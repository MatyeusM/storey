//! Bounded plugin process execution: one lookup under a hard
//! deadline, with concurrent stdin/stdout handling so a plugin
//! filling a pipe cannot deadlock the caller, and a process-group
//! kill on timeout so helpers cannot outlive the lookup.

use std::io::{Read, Write};
use std::process::{Child, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::manifest::ResolvedCommand;

/// Upper bound on one plugin's stdout. Suggestions are a small JSON
/// array; anything beyond this is a malfunctioning plugin, not data.
const MAX_OUTPUT_BYTES: usize = 1 << 20;

pub(crate) struct PluginOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
}

/// Run one plugin lookup under a hard deadline measured from spawn.
///
/// Stdin feeding and stdout draining run on their own threads so a
/// plugin that fills a pipe buffer, or never reads stdin, cannot
/// deadlock the caller before the timer starts (the old sequential
/// feed-then-poll design could hang forever). On timeout the whole
/// process group is killed (unix) so shell/Python helpers cannot
/// outlive the lookup holding the pipes open.
pub(crate) fn run_plugin(
    cmd: &ResolvedCommand,
    input: &[u8],
    timeout: Duration,
) -> Result<PluginOutput> {
    let start = Instant::now();
    let deadline = start + timeout;
    let mut command = std::process::Command::new(&cmd.program);
    command
        .args(&cmd.args)
        .current_dir(&cmd.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child: Child = spawn_retry(&mut command)?;
    let mut stdin = child.stdin.take().context("opening plugin stdin")?;
    let mut stdout = child.stdout.take().context("opening plugin stdout")?;
    let input = input.to_vec();
    let writer = std::thread::spawn(move || {
        let r = stdin.write_all(&input).and_then(|()| stdin.flush());
        r.map_err(|e| e.to_string())
    });
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout
            .by_ref()
            .take((MAX_OUTPUT_BYTES + 1) as u64)
            .read_to_end(&mut buf);
        buf
    });
    let status = wait_child(&mut child, deadline)?;
    let stdout = join_by(reader, deadline, || kill_group(&mut child))?;
    let feed_err = join_by(writer, deadline, || kill_group(&mut child))?;
    if let Err(e) = feed_err
        && status.success()
    {
        anyhow::bail!("writing record to plugin: {e}");
    }
    if stdout.len() > MAX_OUTPUT_BYTES {
        anyhow::bail!("plugin output exceeds {MAX_OUTPUT_BYTES} bytes");
    }
    Ok(PluginOutput { status, stdout })
}

/// Spawn, retrying briefly on ETXTBSY: a plugin binary being
/// replaced (or just written by an installer) can transiently refuse
/// exec with "text file busy" on Linux. Bounded and spawn-only —
/// anything else fails immediately as before.
fn spawn_retry(command: &mut std::process::Command) -> Result<Child> {
    let mut attempt = 0;
    loop {
        match command.spawn() {
            Ok(child) => return Ok(child),
            Err(e) => {
                #[cfg(unix)]
                let busy = e.raw_os_error() == Some(libc::ETXTBSY);
                #[cfg(not(unix))]
                let busy = false;
                attempt += 1;
                if !busy || attempt >= 50 {
                    return Err(e).context("spawning suggester plugin");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// Poll `try_wait` until exit or deadline; on deadline kill the group.
fn wait_child(child: &mut Child, deadline: Instant) -> Result<ExitStatus> {
    loop {
        match child.try_wait().context("polling plugin")? {
            Some(status) => return Ok(status),
            None if Instant::now() >= deadline => {
                kill_group(child);
                let _ = child.wait();
                anyhow::bail!("plugin timed out");
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

/// Join a pipe thread no later than `deadline`; on expiry kill the
/// process group (which closes the pipes) and report a timeout.
fn join_by<T>(
    handle: std::thread::JoinHandle<T>,
    deadline: Instant,
    mut kill: impl FnMut(),
) -> Result<T> {
    loop {
        if handle.is_finished() {
            return handle
                .join()
                .map_err(|_| anyhow::anyhow!("plugin io thread panicked"));
        }
        if Instant::now() >= deadline {
            kill();
            anyhow::bail!("plugin timed out");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Kill the plugin's whole process group on unix (the child was
/// spawned as group leader); fall back to the direct child elsewhere.
/// Grandchildren that setsid away can still escape — plugins are
/// trusted local code, this bounds accidents, not adversaries.
fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    {
        // SAFETY: kill(2) with a stack-derived pgid; ESRCH is fine.
        unsafe {
            libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL);
        }
    }
    let _ = child.kill();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tags::{ExternalPlugin, TagSource};
    use std::path::Path;

    #[cfg(unix)]
    fn script_plugin(tag: &str, body: &str) -> crate::manifest::ResolvedCommand {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "storey-plugin-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("run.sh");
        std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        crate::manifest::ResolvedCommand {
            program: script,
            args: Vec::new(),
            cwd: dir,
        }
    }

    /// Regression: >64 KiB of stdout used to deadlock (parent polled
    /// exit while the child blocked writing to a full pipe).
    #[cfg(unix)]
    #[test]
    fn large_output_does_not_deadlock() {
        let cmd = script_plugin(
            "large",
            "cat >/dev/null; head -c 200000 /dev/zero | tr '\\0' 'a'",
        );
        let out = run_plugin(&cmd, b"rec", Duration::from_secs(10)).unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout.len(), 200_000);
    }

    #[cfg(unix)]
    #[test]
    fn hung_plugin_times_out_promptly() {
        let cmd = script_plugin("hung", "sleep 30");
        let start = Instant::now();
        let r = run_plugin(&cmd, b"rec", Duration::from_millis(300));
        assert!(r.is_err(), "expected timeout, got ok");
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "took {:?}",
            start.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn oversized_output_is_rejected() {
        let cmd = script_plugin(
            "oversized",
            "cat >/dev/null; head -c 2000000 /dev/zero | tr '\\0' 'a'",
        );
        let r = run_plugin(&cmd, b"rec", Duration::from_secs(10));
        assert!(r.is_err());
    }
    /// A capture script records its stdin: rels must arrive absolute,
    /// and an empty stored rel must stay empty (not the root itself).
    #[cfg(unix)]
    #[test]
    fn rels_arrive_absolute() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "storey-plugincap-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("got.json");
        let script = dir.join("cap.sh");
        let body = format!("#!/bin/sh\ncat > {out}\nprintf '[]'\n", out = out.display());
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let plugin = ExternalPlugin::new(script.clone());
        let mut rec = record_named("a.mkv");
        rec.original_rel = "films/a.mkv".into();
        rec.stored_rel = ".files/a.mkv".into();
        assert!(plugin.lookup(&rec, Path::new("/lib")).unwrap().is_empty());
        let got: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
        assert_eq!(got["originalRel"], "/lib/films/a.mkv");
        assert_eq!(got["storedRel"], "/lib/.files/a.mkv");
        rec.stored_rel.clear();
        assert!(plugin.lookup(&rec, Path::new("/lib")).unwrap().is_empty());
        let got: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
        assert_eq!(got["storedRel"], "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn record_named(display_name: &str) -> storey_core::index::Record {
        storey_core::index::Record {
            duplicates: vec![],
            id: "ab".into(),
            display_name: display_name.into(),
            original_rel: display_name.into(),
            stored_rel: String::new(),
            size: 1,
            tags: Default::default(),
        }
    }
}
