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
    pub missing: &'static str,
    pub failed: &'static str,
    pub not_added: &'static str,
    pub not_added_more: &'static str,
    pub needs_codec: &'static str,
    pub unreadable: &'static str,
    pub not_saved: &'static str,
    pub unsupported: &'static str,
    pub report: &'static str,
    pub no_media: &'static str,
    pub videos: &'static str,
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
            missing: "Không tìm thấy file",
            failed: "Không phát được ({code})",
            not_added: "Không thêm được {file}.",
            not_added_more: "Không thêm được {file} và {n} file khác.",
            needs_codec: "Windows trên máy này chưa phát được video {codec}. Hãy dùng video H.264.",
            unreadable: "File bị hỏng hoặc không phải video.",
            not_saved: "Không lưu được thay đổi ({code}).",
            unsupported: "Naptop chưa hỗ trợ bản Windows này.",
            report: "Hãy báo lỗi trên GitHub, ghi kèm số bản dựng {build}.",
            no_media: "Windows trên máy này thiếu Media Feature Pack nên chưa phát được video.\n\nHãy cài nó trong Settings, mục Optional features, rồi mở lại Naptop.",
            videos: "Video",
        },
        Lang::En => Strings {
            playing: "Playing",
            playing_n: "Playing on display {n}",
            resting: "Resting",
            resting_n: "Resting on display {n}",
            paused: "Paused",
            paused_n: "Paused on display {n}",
            missing: "File not found",
            failed: "Can't play ({code})",
            not_added: "Couldn't add {file}.",
            not_added_more: "Couldn't add {file} and {n} more.",
            needs_codec: "Windows on this PC can't play {codec} video yet. Use an H.264 video instead.",
            unreadable: "The file is damaged or isn't a video.",
            not_saved: "Couldn't save the change ({code}).",
            unsupported: "Naptop doesn't support this version of Windows yet.",
            report: "Please report it on GitHub and include build {build}.",
            no_media: "Windows on this PC can't play videos yet, because the Media Feature Pack is missing.\n\nInstall it in Settings under Optional features, then open Naptop again.",
            videos: "Videos",
        },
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
