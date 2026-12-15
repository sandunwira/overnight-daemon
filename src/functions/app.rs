use anyhow::Result;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        Arc,
    },
};

use crate::{config, controller::Controller, qbit::QBit, state, tray, winapi};

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TrayStatus {
    Watching,
    Downloading,
    Error,
    Disabled,
}

impl TrayStatus {
    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Downloading,
            2 => Self::Error,
            3 => Self::Disabled,
            _ => Self::Watching,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Watching => "Watching",
            Self::Downloading => "Downloading",
            Self::Error => "Error",
            Self::Disabled => "Disabled",
        }
    }
}

pub struct Shared {
    pub monitoring: AtomicBool,
    pub winget_busy: AtomicBool,
    status: AtomicU8,
}

impl Shared {
    pub fn status(&self) -> TrayStatus {
        TrayStatus::from_u8(self.status.load(Ordering::Relaxed))
    }

    pub fn set_status(&self, status: TrayStatus) {
        self.status.store(status as u8, Ordering::Relaxed);
    }
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir())
        .join("OvernightDaemon")
}

pub fn run() -> Result<()> {
    let data = data_dir();
    std::fs::create_dir_all(data.join("logs"))?;
    let _logger = flexi_logger::Logger::try_with_env_or_str("info")?
        .log_to_file(
            flexi_logger::FileSpec::default()
                .directory(data.join("logs"))
                .basename("daemon"),
        )
        .rotate(
            flexi_logger::Criterion::Size(1_000_000),
            flexi_logger::Naming::Numbers,
            flexi_logger::Cleanup::KeepLogFiles(5),
        )
        .start()?;
    let mutex = winapi::single_instance();
    if mutex.is_none() {
        winapi::already_running_box();
        return Ok(());
    }
    let config_path = data.join("default.toml");
    if !config_path.exists() {
        let console = winapi::console()?;
        config::prompt_and_save(&config_path)?;
        drop(console);
    }
    let cfg = config::load(&config_path)?;
    let state_path = data.join("state.json");
    let state = state::load(&state_path)?;
    let install_target = crate::selfinstall::install_dir()?.join("OvernightDaemon.exe");
    if let Err(error) = crate::selfinstall::ensure_desktop_shortcut(&install_target) {
        log::error!("unable to create desktop shortcut: {error:#}");
    }
    if std::env::current_exe()?.to_string_lossy().to_lowercase()
        != install_target.to_string_lossy().to_lowercase()
    {
        match crate::selfinstall::ensure_installed(mutex.unwrap()) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(error) => log::error!("unable to relaunch installed application: {error:#}"),
        }
    }
    let shared = Arc::new(Shared {
        monitoring: AtomicBool::new(true),
        winget_busy: AtomicBool::new(false),
        status: AtomicU8::new(TrayStatus::Watching as u8),
    });
    let qbit = QBit::new(
        &cfg.qbittorrent.url,
        &cfg.qbittorrent.username,
        &cfg.qbittorrent.password,
    )?;
    let (tx, rx) = std::sync::mpsc::channel();
    let controller = Controller::new(
        cfg.clone(),
        state.clone(),
        state_path,
        shared.clone(),
        qbit,
        tx.clone(),
        rx,
    )?;
    let thread = std::thread::spawn(move || controller.run());
    tray::run(shared, tx, cfg.clone(), state.autostart)?;
    let _ = thread.join();
    Ok(())
}
