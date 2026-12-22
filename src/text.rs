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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strings {
    pub display: &'static str,
    pub both: &'static str,
    pub all: &'static str,
    pub add: &'static str,
    pub checking: &'static str,
    pub windows: &'static str,
    pub playing: &'static str,
    pub playing_n: &'static str,
    pub resting: &'static str,
    pub resting_n: &'static str,
    pub paused: &'static str,
    pub paused_n: &'static str,
    pub missing: &'static str,
    pub failed: &'static str,
    pub remove: &'static str,
    pub autostart: &'static str,
    pub language: &'static str,
    pub pause_all: &'static str,
    pub resume_all: &'static str,
    pub drop: &'static str,
    pub pick: &'static str,
    pub hint_one: &'static str,
    pub hint_n: &'static str,
    pub hint_all: &'static str,
    pub not_added: &'static str,
    pub not_added_more: &'static str,
    pub needs_codec: &'static str,
    pub unreadable: &'static str,
    pub not_saved: &'static str,
    pub unsupported: &'static str,
    pub report: &'static str,
    pub no_media: &'static str,
    pub close: &'static str,
    pub videos: &'static str,
}

pub fn strings(lang: Lang) -> Strings {
    match lang {
        Lang::Vi => Strings {
            display: "Màn hình {n}",
            both: "Cả hai",
            all: "Tất cả",
            add: "Thêm video",
            checking: "Đang kiểm tra…",
            windows: "Hình nền Windows",
            playing: "Đang phát",
            playing_n: "Màn hình {n} đang phát",
            resting: "Đang nghỉ",
            resting_n: "Màn hình {n} đang nghỉ",
            paused: "Đã tạm dừng",
            paused_n: "Màn hình {n} đã tạm dừng",
            missing: "Không tìm thấy file",
            failed: "Không phát được ({code})",
            remove: "Bỏ khỏi thư viện",
            autostart: "Khởi động cùng Windows",
            language: "English",
            pause_all: "Tạm dừng tất cả",
            resume_all: "Chạy tiếp",
            drop: "Thả video vào đây",
            pick: "Chọn video",
            hint_one: "Video sẽ thành hình nền ngay.",
            hint_n: "Video sẽ thành hình nền của Màn hình {n} ngay.",
            hint_all: "Video sẽ thành hình nền của mọi màn hình ngay.",
            not_added: "Không thêm được {file}.",
            not_added_more: "Không thêm được {file} và {n} file khác.",
            needs_codec: "Windows trên máy này chưa phát được video {codec}. Hãy dùng video H.264.",
            unreadable: "File bị hỏng hoặc không phải video.",
            not_saved: "Không lưu được thay đổi ({code}).",
            unsupported: "Naptop chưa hỗ trợ bản Windows này.",
            report: "Hãy báo lỗi trên GitHub, ghi kèm số bản dựng {build}.",
            no_media: "Windows trên máy này thiếu Media Feature Pack nên chưa phát được video.\n\nHãy cài nó trong Settings, mục Optional features, rồi mở lại Naptop.",
            close: "Đóng",
            videos: "Video",
        },
        Lang::En => Strings {
            display: "Display {n}",
            both: "Both",
            all: "All",
            add: "Add video",
            checking: "Checking…",
            windows: "Windows wallpaper",
            playing: "Playing",
            playing_n: "Playing on display {n}",
            resting: "Resting",
            resting_n: "Resting on display {n}",
            paused: "Paused",
            paused_n: "Paused on display {n}",
            missing: "File not found",
            failed: "Can't play ({code})",
            remove: "Remove from library",
            autostart: "Start with Windows",
            language: "Tiếng Việt",
            pause_all: "Pause all",
            resume_all: "Resume",
            drop: "Drop a video here",
            pick: "Choose video",
            hint_one: "It becomes your wallpaper right away.",
            hint_n: "It becomes the wallpaper on display {n} right away.",
            hint_all: "It becomes the wallpaper on every display right away.",
            not_added: "Couldn't add {file}.",
            not_added_more: "Couldn't add {file} and {n} more.",
            needs_codec: "Windows on this PC can't play {codec} video yet. Use an H.264 video instead.",
            unreadable: "The file is damaged or isn't a video.",
            not_saved: "Couldn't save the change ({code}).",
            unsupported: "Naptop doesn't support this version of Windows yet.",
            report: "Please report it on GitHub and include build {build}.",
            no_media: "Windows on this PC can't play videos yet, because the Media Feature Pack is missing.\n\nInstall it in Settings under Optional features, then open Naptop again.",
            close: "Close",
            videos: "Videos",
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
