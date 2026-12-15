use anyhow::{Context, Result};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
};
use windows::Win32::Foundation::HANDLE;

pub fn ensure_installed(mutex: HANDLE) -> Result<bool> {
    let me = std::env::current_exe()?;
    let target = install_dir()?.join("OvernightDaemon.exe");
    if me
        .to_string_lossy()
        .eq_ignore_ascii_case(&target.to_string_lossy())
    {
        return Ok(false);
    }
    fs::create_dir_all(target.parent().unwrap())?;
    fs::copy(&me, &target)?;
    let user = Command::new("whoami").output()?.stdout;
    let user = String::from_utf8_lossy(&user).trim().to_string();
    let xml=format!("<?xml version='1.0' encoding='UTF-16'?><Task version='1.4' xmlns='http://schemas.microsoft.com/windows/2004/02/mit/task'><Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers><Principals><Principal id='Author'><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals><Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><AllowStartOnDemand>true</AllowStartOnDemand><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><RestartOnFailure><Interval>PT1M</Interval><Count>3</Count></RestartOnFailure></Settings><Actions Context='Author'><Exec><Command>{}</Command></Exec></Actions></Task>",target.display());
    let task = target.parent().unwrap().join("task.xml");
    let mut bytes = vec![0xff, 0xfe];
    bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
    fs::write(&task, bytes)?;
    let _ = Command::new("schtasks")
        .args(["/create", "/tn", "OvernightDaemon", "/xml"])
        .arg(&task)
        .arg("/f")
        .status()?;
    let _ = fs::remove_file(task);
    ensure_desktop_shortcut(&target)?;
    unsafe {
        windows::Win32::Foundation::CloseHandle(mutex)?;
    }
    let direct_launch = Command::new(&target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if direct_launch.is_ok() {
        return Ok(true);
    }
    let shell_launch = Command::new("cmd.exe")
        .args(["/C", "start", "", target.to_string_lossy().as_ref()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if shell_launch.is_ok() {
        return Ok(true);
    }
    let task_launch = Command::new("schtasks")
        .args(["/run", "/tn", "OvernightDaemon"])
        .spawn();
    if task_launch.is_ok() {
        return Ok(true);
    }
    shell_launch
        .err()
        .context("unable to launch the installed application")?;
    Ok(false)
}

pub fn ensure_desktop_shortcut(target: &PathBuf) -> Result<()> {
    let desktop = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|profile| profile.join("Desktop"))
        .or_else(dirs::desktop_dir)
        .context("unable to locate the desktop folder")?;
    let shortcut = desktop.join("OvernightDaemon.lnk");
    if shortcut.exists() {
        return Ok(());
    }
    mslnk::ShellLink::new(target)
        .context("unable to create the desktop shortcut target")?
        .create_lnk(&shortcut)
        .context("unable to save the desktop shortcut")?;
    Ok(())
}

pub fn install_dir() -> Result<PathBuf> {
    Ok(PathBuf::from(std::env::var("ProgramFiles")?).join("OvernightDaemon"))
}
