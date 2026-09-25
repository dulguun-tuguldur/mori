// ABOUTME: User settings from config.toml and the file locations mori uses.
// ABOUTME: Locations honor MORI_CONFIG_DIR / MORI_STATE_DIR, then XDG, then HOME.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaunchMode {
    #[default]
    Exec,
    Return,
    Tmux,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub launch_mode: LaunchMode,
    pub strip_domains: Vec<String>,
    pub default_user: Option<String>,
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, toml::de::Error> {
        toml::from_str(text)
    }

    /// Loads the config file; a missing file means all defaults.
    pub fn load(path: &Path) -> anyhow::Result<Config> {
        if !path.exists() {
            return Ok(Config::default());
        }
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        Config::parse(&text).with_context(|| format!("failed to parse {}", path.display()))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Paths {
    pub config_dir: PathBuf,
    pub state_dir: PathBuf,
}

impl Paths {
    pub fn from_env() -> anyhow::Result<Paths> {
        Paths::resolve(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
    }

    /// Resolves locations using `get` to read environment variables.
    pub fn resolve(get: impl Fn(&str) -> Option<String>) -> anyhow::Result<Paths> {
        let home = get("HOME").map(PathBuf::from);
        let config_dir = match (get("MORI_CONFIG_DIR"), get("XDG_CONFIG_HOME"), &home) {
            (Some(dir), _, _) => PathBuf::from(dir),
            (None, Some(xdg), _) => PathBuf::from(xdg).join("mori"),
            (None, None, Some(home)) => home.join(".config").join("mori"),
            (None, None, None) => bail!("cannot locate config directory: HOME is not set"),
        };
        let state_dir = match (get("MORI_STATE_DIR"), get("XDG_STATE_HOME"), &home) {
            (Some(dir), _, _) => PathBuf::from(dir),
            (None, Some(xdg), _) => PathBuf::from(xdg).join("mori"),
            (None, None, Some(home)) => home.join(".local").join("state").join("mori"),
            (None, None, None) => bail!("cannot locate state directory: HOME is not set"),
        };
        Ok(Paths {
            config_dir,
            state_dir,
        })
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    pub fn hosts_file(&self) -> PathBuf {
        self.config_dir.join("hosts.toml")
    }

    pub fn backup_file(&self) -> PathBuf {
        self.config_dir.join("hosts.toml.bak")
    }

    pub fn history_file(&self) -> PathBuf {
        self.state_dir.join("history.json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn empty_config_uses_defaults() {
        let config = Config::parse("").unwrap();
        assert_eq!(config, Config::default());
        assert_eq!(config.launch_mode, LaunchMode::Exec);
    }

    #[test]
    fn parses_all_fields() {
        let config = Config::parse(
            "launch_mode = \"tmux\"\nstrip_domains = [\"ipa.internal\"]\ndefault_user = \"dulguun\"\n",
        )
        .unwrap();
        assert_eq!(config.launch_mode, LaunchMode::Tmux);
        assert_eq!(config.strip_domains, vec!["ipa.internal"]);
        assert_eq!(config.default_user.as_deref(), Some("dulguun"));
    }

    #[test]
    fn rejects_unknown_keys() {
        let err = Config::parse("lunch_mode = \"exec\"\n").unwrap_err();
        assert!(err.to_string().contains("lunch_mode"), "{err}");
    }

    #[test]
    fn missing_file_is_default() {
        let config = Config::load(Path::new("/nonexistent/mori/config.toml")).unwrap();
        assert_eq!(config, Config::default());
    }

    #[test]
    fn paths_default_to_home() {
        let paths = Paths::resolve(env(&[("HOME", "/home/d")])).unwrap();
        assert_eq!(
            paths.hosts_file(),
            PathBuf::from("/home/d/.config/mori/hosts.toml")
        );
        assert_eq!(
            paths.history_file(),
            PathBuf::from("/home/d/.local/state/mori/history.json")
        );
    }

    #[test]
    fn paths_honor_xdg() {
        let paths = Paths::resolve(env(&[
            ("HOME", "/home/d"),
            ("XDG_CONFIG_HOME", "/xdg/config"),
            ("XDG_STATE_HOME", "/xdg/state"),
        ]))
        .unwrap();
        assert_eq!(paths.config_dir, PathBuf::from("/xdg/config/mori"));
        assert_eq!(paths.state_dir, PathBuf::from("/xdg/state/mori"));
    }

    #[test]
    fn mori_overrides_win() {
        let paths = Paths::resolve(env(&[
            ("HOME", "/home/d"),
            ("XDG_CONFIG_HOME", "/xdg/config"),
            ("MORI_CONFIG_DIR", "/tmp/cfg"),
            ("MORI_STATE_DIR", "/tmp/state"),
        ]))
        .unwrap();
        assert_eq!(paths.config_dir, PathBuf::from("/tmp/cfg"));
        assert_eq!(paths.state_dir, PathBuf::from("/tmp/state"));
    }

    #[test]
    fn no_home_is_an_error() {
        assert!(Paths::resolve(env(&[])).is_err());
    }
}
