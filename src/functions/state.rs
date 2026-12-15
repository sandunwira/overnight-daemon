use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub last_winget_window: Option<String>,
    pub last_winget_result: Option<String>,
    #[serde(default = "enabled")]
    pub autostart: bool,
}
fn enabled() -> bool {
    true
}

pub fn load(path: &Path) -> Result<State> {
    if path.exists() {
        Ok(serde_json::from_slice(&fs::read(path)?)?)
    } else {
        let state = State::default();
        save(path, &state)?;
        Ok(state)
    }
}
pub fn save(path: &Path, state: &State) -> Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(state)?)?;
    fs::rename(&tmp, path).or_else(|_| {
        fs::remove_file(path).ok();
        fs::rename(tmp, path)
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_creates_missing_state_file() {
        let dir = std::env::temp_dir().join(format!(
            "overnight-daemon-state-test-{}",
            std::process::id()
        ));
        let path = dir.join("state.json");
        let _ = fs::remove_dir_all(&dir);

        let state = load(&path).unwrap();

        assert!(path.exists());
        assert_eq!(state.last_winget_window, None);
        assert_eq!(state.last_winget_result, None);
        assert!(!state.autostart);

        let _ = fs::remove_dir_all(dir);
    }
}
