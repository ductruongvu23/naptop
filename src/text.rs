use crate::library::Trouble;
use crate::source::Problem;

const LANG_VIETNAMESE: u16 = 0x2A;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Vi,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Vi => "vi",
            Lang::En => "en",
        }
    }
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
    pub update: &'static str,
    pub update_hint: &'static str,
}

pub fn tray(lang: Lang) -> Tray {
    match lang {
        Lang::Vi => Tray {
            open: "Mở Naptop",
            pause: "Tạm dừng",
            resume: "Chạy tiếp",
            exit: "Thoát",
            update: "Đã có Naptop {}",
            update_hint: "Bấm để xem.",
        },
        Lang::En => Tray {
            open: "Open Naptop",
            pause: "Pause",
            resume: "Resume",
            exit: "Exit",
            update: "Naptop {} is available",
            update_hint: "Click to see it.",
        },
    }
}

/// Strings built in Rust (badges, errors, Win32 dialogs) rather than in Slint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strings {
    pub playing: &'static str,
    pub playing_n: &'static str,
    pub resting: &'static str,
    pub resting_n: &'static str,
    pub paused: &'static str,
    pub paused_n: &'static str,
    pub in_code: &'static str,
    pub failed: &'static str,
    pub no_memory: &'static str,
    /// The first entries of a list of graphics cards.
    pub as_usual: &'static str,
    pub card_of_display: &'static str,
    pub no_limit: &'static str,
    pub threads: &'static str,
    pub not_added: &'static str,
    pub not_added_more: &'static str,
    pub not_saved: &'static str,
    pub unsupported: &'static str,
    pub report: &'static str,
    pub no_media: &'static str,
    pub videos: &'static str,
    pub pictures: &'static str,
    pub wallpapers: &'static str,
    pub saved: &'static str,
    pub no_preview: &'static str,
    pub preview_ended: &'static str,
    pub packing: &'static str,
    pub packed: &'static str,
    pub not_packed: &'static str,
    /// Instead of the song that plays.
    pub song: &'static str,
    pub artist: &'static str,
    /// The first words of a new layer.
    pub words: &'static str,
    /// What layers on top of a wallpaper are called, and their folder.
    pub layers_on: &'static str,
}

pub fn strings(lang: Lang) -> Strings {
    match lang {
        Lang::Vi => Strings {
            playing: "Đang phát",
            playing_n: "Màn hình {n} đang phát",
            resting: "Đang nghỉ",
            resting_n: "Màn hình {n} đang nghỉ",
            paused: "Đã tạm dừng",
            paused_n: "Màn hình {n} đã tạm dừng",
            in_code: "Trong mã có lỗi:",
            failed: "Không phát được ({code})",
            no_memory: "Không đủ RAM cho nền này",
            as_usual: "Theo cài đặt chung",
            card_of_display: "Theo màn hình",
            no_limit: "Không giới hạn",
            threads: "{percent}% ({n} luồng)",
            not_added: "Không dùng được {file}.",
            not_added_more: "Không dùng được {file} và {n} nền khác.",
            not_saved: "Không lưu được thay đổi ({code}).",
            unsupported: "Naptop chưa hỗ trợ bản Windows này.",
            report: "Hãy báo lỗi trên GitHub, ghi kèm số bản dựng {build}.",
            no_media: "Windows trên máy này thiếu Media Feature Pack nên chưa phát được video.\n\nHãy cài nó trong Settings, mục Optional features, rồi mở lại Naptop.",
            videos: "Video",
            pictures: "Ảnh",
            wallpapers: "Hình nền",
            saved: "Đã lưu",
            no_preview: "Không xem trước được ({code}).",
            preview_ended: "Phần xem trước bị dừng. Nó chạy lại khi bạn sửa tiếp.",
            packing: "Đang xuất file",
            packed: "Đã xuất file",
            not_packed: "Không xuất được file. Hãy xem ổ đĩa còn chỗ không, và mọi video, ảnh của hình nền còn ở chỗ cũ không.",
            song: "Tên bài hát",
            artist: "Ca sĩ",
            words: "Chữ của bạn",
            layers_on: "Lớp trên {title}",
        },
        Lang::En => Strings {
            playing: "Playing",
            playing_n: "Playing on display {n}",
            resting: "Resting",
            resting_n: "Resting on display {n}",
            paused: "Paused",
            paused_n: "Paused on display {n}",
            in_code: "There is a mistake in the code:",
            failed: "Can't play ({code})",
            no_memory: "Not enough memory for it",
            as_usual: "Same as in Settings",
            card_of_display: "Match display",
            no_limit: "No limit",
            threads: "{percent}% (threads: {n})",
            not_added: "Couldn't use {file}.",
            not_added_more: "Couldn't use {file} and {n} more.",
            not_saved: "Couldn't save the change ({code}).",
            unsupported: "Naptop doesn't support this version of Windows yet.",
            report: "Please report it on GitHub and include build {build}.",
            no_media: "Windows on this PC can't play videos yet, because the Media Feature Pack is missing.\n\nInstall it in Settings under Optional features, then open Naptop again.",
            videos: "Videos",
            pictures: "Pictures",
            wallpapers: "Wallpapers",
            saved: "Saved",
            no_preview: "There is no preview ({code}).",
            preview_ended: "The preview stopped. It starts again with your next change.",
            packing: "Saving the file",
            packed: "File saved",
            not_packed: "Couldn't save the file. See whether the drive has room, and whether every video and picture of the wallpaper is still in its place.",
            song: "Name of the song",
            artist: "Artist",
            words: "Your text",
            layers_on: "Layers on {title}",
        },
    }
}

