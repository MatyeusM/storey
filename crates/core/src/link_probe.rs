//! Link-capability probe for `view` (sibling of `materialize_fs`).

use std::path::Path;

use crate::index::STORE_DIR;

/// Verify the store can host view links before anything moves:
/// symlink preferred, hard link fallback.
///
/// The probe lives in its own uniquely-named directory inside `.files/` so
/// it can never collide with — let alone truncate — a stored object (a file
/// legitimately named `.probe-target` used to be destroyed on every view).
pub fn probe_links(root: &Path) -> anyhow::Result<()> {
    let stamp = format!(
        ".probe-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let dir = root.join(STORE_DIR);
    let mut probe_dir = None;
    for i in 0..100 {
        let candidate = dir.join(format!("{stamp}-{i}"));
        match std::fs::create_dir(&candidate) {
            Ok(()) => {
                probe_dir = Some(candidate);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    let probe_dir = probe_dir.ok_or_else(|| anyhow::anyhow!("no free probe name in {dir:?}"))?;
    let result = (|| {
        let target = probe_dir.join("target");
        std::fs::write(&target, [])?;
        let link = probe_dir.join("link");
        let ok = symlink_probe(&link).is_ok() || std::fs::hard_link(&target, &link).is_ok();
        if ok {
            Ok(())
        } else {
            anyhow::bail!(
                "view links need symlinks or hard links, and this filesystem supports neither \
                 (exFAT/FAT32 drives, Windows without developer mode, or a store spanning volumes \
                 all fail this way)"
            )
        }
    })();
    let _ = std::fs::remove_dir_all(&probe_dir);
    result
}

#[cfg(unix)]
fn symlink_probe(probe: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink("target", probe)
}

#[cfg(windows)]
fn symlink_probe(probe: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file("target", probe)
}

#[cfg(not(any(unix, windows)))]
fn symlink_probe(probe: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        probe.display().to_string(),
    ))
}
