use crate::{app::Shared, config::Config, controller::Cmd, icons, winapi};
use anyhow::Result;
use std::{
    os::windows::process::CommandExt,
    process::Command,
    sync::{mpsc::Sender, Arc},
    time::{Duration, Instant},
};
use tao::event::Event;
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tray_icon::{
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    TrayIconBuilder,
};

enum UiEvent {
    Menu(MenuEvent),
}

pub fn run(shared: Arc<Shared>, tx: Sender<Cmd>, cfg: Config, autostart: bool) -> Result<()> {
    let event_loop = EventLoopBuilder::<UiEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(move |event| {
        let _ = proxy.send_event(UiEvent::Menu(event));
    }));
    let menu = Menu::new();
    let status = MenuItem::new("Status", false, None);
    let monitoring = CheckMenuItem::new("Enable Monitoring", true, true, None);
    let check = MenuItem::new("Check for Updates", true, None);
    let run = MenuItem::new("Download Updates", true, None);
    let pause = CheckMenuItem::new("Pause All", true, false, None);
    let webui = MenuItem::new("Open WebUI", true, None);
    let qbit_menu = Submenu::with_items("qBittorrent", true, &[&pause, &webui])?;
    let winget_menu = Submenu::with_items("WinGet", true, &[&check, &run])?;
    let logs = MenuItem::new("Open Logs", true, None);
    let config = MenuItem::new("Show Configuration", true, None);
    let startup = CheckMenuItem::new("Start with Windows", true, autostart, None);
    let quit = MenuItem::new("Quit", true, None);
    menu.append(&status)?;
    menu.append(&monitoring)?;
    menu.append(&startup)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&qbit_menu)?;
    menu.append(&winget_menu)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&logs)?;
    menu.append(&config)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&quit)?;
    let initial_status = shared.status();
    status.set_text(format!("Status: {}", initial_status.label()));
    let tray = TrayIconBuilder::new()
        .with_tooltip(format!("Overnight Daemon - {}", initial_status.label()))
        .with_icon(icons::status_icon(initial_status)?)
        .with_menu(Box::new(menu))
        .build()?;
    let mut last_status = initial_status;
    event_loop.run(move |event, _, control_flow| {
        let _tray = &tray;
        let current_status = shared.status();
        if current_status != last_status {
            match icons::status_icon(current_status) {
                Ok(icon) => {
                    if let Err(error) = tray.set_icon(Some(icon)) {
                        log::error!("unable to update tray icon: {error}");
                    }
                    if let Err(error) = tray.set_tooltip(Some(format!(
                        "Overnight Daemon - {}",
                        current_status.label()
                    ))) {
                        log::error!("unable to update tray tooltip: {error}");
                    }
                    status.set_text(format!("Status: {}", current_status.label()));
                    last_status = current_status;
                }
                Err(error) => log::error!("unable to load tray icon: {error:#}"),
            }
        }
        *control_flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(250));
        if let Event::UserEvent(UiEvent::Menu(e)) = event {
            if e.id() == status.id() {
            } else if e.id() == monitoring.id() {
                let enabled = !shared.monitoring.load(std::sync::atomic::Ordering::Relaxed);
                shared
                    .monitoring
                    .store(enabled, std::sync::atomic::Ordering::Relaxed);
                monitoring.set_checked(enabled);
                let _ = tx.send(Cmd::SetMonitoring(enabled));
            } else if e.id() == check.id() {
                let _ = tx.send(Cmd::CheckUpdates);
            } else if e.id() == run.id() {
                let _ = tx.send(Cmd::RunWingetNow);
            } else if e.id() == pause.id() {
                if pause.is_checked() {
                    let _ = tx.send(Cmd::PauseAll);
                } else {
                    let _ = tx.send(Cmd::ResumeAll);
                }
            } else if e.id() == webui.id() {
                let _ = Command::new("explorer.exe")
                    .arg(&cfg.qbittorrent.url)
                    .spawn();
            } else if e.id() == logs.id() {
                let _ = Command::new("explorer.exe")
                    .arg(crate::app::data_dir().join("logs"))
                    .spawn();
            } else if e.id() == config.id() {
                let path = crate::app::data_dir()
                    .join("default.toml")
                    .to_string_lossy()
                    .replace('/', "\\");
                // raw_arg keeps `/select,"<path>"` verbatim; `.arg()` would quote
                // the whole switch and Explorer would ignore it.
                let mut cmd = Command::new("explorer.exe");
                cmd.raw_arg(format!("/select,\"{path}\""));
                let _ = cmd.spawn();
            } else if e.id() == startup.id() {
                let _ = tx.send(Cmd::SetAutostart(startup.is_checked()));
            } else if e.id() == quit.id() {
                if shared
                    .winget_busy
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    let result = winapi::quit_box();
                    if result == 6 {
                        let _ = tx.send(Cmd::QuitAfterWinget);
                        return;
                    }
                    if result == 2 {
                        return;
                    }
                }
                let _ = tx.send(Cmd::Stop);
                *control_flow = ControlFlow::Exit;
            }
        }
    });
}
