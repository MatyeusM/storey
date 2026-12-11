//! Tag-suggestion sources: one built-in, plus plugins.
//!
//! The built-in source is embedded file metadata (`storey-meta`):
//! local-only by construction. Every other source is an external
//! plugin so authors can use any language (including network
//! lookups). [`ExternalPlugin`] speaks
//! the protocol (record JSON on stdin with rels absolutized against
//! the library root, suggestion array on stdout) for either a direct
//! executable or a directory holding `manifest.json`; [`TagSource`] stays as the object-safe trait UIs
//! program against, with [`rank`] to merge results.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::manifest::{self, ResolvedCommand};
use crate::settings::PluginDecl;
use storey_core::index::Record;

/// One suggested `category = value` tag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub category: String,
    pub value: String,
    /// 0.0..=1.0 confidence, for ranking.
    pub score: f32,
    /// Where the suggestion came from (plugin name).
    pub source: String,
}

/// An external database the UIs can query for tag values.
pub trait TagSource {
    /// Stable source name shown in the UI.
    fn name(&self) -> &str;

    /// True when a lookup can currently run (program present).
    fn available(&self) -> bool;

    /// Suggest tags for a record. Empty is a valid answer.
    ///
    /// `root` is the absolute library root: both rels are sent absolute
    /// so plugins can open the file without knowing the library layout.
    fn lookup(&self, record: &Record, root: &Path) -> Result<Vec<Suggestion>>;
}

/// External suggester plugin from `ui.toml` plus `manifest.json`.
pub struct ExternalPlugin {
    name: String,
    cmd: ResolvedCommand,
    extensions: Vec<String>,
    timeout: Duration,
}

impl ExternalPlugin {
    /// Direct executable, no filter, 10s timeout.
    pub fn new(bin: impl Into<PathBuf>) -> Self {
        let bin = bin.into();
        let cwd = bin
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            name: "external".to_string(),
            cmd: ResolvedCommand {
                program: bin,
                args: Vec::new(),
                cwd,
            },
            extensions: Vec::new(),
            timeout: Duration::from_secs(10),
        }
    }

    /// Build from a `ui.toml` entry, resolving `manifest.json` dirs.
    pub fn from_decl(decl: &PluginDecl) -> Result<Self> {
        let cmd = manifest::resolve(&decl.path)
            .with_context(|| format!("resolving plugin {}", decl.name))?;
        Ok(Self {
            name: decl.name.clone(),
            cmd,
            extensions: decl
                .extensions
                .iter()
                .map(|e| lower(e.trim().trim_start_matches('.')))
                .collect(),
            timeout: Duration::from_secs(decl.timeout_secs.max(1)),
        })
    }

    /// False when the record's extension is not in the allow-list.
    fn matches(&self, record: &Record) -> bool {
        if self.extensions.is_empty() {
            return true;
        }
        // `Path::extension` semantics: a dotless name ("Makefile") has
        // no extension and never matches, unlike an rsplit on '.'.
        match Path::new(&record.display_name).extension() {
            Some(ext) => self
                .extensions
                .iter()
                .any(|e| e == &lower(&ext.to_string_lossy())),
            None => false,
        }
    }
}

impl TagSource for ExternalPlugin {
    fn name(&self) -> &str {
        &self.name
    }

    fn available(&self) -> bool {
        program_present(&self.cmd.program)
    }

    fn lookup(&self, record: &Record, root: &Path) -> Result<Vec<Suggestion>> {
        if !self.matches(record) {
            return Ok(Vec::new());
        }
        let input = serde_json::to_string(&for_plugin(record, root)).context("encoding record")?;
        let out = crate::plugin_run::run_plugin(&self.cmd, input.as_bytes(), self.timeout)?;
        if !out.status.success() {
            anyhow::bail!("plugin {} exited with {}", self.name, out.status);
        }
        serde_json::from_slice(&out.stdout).context("parsing plugin suggestions")
    }
}

