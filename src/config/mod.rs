use anyhow::{bail, Result};
use chrono::NaiveTime;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

mod prompt;

pub use prompt::prompt_and_save;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub schedule: Schedule,
    #[serde(default)]
    pub qbittorrent: QBitConfig,
    #[serde(default)]
    pub winget: WingetConfig,
    #[serde(default)]
    pub behavior: Behavior,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Schedule {
    #[serde(with = "time_fmt")]
    pub start: NaiveTime,
    #[serde(with = "time_fmt")]
    pub end: NaiveTime,
    #[serde(default = "tick")]
    pub tick_seconds: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QBitConfig {
    #[serde(default = "url")]
    pub url: String,
    #[serde(default = "username")]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "pause")]
    pub outside_window_action: String,
    #[serde(default)]
    pub enforce_every_tick: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WingetConfig {
    #[serde(default = "enabled")]
    pub enabled: bool,
    #[serde(default = "timeout")]
    pub timeout_minutes: u64,
    #[serde(default = "exclude")]
    pub exclude: Vec<String>,
    #[serde(default = "enabled")]
    pub skip_on_metered: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Behavior {
    #[serde(default = "enabled")]
    pub keep_awake_in_window: bool,
    #[serde(default = "enabled")]
    pub toast_notifications: bool,
    #[serde(default)]
    pub lock_workstation_after_autologon: bool,
    #[serde(default)]
    pub dry_run: bool,
}

fn tick() -> u64 {
    10
}
fn url() -> String {
    "http://127.0.0.1:8080".into()
}
fn username() -> String {
    "admin".into()
}
fn pause() -> String {
    "pause".into()
}
fn enabled() -> bool {
    true
}
fn timeout() -> u64 {
    120
}
fn exclude() -> Vec<String> {
    vec!["Valve.Steam".into(), "qBittorrent.qBittorrent".into()]
}
impl Default for Schedule {
    fn default() -> Self {
        Self {
            start: NaiveTime::from_hms_opt(0, 0, 0).unwrap(),
            end: NaiveTime::from_hms_opt(7, 0, 0).unwrap(),
            tick_seconds: tick(),
        }
    }
}
impl Default for QBitConfig {
    fn default() -> Self {
        Self {
            url: url(),
            username: username(),
            password: String::new(),
            outside_window_action: pause(),
            enforce_every_tick: false,
        }
    }
}
impl Default for WingetConfig {
    fn default() -> Self {
        Self {
            enabled: enabled(),
            timeout_minutes: timeout(),
            exclude: exclude(),
            skip_on_metered: enabled(),
        }
    }
}
impl Default for Behavior {
    fn default() -> Self {
        Self {
            keep_awake_in_window: enabled(),
            toast_notifications: enabled(),
            lock_workstation_after_autologon: false,
            dry_run: false,
        }
    }
}
impl Default for Config {
    fn default() -> Self {
        Self {
            schedule: Default::default(),
            qbittorrent: Default::default(),
            winget: Default::default(),
            behavior: Default::default(),
        }
    }
}

mod time_fmt {
    use chrono::NaiveTime;
    use serde::{self, Deserialize, Deserializer, Serializer};
    pub fn serialize<S>(t: &NaiveTime, s: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        s.serialize_str(&t.format("%H:%M").to_string())
    }
    pub fn deserialize<'de, D>(d: D) -> Result<NaiveTime, D::Error>
    where
        D: Deserializer<'de>,
    {
        let v = String::deserialize(d)?;
        NaiveTime::parse_from_str(&v, "%H:%M").map_err(serde::de::Error::custom)
    }
}

pub fn load(path: &Path) -> Result<Config> {
    let cfg: Config = toml::from_str(&fs::read_to_string(path)?)?;
    if cfg.schedule.start == cfg.schedule.end {
        bail!("start and end must differ")
    }
    if !(10..=300).contains(&cfg.schedule.tick_seconds) {
        bail!("tick_seconds out of range")
    }
    if cfg.qbittorrent.outside_window_action != "pause"
        && cfg.qbittorrent.outside_window_action != "throttle"
    {
        bail!("invalid outside action")
    }
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_defaults_have_expected_values() {
        let actual = Config::default();

        assert_eq!(
            actual.schedule.start,
            NaiveTime::from_hms_opt(0, 0, 0).unwrap()
        );
        assert_eq!(
            actual.schedule.end,
            NaiveTime::from_hms_opt(7, 0, 0).unwrap()
        );
        assert_eq!(actual.schedule.tick_seconds, 10);
        assert_eq!(actual.qbittorrent.url, "http://127.0.0.1:8080");
        assert_eq!(actual.qbittorrent.username, "admin");
        assert_eq!(actual.qbittorrent.password, "");
        assert_eq!(actual.qbittorrent.outside_window_action, "pause");
        assert!(!actual.qbittorrent.enforce_every_tick);
        assert!(actual.winget.enabled);
        assert_eq!(actual.winget.timeout_minutes, 120);
        assert_eq!(
            actual.winget.exclude,
            ["Valve.Steam", "qBittorrent.qBittorrent"]
        );
        assert!(actual.winget.skip_on_metered);
        assert!(actual.behavior.keep_awake_in_window);
        assert!(actual.behavior.toast_notifications);
        assert!(!actual.behavior.lock_workstation_after_autologon);
        assert!(!actual.behavior.dry_run);
    }

    #[test]
    fn password_is_loaded_from_toml() {
        let toml = r#"
            [qbittorrent]
            url = "http://127.0.0.1:8080"
            username = "admin"
            password = "secret"
        "#;
        let config: Config = toml::from_str(toml).unwrap();

        assert_eq!(config.qbittorrent.password, "secret");
    }
}