/// Why a wallpaper cannot be used.
pub struct Reason {
    /// A few words for its tile.
    pub short: String,
    pub long: String,
    /// A page that helps: the words on the button, and the address.
    pub link: Option<(&'static str, String)>,
}

pub fn reason(problem: &Problem, lang: Lang) -> Reason {
    let say = |vi: &'static str, en: &'static str| match lang {
        Lang::Vi => vi,
        Lang::En => en,
    };
    let mut link = None;
    let (short, long) = match problem {
        Problem::Missing => (
            say("Không tìm thấy file", "File not found"),
            say(
                "File đã bị xóa hoặc chuyển đi chỗ khác.",
                "The file was deleted or moved.",
            ),
        ),
        Problem::ThreeD => (
            say("Nền 3D, chưa chạy được", "3D, can't play yet"),
            say(
                "Naptop chưa chạy được nền 3D.",
                "Naptop can't play 3D wallpapers yet.",
            ),
        ),
        Problem::Program => (
            say("Là chương trình, không chạy", "A program, not supported"),
            say(
                "Nền này là một chương trình. Naptop không chạy chương trình trong hình nền.",
                "This wallpaper is a program. Naptop doesn't run programs in wallpapers.",
            ),
        ),
        Problem::Address => (
            say(
                "Là địa chỉ web, chưa hỗ trợ",
                "A web address, not supported",
            ),
            say(
                "Nền này mở một địa chỉ web. Naptop chỉ chạy nền web có file trên máy.",
                "This wallpaper opens a web address. Naptop only plays web wallpapers whose files are on this PC.",
            ),
        ),
        Problem::Unsupported => (
            say("Loại này chưa hỗ trợ", "Not supported yet"),
            say(
                "Naptop chưa hỗ trợ loại nền này.",
                "Naptop doesn't support this kind of wallpaper yet.",
            ),
        ),
        Problem::NeedsEngine => (
            say("Cần có Wallpaper Engine", "Needs Wallpaper Engine"),
            say(
                "Nền này dùng file của Wallpaper Engine, nên máy phải cài sẵn Wallpaper Engine.",
                "This wallpaper uses files of Wallpaper Engine, so that has to be installed on this PC.",
            ),
        ),
        Problem::NeedsBase(id) => {
            // The number comes from a stranger's file.
            if id.bytes().all(|b| b.is_ascii_digit()) {
                let page = format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}");
                link = Some((
                    say("Mở nền gốc trên Steam", "Open the original on Steam"),
                    page,
                ));
            }
            (
                say("Thiếu nền gốc", "The original is missing"),
                say(
                    "Nền này sửa từ một nền khác chưa có trên máy. Hãy đăng ký nền gốc trên Steam, đợi tải xong rồi thêm lại.",
                    "This wallpaper changes another one that isn't on this PC. Subscribe to the original on Steam, wait until it is downloaded, then add this one again.",
                ),
            )
        }
        Problem::NeedsWebView => {
            let page = "https://developer.microsoft.com/microsoft-edge/webview2/";
            link = Some((say("Tải WebView2", "Get WebView2"), page.to_string()));
            (
                say("Thiếu WebView2", "Needs WebView2"),
                say(
                    "Nền web cần WebView2 của Microsoft, mà máy này chưa có.",
                    "Web wallpapers need Microsoft's WebView2, which isn't on this PC.",
                ),
            )
        }
        Problem::NeedsCodec(codec) => {
            return Reason {
                short: say("Chưa phát được {}", "Can't play {}").replace("{}", codec),
                long: say(
                    "Windows trên máy này chưa phát được video {}. Hãy dùng video H.264.",
                    "Windows on this PC can't play {} video yet. Use an H.264 video instead.",
                )
                .replace("{}", codec),
                link: None,
            };
        }
        Problem::Unreadable => (
            say("File bị hỏng", "The file is damaged"),
            say(
                "File bị hỏng, hoặc không phải video hay hình nền.",
                "The file is damaged, or isn't a video or a wallpaper.",
            ),
        ),
        Problem::Broken(file) => {
            let short = say("{} bị lỗi", "{} is broken").replace("{}", file);
            return Reason {
                long: format!("{short}."),
                short,
                link: None,
            };
        }
    };
    Reason {
        short: short.into(),
        long: long.into(),
        link,
    }
}

