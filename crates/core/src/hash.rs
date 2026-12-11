//! SHA-256 file hashing with a worker pool (NumCPU-1, one core
//! left for UI/OS, per `docs/ARCHITECTURE.md`).

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

/// Default pool size: NumCPU-1, minimum 1.
pub fn workers() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get().saturating_sub(1).max(1))
        .unwrap_or(1)
}

/// Hash one file, returning hex digest and size. Non-regular files
/// (FIFOs, devices, sockets) are refused before opening: opening a
/// FIFO for reading blocks until a writer appears, which would hang
/// a verify/intake worker indefinitely on a crafted index.
pub fn file(path: &Path) -> Result<(String, i64)> {
    let md = std::fs::metadata(path).with_context(|| format!("open {}", path.display()))?;
    if !md.is_file() {
        anyhow::bail!("not a regular file: {}", path.display());
    }
    let mut f = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut h = Sha256::new();
    let n = std::io::copy(&mut f, &mut h)? as i64;
    Ok((format!("{:x}", h.finalize()), n))
}

/// Whether the error chain bottoms out in an absent file.
fn is_not_found(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        c.downcast_ref::<std::io::Error>()
            .map(|io| io.kind() == std::io::ErrorKind::NotFound)
            .unwrap_or(false)
    })
}

/// Outcome for one path. Failures are report-only, never fatal.
#[derive(Clone)]
pub struct Outcome {
    pub path: PathBuf,
    pub hash: String,
    pub size: i64,
    pub error: Option<String>,
    /// The failure was an absent file (NotFound), so callers can
    /// prune instead of reporting.
    pub missing: bool,
}

/// Hash paths concurrently. `progress` runs after each file with
/// (done, total, path) — live, as workers finish. `abort` is
/// polled between files: set it to stop early, keeping whatever
/// finished so far. Results arrive unordered.
pub fn files(
    paths: &[PathBuf],
    workers: usize,
    abort: &AtomicBool,
    mut progress: impl FnMut(usize, usize, &Path),
) -> Vec<Outcome> {
    use std::sync::atomic::Ordering;
    let workers = workers.max(1);
    let (out_tx, out_rx) = std::sync::mpsc::channel::<Outcome>();
    let chunk = paths.len().div_ceil(workers).max(1);
    let mut results = Vec::with_capacity(paths.len());
    std::thread::scope(|s| {
        for group in paths.chunks(chunk) {
            let out_tx = out_tx.clone();
            s.spawn(move || {
                for p in group {
                    if abort.load(Ordering::Relaxed) {
                        break;
                    }
                    let outcome = match file(p) {
                        Ok((hash, size)) => Outcome {
                            path: p.clone(),
                            hash,
                            size,
                            error: None,
                            missing: false,
                        },
                        Err(e) => Outcome {
                            path: p.clone(),
                            hash: String::new(),
                            size: 0,
                            missing: is_not_found(&e),
                            error: Some(e.to_string()),
                        },
                    };
                    if out_tx.send(outcome).is_err() {
                        break;
                    }
                }
            });
        }
        drop(out_tx);
        // Drain inside the scope so progress flows while workers run;
        // the loop ends when the last worker drops its sender.
        for outcome in out_rx {
            results.push(outcome);
            let last = &results[results.len() - 1];
            progress(results.len(), paths.len(), &last.path);
        }
    });
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_a_file() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("storey-core-hash-{}", std::process::id()));
        std::fs::write(&path, b"hello").unwrap();
        let (hash, size) = file(&path).unwrap();
        assert_eq!(size, 5);
        assert_eq!(hash.len(), 64);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn pool_reports_failures() {
        let missing = PathBuf::from("/no/such/file/ever.txt");
        let calm = AtomicBool::new(false);
        let out = files(std::slice::from_ref(&missing), 2, &calm, |_, _, _| {});
        assert_eq!(out.len(), 1);
        assert!(out[0].error.is_some());
        assert!(out[0].missing);
    }

    #[test]
    fn default_workers_sane() {
        assert!(workers() >= 1);
    }
}
