//! Library write lock: atomic create with the owner pid inside.
//! A second writer fails loudly instead of clobbering records. A
//! leftover lock (killed process) needs a manual remove, which the
//! error names along with the owning pid. Held across the whole
//! read-modify-write span; readers never lock (the index saves
//! atomically).
//!
//! The lock file carries a random token; drop only removes the file
//! when it still carries ours, so a holder whose lock was manually
//! removed and recreated by a successor never deletes the successor's
//! lock out from under it.

use std::path::{Path, PathBuf};

use crate::index;

/// Owned write lock; removed on drop (only if still ours).
pub struct Guard {
    path: PathBuf,
    token: String,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let ours = std::fs::read_to_string(&self.path)
            .map(|s| s.trim() == self.token.trim())
            .unwrap_or(false);
        if ours {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn lock_token() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    // Not cryptographic — ownership discrimination only needs to be
    // unique per acquisition in practice (pid + timestamp + a mix).
    let mix =
        nanos ^ ((std::process::id() as u128) << 64) ^ ((nanos >> 32) * 0x9e37_79b9_7f4a_7c15);
    format!("{}-{mix:x}", std::process::id())
}

/// Claim the library for writing.
pub fn acquire(root: &Path) -> Result<Guard, String> {
    let path = root.join(index::LOCK_NAME);
    let created = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .is_ok();
    if !created {
        let holder = std::fs::read_to_string(&path)
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "unknown".to_string());
        // Tokens are `<pid>-<mix>`; the message names the pid.
        let holder = if holder.is_empty() {
            "unknown".into()
        } else {
            holder.split('-').next().unwrap_or("unknown").to_string()
        };
        return Err(format!(
            "library locked by pid {holder} (remove {} if no storey process is running)",
            path.display()
        ));
    }
    let token = lock_token();
    if std::fs::write(&path, format!("{token}\n")).is_err() {
        let _ = std::fs::remove_file(&path);
        return Err(format!("cannot write lock {}", path.display()));
    }
    Ok(Guard { path, token })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("storey-core-lock-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn second_writer_fails_and_drop_removes() {
        let d = dir("basic");
        let g = acquire(&d).unwrap();
        assert!(acquire(&d).is_err());
        drop(g);
        assert!(!d.join(index::LOCK_NAME).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn drop_never_removes_a_successors_lock() {
        let d = dir("successor");
        let first = acquire(&d).unwrap();
        // Manual removal + a successor acquiring, as an operator (or a
        // stale-lock cleanup) might do while the first holder lives.
        std::fs::remove_file(d.join(index::LOCK_NAME)).unwrap();
        let second = acquire(&d).unwrap();
        drop(first);
        assert!(d.join(index::LOCK_NAME).exists(), "successor lock deleted");
        drop(second);
        assert!(!d.join(index::LOCK_NAME).exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}