/// What to say about a mistake that somebody made in a wallpaper, such as "script.js:3: …".
pub fn in_code(trouble: &str, lang: Lang) -> String {
    match trouble.strip_suffix(": missing") {
        Some(file) => format!("{}: {file}", reason(&Problem::Missing, lang).short),
        None => format!("{}\n{trouble}", strings(lang).in_code),
    }
}

/// Why nothing was taken out of a .zip, .naptop or .pkg, or found in a folder.
pub fn package(trouble: &Trouble, lang: Lang) -> &'static str {
    let (vi, en) = match trouble {
        Trouble::Unsafe(_) => (
            "File này chứa đường dẫn không an toàn nên Naptop không mở.",
            "This file holds unsafe paths, so Naptop doesn't open it.",
        ),
        Trouble::TooLarge => (
            "Bung ra thì file này lớn hơn 4 GB.",
            "Unpacked, this file is larger than 4 GB.",
        ),
        Trouble::Empty => (
            "Bên trong không có hình nền nào.",
            "There is no wallpaper inside.",
        ),
        Trouble::Tool(_) => (
            "Không mở được file này. Có thể file bị hỏng hoặc tải chưa xong.",
            "Couldn't open this file. It may be damaged or not fully downloaded.",
        ),
    };
    match lang {
        Lang::Vi => vi,
        Lang::En => en,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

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
            (
                vi.open,
                vi.pause,
                vi.resume,
                vi.exit,
                vi.update,
                vi.update_hint
            ),
            (
                "Mở Naptop",
                "Tạm dừng",
                "Chạy tiếp",
                "Thoát",
                "Đã có Naptop {}",
                "Bấm để xem."
            )
        );
        let en = tray(Lang::En);
        assert_eq!(
            (
                en.open,
                en.pause,
                en.resume,
                en.exit,
                en.update,
                en.update_hint
            ),
            (
                "Open Naptop",
                "Pause",
                "Resume",
                "Exit",
                "Naptop {} is available",
                "Click to see it."
            )
        );
    }

    fn unescape_quoted(s: &str, start: usize) -> Option<(String, usize)> {
        let bytes = s.as_bytes();
        if bytes.get(start) != Some(&b'"') {
            return None;
        }
        let mut out = String::new();
        let mut i = start + 1;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'"' {
                return Some((out, i + 1));
            }
            if b == b'\\' {
                i += 1;
                let esc = *bytes.get(i)?;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'n' => out.push('\n'),
                    b't' => out.push('\t'),
                    other => out.push(other as char),
                }
                i += 1;
            } else {
                let ch = s[i..].chars().next()?;
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        None
    }

    fn collect_slint_tr(dir: &Path) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        for entry in std::fs::read_dir(dir).expect("read ui dir") {
            let path = entry.expect("dir entry").path();
            if path.extension().and_then(|e| e.to_str()) != Some("slint") {
                continue;
            }
            let src = std::fs::read_to_string(&path).expect("read slint file");
            let mut pos = 0;
            while let Some(rel) = src[pos..].find("@tr(") {
                let mut i = pos + rel + 4;
                while let Some(&b) = src.as_bytes().get(i) {
                    if b.is_ascii_whitespace() {
                        i += 1;
                    } else {
                        break;
                    }
                }
                let (text, next) = unescape_quoted(&src, i)
                    .unwrap_or_else(|| panic!("expected string literal after @tr( in {path:?}"));
                found.insert(text);
                pos = next;
            }
        }
        found
    }

    fn parse_po(path: &Path) -> BTreeMap<String, String> {
        let content = std::fs::read_to_string(path).expect("read po file");
        let mut map = BTreeMap::new();
        let mut cur_id: Option<String> = None;
        let mut cur_str: Option<String> = None;
        let mut reading_str = false;

        let flush = |id: &mut Option<String>,
                     val: &mut Option<String>,
                     out: &mut BTreeMap<String, String>| {
            if let (Some(k), Some(v)) = (id.take(), val.take())
                && !k.is_empty()
            {
                assert!(out.insert(k.clone(), v).is_none(), "duplicate msgid: {k:?}");
            }
        };

        for raw in content.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                flush(&mut cur_id, &mut cur_str, &mut map);
                reading_str = false;
                continue;
            }
            if let Some(rest) = line.strip_prefix("msgid ") {
                flush(&mut cur_id, &mut cur_str, &mut map);
                let (s, _) = unescape_quoted(rest.trim(), 0).expect("valid msgid string");
                cur_id = Some(s);
                reading_str = false;
            } else if let Some(rest) = line.strip_prefix("msgstr ") {
                let (s, _) = unescape_quoted(rest.trim(), 0).expect("valid msgstr string");
                cur_str = Some(s);
                reading_str = true;
            } else if line.starts_with('"') {
                let (s, _) = unescape_quoted(line, 0).expect("valid continued string");
                if reading_str {
                    cur_str.get_or_insert_with(String::new).push_str(&s);
                } else {
                    cur_id.get_or_insert_with(String::new).push_str(&s);
                }
            }
        }
        flush(&mut cur_id, &mut cur_str, &mut map);
        map
    }

    #[test]
    fn every_slint_tr_has_a_vietnamese_translation_and_none_are_unused() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let used = collect_slint_tr(&root.join("ui"));
        assert!(!used.is_empty(), "expected @tr strings in ui/*.slint");

        let po = parse_po(&root.join("lang/vi/LC_MESSAGES/naptop.po"));

        for key in &used {
            let vi = po
                .get(key)
                .unwrap_or_else(|| panic!("missing Vietnamese translation for {key:?}"));
            assert!(
                !vi.trim().is_empty(),
                "empty Vietnamese translation for {key:?}"
            );
            assert_eq!(
                key.matches("{}").count(),
                vi.matches("{}").count(),
                "placeholder count mismatch for {key:?} -> {vi:?}"
            );
        }

        for key in po.keys() {
            assert!(
                used.contains(key),
                "unused translation in naptop.po: {key:?}"
            );
        }
    }
}
