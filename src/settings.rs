use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows_core::Error;
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Result};

const SOFTWARE_KEY: &str = "Software";
const APP_KEY: &str = "Naptop";
const MONITORS_KEY: &str = "Monitors";
const RUN_KEY: &str = r"Microsoft\Windows\CurrentVersion\Run";
const STARTUP_APPROVED_KEY: &str = r"Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const ACCENT_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
const CURRENT_VERSION_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

const VALUE_LIBRARY: &str = "Library";
const VALUE_LANGUAGE: &str = "Language";
const VALUE_AUTOSTART: &str = "Naptop";

fn same_path(a: &str, b: &str) -> bool {
    a.chars()
        .flat_map(char::to_lowercase)
        .eq(b.chars().flat_map(char::to_lowercase))
}

fn is_not_found(err: &Error) -> bool {
    let code = err.code();
    code == ERROR_FILE_NOT_FOUND.to_hresult() || code == ERROR_PATH_NOT_FOUND.to_hresult()
}

fn ignore_not_found(res: Result<()>) -> Result<()> {
    match res {
        Err(err) if is_not_found(&err) => Ok(()),
        other => other,
    }
}

pub struct Settings {
    software: Key,
    app: Key,
    monitors: Key,
}

impl Settings {
    pub fn open(root: &Key) -> Result<Settings> {
        let software = root.create(SOFTWARE_KEY)?;
        let app = software.create(APP_KEY)?;
        let monitors = app.create(MONITORS_KEY)?;
        Ok(Settings {
            software,
            app,
            monitors,
        })
    }

    pub fn library(&self) -> Vec<String> {
        self.app.get_multi_string(VALUE_LIBRARY).unwrap_or_default()
    }

    pub fn add(&self, path: &str) -> Result<bool> {
        let mut items = self.library();
        if items.iter().any(|existing| same_path(existing, path)) {
            return Ok(false);
        }
        items.push(path.to_string());
        let refs: Vec<&str> = items.iter().map(String::as_str).collect();
        self.app.set_multi_string(VALUE_LIBRARY, &refs)?;
        Ok(true)
    }

    pub fn remove(&self, path: &str) -> Result<()> {
        let mut items = self.library();
        let before = items.len();
        items.retain(|existing| !same_path(existing, path));
        if items.is_empty() {
            ignore_not_found(self.app.remove_value(VALUE_LIBRARY))?;
        } else if items.len() != before {
            let refs: Vec<&str> = items.iter().map(String::as_str).collect();
            self.app.set_multi_string(VALUE_LIBRARY, &refs)?;
        }

        // Collect names before deleting so registry enumeration indices do not shift mid-loop.
        let to_clear: Vec<String> = self
            .monitors
            .values()?
            .filter_map(|(name, value)| {
                let assigned = String::try_from(value).ok()?;
                same_path(&assigned, path).then_some(name)
            })
            .collect();
        for monitor_id in to_clear {
            ignore_not_found(self.monitors.remove_value(&monitor_id))?;
        }
        Ok(())
    }

    pub fn video(&self, monitor_id: &str) -> Option<String> {
        self.monitors
            .get_string(monitor_id)
            .ok()
            .filter(|s| !s.is_empty())
    }

    pub fn set_video(&self, monitor_id: &str, path: Option<&str>) -> Result<()> {
        match path {
            Some(p) => self.monitors.set_string(monitor_id, p),
            None => ignore_not_found(self.monitors.remove_value(monitor_id)),
        }
    }

    pub fn language(&self) -> Option<String> {
        self.app
            .get_string(VALUE_LANGUAGE)
            .ok()
            .filter(|s| !s.is_empty())
    }

    pub fn set_language(&self, lang: &str) -> Result<()> {
        self.app.set_string(VALUE_LANGUAGE, lang)
    }

    pub fn autostart(&self) -> bool {
        let Ok(run) = self.software.open(RUN_KEY) else {
            return false;
        };
        if run
            .get_string(VALUE_AUTOSTART)
            .ok()
            .filter(|s| !s.is_empty())
            .is_none()
        {
            return false;
        }
        if let Ok(approved) = self.software.open(STARTUP_APPROVED_KEY)
            && let Ok(bytes) = approved.get_bytes(VALUE_AUTOSTART)
            && bytes.first().is_some_and(|&b| b & 1 == 1)
        {
            // Task Manager marks a disabled startup entry with an odd leading byte.
            return false;
        }
        true
    }

    pub fn set_autostart(&self, exe: Option<&str>) -> Result<()> {
        match exe {
            Some(path) => {
                let run = self.software.create(RUN_KEY)?;
                run.set_string(VALUE_AUTOSTART, format!("\"{path}\" --background"))?;
                self.clear_startup_approved()?;
            }
            None => {
                match self.software.options().read().write().open(RUN_KEY) {
                    Ok(run) => ignore_not_found(run.remove_value(VALUE_AUTOSTART))?,
                    Err(err) if is_not_found(&err) => {}
                    Err(err) => return Err(err),
                }
                self.clear_startup_approved()?;
            }
        }
        Ok(())
    }

