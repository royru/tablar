use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Where the window was, so that it opens there again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPlace {
    /// Identifies the display; the position is relative to it.
    pub display: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The file inside a data folder.
pub fn window_path(data_dir: &Path) -> PathBuf {
    data_dir.join("window.yaml")
}

impl WindowPlace {
    /// A missing or broken file only means that the window opens in the default place.
    pub fn load(path: &Path) -> Option<Self> {
        serde_yaml::from_str(&std::fs::read_to_string(path).ok()?).ok()
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        Ok(std::fs::write(path, serde_yaml::to_string(self)?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_ignores_broken_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = window_path(dir.path());
        assert_eq!(WindowPlace::load(&path), None);
        let place = WindowPlace {
            display: "id".into(),
            x: 10.,
            y: -5.5,
            width: 760.,
            height: 860.,
        };
        place.save(&path).unwrap();
        assert_eq!(WindowPlace::load(&path), Some(place));
        std::fs::write(&path, "nonsense").unwrap();
        assert_eq!(WindowPlace::load(&path), None);
    }
}
