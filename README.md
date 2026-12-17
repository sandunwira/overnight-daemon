# overnight-daemon

Overnight Daemon is a native Windows tray application that:

- pauses qBittorrent torrents outside a configured daily window;
- resumes torrents inside the window;
- keeps the workstation awake while the window is active;
- runs a full `winget upgrade` once per configured window;
- provides tray controls for monitoring, manual winget upgrades, torrent overrides, configuration, logs, and Windows autostart.

The application is Windows-only and uses the Windows Task Scheduler and power APIs.

## Requirements

- Windows 10 or Windows 11
- Visual Studio Build Tools with the C++ workload
- Rust toolchain using the MSVC target
- qBittorrent Web UI enabled for qBittorrent automation
- `winget` available on `PATH` or at `%LOCALAPPDATA%\Microsoft\WindowsApps\winget.exe`

Install the Rust MSVC toolchain:

```powershell
rustup default stable-x86_64-pc-windows-msvc
```

## Build

```powershell
cargo build --release
```

The release executable is:

```text
target\release\OvernightDaemon.exe
```

All builds embed a manifest that enables Common Controls v6 (required by the task dialog). Release builds additionally request `requireAdministrator`; debug and test builds use `asInvoker`.

## Test

```powershell
cargo test
cargo check
```

The test binaries use the non-elevated manifest so tests can run from a non-elevated terminal.

## Launch and installation

Run from source:

```powershell
cargo run
```

On first launch, the application:

1. creates `%APPDATA%\OvernightDaemon`;
2. opens a console window and prompts for configuration if `default.toml` does
   not exist, closes the console after saving the entered values to
   `%APPDATA%\OvernightDaemon\default.toml`;
3. copies itself to `%ProgramFiles%\OvernightDaemon\OvernightDaemon.exe`;
4. creates a `OvernightDaemon` logon task with the highest available privileges;
5. creates `OvernightDaemon.lnk` on the desktop;
6. starts the installed copy.

The installed executable is also registered as a logon task. The tray's **Start with Windows** option enables or disables that task.

The application enforces a single running instance using a named Windows mutex.

## Runtime files

Runtime data is stored under `%APPDATA%\OvernightDaemon`:

```text
%APPDATA%\OvernightDaemon\
|-- default.toml
|-- state.json
`-- logs\
    |-- daemon.*
    `-- winget-*.log
```

- `default.toml` controls the daemon.
- `state.json` stores the last winget window/result and the autostart setting.
- `daemon.*` contains application logs.
- `winget-*.log` contains winget command output, including `winget-check-*.log` from the Check for updates action.

The tray menu can open the configuration and log folders.

Application logs use `INFO`, `WARN`, and `ERROR` levels. They include startup,
configuration loading and saving, installation, relaunch attempts, qBittorrent
reachability changes, winget results, tray errors, and panic/error details.
Log files rotate at 1 MB and the newest five files are retained.

## Configuration

The configuration is TOML. On first launch, the application opens a console
window and prompts only for the schedule, qBittorrent URL, username, and
password. All other values are generated from defaults. Press Enter to accept
the shown default. The console closes after the resulting file is saved to
`%APPDATA%\OvernightDaemon\default.toml`; the prompt does not run when that file
already exists.

The prompt defaults are defined in the Rust configuration code.

### Schedule

```toml
[schedule]
start = "00:00"
end = "07:00"
tick_seconds = 10
```

- `start` and `end` use 24-hour `HH:mm` values.
- The start and end times must differ.
- The window supports crossing midnight.
- `tick_seconds` must be between 10 and 300.
- The window ends at `end` and does not include that exact time.

### qBittorrent

```toml
[qbittorrent]
url = "http://127.0.0.1:8080"
username = "admin"
password = ""
outside_window_action = "pause"
enforce_every_tick = false
```

- `url` is the qBittorrent Web UI base URL.
- `username` is used for qBittorrent authentication.
- `password` is stored directly in `default.toml` and used for qBittorrent authentication.
- `outside_window_action` accepts `pause` or `throttle`. Both values stop all torrents outside the window; no speed limiting is applied.
- `enforce_every_tick` applies the phase action on every tick. When false, it is applied on phase changes and when qBittorrent reconnects.

### winget

```toml
[winget]
enabled = true
timeout_minutes = 120
exclude = ["Valve.Steam", "qBittorrent.qBittorrent"]
skip_on_metered = true
```

- `enabled` controls automatic winget upgrades.
- `timeout_minutes` is the upgrade timeout. When it is exceeded, the winget process is terminated and the result is recorded as `timeout`.
- `exclude` contains package IDs that are pinned before the upgrade command runs.
- `skip_on_metered` skips upgrades while the active internet connection is metered (fixed or variable cost). This applies to automatic and manual upgrades; detection failures are treated as not metered. The window is not marked as completed, so an upgrade can be retried later.

An upgrade runs once per daily window. When the application launches inside
the configured window, it performs an immediate monitoring tick and starts the
winget update. Before upgrading, the daemon runs
`winget source update --disable-interactivity`, then runs the fully
non-interactive `winget upgrade --all` command. It is skipped if the daemon is
not running with administrator privileges. The tray's **Run winget upgrade now**
item starts the same process immediately.

Packages that require an explicit install location are skipped by the
non-interactive upgrade command.

### Behavior

```toml
[behavior]
keep_awake_in_window = true
toast_notifications = true
lock_workstation_after_autologon = false
dry_run = false
```

- `keep_awake_in_window` keeps the system awake while inside the configured window.
- While monitoring is enabled, qBittorrent's `sync/maindata` feed is polled about once a second: torrents added or resumed outside the window are stopped, and torrents added inside the window while paused are resumed. Full phase changes still resume or stop every torrent. Manual pauses made inside the window are left alone.
- `dry_run` logs phase actions instead of changing qBittorrent.
- `toast_notifications` shows Windows toast notifications for phase changes, qBittorrent reachability changes, and winget start/finish. It registers the `OvernightDaemon.Toast` AppUserModelId under `HKCU` on startup.
- `lock_workstation_after_autologon` locks the workstation about 10 seconds after startup when Windows `AutoAdminLogon` is enabled.

## Tray controls

The tray menu provides:

- Monitoring enable/disable
- qBittorrent submenu
  - Pause All — stays enabled until unchecked; uses qBittorrent's `sync/maindata` feed to stop torrents added later or resumed manually within about a second
  - Manual resume override for all torrents
  - qBittorrent Web UI
- WinGet submenu
  - Check for updates — lists available upgrades as `name: version -> available` in a dialog with **Download Now** / **Download Later** buttons
  - Download available updates — starts the upgrade immediately
- Log folder
- Show Configuration (opens File Explorer with `default.toml` selected, without opening the file)
- Windows autostart enable/disable
- Quit

The tray icon reflects the current application status:

- **Watching**: monitoring is active and qBittorrent is reachable
- **Downloading**: a winget upgrade is running
- **Error**: qBittorrent is unreachable
- **Disabled**: monitoring is disabled

The status is also shown in the tray menu and tooltip. The three icons are
embedded from `assets\tray`.

When a winget upgrade is active, quitting offers to wait for the upgrade, quit immediately, or keep the application running.

## Platform notes

- Real first-launch UAC, Task Scheduler, and orphaned-winget behavior require Windows 10/11 acceptance testing.
- The scheduled-task job may terminate winget when the daemon exits. The `CREATE_BREAKAWAY_FROM_JOB` fallback is included.
- On timeout, only the direct winget process is terminated; installer child processes are not individually killed.
