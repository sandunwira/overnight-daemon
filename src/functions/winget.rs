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

pub struct CheckResult {
    pub available: bool,
    pub summary: String,
}

/// Lists available upgrades without installing anything.
pub fn check(_cfg: &WingetConfig) -> CheckResult {
    let Some(exe) = which_winget() else {
        return CheckResult {
            available: false,
            summary: "winget is not available on this machine.".into(),
        };
    };
    let dir = data_dir().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!(
        "winget-check-{}.log",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    ));
    let Ok(log) = File::create(&path) else {
        return CheckResult {
            available: false,
            summary: "unable to create the winget check log.".into(),
        };
    };
    let status = Command::new(&exe)
        .args([
            "list",
            "--upgrade-available",
            "--accept-source-agreements",
            "--disable-interactivity",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone().unwrap()))
        .stderr(Stdio::from(log.try_clone().unwrap()))
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    let status = match status {
        Ok(status) if status.success() => status,
        Ok(status) => {
            return CheckResult {
                available: false,
                summary: format!("winget check failed: {status}"),
            }
        }
        Err(error) => {
            return CheckResult {
                available: false,
                summary: format!("winget check failed: {error}"),
            }
        }
    };
    let _ = status;
    let contents = std::fs::read_to_string(&path).unwrap_or_default();
    if no_updates_text(&contents) {
        return CheckResult {
            available: false,
            summary: "No updates available.".into(),
        };
    }
    let rows = update_rows(&contents);
    // A parsed table with no package rows means winget found nothing to do.
    // With no recognizable table, stay conservative and offer the download
    // rather than hiding a possible upgrade.
    let has_table = contents.lines().any(|line| {
        let cols = table_columns(line);
        cols.first().map_or(false, |col| *col == "Name")
            && cols.get(1).map_or(false, |col| *col == "Id")
    });
    if rows.is_empty() && has_table {
        return CheckResult {
            available: false,
            summary: "No updates available.".into(),
        };
    }
    let summary = if rows.is_empty() {
        "Updates are available.".into()
    } else {
        let lines = rows
            .iter()
            .map(|row| format!("{}: {} -> {}", row.name, row.version, row.available))
            .collect::<Vec<_>>()
            .join("\n");
        format!("{} update(s) available:\n\n{}", rows.len(), lines)
    };
    CheckResult {
        available: true,
        summary,
    }
}

struct UpdateRow {
    name: String,
    id: String,
    version: String,
    available: String,
}

fn update_rows(contents: &str) -> Vec<UpdateRow> {
    let mut rows = Vec::new();
    for line in contents.lines() {
        // The ID is normally the second column, but winget sometimes omits it
        // and the version shifts into that slot. Scan the remaining columns
        // for something that actually looks like a package ID.
        let columns = table_columns(line);
        let Some(name) = columns.first() else {
            continue;
        };
        if *name == "Name" || name.starts_with('-') {
            continue;
        }
        let Some(index) = columns
            .iter()
            .enumerate()
            .skip(1)
            .find_map(|(i, value)| is_package_id(value).then_some(i))
        else {
            continue;
        };
        let id = columns[index];
        if rows.iter().any(|row: &UpdateRow| row.id == id) {
            continue;
        }
        let version = columns.get(index + 1).copied().unwrap_or("");
        let available = columns.get(index + 2).copied().unwrap_or("");
        if version.is_empty() || available.is_empty() {
            continue;
        }
        rows.push(UpdateRow {
            name: (*name).to_string(),
            id: id.to_string(),
            version: version.to_string(),
            available: available.to_string(),
        });
    }
    rows
}

/// Package IDs are `Publisher.Package`-shaped. Numeric groups such as
/// `16.20326.20468` are version strings and must not be reported as updates.
fn is_package_id(value: &str) -> bool {
    let first = value.split('.').next().unwrap_or("");
    value.contains('.')
        && first.chars().any(|c| c.is_ascii_alphabetic())
        && !value.chars().any(char::is_whitespace)
        && value.split('.').all(|part| !part.is_empty())
}

/// Splits a winget table row on runs of two or more spaces, so package names
/// containing single spaces stay in the first column.
fn table_columns(line: &str) -> Vec<&str> {
    let bytes = line.as_bytes();
    let mut cols = Vec::new();
    let mut last = 0;
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b' ' && bytes[i + 1] == b' ' {
            let col = line[last..i].trim();
            if !col.is_empty() {
                cols.push(col);
            }
            while i < bytes.len() && bytes[i] == b' ' {
                i += 1;
            }
            last = i;
        } else {
            i += 1;
        }
    }
    let col = line[last..].trim();
    if !col.is_empty() {
        cols.push(col);
    }
    cols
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
    std::fs::read_to_string(path)
        .map(|contents| no_updates_text(&contents))
        .unwrap_or(false)
}

fn no_updates_text(contents: &str) -> bool {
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
    fn parses_upgradable_package_ids() {
        let output = "\
Name                                  Id                          Version   Available   Source\n\
---------------------------------------------------------------------------------------------\n\
Microsoft Edge                        Microsoft.Edge              1.0       2.0         winget\n\
7-Zip                                 7zip.7zip                   23.01     24.09       winget\n\
Microsoft Visual C++                  14.38.33130.0              14.40.33810.0 winget\n";
        let rows = update_rows(output);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "Microsoft Edge");
        assert_eq!(rows[0].version, "1.0");
        assert_eq!(rows[0].available, "2.0");
        assert_eq!(rows[1].name, "7-Zip");
        assert_eq!(rows[1].version, "23.01");
        assert_eq!(rows[1].available, "24.09");
        assert!(no_updates_text("No applicable upgrade found."));
    }

    #[test]
    fn detects_no_updates_output() {
        let path = std::env::temp_dir().join("overnight-daemon-winget-no-updates-test.log");
        std::fs::write(&path, "No installed package found matching input criteria.").unwrap();

        assert!(no_updates(&path));

        let _ = std::fs::remove_file(path);
    }
}
