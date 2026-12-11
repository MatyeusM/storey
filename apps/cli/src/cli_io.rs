//! Stderr diagnostics: JSONL under `--json`, plain text otherwise,
//! so failure paths keep the machine-readable stream parseable.

/// Set once argv is scanned: diagnostics must know whether stderr
/// carries the JSONL stream or plain human text.
static AS_JSON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// One stderr diagnostic line: JSONL under `--json` (so the stream
/// stays machine-parseable on failure paths too), plain otherwise.
pub(crate) fn stderr_line(msg: &str) {
    if AS_JSON.load(std::sync::atomic::Ordering::Relaxed) {
        let line = serde_json::json!({"level": "error", "msg": msg}).to_string();
        eprintln!("{line}");
    } else {
        eprintln!("{msg}");
    }
}

/// Record whether `--json` was passed (set once argv is scanned).
pub(crate) fn set_as_json(v: bool) {
    AS_JSON.store(v, std::sync::atomic::Ordering::Relaxed);
}

fn usage_text() -> String {
    format!(
        "storey {}\nusage: storey [--json] [--quiet] <command> [args]\n\
         commands: init update view list tag remove|rm mv restore status\n\
         logs and hashing progress go to stderr (JSONL under --json);\n\
         see docs/CLI-CONTRACT.md",
        env!("CARGO_PKG_VERSION")
    )
}

/// Program usage as requested output (`--help`, bare invocation):
/// stdout, even when `--json` was also passed — the user asked for
/// the text itself.
pub(crate) fn usage() {
    println!("{}", usage_text());
}

/// Usage as a diagnostic (unknown command): stderr, JSONL-encoded
/// under `--json` so stdout stays reserved for the envelope.
pub(crate) fn usage_diagnostic() {
    stderr_line(&usage_text());
}
