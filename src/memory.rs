//! How much of the machine's memory is used.

use crate::system::{Invocation, System};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Memory {
    /// In bytes.
    pub used: f64,
    pub total: f64,
}

pub fn read(system: &dyn System) -> Option<Memory> {
    if system.is_macos() {
        read_macos(system)
    } else {
        read_others()
    }
}

#[cfg(windows)]
fn read_others() -> Option<Memory> {
    crate::windows::memory()
}

#[cfg(not(windows))]
fn read_others() -> Option<Memory> {
    parse_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

fn read_macos(system: &dyn System) -> Option<Memory> {
    // /usr/sbin is not always in the PATH
    const NAMES: &[&str] = &["-n", "hw.memsize", "hw.pagesize", "vm.page_free_count"];
    let sizes = system
        .run(&Invocation::new("/usr/sbin/sysctl", NAMES))
        .ok()?;
    let mut sizes = sizes.lines().map(|line| line.trim().parse::<f64>().ok());
    let total = sizes.next()??;
    let vm_stat = system.run(&Invocation::new("vm_stat", &[])).ok();
    let used = vm_stat.and_then(|output| parse_vm_stat(&output));
    let mut free = || Some(sizes.next()?? * sizes.next()??);
    Some(Memory {
        used: match used {
            Some(used) => used,
            None => total - free()?,
        },
        total,
    })
}

/// The memory in use as htop counts it: active and wired down.
fn parse_vm_stat(output: &str) -> Option<f64> {
    let (_, size) = output.lines().next()?.split_once("page size of ")?;
    let (page_size, _) = size.split_once(" bytes")?;
    let page_size: f64 = page_size.parse().ok()?;
    let pages = |name: &str| {
        let count = output.lines().find_map(|line| line.strip_prefix(name))?;
        count.trim().trim_end_matches('.').parse::<f64>().ok()
    };
    let active = pages("Pages active:").unwrap_or(0.0);
    let wired = pages("Pages wired down:").unwrap_or(0.0);
    Some((active + wired) * page_size)
}

/// What Node takes from Linux's /proc/meminfo.
#[cfg(any(not(windows), test))]
fn parse_meminfo(text: &str) -> Option<Memory> {
    let bytes = |name: &str| {
        let size = text.lines().find_map(|line| line.strip_prefix(name))?;
        let kilobytes: f64 = size.trim().strip_suffix("kB")?.trim().parse().ok()?;
        Some(kilobytes * 1024.0)
    };
    let total = bytes("MemTotal:")?;
    // Linux before 3.14 doesn't say what is available
    let free = bytes("MemAvailable:").or_else(|| bytes("MemFree:"))?;
    let used = total - free;
    Some(Memory { used, total })
}

/// Ported from src/widgets/__tests__/FreeMemory.test.ts.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::FakeSystem;

    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const SYSCTL: &str = "17179869184\n16384\n524288\n";
    const VM_STAT: &str = "Mach Virtual Memory Statistics: (page size of 16384 bytes)
Pages free:                                    1000.
Pages active:                                400000.
Pages inactive:                              300000.
Pages wired down:                            200000.
";

    fn read_with(outputs: [Option<&str>; 2]) -> Option<Memory> {
        let mut system = FakeSystem::new(outputs);
        system.set_macos("user");
        read(&system)
    }

    #[test]
    fn adds_active_and_wired_pages() {
        let memory = read_with([Some(SYSCTL), Some(VM_STAT)]).unwrap();
        assert_eq!(memory.used, 600_000.0 * 16384.0);
        assert_eq!(memory.total, 16.0 * GB);
    }

    #[test]
    fn falls_back_to_what_is_not_free() {
        for vm_stat in [None, Some("malformed"), Some("")] {
            let memory = read_with([Some(SYSCTL), vm_stat]).unwrap();
            assert_eq!(memory.used, 8.0 * GB);
        }
    }

    #[test]
    fn needs_the_total() {
        let mut system = FakeSystem::new([None]);
        system.set_macos("user");
        assert_eq!(read(&system), None);
    }

    #[test]
    fn reads_linux_figures() {
        let text = "MemTotal:       16777216 kB\nMemFree:  1 kB\nMemAvailable:    8388608 kB\n";
        let memory = parse_meminfo(text).unwrap();
        assert_eq!((memory.used, memory.total), (8.0 * GB, 16.0 * GB));
        let memory = parse_meminfo("MemTotal: 5 kB\nMemFree: 2 kB\n").unwrap();
        assert_eq!(memory.used, 3.0 * 1024.0);
        assert_eq!(parse_meminfo("MemTotal: 5 kB"), None);
    }
}
