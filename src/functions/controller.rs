use crate::{
    app::{Shared, TrayStatus},
    config::Config,
    notify,
    qbit::QbitApi,
    state::{save, State},
    winapi,
    window::{in_window, window_id},
};
use anyhow::Result;
use chrono::{Local, NaiveDateTime};
use std::{
    sync::{
        mpsc::{Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    thread,
};

#[derive(Clone, Copy, PartialEq)]
pub enum Phase {
    InWindow,
    Outside,
}
pub enum Cmd {
    SetMonitoring(bool),
    PauseAll,
    ResumeAll,
    RunWingetNow,
    CheckUpdates,
    CheckFinished {
        result: crate::winget::CheckResult,
    },
    SetAutostart(bool),
    QuitAfterWinget,
    WingetFinished {
        result: crate::winget::RunResult,
        manual: bool,
    },
    Stop,
}

pub struct Controller<Q> {
    cfg: Config,
    state: State,
    state_path: std::path::PathBuf,
    shared: Arc<Shared>,
    qbit: Q,
    tx: Sender<Cmd>,
    rx: Receiver<Cmd>,
    last_phase: Option<Phase>,
    was_reachable: bool,
    override_active: bool,
    quit_after_winget: bool,
    check_busy: bool,
}
impl<Q: QbitApi + Send + 'static> Controller<Q> {
    pub fn new(
        cfg: Config,
        state: State,
        state_path: std::path::PathBuf,
        shared: Arc<Shared>,
        qbit: Q,
        tx: Sender<Cmd>,
        rx: Receiver<Cmd>,
    ) -> Result<Self> {
        Ok(Self {
            cfg,
            state,
            state_path,
            shared,
            qbit,
            tx,
            rx,
            last_phase: None,
            was_reachable: false,
            override_active: false,
            quit_after_winget: false,
            check_busy: false,
        })
    }
    fn notify(&self, title: &str, body: &str) {
        if !self.cfg.behavior.toast_notifications {
            return;
        }
        if let Err(error) = notify::toast(title, body) {
            log::warn!("unable to show notification: {error:#}");
        }
    }

    pub fn run(mut self) {
        log::info!("running initial monitoring tick");
        if let Err(error) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.tick())) {
            log::error!("initial tick panicked: {error:?}");
        }
        loop {
            match self.rx.recv_timeout(std::time::Duration::from_secs(
                self.cfg.schedule.tick_seconds,
            )) {
                Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(cmd) => self.handle(cmd),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if self.quit_after_winget
                && !self
                    .shared
                    .winget_busy
                    .load(std::sync::atomic::Ordering::Relaxed)
            {
                break;
            }
            if let Err(e) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.tick())) {
                log::error!("tick panicked: {e:?}")
            }
        }
    }
    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::SetMonitoring(v) => {
                self.shared
                    .monitoring
                    .store(v, std::sync::atomic::Ordering::Relaxed);
                self.shared.set_status(if v {
                    TrayStatus::Watching
                } else {
                    TrayStatus::Disabled
                });
                self.last_phase = None
            }
            Cmd::PauseAll => {
                self.override_active = true;
                let _ = self.qbit.set_all(false);
            }
            Cmd::ResumeAll => {
                self.override_active = true;
                let _ = self.qbit.set_all(true);
            }
            Cmd::RunWingetNow => self.maybe_run_winget(Local::now().naive_local(), true),
            Cmd::CheckUpdates => self.check_updates(),
            Cmd::CheckFinished { result } => {
                self.check_busy = false;
                if result.available {
                    if winapi::download_now_box(&result.summary) {
                        self.maybe_run_winget(Local::now().naive_local(), true);
                    }
                } else {
                    winapi::info_box(&result.summary);
                }
            }
            Cmd::SetAutostart(v) => {
                self.state.autostart = v;
                let _ = save(&self.state_path, &self.state);
                let action = if v { "/enable" } else { "/disable" };
                let _ = std::process::Command::new("schtasks")
                    .args(["/change", "/tn", "OvernightDaemon", action])
                    .status();
            }
            Cmd::QuitAfterWinget => {
                self.quit_after_winget = true;
            }
            Cmd::WingetFinished { result, manual } => {
                log::info!("winget finished with result: {}", result.status);
                if manual && result.no_updates {
                    winapi::no_updates_box();
                }
                self.notify("winget", &format!("Upgrade finished: {}", result.status));
                self.state.last_winget_result = Some(result.status);
                let _ = save(&self.state_path, &self.state);
                self.shared
                    .winget_busy
                    .store(false, std::sync::atomic::Ordering::Relaxed);
                self.shared.set_status(
                    if self
                        .shared
                        .monitoring
                        .load(std::sync::atomic::Ordering::Relaxed)
                    {
                        TrayStatus::Watching
                    } else {
                        TrayStatus::Disabled
                    },
                );
            }
            Cmd::Stop => {}
        }
    }
    fn tick(&mut self) {
        let now = Local::now().naive_local();
        let phase = if in_window(now.time(), self.cfg.schedule.start, self.cfg.schedule.end) {
            Phase::InWindow
        } else {
            Phase::Outside
        };
        if !self
            .shared
            .monitoring
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            winapi::keep_awake(false);
            self.shared.set_status(TrayStatus::Disabled);
            return;
        }
        if self
            .shared
            .winget_busy
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            self.shared.set_status(TrayStatus::Downloading);
        } else {
            self.shared.set_status(TrayStatus::Watching);
        }
        winapi::keep_awake(phase == Phase::InWindow && self.cfg.behavior.keep_awake_in_window);
        let reachable = self.qbit.ping();
        if reachable != self.was_reachable {
            if reachable {
                log::info!("qBittorrent became reachable");
                self.notify("qBittorrent", "Web UI is reachable again");
            } else {
                log::warn!("qBittorrent became unreachable");
                self.notify("qBittorrent", "Web UI is unreachable");
            }
        }
        if self
            .shared
            .winget_busy
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            self.shared.set_status(TrayStatus::Downloading);
        } else if reachable {
            self.shared.set_status(TrayStatus::Watching);
        } else {
            self.shared.set_status(TrayStatus::Error);
        }
        let changed = Some(phase) != self.last_phase;
        if changed {
            self.override_active = false;
            // Do not announce the phase detected during the initial tick.
            if self.last_phase.is_some() {
                if phase == Phase::InWindow {
                    self.notify(
                        "Download window",
                        "Torrents will run and the PC stays awake",
                    );
                } else {
                    self.notify("Download window", "Torrents will be stopped");
                }
            }
        }
        let reconnected = reachable && !self.was_reachable;
        if reachable
            && !self.override_active
            && (changed || reconnected || self.cfg.qbittorrent.enforce_every_tick)
        {
            if self.cfg.behavior.dry_run {
                log::info!("dry-run phase action")
            } else {
                // Both accepted outside-window actions ("pause" and "throttle")
                // stop all torrents; no speed-limit mode is applied.
                if let Err(error) = self.qbit.set_all(phase == Phase::InWindow) {
                    log::error!("unable to update qBittorrent torrents: {error:#}");
                    self.notify("qBittorrent", "Unable to update torrent state");
                }
            }
        }
        self.last_phase = Some(phase);
        self.was_reachable = reachable;
        if phase == Phase::InWindow {
            self.maybe_run_winget(now, false)
        }
    }
    fn check_updates(&mut self) {
        if self.check_busy
            || self
                .shared
                .winget_busy
                .load(std::sync::atomic::Ordering::Relaxed)
        {
            return;
        }
        self.check_busy = true;
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = crate::winget::check(&cfg.winget);
            let _ = tx.send(Cmd::CheckFinished { result });
        });
    }

    fn maybe_run_winget(&mut self, now: NaiveDateTime, manual: bool) {
        let wid = window_id(now, self.cfg.schedule.start, self.cfg.schedule.end);
        if !self.cfg.winget.enabled
            || self
                .shared
                .winget_busy
                .load(std::sync::atomic::Ordering::Relaxed)
            || (!manual && self.state.last_winget_window.as_deref() == Some(&wid.to_string()))
        {
            return;
        }
        if !winapi::is_admin() {
            log::warn!("not elevated");
            return;
        }
        if self.cfg.winget.skip_on_metered && winapi::is_metered_connection() {
            log::info!("skipping winget upgrade on a metered connection");
            return;
        }
        self.notify("winget", "Starting package upgrades");
        self.state.last_winget_window = Some(wid.to_string());
        if save(&self.state_path, &self.state).is_err() {
            return;
        }
        self.shared
            .winget_busy
            .store(true, std::sync::atomic::Ordering::Relaxed);
        if self
            .shared
            .monitoring
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            self.shared.set_status(TrayStatus::Downloading);
        }
        let cfg = self.cfg.clone();
        let tx = self.tx.clone();
        let shared = self.shared.clone();
        thread::spawn(move || {
            let r = crate::winget::run(&cfg.winget, &shared);
            let _ = tx.send(Cmd::WingetFinished { result: r, manual });
        });
    }
}
