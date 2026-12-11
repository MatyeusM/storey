//! Store reconciliation: heal `.files/` crash residue by
//! repointing records whose location is gone (sibling of `intake`).

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::hash;
use crate::index::Index;
use crate::intake::on_disk;
use crate::library;

/// gone repoints it (tags kept); anything else is reported.
pub fn reconcile_store(root: &Path, ix: &mut Index) -> Vec<String> {
    let referenced: HashSet<String> = ix
        .files
        .iter()
        .filter(|r| r.stored())
        .map(|r| r.stored_rel.clone())
        .collect();
    let store = root.join(crate::index::STORE_DIR);
    let entries = match std::fs::read_dir(&store) {
        Ok(e) => e,
        Err(_) => return vec![],
    };
    let by_hash: HashMap<String, usize> = ix
        .files
        .iter()
        .enumerate()
        .map(|(i, r)| (r.id.clone(), i))
        .collect();
    let mut orphans = Vec::new();
    for entry in entries.flatten() {
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(true) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if unsafe_store_name(&name) {
            orphans.push(format!(
                "{}/{name}: skipped (unsafe store name)",
                crate::index::STORE_DIR
            ));
            continue;
        }
        let rel = format!("{}/{name}", crate::index::STORE_DIR);
        if referenced.contains(&rel) {
            continue;
        }
        match repoint_or_orphan(root, ix, &by_hash, &rel) {
            Ok(()) => {}
            Err(msg) => orphans.push(msg),
        }
    }
    orphans
}

/// Hash one stranded store file; repoint its record when the record's
/// location is gone, else report it as an orphan. Err carries the
/// orphan/problem string.
fn repoint_or_orphan(
    root: &Path,
    ix: &mut Index,
    by_hash: &HashMap<String, usize>,
    rel: &str,
) -> Result<(), String> {
    let abs = root.join(library::from_slash(rel));
    let (hash, size) = hash::file(&abs).map_err(|e| format!("{rel}: {e}"))?;
    match by_hash.get(&hash) {
        Some(&j) if !on_disk(root, ix.files[j].location()) => {
            ix.files[j].stored_rel = rel.to_string();
            ix.files[j].size = size;
            Ok(())
        }
        _ => Err(rel.to_string()),
    }
}

/// A `.files/` entry name that could never validate as `storedRel`.
fn unsafe_store_name(name: &str) -> bool {
    crate::validate::basename(name).is_err() || crate::validate::is_system_component(name)
}
