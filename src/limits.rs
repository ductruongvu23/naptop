//! The limits that a person set, as far as Windows has to help: the threads of the processor for all
//! of Naptop, and a look at what a browser takes. `cage.rs` and `scene/pace.rs` have the rest.
#![allow(unsafe_code)]

use std::cmp::Reverse;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::Duration;
use windows::Win32::Foundation::{ERROR_NOT_ENOUGH_QUOTA, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::SystemInformation::{
    GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION,
};
use windows::Win32::System::Threading::*;
use windows_core::{HRESULT, Result, w};

/// How a wallpaper ends that took more memory than a person allows. More tries would only take as
/// much again.
pub const TOO_MUCH: HRESULT = ERROR_NOT_ENOUGH_QUOTA.to_hresult();

/// How often a browser is looked at.
pub const LOOK: Duration = Duration::from_secs(2);

/// One bit for each thread of the processor.
/// shortcut: sees 64 of them at most, use CPU sets when somebody has a larger one
fn everything() -> usize {
    let (mut mine, mut all) = (0, 0);
    // SAFETY: Both results are locals.
    let _ = unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut mine, &mut all) };
    all
}

/// How many threads the processor has.
pub fn threads() -> u32 {
    everything().count_ones()
}

/// The kind and the number of each thread. The lower the kind, the less energy it takes.
fn kinds() -> Vec<(u8, u8)> {
    let mut size = 0;
    let mut found = Vec::new();
    // SAFETY: The first call only tells the size, the second one gets as much room. Each entry says
    // itself how long it is, and is read only when all of it is there.
    unsafe {
        let _ = GetSystemCpuSetInformation(None, 0, &mut size, None, None);
        let mut room = vec![0u64; size.div_ceil(8) as usize];
        let start = room.as_mut_ptr().cast::<u8>();
        if !GetSystemCpuSetInformation(Some(start.cast()), size, &mut size, None, None).as_bool() {
            return found;
        }
        let mut at = 0;
        while at + size_of::<SYSTEM_CPU_SET_INFORMATION>() <= size as usize {
            let one = start.add(at).cast::<SYSTEM_CPU_SET_INFORMATION>().read();
            let set = one.Anonymous.CpuSet;
            if set.Group == 0 && set.LogicalProcessorIndex < 64 {
                found.push((set.EfficiencyClass, set.LogicalProcessorIndex));
            }
            at += one.Size.max(1) as usize;
        }
    }
    found
}

/// Which threads to take: those that save energy, then the last ones, because Windows and most
/// programs begin with the first ones.
fn pick(mut all: Vec<(u8, u8)>, most: u32) -> usize {
    all.sort_by_key(|&(kind, number)| (kind, Reverse(number)));
    let taken = all.iter().take(most as usize);
    taken.fold(0, |mask, &(_, number)| mask | 1 << number)
}

fn process(id: u32, rights: PROCESS_ACCESS_RIGHTS) -> Result<OwnedHandle> {
    // SAFETY: The new handle gets its owner at once.
    unsafe {
        Ok(OwnedHandle::from_raw_handle(
            OpenProcess(rights, false, id)?.0,
        ))
    }
}

fn raw(h: &OwnedHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}

/// The number of each running program of Naptop and of a browser, and of the one that started it.
fn programs() -> Vec<(u32, u32)> {
    let mut found = Vec::new();
    // SAFETY: The list gets its owner at once, and each entry is a local that knows its own size.
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let list = OwnedHandle::from_raw_handle(list.0);
        let mut one = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(raw(&list), &mut one).is_ok();
        while more {
            // The numbers of programs that ended are used again, so a stranger can look like a child.
            let end = one.szExeFile.iter().position(|c| *c == 0);
            let name = String::from_utf16_lossy(&one.szExeFile[..end.unwrap_or(0)]).to_lowercase();
            if name.starts_with("naptop") || name == "msedgewebview2.exe" {
                found.push((one.th32ProcessID, one.th32ParentProcessID));
            }
            more = Process32NextW(raw(&list), &mut one).is_ok();
        }
    }
    found
}

