use windows::{
    core::{w, HSTRING},
    Networking::Connectivity::{NetworkCostType, NetworkInformation},
    Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WIN32_ERROR},
        System::{
            Com::{CoIncrementMTAUsage, CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
            Console::{AllocConsole, FreeConsole, GetConsoleWindow},
            Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED},
            Registry::{
                RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
            },
            Shutdown::LockWorkStation,
            Threading::CreateMutexW,
        },
        UI::{
            Controls::{TaskDialogIndirect, TASKDIALOGCONFIG, TASKDIALOG_BUTTON},
            Shell::IsUserAnAdmin,
            WindowsAndMessaging::*,
        },
    },
};

pub struct ConsoleGuard {
    allocated: bool,
}

impl Drop for ConsoleGuard {
    fn drop(&mut self) {
        if self.allocated {
            unsafe {
                let _ = FreeConsole();
            }
        }
    }
}

pub fn console() -> windows::core::Result<ConsoleGuard> {
    unsafe {
        if !GetConsoleWindow().0.is_null() {
            return Ok(ConsoleGuard { allocated: false });
        }
        AllocConsole()?;
        Ok(ConsoleGuard { allocated: true })
    }
}

/// Initializes COM for the current thread. WinRT calls need an initialized
/// apartment; `S_FALSE` means COM was already initialized, in which case we
/// must not balance it with `CoUninitialize`.
pub struct ComGuard {
    initialized: bool,
}

impl ComGuard {
    pub fn new() -> Self {
        // Keep the process MTA alive forever. The `windows` crate caches
        // WinRT activation factories process-wide; if the last
        // `CoUninitialize` tears COM down, those cached factory pointers
        // become invalid and the next WinRT call crashes.
        static KEEP_MTA_ALIVE: std::sync::Once = std::sync::Once::new();
        KEEP_MTA_ALIVE.call_once(|| unsafe {
            if let Err(error) = CoIncrementMTAUsage() {
                log::warn!("unable to keep MTA alive: {error}");
            }
        });
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            Self {
                initialized: hr.is_ok() && hr.0 != 1,
            }
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

pub fn single_instance() -> Option<HANDLE> {
    unsafe {
        let h = CreateMutexW(None, false, w!("OvernightDaemonSingleInstance")).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(h);
            None
        } else {
            Some(h)
        }
    }
}
pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin().as_bool() }
}
pub fn keep_awake(on: bool) {
    unsafe {
        let _ = SetThreadExecutionState(if on {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED
        } else {
            ES_CONTINUOUS
        });
    }
}

/// Returns true when the active internet connection is metered (a fixed or
/// variable-cost connection). Detection failures are treated as not metered so
/// a WinRT hiccup never suppresses an upgrade permanently.
pub fn is_metered_connection() -> bool {
    let _com = ComGuard::new();
    match NetworkInformation::GetInternetConnectionProfile()
        .and_then(|profile| profile.GetConnectionCost())
        .and_then(|cost| cost.NetworkCostType())
    {
        Ok(cost) => cost == NetworkCostType::Fixed || cost == NetworkCostType::Variable,
        Err(error) => {
            log::debug!("unable to determine connection cost: {error}");
            false
        }
    }
}

/// Reads the Windows `AutoAdminLogon` setting. This is the best available
/// signal that a session was started automatically rather than by a user.
pub fn autologon_enabled() -> bool {
    unsafe {
        let mut key = HKEY::default();
        let code = RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon"),
            None,
            KEY_READ,
            &mut key,
        );
        if code != WIN32_ERROR(0) {
            return false;
        }
        let mut value = [0u16; 16];
        let mut len = (value.len() * 2) as u32;
        let code = RegQueryValueExW(
            key,
            w!("AutoAdminLogon"),
            None,
            None,
            Some(value.as_mut_ptr() as *mut u8),
            Some(&mut len),
        );
        let _ = RegCloseKey(key);
        code == WIN32_ERROR(0)
            && len > 0
            && String::from_utf16_lossy(&value[..len as usize / 2]).trim() == "1"
    }
}

pub fn lock_workstation() {
    unsafe {
        if let Err(error) = LockWorkStation() {
            log::warn!("unable to lock workstation: {error}");
        }
    }
}

pub fn already_running_box() {
    unsafe {
        let _ = MessageBoxW(
            None,
            w!("Overnight Daemon is already running."),
            w!("Overnight Daemon"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}
pub fn quit_box() -> i32 {
    unsafe {
        MessageBoxW(
            None,
            w!("A winget upgrade is active.\n\nYes: wait; No: quit now; Cancel: keep running"),
            w!("Overnight Daemon"),
            MB_YESNOCANCEL | MB_ICONQUESTION,
        )
        .0
    }
}

pub fn info_box(text: &str) {
    unsafe {
        let _ = MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("Overnight Daemon"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

/// A task dialog is used instead of MessageBox because its buttons need
/// custom labels. Returns true only for "Download".
pub fn download_now_box(text: &str) -> bool {
    let _com = ComGuard::new();
    let title = HSTRING::from("Overnight Daemon");
    let content = HSTRING::from(text);
    let now = HSTRING::from("Download");
    let later = HSTRING::from("Cancel");
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: 1,
            pszButtonText: windows::core::PCWSTR(now.as_ptr()),
        },
        TASKDIALOG_BUTTON {
            nButtonID: 2,
            pszButtonText: windows::core::PCWSTR(later.as_ptr()),
        },
    ];
    let config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        pszWindowTitle: windows::core::PCWSTR(title.as_ptr()),
        pszContent: windows::core::PCWSTR(content.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: 1,
        cxWidth: 200,
        ..Default::default()
    };
    let mut chosen = 0i32;
    unsafe {
        if TaskDialogIndirect(&config, Some(&mut chosen), None, None).is_err() {
            return false;
        }
    }
    chosen == 1
}

pub fn no_updates_box() {
    unsafe {
        let _ = MessageBoxW(
            None,
            w!("No winget updates are available."),
            w!("Overnight Daemon"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Data::Xml::Dom::XmlDocument;

    #[test]
    fn winrt_activation_survives_com_teardown() {
        // Before the MTA was pinned, the second activation used a dangling
        // cached factory and crashed with an access violation.
        for _ in 0..3 {
            let _com = ComGuard::new();
            let document = XmlDocument::new().unwrap();
            document.LoadXml(&HSTRING::from("<toast/>")).unwrap();
        }
    }
}
