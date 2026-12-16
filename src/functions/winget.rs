use crate::{
    app::{data_dir, Shared},
    config::WingetConfig,
};
use std::os::windows::process::CommandExt;
use std::{
    fs::File,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
const CREATE_NO_WINDOW: u32 = 0x08000000;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x01000000;

pub struct RunResult {
    pub status: String,
    pub no_updates: bool,
}

impl RunResult {
    fn completed(status: &std::process::ExitStatus, log_path: &PathBuf) -> Self {
        Self {
            status: if status.success() {
                "success".into()
            } else {
                format!("exit-{status}")
            },
            no_updates: status.success() && no_updates(log_path),
        }
    }

    fn failed(status: impl Into<String>) -> Self {
        Self {
            status: status.into(),
            no_updates: false,
        }
    }
}

pub fn run(cfg: &WingetConfig, _shared: &Arc<Shared>) -> RunResult {
    let exe = which_winget();
    let Some(exe) = exe else {
        return RunResult::failed("missing");
    };
    let dir = data_dir().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!(
        "winget-{}.log",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    ));
    let log_path = path.clone();
    let Ok(log) = File::create(path) else {
        return RunResult::failed("log-error");
    };
    let source_update = Command::new(&exe)
        .args(["source", "update", "--disable-interactivity"])
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone().unwrap()))
        .stderr(Stdio::from(log.try_clone().unwrap()))
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    match source_update {
        Ok(status) if !status.success() => {
            log::warn!("winget source update exited with {status}");
        }
        Err(error) => log::warn!("winget source update failed to start: {error}"),
        Ok(_) => {}
    }
    for id in &cfg.exclude {
        let _ = Command::new(&exe)
            .args(["pin", "add", "--id", id, "--exact"])
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log.try_clone().unwrap()))
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    let args = upgrade_args();
    let mut cmd = Command::new(&exe);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone().unwrap()))
        .stderr(Stdio::from(log.try_clone().unwrap()))
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(_) => {
            let mut c = Command::new(&exe);
            c.args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::from(log.try_clone().unwrap()))
                .stderr(Stdio::from(log.try_clone().unwrap()))
                .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
            match c.spawn() {
                Ok(c) => c,
                Err(_) => return RunResult::failed("spawn-error"),
            }
        }
    };
    let deadline = Instant::now() + Duration::from_secs(cfg.timeout_minutes.saturating_mul(60));
    loop {
        match child.try_wait() {
            Ok(Some(s)) => {
                if s.success() {
                    return RunResult::completed(&s, &log_path);
                }
                let ids = location_required_ids(&log_path);
                if ids.is_empty() {
                    return RunResult::completed(&s, &log_path);
                }
                for id in ids {
                    log::info!("skipping package requiring an install location: {id}");
                    match Command::new(&exe)
                        .args(["pin", "add", "--id", &id, "--exact"])
                        .stdout(Stdio::from(log.try_clone().unwrap()))
                        .stderr(Stdio::from(log.try_clone().unwrap()))
                        .creation_flags(CREATE_NO_WINDOW)
                        .status()
                    {
                        Ok(status) if !status.success() => {
                            log::warn!("unable to pin package {id}: {status}");
                        }
                        Err(error) => log::warn!("unable to pin package {id}: {error}"),
                        Ok(_) => {}
                    }
                }
                let mut retry = Command::new(&exe);
                retry
                    .args(&args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::from(log.try_clone().unwrap()))
                    .stderr(Stdio::from(log.try_clone().unwrap()))
                    .creation_flags(
                        CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB,
                    );
                let mut retry = match retry.spawn() {
                    Ok(child) => child,
                    Err(_) => return RunResult::failed("spawn-error"),
                };
                loop {
                    match retry.try_wait() {
                        Ok(Some(s)) => {
                            return RunResult::completed(&s, &log_path);
                        }
                        Ok(None) => {
                            if Instant::now() >= deadline {
                                return terminate(&mut retry, cfg.timeout_minutes);
                            }
                            std::thread::sleep(Duration::from_secs(5))
                        }
                        Err(_) => return RunResult::failed("poll-error"),
                    }
                }
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    return terminate(&mut child, cfg.timeout_minutes);
                }
                std::thread::sleep(Duration::from_secs(5))
            }
            Err(_) => return RunResult::failed("poll-error"),
        }
    }
}

fn terminate(child: &mut std::process::Child, timeout_minutes: u64) -> RunResult {
    log::warn!("winget exceeded the {timeout_minutes}-minute timeout; terminating");
    if let Err(error) = child.kill() {
        log::warn!("unable to terminate winget: {error}");
    }
    let _ = child.wait();
    RunResult::failed("timeout")
}

fn no_updates(path: &PathBuf) -> bool {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return false;
    };
    let lower = contents.to_lowercase();
    [
        "no applicable upgrade found",
        "no installed package found matching input criteria",
        "no upgrades available",
    ]
    .iter()
    .any(|text| lower.contains(text))
}

fn location_required_ids(path: &PathBuf) -> Vec<String> {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut in_location_section = false;
    let mut ids = Vec::new();
    for line in contents.lines() {
        let line = line.trim();
        if line.contains("The following installers require an install location") {
            in_location_section = true;
            continue;
        }
        if !in_location_section {
            continue;
        }
        if line.starts_with("- ") {
            if let (Some(start), Some(end)) = (line.find('['), line.find(']')) {
                if start < end {
                    ids.push(line[start + 1..end].to_string());
                }
            }
        } else if !line.is_empty() {
            break;
        }
    }
    ids
}

fn upgrade_args() -> Vec<String> {
    vec![
        "upgrade".into(),
        "--all".into(),
        "--silent".into(),
        "--accept-package-agreements".into(),
        "--accept-source-agreements".into(),
        "--include-unknown".into(),
        "--disable-interactivity".into(),
    ]
}

fn which_winget() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("PATH") {
        for d in std::env::split_paths(&p) {
            let f = d.join("winget.exe");
            if f.exists() {
                return Some(f);
            }
        }
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("Microsoft/WindowsApps/winget.exe"))
        .filter(|p| p.exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrade_args_are_noninteractive() {
        let args = upgrade_args();

        assert!(args.iter().any(|arg| arg == "--disable-interactivity"));
        assert!(!args.iter().any(|arg| arg == "--location"));
    }

    #[test]
    fn parses_packages_requiring_an_install_location() {
        let path = std::env::temp_dir().join("overnight-daemon-winget-location-test.log");
        std::fs::write(
            &path,
            "The following installers require an install location:\n\
             - Battle.net Setup [Blizzard.BattleNet] Version 2.0.0\n\
             - Example [Example.Package] Version 1.0\n\
             Install location is required by the package\n",
        )
        .unwrap();

        assert_eq!(
            location_required_ids(&path),
            ["Blizzard.BattleNet", "Example.Package"]
        );

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn detects_no_updates_output() {
        let path = std::env::temp_dir().join("overnight-daemon-winget-no-updates-test.log");
        std::fs::write(&path, "No installed package found matching input criteria.").unwrap();

        assert!(no_updates(&path));

        let _ = std::fs::remove_file(path);
    }
}