/// A program and all that it started, but not `except` and what that one started.
fn family(all: &[(u32, u32)], of: u32, except: Option<u32>) -> Vec<u32> {
    let mut found = vec![of];
    let mut at = 0;
    while let Some(&parent) = found.get(at) {
        for &(id, by) in all {
            if by == parent && Some(id) != except && !found.contains(&id) {
                found.push(id);
            }
        }
        at += 1;
    }
    found
}

/// Keeps this program and what it started to so many threads of the processor, or lets them have all
/// for 0. What it starts later stays with these too. `except` is the window for a person, which is
/// not a wallpaper. For the thread that owns the wallpapers' windows: Explorer waits for it, so it
/// goes first where there is little room.
pub fn keep_to(most: u32, except: Option<u32>) {
    let all = everything();
    let mask = match most {
        0 => all,
        _ => all & pick(kinds(), most),
    };
    if mask == 0 {
        return;
    }
    let first = if mask == all {
        THREAD_PRIORITY_NORMAL
    } else {
        THREAD_PRIORITY_HIGHEST
    };
    // SAFETY: This thread and open processes. One that has just ended does not matter.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), first);
        for id in family(&programs(), std::process::id(), except) {
            if let Ok(p) = process(id, PROCESS_SET_INFORMATION) {
                let _ = SetProcessAffinityMask(raw(&p), mask);
            }
        }
    }
}

/// How much memory only this program has, in bytes.
fn memory(id: u32) -> u64 {
    let mut m = PROCESS_MEMORY_COUNTERS::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let Ok(p) = process(id, PROCESS_QUERY_LIMITED_INFORMATION) else {
        return 0;
    };
    // SAFETY: The process is open, and the result is a local.
    match unsafe { GetProcessMemoryInfo(raw(&p), &mut m, size) } {
        Ok(()) => m.PagefileUsage as u64,
        Err(_) => 0,
    }
}

/// How busy programs keep the graphics cards. Task Manager shows the same numbers.
#[derive(Default)]
pub struct Cards {
    query: PDH_HQUERY,
    busy: PDH_HCOUNTER,
}

impl Cards {
    pub fn new() -> Option<Cards> {
        let mut c = Cards::default();
        let what = w!("\\GPU Engine(*engtype_3D)\\Utilization Percentage");
        // SAFETY: Both results are fields of a local, which closes the query.
        let ok = unsafe {
            PdhOpenQueryW(None, 0, &mut c.query) == 0
                && PdhAddEnglishCounterW(c.query, what, 0, &mut c.busy) == 0
                && PdhCollectQueryData(c.query) == 0
        };
        ok.then_some(c)
    }

    /// In per cent of the time since the last question, or 0 when Windows does not say it.
    pub fn busy(&self, programs: &[u32]) -> f64 {
        let (mut size, mut count) = (0, 0);
        // SAFETY: The first call only tells the size, the second one gets as much room. The names lie
        // in there too, and `room` outlives them.
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return 0.;
            }
            let form = PDH_FMT_DOUBLE;
            PdhGetFormattedCounterArrayW(self.busy, form, &mut size, &mut count, None);
            let mut room = vec![0u64; size.div_ceil(8) as usize];
            let start = room.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            let read =
                PdhGetFormattedCounterArrayW(self.busy, form, &mut size, &mut count, Some(start));
            if read != 0 {
                return 0.;
            }
            let all = std::slice::from_raw_parts(start, count as usize);
            let ours = all.iter().filter(|one| {
                let name = one.szName.to_string().unwrap_or_default();
                let id = name.strip_prefix("pid_").and_then(|n| n.split('_').next());
                id.and_then(|id| id.parse().ok())
                    .is_some_and(|id| programs.contains(&id))
            });
            let fine = [PDH_CSTATUS_VALID_DATA, PDH_CSTATUS_NEW_DATA];
            ours.filter(|one| fine.contains(&one.FmtValue.CStatus))
                .map(|one| one.FmtValue.Anonymous.doubleValue)
                .sum()
        }
    }
}