/// Clone `record` with both rels absolutized against the library root,
/// so plugins receive openable paths instead of root-relative ones.
fn for_plugin(record: &Record, root: &Path) -> Record {
    let mut out = record.clone();
    out.original_rel = join_abs(root, &record.original_rel);
    out.stored_rel = join_abs(root, &record.stored_rel);
    out
}

/// `root.join(rel)`, keeping empty rels empty (file not yet stored).
fn join_abs(root: &Path, rel: &str) -> String {
    if rel.is_empty() {
        String::new()
    } else {
        root.join(rel).to_string_lossy().into_owned()
    }
}

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// True when the program exists (and is executable where the OS
/// records an execute bit), or is a bare name assumed to be on PATH.
fn program_present(program: &std::path::Path) -> bool {
    let text = program.to_string_lossy();
    if text.is_empty() {
        return false;
    }
    if text.contains('/') || text.contains('\\') {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(program)
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        }
        #[cfg(not(unix))]
        {
            program.is_file()
        }
    } else {
        true
    }
}

/// Keep the highest score per (category, value), sorted by score.
/// Scores are clamped to the documented 0.0..=1.0 range (NaN → 0)
/// before sorting; dedupe is global, not just adjacent (`dedup_by`
/// alone would keep a 0.9/0.4 pair separated by a 0.5 suggestion).
pub fn rank(mut suggestions: Vec<Suggestion>) -> Vec<Suggestion> {
    for s in &mut suggestions {
        s.score = if s.score.is_finite() {
            s.score.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    suggestions.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut seen = std::collections::HashSet::new();
    suggestions.retain(|s| seen.insert((s.category.clone(), s.value.clone())));
    suggestions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rank_orders_and_dedupes() {
        let out = rank(vec![
            suggestion("actor", "X", 0.2),
            suggestion("actor", "Y", 0.9),
            suggestion("actor", "Y", 0.9),
        ]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].value, "Y");
    }

    #[test]
    fn rank_dedupes_non_adjacent_and_clamps() {
        let out = rank(vec![
            suggestion("actor", "Y", 0.9),
            suggestion("actor", "Z", 0.5),
            suggestion("actor", "Y", 0.4),
            suggestion("actor", "W", 7.5),
            suggestion("actor", "V", f32::NAN),
        ]);
        let vals: Vec<&str> = out.iter().map(|s| s.value.as_str()).collect();
        assert_eq!(vals, vec!["W", "Y", "Z", "V"]);
        assert_eq!(out[0].score, 1.0);
        assert_eq!(out[3].score, 0.0);
    }

    #[test]
    fn dotless_names_have_no_extension() {
        let mut p = ExternalPlugin::new("/bin/true");
        p.extensions = vec!["makefile".to_string()];
        assert!(!p.matches(&record_named("Makefile")));
        // A leading dot in the configured extension is normalized away.
        let decl_ext = lower(".MKV".trim().trim_start_matches('.'));
        p.extensions = vec![decl_ext];
        assert!(p.matches(&record_named("film.mkv")));
    }

    #[test]
    fn suggestion_roundtrips_json() {
        let s = suggestion("actor", "X", 0.5);
        let back: Suggestion = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn extension_filter_skips() {
        let mut p = ExternalPlugin::new("/bin/true");
        p.extensions = vec!["mp3".to_string()];
        let rec = record_named("film.mkv");
        assert!(p.lookup(&rec, Path::new("/lib")).unwrap().is_empty());
    }

    fn record_named(display_name: &str) -> Record {
        Record {
            duplicates: vec![],
            id: "ab".into(),
            display_name: display_name.into(),
            original_rel: display_name.into(),
            stored_rel: String::new(),
            size: 1,
            tags: Default::default(),
        }
    }

    fn suggestion(category: &str, value: &str, score: f32) -> Suggestion {
        Suggestion {
            category: category.into(),
            value: value.into(),
            score,
            source: "test".into(),
        }
    }
}
