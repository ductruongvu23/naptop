//! Notices when somebody changes the files of a wallpaper.
#![allow(unsafe_code)]

use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification, FindFirstChangeNotificationW,
    FindNextChangeNotification,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows_core::{PCWSTR, Result};

/// An editor often writes a file in several steps.
const QUIET: Duration = Duration::from_millis(200);
const LONGEST_WAIT: Duration = Duration::from_secs(1);
/// shortcut: changes in larger folders are not seen, count more when somebody makes one by hand
const MOST_FILES: usize = 5000;
/// The picture for the library. It changes nothing on the screen.
pub const PREVIEW: &str = "preview.jpg";

/// Tells about changes until it is dropped.
pub struct Watch {
    stop: Arc<OwnedHandle>,
}

struct Changes(HANDLE);

// SAFETY: A handle means the same on every thread, and this is its only owner.
unsafe impl Send for Changes {}

impl Drop for Changes {
    fn drop(&mut self) {
        // SAFETY: Our own handle.
        let _ = unsafe { FindCloseChangeNotification(self.0) };
    }
}

impl Watch {
    pub fn new(folder: &Path, tell: impl Fn() + Send + 'static) -> Result<Watch> {
        let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let what = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE;
        // SAFETY: The name ends with 0, and both handles get their owners at once.
        let (changes, stop) = unsafe {
            let changes = FindFirstChangeNotificationW(PCWSTR(wide.as_ptr()), true, what)?;
            let changes = Changes(changes);
            let stop = CreateEventW(None, true, false, None)?;
            (changes, Arc::new(OwnedHandle::from_raw_handle(stop.0)))
        };
        let (stopped, folder) = (stop.clone(), folder.to_path_buf());
        let mut last = stamp(&folder);
        std::thread::spawn(move || {
            while wait(&changes, &stopped, None) == Some(true) {
                let begun = Instant::now();
                while begun.elapsed() < LONGEST_WAIT {
                    match wait(&changes, &stopped, Some(QUIET)) {
                        Some(true) => {}
                        Some(false) => break,
                        None => return,
                    }
                }
                let now = stamp(&folder);
                if now != last {
                    last = now;
                    tell();
                }
            }
        });
        Ok(Watch { stop })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: Our own event.
        let _ = unsafe { SetEvent(HANDLE(self.stop.as_raw_handle())) };
    }
}

/// Whether something changed within this time. None: nobody wants to know any more.
fn wait(changes: &Changes, stop: &OwnedHandle, most: Option<Duration>) -> Option<bool> {
    let ms = most.map_or(INFINITE, |d| d.as_millis() as u32);
    let all = [HANDLE(stop.as_raw_handle()), changes.0];
    // SAFETY: Both are open.
    let rang = unsafe { WaitForMultipleObjects(&all, false, ms) };
    if rang.0 == WAIT_OBJECT_0.0 + 1 {
        // SAFETY: As above.
        unsafe { FindNextChangeNotification(changes.0) }.ok()?;
        return Some(true);
    }
    (rang == windows::Win32::Foundation::WAIT_TIMEOUT).then_some(false)
}

/// Another number when any file is another one.
fn stamp(folder: &Path) -> u64 {
    let mut all: Vec<(PathBuf, u64, Option<std::time::SystemTime>)> = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(about) = entry.metadata() else {
                continue;
            };
            if about.is_dir() {
                folders.push(entry.path());
            } else if entry.file_name() != PREVIEW {
                all.push((entry.path(), about.len(), about.modified().ok()));
            }
            if all.len() + folders.len() > MOST_FILES {
                return 0;
            }
        }
    }
    all.sort();
    let mut hash = DefaultHasher::new();
    all.hash(&mut hash);
    hash.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::mpsc;

    #[test]
    fn tells_once_for_each_change() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-files/watch");
        let _ = fs::remove_dir_all(&root);
        let folder = root.join("Nền #1 100% đẹp");
        fs::create_dir_all(folder.join("scripts")).unwrap();
        let main = folder.join("naptop.json");
        fs::write(&main, "1").unwrap();
        let (tell, told) = mpsc::channel();
        let watch = Watch::new(&folder, move || tell.send(()).unwrap_or(())).unwrap();
        let heard = |ms| told.recv_timeout(Duration::from_millis(ms));

        for text in ["12", "123", "1234"] {
            fs::write(&main, text).unwrap();
        }
        assert!(heard(3000).is_ok());
        // The way that Naptop saves, and a file in a folder below.
        fs::write(folder.join("naptop.new"), "12345").unwrap();
        fs::rename(folder.join("naptop.new"), &main).unwrap();
        fs::write(folder.join("scripts/a.js"), "1").unwrap();
        assert!(heard(3000).is_ok());
        fs::write(folder.join(PREVIEW), "picture").unwrap();
        assert!(heard(600).is_err());
        drop(watch);
        fs::write(&main, "1").unwrap();
        // The thread has ended, so nothing can come any more.
        assert_eq!(heard(3000), Err(mpsc::RecvTimeoutError::Disconnected));
    }
}
