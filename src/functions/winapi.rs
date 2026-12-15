use windows::{
    core::w,
    Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE},
    Win32::System::Console::{AllocConsole, FreeConsole, GetConsoleWindow},
    Win32::System::{
        Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED},
        Threading::CreateMutexW,
    },
    Win32::UI::{Shell::IsUserAnAdmin, WindowsAndMessaging::*},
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
