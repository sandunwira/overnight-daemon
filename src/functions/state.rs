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
    Ok(if path.exists() {
        serde_json::from_slice(&fs::read(path)?)?
    } else {
        State::default()
    })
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
