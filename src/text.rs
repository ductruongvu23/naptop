#![allow(dead_code)] // Used by background and ui in Tasks 6 and 8.

const LANG_VIETNAMESE: u16 = 0x2A;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Vi,
    En,
}

pub fn detect(saved: Option<&str>, region: &str, ui_language: u16) -> Lang {
    if let Some(choice) = saved {
        if choice.eq_ignore_ascii_case("vi") {
            return Lang::Vi;
        }
        if choice.eq_ignore_ascii_case("en") {
            return Lang::En;
        }
    }
    // Primary language ID sits in the low 10 bits of a Win32 LANGID.
    if region.eq_ignore_ascii_case("VN") || (ui_language & 0x03FF) == LANG_VIETNAMESE {
        Lang::Vi
    } else {
        Lang::En
    }
}

pub struct Tray {
    pub open: &'static str,
    pub pause: &'static str,
    pub resume: &'static str,
    pub exit: &'static str,
}

pub fn tray(lang: Lang) -> Tray {
    match lang {
        Lang::Vi => Tray {
            open: "Mở Naptop",
            pause: "Tạm dừng",
            resume: "Chạy tiếp",
            exit: "Thoát",
        },
        Lang::En => Tray {
            open: "Open Naptop",
            pause: "Pause",
            resume: "Resume",
            exit: "Exit",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_follows_windows_until_chosen() {
        assert_eq!(detect(None, "VN", 0x0409), Lang::Vi);
        assert_eq!(detect(None, "US", 0x042A), Lang::Vi);
        assert_eq!(detect(None, "US", 0x0409), Lang::En);
        assert_eq!(detect(Some("en"), "VN", 0x042A), Lang::En);
    }

    #[test]
    fn tray_labels_match_language() {
        let vi = tray(Lang::Vi);
        assert_eq!(
            (vi.open, vi.pause, vi.resume, vi.exit),
            ("Mở Naptop", "Tạm dừng", "Chạy tiếp", "Thoát")
        );
        let en = tray(Lang::En);
        assert_eq!(
            (en.open, en.pause, en.resume, en.exit),
            ("Open Naptop", "Pause", "Resume", "Exit")
        );
    }
}
