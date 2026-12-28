//! What only Windows needs, or tells in its own way.

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Globalization::CP_UTF8;
use windows_sys::Win32::System::Console::SetConsoleOutputCP;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

use crate::memory::Memory;

/// Where the registry has the fonts of the user.
const FONTS_KEY: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Fonts";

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

/// Lets programs use the user's own fonts. Having the files isn't enough.
pub fn register_fonts(fonts: &[PathBuf]) -> io::Result<()> {
    (fonts.iter()).try_for_each(|font| register_font(FONTS_KEY, font))
}

fn register_font(key: &str, font: &Path) -> io::Result<()> {
    let wide = |text: &OsStr| -> Vec<u16> { text.encode_wide().chain([0]).collect() };
    let kind = match font.extension().is_some_and(|extension| extension == "otf") {
        true => " (OpenType)",
        false => " (TrueType)",
    };
    let mut name = font.file_stem().unwrap_or_default().to_owned();
    name.push(kind);
    let path = wide(font.as_os_str());
    // SAFETY: The strings end with a null, and the data is as long as it says.
    let error = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(key.as_ref()).as_ptr(),
            wide(&name).as_ptr(),
            REG_SZ,
            path.as_ptr().cast(),
            size_of_val(path.as_slice()) as u32,
        )
    };
    match error {
        0 => Ok(()),
        error => Err(io::Error::from_raw_os_error(error as i32)),
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use windows_sys::Win32::Foundation::GetHandleInformation;

    use super::*;

    #[test]
    fn reads_the_memory() {
        let memory = memory().unwrap();
        assert!(0.0 < memory.used && memory.used < memory.total);
    }

    #[test]
    fn registers_fonts() {
        let key = format!(r"Software\ccstatusline-rust-test-{}", std::process::id());
        for font in [r"C:\f\A b.ttf", r"C:\f\A b.otf"] {
            register_font(&key, Path::new(font)).unwrap();
        }
        let full_key = format!(r"HKCU\{key}");
        let reg = |args: &[&str]| Command::new("reg").args(args).output().unwrap().stdout;
        let values = String::from_utf8(reg(&["query", &full_key])).unwrap();
        reg(&["delete", &full_key, "/f"]);
        for value in [
            r"A b (TrueType)    REG_SZ    C:\f\A b.ttf",
            r"A b (OpenType)    REG_SZ    C:\f\A b.otf",
        ] {
            assert!(values.contains(value), "{values}");
        }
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
