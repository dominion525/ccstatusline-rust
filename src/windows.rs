//! What only Windows needs, or tells in its own way.

use std::io;
use std::os::windows::io::AsRawHandle;

use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Globalization::CP_UTF8;
use windows_sys::Win32::System::Console::SetConsoleOutputCP;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

use crate::memory::Memory;

/// Has the console take the output for UTF-8. PowerShell decodes what it passes on
/// that way. Without a console there is nothing to do.
pub fn use_utf8() {
    // SAFETY: It takes a number, and no memory of ours.
    unsafe { SetConsoleOutputCP(CP_UTF8) };
}

/// Keeps programs that are started from now on from having the input and output of
/// this one open, unless they are given them. Whoever reads the status line waits
/// until nobody has its output open.
pub fn keep_standard_handles() {
    let handles = [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ];
    for handle in handles {
        // SAFETY: These stay open as long as the program runs. One that is missing
        // is null, which the function refuses.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    }
}

pub fn memory() -> Option<Memory> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: The structure is as long as it says.
    let is_known = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
    is_known.then(|| Memory {
        used: status.ullTotalPhys.saturating_sub(status.ullAvailPhys) as f64,
        total: status.ullTotalPhys as f64,
    })
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Foundation::GetHandleInformation;

    use super::*;

    #[test]
    fn reads_the_memory() {
        let memory = memory().unwrap();
        assert!(0.0 < memory.used && memory.used < memory.total);
    }

    #[test]
    fn keeps_its_output_to_itself() {
        keep_standard_handles();
        let mut flags = HANDLE_FLAG_INHERIT;
        // SAFETY: The handle is open, and the function writes just the flags.
        let is_known = unsafe { GetHandleInformation(io::stdout().as_raw_handle(), &mut flags) };
        assert!(is_known != 0);
        assert_eq!(flags & HANDLE_FLAG_INHERIT, 0);
    }
}
