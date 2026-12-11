//! `restore` wiring: clear view artifacts, move objects back.

use storey_core::flows::FlowDone;
use storey_core::index::Index;
use storey_core::log::Logger;

use crate::{EXIT_OK, emit, fail, usage_err};

/// `storey restore`: remove view artifacts, move objects back.
pub fn cmd_restore(args: &[String], as_json: bool, _logger: &Logger) -> i32 {
    let (force, dry, dups) = match parse_restore_args(args) {
        Ok(v) => v,
        Err(msg) => return usage_err(&msg),
    };
    let mut opened = match crate::open_locked() {
        Ok(o) => o,
        Err(code) => return code,
    };
    // Heal crash residue before planning (like `view`); dry previews
    // and skipped counts then see the same index `exec` will use.
    storey_core::intake::reconcile_store(&opened.root, &mut opened.ix);
    let stored = storey_core::restore::stored_positions(&opened.ix);
    let rep = storey_core::restore::RestoreReport {
        restored: 0,
        skipped: opened.ix.files.len() - stored.len(),
        conflicts: vec![],
        problems: vec![],
        untracked: vec![],
        moves: Default::default(),
        duplicates_recreated: 0,
        duplicate_paths: vec![],
    };
    if stored.is_empty() && !dups {
        // Nothing to move, but a recorded view key order (e.g. an empty
        // library viewed with --tags=x) must still be cleared, or the
        // phantom view survives the restore.
        if !dry && !opened.ix.view.by.is_empty() {
            opened.ix.view.by.clear();
            if let Err(e) = opened.ix.save(&opened.root) {
                return fail(&format!("{e}"));
            }
        }
        emit("restore", as_json, &rep);
        if !as_json {
            println!("nothing to restore");
        }
        return EXIT_OK;
    }
    let rep = match guard_restore(&mut opened, &stored, force, as_json, rep) {
        Ok(rep) => rep,
        Err(code) => return code,
    };
    run_restore(
        &mut opened,
        RestoreOpts {
            stored: &stored,
            dry,
            dups,
            as_json,
        },
        rep,
    )
}

/// Options for the restore execution stage.
struct RestoreOpts<'a> {
    stored: &'a [usize],
    dry: bool,
    dups: bool,
    as_json: bool,
}

/// Execute the dry preview or the live restore.
fn run_restore(
    opened: &mut crate::Opened,
    opts: RestoreOpts,
    mut rep: storey_core::restore::RestoreReport,
) -> i32 {
    let RestoreOpts {
        stored,
        dry,
        dups,
        as_json,
    } = opts;
    if dry {
        return dry_restore(as_json, &opened.ix, stored, dups, rep);
    }
    let abort = crate::trap_abort();
    match storey_core::restore::exec_restore(&opened.root, &mut opened.ix, &abort, dups) {
        Ok(FlowDone::Done(outcome)) => {
            rep.restored = outcome.restored;
            rep.duplicates_recreated = outcome.duplicates;
            rep.duplicate_paths = outcome.duplicate_paths;
            rep.problems.extend(outcome.failures);
            emit("restore", as_json, &rep);
            if !as_json {
                println!(
                    "restored: {}\nskipped (in place): {}\nduplicates recreated: {}",
                    rep.restored, rep.skipped, rep.duplicates_recreated
                );
            }
            // Forced destruction is named on stderr, not buried in
            // the JSON payload (mirrors `view --force`).
            for u in &rep.untracked {
                crate::stderr_line(&format!(
                    "storey: warning: destroyed untracked {u} (--force)"
                ));
            }
            for c in &rep.conflicts {
                crate::stderr_line(&format!(
                    "storey: warning: overwrote conflict {c} (--force)"
                ));
            }
            // Duplicate-recreation failures are problems: report-only
            // exit 1 like every other flow, never a silent success.
            if rep.problems.is_empty() {
                EXIT_OK
            } else {
                crate::EXIT_FAILURE
            }
        }
        Ok(FlowDone::Aborted) => crate::emergency_save(&opened.root, &opened.ix),
        Err(e) => fail(&format!("{e}")),
    }
}

fn parse_restore_args(args: &[String]) -> Result<(bool, bool, bool), String> {
    let mut force = false;
    let mut dry = false;
    let mut dups = false;
    for a in args {
        match a.as_str() {
            "--force" => force = true,
            "--dry-run" => dry = true,
            "--duplicates" => dups = true,
            _ => return Err(format!("restore: unknown argument {a:?}")),
        }
    }
    Ok((force, dry, dups))
}

/// Enforce the untracked/conflict/missing guards, returning the
/// filled report. Guard exits print their own notice.
fn guard_restore(
    opened: &mut crate::Opened,
    stored: &[usize],
    force: bool,
    as_json: bool,
    mut rep: storey_core::restore::RestoreReport,
) -> Result<storey_core::restore::RestoreReport, i32> {
    let untracked = match find_untracked_for(&opened.root, &opened.ix) {
        Ok(u) => u,
        Err(e) => return Err(fail(&format!("{e}"))),
    };
    rep.untracked = untracked;
    let found = storey_core::restore::find_conflicts(&opened.root, &opened.ix, stored);
    rep.conflicts = found;
    let has_conflicts = !rep.conflicts.is_empty();
    if (!rep.untracked.is_empty() || has_conflicts) && !force {
        emit("restore", as_json, &rep);
        report_blocked(&rep.untracked, &rep.conflicts);
        return Err(crate::EXIT_FAILURE);
    }
    let missing = storey_core::restore::missing_stored(&opened.root, &opened.ix, stored);
    if !missing.is_empty() {
        rep.problems = missing.clone();
        emit("restore", as_json, &rep);
        return Err(fail(&format!(
            "restore: {} stored file(s) missing: {}",
            missing.len(),
            missing.join(", ")
        )));
    }
    Ok(rep)
}

/// Preview restoration without touching files or the index.
fn dry_restore(
    as_json: bool,
    ix: &Index,
    stored: &[usize],
    dups: bool,
    mut rep: storey_core::restore::RestoreReport,
) -> i32 {
    rep.moves = storey_core::restore::restore_moves(ix, stored);
    if dups {
        rep.duplicate_paths = storey_core::restore::planned_duplicates(ix);
        rep.duplicates_recreated = rep.duplicate_paths.len();
    }
    emit("restore", as_json, &rep);
    if !as_json {
        println!(
            "restore (dry run)\nmove back: {}\nconflicts: {}\nduplicates to recreate: {}",
            rep.moves.len(),
            rep.conflicts.len(),
            rep.duplicates_recreated
        );
    }
    EXIT_OK
}

/// Untracked files for the restore block check.
fn find_untracked_for(root: &std::path::Path, ix: &Index) -> anyhow::Result<Vec<String>> {
    let tracked = storey_core::library::current_locations(&ix.files);
    let artifacts: std::collections::HashSet<String> =
        storey_core::views::plan_set(&ix.files, &ix.view.by)
            .into_iter()
            .collect();
    storey_core::library::find_untracked(root, &tracked, &artifacts)
}

/// Block notice shared with `view` (restore names its own command).
fn report_blocked(untracked: &[String], conflicts: &[String]) {
    crate::stderr_line("storey: restore: blocked (use --force to destroy/overwrite):");
    for u in untracked {
        crate::stderr_line(&format!("  untracked: {u}"));
    }
    for c in conflicts {
        crate::stderr_line(&format!("  conflict: {c}"));
    }
}
