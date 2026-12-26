use std::path::{Path, PathBuf};

use serde::Deserialize;

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// `~/Library/Application Support/tablar`
pub fn default_data_dir() -> PathBuf {
    home().join("Library/Application Support/tablar")
}

/// Where the legacy Electron app (Gstell) kept its nedb files.
pub fn legacy_data_dir() -> PathBuf {
    home().join("Library/Application Support/Gstell/data")
}

/// The database inside a data folder.
pub fn db_path(data_dir: &Path) -> PathBuf {
    data_dir.join("tablar.sqlite")
}

/// The subset of the legacy `config.yaml` that still applies. Unknown keys
/// (appMode, studyMode, globalShortcut, ...) are ignored.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub open_tabs_in_new_window: bool,
    /// WebSocket port the browser extension connects to.
    pub port: u16,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            open_tabs_in_new_window: false,
            port: 8083,
        }
    }
}

impl Config {
    /// Missing file means defaults; a malformed file is an error the user should see.
    pub fn load(path: &Path) -> anyhow::Result<Config> {
        match std::fs::read_to_string(path) {
            Ok(text) if text.trim().is_empty() => Ok(Config::default()),
            Ok(text) => Ok(serde_yaml::from_str(&text)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_legacy_config() {
        let yaml = "globalShortcut: Cmd+Enter\nappMode: gstell\nopenTabsInNewWindow: true\n";
        let c: Config = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(
            c,
            Config {
                open_tabs_in_new_window: true,
                port: 8083
            }
        );
    }

    #[test]
    fn missing_file_is_default() {
        assert_eq!(
            Config::load(Path::new("/nonexistent/config.yaml")).unwrap(),
            Config::default()
        );
    }
}
