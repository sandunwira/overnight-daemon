use anyhow::Result;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        Arc,
    },
};

use crate::{config, controller::Controller, notify, qbit::QBit, state, tray, winapi};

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
    pub fn new() -> Self {
        Self {
            monitoring: AtomicBool::new(true),
            winget_busy: AtomicBool::new(false),
            status: AtomicU8::new(TrayStatus::Watching as u8),
        }
    }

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
    std::panic::set_hook(Box::new(|info| {
        log::error!("panic: {info}");
    }));
    log::info!("Overnight Daemon starting");
    let result = run_inner(data);
    if let Err(error) = &result {
        log::error!("Overnight Daemon stopped with an error: {error:#}");
    } else {
        log::info!("Overnight Daemon stopped");
    }
    result
}

fn run_inner(data: PathBuf) -> Result<()> {
    let mutex = winapi::single_instance();
    if mutex.is_none() {
        log::warn!("another Overnight Daemon instance is already running");
        winapi::already_running_box();
        return Ok(());
    }
    let config_path = data.join("default.toml");
    if !config_path.exists() {
        log::info!("configuration does not exist; opening first-run prompt");
        let console = winapi::console()?;
        config::prompt_and_save(&config_path)?;
        drop(console);
    }
    let cfg = config::load(&config_path)?;
    log::info!("configuration loaded from {}", config_path.display());
    if cfg.behavior.toast_notifications {
        notify::ensure_registered();
    }
    let state_path = data.join("state.json");
    let state = state::load(&state_path)?;
    let install_target = crate::selfinstall::install_dir()?.join("OvernightDaemon.exe");
    if std::env::current_exe()?.to_string_lossy().to_lowercase()
        != install_target.to_string_lossy().to_lowercase()
    {
        log::info!("running from a non-installed executable");
        match crate::selfinstall::ensure_installed(mutex.unwrap()) {
            Ok(true) => {
                log::info!("installed application launched");
                return Ok(());
            }
            Ok(false) => {}
            Err(error) => log::error!("unable to relaunch installed application: {error:#}"),
        }
    }
    if cfg.behavior.lock_workstation_after_autologon && winapi::autologon_enabled() {
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(10));
            log::info!("locking workstation after autologon");
            winapi::lock_workstation();
        });
    }
    let shared = Arc::new(Shared::new());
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
    log::info!("tray application started");
    tray::run(shared, tx, cfg.clone(), state.autostart)?;
    let _ = thread.join();
    Ok(())
}
