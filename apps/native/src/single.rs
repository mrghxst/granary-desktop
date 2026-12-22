//! One Granary at a time: a second launch brings the running window forward and exits before it touches anything
//! (display repair, player). The named mutex is per user session.
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
};
use windows::core::w;

/// Held for the life of the process.
pub struct Guard(HANDLE);

impl Drop for Guard {
    fn drop(&mut self) {
        // SAFETY: our own mutex handle, closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// `Some` when this is the only Granary; `None` after bringing the running one forward.
pub fn acquire() -> Option<Guard> {
    // SAFETY: creates (or opens) a named mutex owned by this process; the handle is closed by `Guard`.
    let handle = unsafe { CreateMutexW(None, false, w!("Local\\Granary.Desktop.SingleInstance")) };
    // SAFETY: reads the calling thread's last error right after CreateMutexW.
    let error = unsafe { GetLastError() };
    let handle = handle.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "single-instance lock not created");
        HANDLE::default()
    });
    // Access denied: the running Granary was started as administrator.
    if error == ERROR_ALREADY_EXISTS || error == ERROR_ACCESS_DENIED {
        // SAFETY: closing the handle we just got; then plain window queries and activation.
        unsafe {
            let _ = CloseHandle(handle);
            // winit's window class: an Explorer window can have the same title.
            if let Ok(h) = FindWindowW(w!("Window Class"), w!("Granary"))
                && !h.is_invalid()
            {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = ShowWindow(h, SW_SHOW);
                let _ = SetForegroundWindow(h);
            }
        }
        return None;
    }
    Some(Guard(handle))
}
