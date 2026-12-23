//! Windows' own dialogs. Each call waits until the person is done, so it needs a thread of its own.
#![allow(unsafe_code)]

use crate::probe::{ComScope, take_co_string};
use std::path::Path;
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Controls::Dialogs::{
    CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
    FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileOpenDialog,
    IFileSaveDialog, IShellItem, SIGDN_FILESYSPATH,
};
use windows_core::{HSTRING, Interface, PCWSTR, Result};

pub const VIDEOS: &str = "*.mp4;*.m4v;*.mov;*.wmv;*.avi;*.mkv;*.webm";
pub const PICTURES: &str = "*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif;*.tif;*.tiff";

/// The window that a dialog belongs to. It cannot be used until the dialog is closed.
#[derive(Clone, Copy)]
pub struct Owner(pub isize);

impl Owner {
    fn window(self) -> HWND {
        HWND(self.0 as *mut _)
    }

    fn some(self) -> Option<HWND> {
        (self.0 != 0).then(|| self.window())
    }
}

fn path_of(item: &IShellItem) -> Option<String> {
    // SAFETY: The string is freed by `take_co_string`.
    unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }
        .ok()
        .and_then(take_co_string)
}

/// Lets the person choose files. `filters`: a name and the endings, as in ("Video", "*.mp4;*.mkv").
/// Without any filter it lets them choose one folder instead. Empty when they cancel.
pub fn open(owner: Owner, filters: &[(&str, &str)], many: bool) -> Vec<String> {
    let ask = || -> Result<Vec<String>> {
        let _com = ComScope::init_sta()?;
        // SAFETY: Runs on a thread of its own with COM started. The texts outlive the calls.
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let mut options = dialog.GetOptions()? | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM;
            options |= FOS_FILEMUSTEXIST | FOS_NOCHANGEDIR;
            if many {
                options |= FOS_ALLOWMULTISELECT;
            }
            if filters.is_empty() {
                options |= FOS_PICKFOLDERS;
            }
            dialog.SetOptions(options)?;
            let texts = wide(filters);
            if !texts.is_empty() {
                dialog.SetFileTypes(&specs(&texts))?;
            }
            dialog.Show(owner.some())?;
            let items = dialog.GetResults()?;
            let all = (0..items.GetCount()?).filter_map(|i| items.GetItemAt(i).ok());
            Ok(all.filter_map(|i| path_of(&i)).collect())
        }
    };
    ask().unwrap_or_default()
}

/// Lets the person choose where to save a file, `name` with the ending `ending`, for example
/// ("Snow", "Naptop", "naptop"). None when they cancel.
pub fn save(owner: Owner, name: &str, kind: &str, ending: &str) -> Option<String> {
    let ask = || -> Result<Option<String>> {
        let _com = ComScope::init_sta()?;
        // SAFETY: Runs on a thread of its own with COM started. The texts outlive the calls.
        unsafe {
            let dialog: IFileSaveDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR)?;
            let texts = wide(&[(kind, &format!("*.{ending}"))]);
            dialog.SetFileTypes(&specs(&texts))?;
            dialog.SetDefaultExtension(&HSTRING::from(ending))?;
            dialog.SetFileName(&HSTRING::from(name))?;
            dialog.Show(owner.some())?;
            Ok(path_of(&dialog.GetResult()?.cast()?))
        }
    };
    ask().ok().flatten()
}

fn wide(filters: &[(&str, &str)]) -> Vec<(HSTRING, HSTRING)> {
    let both = |&(name, endings): &(&str, &str)| (name.into(), endings.into());
    filters.iter().map(both).collect()
}

fn specs(texts: &[(HSTRING, HSTRING)]) -> Vec<COMDLG_FILTERSPEC> {
    let spec = |(name, endings): &(HSTRING, HSTRING)| COMDLG_FILTERSPEC {
        pszName: PCWSTR(name.as_ptr()),
        pszSpec: PCWSTR(endings.as_ptr()),
    };
    texts.iter().map(spec).collect()
}

/// Lets the person choose a colour, red, green and blue. None when they cancel.
pub fn color(owner: Owner, [r, g, b]: [u8; 3]) -> Option<[u8; 3]> {
    let mut own = [COLORREF(0x00FF_FFFF); 16];
    let mut c = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner.window(),
        rgbResult: COLORREF(u32::from_le_bytes([r, g, b, 0])),
        lpCustColors: own.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR,
        ..Default::default()
    };
    // SAFETY: The structure and the 16 colours it points to are locals.
    let chosen = unsafe { ChooseColorW(&mut c) }.as_bool();
    let [r, g, b, _] = c.rgbResult.0.to_le_bytes();
    chosen.then_some([r, g, b])
}

/// Whether a file has one of these endings.
pub fn is_one_of(path: &Path, endings: &str) -> bool {
    let end = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    !end.is_empty()
        && endings
            .split(';')
            .any(|e| e.trim_start_matches("*.").eq_ignore_ascii_case(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_files_by_their_ending() {
        let is = |name: &str, e| is_one_of(Path::new(name), e);
        assert!(is(r"D:\Biển #1.MP4", VIDEOS) && is("a.jpeg", PICTURES));
        assert!(!is("a.mp4.exe", VIDEOS) && !is("mp4", VIDEOS) && !is("a.", PICTURES));
    }
}