impl Drop for Cards {
    fn drop(&mut self) {
        // SAFETY: Our own query. An empty one is only an error.
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// What a browser took when somebody last looked.
#[derive(Default)]
pub struct Use {
    looks: AtomicU32,
    memory: AtomicU64,
    /// In thousandths of a per cent.
    card: AtomicU32,
}

impl Use {
    /// How often somebody has looked so far.
    pub fn looks(&self) -> u32 {
        self.looks.load(Relaxed)
    }

    /// Bytes of memory.
    pub fn memory(&self) -> u64 {
        self.memory.load(Relaxed)
    }

    /// Per cent of the graphics card's time since the look before.
    pub fn card(&self) -> f64 {
        f64::from(self.card.load(Relaxed)) / 1000.
    }
}

/// Looks at a browser again and again until the result is dropped. On a thread of its own, because
/// the first question about the graphics cards takes Windows a while.
pub fn watch(browser: u32) -> Arc<Use> {
    let seen = Arc::new(Use::default());
    let to = Arc::downgrade(&seen);
    std::thread::spawn(move || {
        let cards = Cards::new();
        loop {
            std::thread::sleep(LOOK);
            let Some(to) = to.upgrade() else { return };
            let all = family(&programs(), browser, None);
            let busy = cards.as_ref().map_or(0., |c| c.busy(&all));
            to.card.store((busy * 1000.) as u32, Relaxed);
            to.memory
                .store(all.iter().map(|id| memory(*id)).sum(), Relaxed);
            to.looks.fetch_add(1, Relaxed);
        }
    });
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_threads_that_save_energy_and_then_the_last_ones() {
        // Six fast cores with two threads each, then four small ones.
        let mixed: Vec<(u8, u8)> = (0..16).map(|n| (u8::from(n < 12), n)).collect();
        assert_eq!(pick(mixed.clone(), 2), 0b1100_0000_0000_0000);
        assert_eq!(pick(mixed.clone(), 6), 0b1111_1100_0000_0000);
        assert_eq!(pick(mixed, 99), 0xffff);
        assert_eq!(pick((0..8).map(|n| (0, n)).collect(), 4), 0b1111_0000);
    }

    #[test]
    fn knows_every_thread_of_this_processor() {
        assert!(threads() > 0);
        assert_eq!(pick(kinds(), 999) & everything(), everything());
    }

    #[test]
    fn a_family_has_no_strangers() {
        let all = [(2, 1), (3, 2), (4, 1), (5, 4), (6, 99), (1, 6), (7, 3)];
        assert_eq!(family(&all, 1, Some(4)), [1, 2, 3, 7]);
        assert_eq!(family(&all, 2, None), [2, 3, 7]);
        // Numbers are used again, so there can even be a ring.
        assert_eq!(family(&[(1, 2), (2, 1)], 1, None), [1, 2]);
    }

    #[test]
    fn finds_itself_and_its_memory() {
        let me = std::process::id();
        assert!(programs().iter().any(|p| p.0 == me));
        assert!(memory(me) > 1 << 20);
    }

    #[test]
    #[ignore = "changes where the whole test program runs"]
    fn keeps_to_some_threads_and_lets_go_again() {
        let mine = || {
            let (mut mine, mut all) = (0, 0);
            // SAFETY: Both results are locals.
            unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut mine, &mut all) }.unwrap();
            mine.count_ones()
        };
        keep_to(1, None);
        assert_eq!(mine(), 1);
        keep_to(0, None);
        assert_eq!(mine(), threads());
    }
}
