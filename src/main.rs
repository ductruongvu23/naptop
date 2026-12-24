#![windows_subsystem = "windows"]
#![deny(unsafe_code)]

mod background;
mod cage;
mod cards;
mod coverage;
mod desktop;
mod dialogs;
mod library;
mod limits;
mod live;
mod look;
mod player;
mod probe;
mod scene;
mod settings;
mod shared;
mod song;
mod sound;
mod source;
mod state;
mod still;
mod text;
mod ui;
mod update;
mod video;
mod watch;
mod web;
mod zip;

#[allow(unsafe_code)]
mod startup {
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
    use windows::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW, SetDefaultDllDirectories,
    };
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, MB_ICONERROR, MessageBoxW, SW_RESTORE, SW_SHOW, SetForegroundWindow,
        ShowWindow,
    };
    use windows_core::{HSTRING, PCWSTR, w};

    pub fn harden_dll_search() {
        // SAFETY: Process-wide DLL search hardening before any delayed DLL loads.
        let _ = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    }

    /// Windows N comes without it. It loads at its first use, which would end the app without a word.
    pub fn has_media_foundation() -> bool {
        // SAFETY: Loading a system DLL by name; it stays loaded.
        unsafe { LoadLibraryExW(w!("mfreadwrite.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_ok()
    }

    pub fn show_error(text: &str) {
        // SAFETY: A message box without an owner; both strings outlive the call.
        unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Naptop"), MB_ICONERROR) };
    }

    pub struct SingleInstance(HANDLE);

    impl Drop for SingleInstance {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: Closing our owned named mutex handle on process exit.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    pub fn acquire_mutex(name: PCWSTR) -> Option<SingleInstance> {
        // SAFETY: Creating/opening a session-local named mutex to enforce a single instance.
        let handle = unsafe { CreateMutexW(None, false, name) }.ok()?;
        // SAFETY: Checking whether the named mutex already existed in this session.
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            // SAFETY: Closing the duplicate handle before exiting.
            let _ = unsafe { CloseHandle(handle) };
            return None;
        }
        Some(SingleInstance(handle))
    }

    pub fn background_mutex() -> Option<SingleInstance> {
        acquire_mutex(w!("Local\\Naptop.Background"))
    }

    pub fn settings_mutex() -> Option<SingleInstance> {
        acquire_mutex(w!("Local\\Naptop.Settings"))
    }

    pub fn bring_settings_to_front() {
        // SAFETY: Looking up an existing NaptopSettings window and raising it to the foreground.
        unsafe {
            if let Ok(hwnd) = FindWindowW(w!("NaptopSettings"), None)
                && !hwnd.is_invalid()
            {
                let cmd = if IsIconic(hwnd).as_bool() {
                    SW_RESTORE
                } else {
                    SW_SHOW
                };
                let _ = ShowWindow(hwnd, cmd);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
}

fn main() {
    startup::harden_dll_search();

    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        Some("--background") => {
            let Some(_guard) = startup::background_mutex() else {
                return;
            };
            if startup::has_media_foundation() {
                let _ = background::run();
            }
        }
        None => {
            let Some(_guard) = startup::settings_mutex() else {
                startup::bring_settings_to_front();
                return;
            };
            if !startup::has_media_foundation() {
                startup::show_error(text::strings(background::read_language()).no_media);
                return;
            }
            let _ = ui::run();
        }
        Some("--scene") => scene::run::run(),
        // Only the uninstaller does this.
        Some("--forget") => cage::remove_profile(),
        Some(_) => {}
    }
}
