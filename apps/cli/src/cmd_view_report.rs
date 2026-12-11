//! `view` reports: dry previews, block notices, summaries.

use std::collections::BTreeMap;

use crate::{EXIT_FAILURE, EXIT_OK, emit};
use storey_core::materialize::{self, ViewReport};

pub(crate) fn dry_view(
    as_json: bool,
    by: &[String],
    moves: &BTreeMap<String, Option<String>>,
    links: &[storey_core::views::Link],
    mut rep: ViewReport,
) -> i32 {
    rep.moves = moves
        .iter()
        .map(|(k, v)| (k.clone(), v.clone().unwrap_or_default()))
        .collect();
    rep.plan = materialize::link_paths(links);
    emit("view", as_json, &rep);
    print_summary(as_json, by, rep.moves.len(), &rep, true);
    EXIT_OK
}

pub(crate) fn blocked(as_json: bool, rep: &ViewReport, extra: &[String]) -> i32 {
    emit("view", as_json, rep);
    crate::stderr_line("storey: view: blocked (use --force to destroy/overwrite):");
    for u in &rep.untracked {
        crate::stderr_line(&format!("  untracked: {u}"));
    }
    for line in extra {
        crate::stderr_line(line);
    }
    EXIT_FAILURE
}

pub(crate) fn orphan_lines(orphans: &[String]) -> Vec<String> {
    orphans
        .iter()
        .map(|o| format!("  orphaned store file: {o}"))
        .collect()
}

pub(crate) fn print_summary(
    as_json: bool,
    by: &[String],
    moved: usize,
    rep: &ViewReport,
    dry: bool,
) {
    if as_json {
        return;
    }
    let suffix = if dry { " (dry run)" } else { "" };
    println!(
        "view by {}{}\nmoved: {}\nduplicates (kept): {}\nlinks: {}\nlink errors: {}\nunsorted: {}",
        by.join(","),
        suffix,
        moved,
        rep.duplicates.len(),
        rep.links,
        rep.link_errors.len(),
        rep.unsorted
    );
    // `--force` destroys untracked files: name them on stderr even
    // though the blocked notice only fires without force.
    if !dry {
        for u in &rep.untracked {
            crate::stderr_line(&format!(
                "storey: warning: destroyed untracked {u} (--force)"
            ));
        }
    }
}
