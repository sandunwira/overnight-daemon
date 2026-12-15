use super::Config;
use anyhow::{bail, Context, Result};
use chrono::NaiveTime;
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

fn prompt_value<T>(label: &str, default: &str, parse: impl Fn(&str) -> Result<T>) -> Result<T> {
    loop {
        print!("{label} [{default}]: ");
        io::stdout()
            .flush()
            .context("unable to write configuration prompt")?;

        let mut input = String::new();
        io::stdin()
            .read_line(&mut input)
            .context("unable to read configuration input")?;
        if input.is_empty() {
            bail!("configuration input ended unexpectedly");
        }

        let value = input.trim();
        let value = if value.is_empty() { default } else { value };
        match parse(value) {
            Ok(parsed) => return Ok(parsed),
            Err(error) => println!("Invalid value: {error}"),
        }
    }
}

fn parse_time(value: &str) -> Result<NaiveTime> {
    NaiveTime::parse_from_str(value, "%H:%M")
        .with_context(|| format!("expected HH:mm, received '{value}'"))
}

fn parse_tick(value: &str) -> Result<u64> {
    let tick = value
        .parse::<u64>()
        .with_context(|| format!("expected a whole number, received '{value}'"))?;
    if !(10..=300).contains(&tick) {
        bail!("tick_seconds must be between 10 and 300");
    }
    Ok(tick)
}

fn parse_http_url(value: &str) -> Result<String> {
    let value = value.trim();
    let host = value
        .strip_prefix("http://")
        .or_else(|| value.strip_prefix("https://"))
        .filter(|host| !host.is_empty());
    if host.is_none() {
        bail!("expected an absolute http:// or https:// URL");
    }
    Ok(value.to_string())
}

fn parse_username(value: &str) -> Result<String> {
    if value.trim().is_empty() {
        bail!("username cannot be empty");
    }
    Ok(value.trim().to_string())
}

pub fn prompt_and_save(path: &Path) -> Result<Config> {
    let mut cfg = Config::default();
    println!("Overnight Daemon first-run configuration");
    println!("Press Enter to accept the default value.");

    cfg.schedule.start = prompt_value(
        "Daemon window start (HH:mm)",
        &cfg.schedule.start.format("%H:%M").to_string(),
        parse_time,
    )?;
    cfg.schedule.end = prompt_value(
        "Daemon window end (HH:mm)",
        &cfg.schedule.end.format("%H:%M").to_string(),
        parse_time,
    )?;
    if cfg.schedule.start == cfg.schedule.end {
        bail!("start and end must differ");
    }

    cfg.schedule.tick_seconds = prompt_value(
        "Tick interval in seconds (10-300)",
        &cfg.schedule.tick_seconds.to_string(),
        parse_tick,
    )?;
    cfg.qbittorrent.url = prompt_value(
        "qBittorrent Web UI URL",
        &cfg.qbittorrent.url,
        parse_http_url,
    )?;
    cfg.qbittorrent.username = prompt_value(
        "qBittorrent username",
        &cfg.qbittorrent.username,
        parse_username,
    )?;
    cfg.qbittorrent.password =
        prompt_value("qBittorrent password", "", |value| Ok(value.to_string()))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, toml::to_string_pretty(&cfg)?)?;
    log::info!("configuration saved to {}", path.display());
    println!("Configuration saved to {}", path.display());
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_prompt_values() {
        assert_eq!(
            parse_time("23:30").unwrap(),
            NaiveTime::from_hms_opt(23, 30, 0).unwrap()
        );
        assert_eq!(parse_tick("45").unwrap(), 45);
    }
}
