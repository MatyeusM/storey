//! Shared UI settings: OS config dir plus `storey/ui.toml`.
//!
//! The file is optional; missing means defaults. Plugins are an
//! ordered `[[plugins]]` array so each entry can carry its own path,
//! enable flag, extension filter, and timeout:
//!
//! ```toml
//! [gui]
//! rem_px = 18
//! [[plugins]]
//! name = "music"
//! path = "/home/u/bin/storey-suggest-music"
//! enabled = true
//! extensions = ["mp3", "flac"]
//! timeout_secs = 10
//! ```

use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

fn default_enabled() -> bool {
    true
}

fn default_timeout() -> u64 {
    10
}

/// One plugin entry in `ui.toml`. Unknown keys are rejected so a
/// typo'd `enabled = false` can never silently leave a plugin on —
/// the load error is surfaced by the GUI instead of vanishing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginDecl {
    pub name: String,
    pub path: PathBuf,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
}

/// Whole `ui.toml` document.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub plugins: Vec<PluginDecl>,
    /// `[gui]` design-token overrides (colors, base font size).
    #[serde(default)]
    pub gui: crate::theme::GuiOverrides,
}

/// Env var as a config directory, ignoring empty/relative values:
/// per the XDG spec those are invalid, and honoring them would let a
/// launch directory smuggle in `./storey/ui.toml` (and its plugins).
fn env_dir(name: &str) -> Option<PathBuf> {
    let v = std::env::var_os(name)?;
    let p = PathBuf::from(v);
    if p.is_absolute() { Some(p) } else { None }
}

/// OS config base: `APPDATA` on Windows, Library on macOS, XDG on Linux.
pub fn config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        env_dir("APPDATA")
    }
    #[cfg(target_os = "macos")]
    {
        env_dir("HOME").map(|h| h.join("Library").join("Application Support"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(xdg) = env_dir("XDG_CONFIG_HOME") {
            return Some(xdg);
        }
        env_dir("HOME").map(|h| h.join(".config"))
    }
}

/// Full path to `storey/ui.toml`, or None when no home is known.
pub fn config_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("storey").join("ui.toml"))
}

/// Load settings; missing file yields defaults.
pub fn load() -> Result<Settings> {
    let Some(path) = config_path() else {
        return Ok(Settings::default());
    };
    load_from(&path)
}

/// Load from an explicit path; missing file yields defaults.
pub fn load_from(path: &std::path::Path) -> Result<Settings> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        Ok(text) => parse(&text),
    }
}

/// Parse `ui.toml` text.
pub fn parse(text: &str) -> Result<Settings> {
    toml::from_str(text).context("parsing ui.toml")
}

impl Settings {
    /// Enabled plugins in declared order.
    pub fn enabled_plugins(&self) -> impl Iterator<Item = &PluginDecl> {
        self.plugins.iter().filter(|p| p.enabled)
    }

    /// Write settings atomically (temp file in the same directory,
    /// fsync, rename), creating parent dirs. A crash or a second GUI
    /// instance mid-write can never leave a truncated `ui.toml`.
    pub fn save_to(&self, path: &std::path::Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        let text = toml::to_string_pretty(self).context("encoding ui.toml")?;
        let dir = path.parent().unwrap_or(std::path::Path::new("."));
        let stem = path.file_name().unwrap_or_default().to_string_lossy();
        let tmp = dir.join(format!("{stem}.tmp-{}", std::process::id()));
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)
                .with_context(|| format!("writing {}", path.display()))?;
            f.write_all(text.as_bytes())
                .with_context(|| format!("writing {}", path.display()))?;
            f.sync_all().ok();
        }
        std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_when_empty() {
        let s: Settings = parse("").unwrap();
        assert!(s.plugins.is_empty());
    }

    #[test]
    fn parses_plugin_array() {
        let s = parse(
            "[[plugins]]\nname = \"music\"\npath = \"/bin/x\"\n"
                .to_owned()
                .as_str(),
        )
        .unwrap();
        assert_eq!(s.plugins.len(), 1);
        assert!(s.plugins[0].enabled);
        assert_eq!(s.plugins[0].timeout_secs, 10);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = std::env::temp_dir().join("storey-no-such-file-ui-toml");
        let s = load_from(&dir.join("ui.toml")).unwrap();
        assert!(s.plugins.is_empty());
    }

    #[test]
    fn parses_gui_overrides() {
        let s = parse("[gui]\nrem_px = 18\ndanger = \"#ff00ff\"\n").unwrap();
        let theme = crate::theme::GuiTheme::resolve(&s.gui);
        assert_eq!(theme.rem_px, 18.0);
        assert_eq!(theme.danger, "#ff00ff");
        assert_eq!(theme.background, crate::theme::BACKGROUND);
    }

    #[test]
    fn disabled_plugins_filtered() {
        let text = "[[plugins]]\nname = \"a\"\npath = \"/a\"\nenabled = false\n".to_owned()
            + "[[plugins]]\nname = \"b\"\npath = \"/b\"\n";
        let s = parse(&text).unwrap();
        let names: Vec<_> = s.enabled_plugins().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["b"]);
    }
}