    fn clear_startup_approved(&self) -> Result<()> {
        match self
            .software
            .options()
            .read()
            .write()
            .open(STARTUP_APPROVED_KEY)
        {
            Ok(approved) => ignore_not_found(approved.remove_value(VALUE_AUTOSTART)),
            Err(err) if is_not_found(&err) => Ok(()),
            Err(err) => Err(err),
        }
    }
}

/// The accent colour is the fourth of eight in this list, each stored as R, G, B and a spare byte.
fn accent_from_palette(palette: &[u8]) -> Option<[u8; 3]> {
    let [r, g, b, _] = *palette.as_chunks::<4>().0.get(3)?;
    Some([r, g, b])
}

/// The accent colour chosen in Windows, as R, G, B.
pub fn windows_accent() -> Option<[u8; 3]> {
    let palette = CURRENT_USER
        .open(ACCENT_KEY)
        .and_then(|key| key.get_bytes("AccentPalette"))
        .ok()?;
    accent_from_palette(&palette)
}

pub fn windows_build() -> String {
    let Ok(key) = LOCAL_MACHINE.open(CURRENT_VERSION_KEY) else {
        return String::from("unknown");
    };
    let build = key
        .get_string("CurrentBuildNumber")
        .or_else(|_| key.get_string("CurrentBuild"))
        .unwrap_or_default();
    if build.is_empty() {
        return String::from("unknown");
    }
    match key.get_u32("UBR") {
        Ok(ubr) => format!("{build}.{ubr}"),
        Err(_) => build,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_registry::{CURRENT_USER, Type};

    struct Scratch {
        path: String,
        key: Option<Key>,
    }

    impl Scratch {
        fn new(name: &str) -> Self {
            let path = format!(r"Software\Naptop-test-{name}");
            let _ = CURRENT_USER.remove_tree(&path);
            let key = CURRENT_USER.create(&path).unwrap();
            Self {
                path,
                key: Some(key),
            }
        }

        fn key(&self) -> &Key {
            self.key.as_ref().unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            drop(self.key.take());
            let _ = CURRENT_USER.remove_tree(&self.path);
        }
    }

    #[test]
    fn accent_is_the_fourth_colour() {
        let palette: Vec<u8> = (0..32).collect();
        assert_eq!(accent_from_palette(&palette), Some([12, 13, 14]));
        assert_eq!(accent_from_palette(&palette[..15]), None);
        assert_eq!(accent_from_palette(&[]), None);
    }

    #[test]
    fn library_keeps_order_and_ignores_case() {
        let scratch = Scratch::new("library_keeps_order_and_ignores_case");
        let s = Settings::open(scratch.key()).unwrap();
        assert!(s.add(r"C:\Video\Biển.mp4").unwrap() && s.add(r"C:\Video\núi.mp4").unwrap());
        assert!(!s.add(r"c:\video\BIỂN.mp4").unwrap());
        assert_eq!(s.library(), [r"C:\Video\Biển.mp4", r"C:\Video\núi.mp4"]);
    }

    #[test]
    fn removing_the_last_video_clears_monitors_and_library() {
        let scratch = Scratch::new("removing_the_last_video_clears_monitors_and_library");
        let s = Settings::open(scratch.key()).unwrap();
        s.add("a.mp4").unwrap();
        s.set_video("M1", Some("a.mp4")).unwrap();
        s.set_video("M2", Some("A.MP4")).unwrap();
        s.remove("a.mp4").unwrap();
        assert!(s.library().is_empty() && s.video("M1").is_none() && s.video("M2").is_none());
    }

    #[test]
    fn autostart_quotes_the_path_and_respects_task_manager() {
        let scratch = Scratch::new("autostart_quotes_the_path_and_respects_task_manager");
        let s = Settings::open(scratch.key()).unwrap();
        let run_value = || {
            scratch
                .key()
                .open(r"Software\Microsoft\Windows\CurrentVersion\Run")
                .unwrap()
                .get_string("Naptop")
                .unwrap()
        };
        let set_startup_approved = |bytes: &[u8]| {
            scratch
                .key()
                .create(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run")
                .unwrap()
                .set_bytes("Naptop", Type::Bytes, bytes)
                .unwrap();
        };

        s.set_autostart(Some(r"C:\Users\Lan Anh\naptop.exe"))
            .unwrap();
        assert_eq!(run_value(), r#""C:\Users\Lan Anh\naptop.exe" --background"#);
        assert!(s.autostart());
        set_startup_approved(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(!s.autostart());
        s.set_autostart(Some(r"C:\naptop.exe")).unwrap();
        assert!(s.autostart());
        s.set_autostart(None).unwrap();
        assert!(!s.autostart());
    }

    #[test]
    fn language_round_trips_and_windows_build_is_populated() {
        let scratch = Scratch::new("language_round_trips");
        let s = Settings::open(scratch.key()).unwrap();
        assert_eq!(s.language(), None);
        s.set_language("vi").unwrap();
        assert_eq!(s.language().as_deref(), Some("vi"));
        let build = windows_build();
        assert!(build.contains('.') && build.chars().next().is_some_and(|c| c.is_ascii_digit()));
    }
}
