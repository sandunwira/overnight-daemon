use crate::{app::Shared, config::WingetConfig};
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

pub fn run(cfg: &WingetConfig, _shared: &Arc<Shared>) -> String {
    let exe = which_winget();
    let Some(exe) = exe else {
        return "missing".into();
    };
    let dir = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("OvernightDaemon/logs");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!(
        "winget-{}.log",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    ));
    let Ok(log) = File::create(path) else {
        return "log-error".into();
    };
    for id in &cfg.exclude {
        let _ = Command::new(&exe)
            .args(["pin", "add", "--id", id, "--exact"])
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log.try_clone().unwrap()))
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    let _ = Command::new(&exe)
        .args(["upgrade", "--accept-source-agreements"])
        .stdout(Stdio::from(log.try_clone().unwrap()))
        .stderr(Stdio::from(log.try_clone().unwrap()))
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    let args = [
        "upgrade",
        "--all",
        "--silent",
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--include-unknown",
        "--disable-interactivity",
    ];
    let mut cmd = Command::new(&exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone().unwrap()))
        .stderr(Stdio::from(log.try_clone().unwrap()))
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(_) => {
            let mut c = Command::new(&exe);
            c.args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::from(log.try_clone().unwrap()))
                .stderr(Stdio::from(log.try_clone().unwrap()))
                .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
            match c.spawn() {
                Ok(c) => c,
                Err(_) => return "spawn-error".into(),
            }
        }
    };
    let deadline = Instant::now() + Duration::from_secs(cfg.timeout_minutes * 60);
    loop {
        match child.try_wait() {
            Ok(Some(s)) => {
                return if s.success() {
                    "success".into()
                } else {
                    format!("exit-{s}")
                }
            }
            Ok(None) => {
                if Instant::now() > deadline {
                    log::warn!("winget overrun")
                };
                std::thread::sleep(Duration::from_secs(5))
            }
            Err(_) => return "poll-error".into(),
        }
    }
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
