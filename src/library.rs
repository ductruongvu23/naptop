//! Finds the wallpapers of Wallpaper Engine on this PC, and unpacks, packs and deletes wallpapers.
#![allow(unsafe_code)]

use crate::dialogs::{PICTURES, VIDEOS, is_one_of};
use crate::scene::files::{clean, plain, scene_in};
use crate::watch::PREVIEW;
use crate::zip;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::{E_ABORT, E_INVALIDARG};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, MOVEFILE_REPLACE_EXISTING, MoveFileExW,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOFX_RECYCLEONDELETE,
    FOLDERID_LocalAppData, FileOperation, IFileOperation, IShellItem, KF_FLAG_DEFAULT,
    SHCreateItemFromParsingName, SHGetKnownFolderPath,
};
use windows_core::{Error, HSTRING, PWSTR};
use windows_registry::CURRENT_USER;

const MAX_UNPACK_BYTES: u64 = 4u64 << 30;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// A name in the archive that leads out of its folder, or a link.
    Unsafe(String),
    TooLarge,
    Empty,
    Tool(String),
}

struct TempDir(Option<PathBuf>);

impl TempDir {
    fn create(parent: &Path, prefix: &str) -> Result<Self, Trouble> {
        fs::create_dir_all(parent).map_err(|e| Trouble::Tool(e.to_string()))?;
        let pid = std::process::id();
        for _ in 0..1000 {
            let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".naptop-{prefix}-{pid}-{seq}"));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(Some(path))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(Trouble::Tool(e.to_string())),
            }
        }
        Err(Trouble::Tool("could not create temporary folder".into()))
    }

    fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or(Path::new(""))
    }

    fn keep(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_dir_all(path);
        }
    }
}

struct TempFile(Option<PathBuf>);

impl TempFile {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or(Path::new(""))
    }

    fn keep(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
}

/// Naptop's own folder, %LOCALAPPDATA%\Naptop.
pub fn data() -> Option<PathBuf> {
    // SAFETY: Asking Windows for the current user's LocalAppData folder; freed by `CoMem`.
    let raw =
        unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None) }.ok()?;
    struct CoMem(PWSTR);
    impl Drop for CoMem {
        fn drop(&mut self) {
            // SAFETY: `self.0` was allocated by `SHGetKnownFolderPath` via CoTaskMemAlloc.
            unsafe { CoTaskMemFree(Some(self.0.0.cast())) };
        }
    }
    let guard = CoMem(raw);
    // SAFETY: `SHGetKnownFolderPath` returns a valid null-terminated UTF-16 string on success.
    let wide = unsafe { guard.0.as_wide() };
    Some(PathBuf::from(OsString::from_wide(wide)).join("Naptop"))
}

/// Whether Naptop made the folder of a wallpaper itself, or has looked through it.
pub fn is_own(folder: &Path) -> bool {
    data().is_some_and(|d| folder.starts_with(d.join("Wallpapers")))
}

/// Whether opening it could make Windows log in at another computer.
pub fn is_remote(name: &str) -> bool {
    let start: Vec<char> = name.chars().take(2).collect();
    start.len() == 2 && start.iter().all(|c| matches!(c, '\\' | '/'))
}

fn path_key(path: &Path) -> String {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    resolved
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_lowercase()
}

fn steam_libraries() -> Vec<PathBuf> {
    let Ok(key) = CURRENT_USER.open(r"Software\Valve\Steam") else {
        return Vec::new();
    };
    let Ok(raw_steam) = key.get_string("SteamPath") else {
        return Vec::new();
    };
    let steam_str = raw_steam.trim().replace('/', "\\");
    if steam_str.is_empty() {
        return Vec::new();
    }
    let steam = PathBuf::from(steam_str);
    let mut libs = Vec::new();
    let mut seen = HashSet::new();
    let mut push_unique = |p: PathBuf| {
        if seen.insert(path_key(&p)) {
            libs.push(p);
        }
    };
    push_unique(steam.clone());

    let vdf_path = steam.join("steamapps").join("libraryfolders.vdf");
    if let Ok(bytes) = fs::read(&vdf_path) {
        for lib in parse_library_folders(&plain(&bytes)) {
            push_unique(lib);
        }
    }
    libs
}

fn parse_library_folders(vdf: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in vdf.lines() {
        let tokens = quoted_tokens(line);
        if tokens.len() >= 2
            && tokens[0].eq_ignore_ascii_case("path")
            && !tokens[1].trim().is_empty()
        {
            out.push(PathBuf::from(tokens[1].replace('/', "\\")));
        }
    }
    out
}

fn quoted_tokens(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut s = String::new();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                if let Some(esc) = chars.next() {
                    s.push(esc);
                }
            } else if ch == '"' {
                tokens.push(s);
                break;
            } else {
                s.push(ch);
            }
        }
    }
    tokens
}

fn engine_in(libraries: &[PathBuf]) -> Option<PathBuf> {
    libraries.iter().find_map(|lib| {
        let dir = lib
            .join("steamapps")
            .join("common")
            .join("wallpaper_engine");
        dir.join("assets").is_dir().then_some(dir)
    })
}

/// The folder of Wallpaper Engine.
pub fn engine() -> Option<PathBuf> {
    engine_in(&steam_libraries())
}

fn collect_projects(parent: &Path, seen: &mut HashSet<String>, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if dir.is_dir() && dir.join("project.json").is_file() && seen.insert(path_key(&dir)) {
            out.push(dir);
        }
    }
}

fn engine_wallpapers_in(libraries: &[PathBuf], engine_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for lib in libraries {
        let workshop = lib
            .join("steamapps")
            .join("workshop")
            .join("content")
            .join("431960");
        collect_projects(&workshop, &mut seen, &mut out);
    }
    if let Some(eng) = engine_dir {
        collect_projects(
            &eng.join("projects").join("myprojects"),
            &mut seen,
            &mut out,
        );
        collect_projects(
            &eng.join("projects").join("defaultprojects"),
            &mut seen,
            &mut out,
        );
    }
    out
}

/// The folders of all wallpapers that Wallpaper Engine has on this PC.
pub fn engine_wallpapers() -> Vec<PathBuf> {
    let libs = steam_libraries();
    let eng = engine_in(&libs);
    engine_wallpapers_in(&libs, eng.as_deref())
}

fn check_naptop_layers(folder: &Path) -> Result<(), Trouble> {
    let path = folder.join("naptop.json");
    if !path.is_file() {
        return Ok(());
    }
    let bytes = fs::read(&path).map_err(|e| Trouble::Tool(e.to_string()))?;
    let Ok(val) = serde_json::from_str::<Value>(&plain(&bytes)) else {
        return Ok(());
    };
    if let Some(layers) = val.get("layers").and_then(Value::as_array) {
        for layer in layers {
            if let Some(file_val) = layer.get("file")
                && !file_val.is_null()
            {
                let Some(s) = file_val.as_str() else {
                    return Err(Trouble::Unsafe("file".into()));
                };
                if !s.trim().is_empty() && clean(s).is_none() {
                    return Err(Trouble::Unsafe(s.to_string()));
                }
            }
        }
    }
    Ok(())
}

/// Copies a package of Wallpaper Engine that came alone, and writes the `project.json` it needs.
/// Returns the usual name of such a package.
fn adopt(package: &Path, to: &Path) -> Result<PathBuf, Trouble> {
    let failed = |e: std::io::Error| Trouble::Tool(e.to_string());
    let main = scene_in(package).map_err(failed)?.ok_or(Trouble::Empty)?;
    let name = Path::new(main).with_extension("pkg");
    copy_into(package, &to.join(&name))?;
    let project = json!({ "type": "scene", "file": main, "preview": PREVIEW });
    fs::write(to.join("project.json"), project.to_string()).map_err(failed)?;
    Ok(name)
}

/// Unpacks a .zip or .naptop into a new folder under `wallpapers`, or puts a .pkg into one.
pub fn unpack(archive: &Path, wallpapers: &Path) -> Result<PathBuf, Trouble> {
    unpack_with_limit(archive, wallpapers, MAX_UNPACK_BYTES)
}

fn unpack_with_limit(
    archive: &Path,
    wallpapers: &Path,
    max_bytes: u64,
) -> Result<PathBuf, Trouble> {
    let mut temp = TempDir::create(wallpapers, "unpack")?;
    let mut title = archive.file_stem();
    if is_one_of(archive, "*.pkg") {
        let usual = adopt(archive, temp.path())?;
        // Nearly all of them have the same name, so the one of the folder says more.
        if archive
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(&usual))
        {
            title = archive.parent().and_then(Path::file_name);
        }
    } else {
        zip::unpack(archive, temp.path(), max_bytes)?;
    }

    let top: Vec<PathBuf> = fs::read_dir(temp.path())
        .map_err(|e| Trouble::Tool(e.to_string()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    if top.is_empty() {
        return Err(Trouble::Empty);
    }
    let unwrapped = top.len() == 1 && top[0].is_dir();
    let content = if unwrapped {
        top[0].clone()
    } else {
        temp.path().to_path_buf()
    };

    check_naptop_layers(&content)?;

    let title = title.and_then(|s| s.to_str()).unwrap_or("Naptop");
    let dest = free_folder(wallpapers, title);
    // A virus scanner may still look into the new files, and Windows moves no folder in use.
    let mut moved = fs::rename(&content, &dest);
    for _ in 0..20 {
        if moved.is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
        moved = fs::rename(&content, &dest);
    }
    moved.map_err(|e| Trouble::Tool(e.to_string()))?;
    if !unwrapped {
        temp.keep();
    }
    Ok(dest)
}

fn copy_into(src: &Path, dst: &Path) -> Result<(), Trouble> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| Trouble::Tool(e.to_string()))?;
    }
    fs::copy(src, dst).map_err(|e| Trouble::Tool(e.to_string()))?;
    Ok(())
}

struct PackState {
    root: PathBuf,
    folder: PathBuf,
    staging: PathBuf,
    external: HashMap<PathBuf, String>,
    next_id: usize,
}

impl PackState {
    fn stage_file(&mut self, raw: &str) -> Result<String, Trouble> {
        if let Some(rel) = clean(raw) {
            let candidate = self.folder.join(Path::new(&rel));
            let Ok(canon) = candidate.canonicalize() else {
                return Err(Trouble::Tool(raw.to_string()));
            };
            if canon.starts_with(&self.root) && canon.is_file() {
                copy_into(&canon, &self.staging.join(Path::new(&rel)))?;
                return Ok(rel);
            }
            return Err(Trouble::Tool(raw.to_string()));
        }

        let src = if Path::new(raw).is_absolute() {
            PathBuf::from(raw)
        } else {
            self.folder.join(raw)
        };
        // A stranger's wallpaper can name any file of this PC, and the package goes to others.
        let shown = is_one_of(&src, VIDEOS) || is_one_of(&src, PICTURES);
        if !is_own(&self.folder) && (is_remote(raw) || !shown) || !src.is_file() {
            return Err(Trouble::Tool(raw.to_string()));
        }
        let canon = src.canonicalize().unwrap_or(src);
        if let Some(existing) = self.external.get(&canon) {
            return Ok(existing.clone());
        }
        let ext = canon
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| !e.is_empty());
        let rel = match ext {
            Some(e) => format!("files/{}.{e}", self.next_id),
            None => format!("files/{}", self.next_id),
        };
        self.next_id += 1;
        copy_into(&canon, &self.staging.join(Path::new(&rel)))?;
        self.external.insert(canon, rel.clone());
        Ok(rel)
    }
}

fn is_font_file(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.ends_with(".ttf") || lower.ends_with(".otf")
}

fn replace_file(from: &Path, to: &Path) -> Result<(), Trouble> {
    // SAFETY: Both paths are valid null-terminated UTF-16 HSTRINGs for the duration of the call.
    unsafe {
        MoveFileExW(
            &HSTRING::from(from.as_os_str()),
            &HSTRING::from(to.as_os_str()),
            MOVEFILE_REPLACE_EXISTING,
        )
    }
    .map_err(|e| Trouble::Tool(e.to_string()))
}

/// Packs a wallpaper made in Naptop into one .naptop file, together with every file it uses.
pub fn pack(folder: &Path, target: &Path) -> Result<(), Trouble> {
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|e| Trouble::Tool(e.to_string()))?;

    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_name = format!(".naptop-pack-{}-{seq}.tmp", std::process::id());
    let mut temp_zip = TempFile::new(parent.join(temp_name));

    let naptop_path = folder.join("naptop.json");
    if naptop_path.is_file() {
        let root = folder
            .canonicalize()
            .map_err(|e| Trouble::Tool(e.to_string()))?;
        let bytes = fs::read(&naptop_path).map_err(|e| Trouble::Tool(e.to_string()))?;
        let mut val: Value = serde_json::from_str(&plain(&bytes))
            .map_err(|_| Trouble::Tool("naptop.json".into()))?;
        let Some(obj) = val.as_object_mut() else {
            return Err(Trouble::Tool("naptop.json".into()));
        };

        let staging = TempDir::create(parent, "stage")?;
        let mut state = PackState {
            root: root.clone(),
            folder: folder.to_path_buf(),
            staging: staging.path().to_path_buf(),
            external: HashMap::new(),
            next_id: 1,
        };

        if let Some(layers) = obj.get_mut("layers").and_then(Value::as_array_mut) {
            for layer in layers {
                let Some(lobj) = layer.as_object_mut() else {
                    continue;
                };
                if let Some(raw) = lobj
                    .get("file")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .map(ToOwned::to_owned)
                {
                    let rel = state.stage_file(&raw)?;
                    lobj.insert("file".into(), Value::String(rel));
                }
                if let Some(raw) = lobj
                    .get("font")
                    .and_then(Value::as_str)
                    .filter(|s| is_font_file(s))
                    .map(ToOwned::to_owned)
                {
                    let rel = state.stage_file(&raw)?;
                    lobj.insert("font".into(), Value::String(rel));
                }
            }
        }

        if let Some(raw) = obj
            .get("script")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(ToOwned::to_owned)
        {
            let rel = state.stage_file(&raw)?;
            obj.insert("script".into(), Value::String(rel));
        }

        let preview = folder.join("preview.jpg");
        if let Ok(canon) = preview.canonicalize()
            && canon.starts_with(&root)
            && canon.is_file()
        {
            copy_into(&canon, &staging.path().join("preview.jpg"))?;
        }

        let out_json =
            serde_json::to_string_pretty(&val).map_err(|e| Trouble::Tool(e.to_string()))?;
        fs::write(staging.path().join("naptop.json"), out_json)
            .map_err(|e| Trouble::Tool(e.to_string()))?;

        zip::pack(staging.path(), temp_zip.path())?;
    } else if folder.join("LivelyInfo.json").is_file() {
        zip::pack(folder, temp_zip.path())?;
    } else {
        return Err(Trouble::Tool("naptop.json".into()));
    }

    replace_file(temp_zip.path(), target)?;
    temp_zip.keep();
    Ok(())
}

pub fn is_reserved_windows_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("");
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(
            upper.as_bytes(),
            [b'C', b'O', b'M', b'0'..=b'9'] | [b'L', b'P', b'T', b'0'..=b'9']
        )
}

/// A title as Windows allows it for the name of a file or folder.
pub fn file_title(title: &str) -> String {
    let filtered: String = title
        .chars()
        .filter(|&c| {
            !c.is_control() && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        .take(60)
        .collect();
    let trimmed = filtered.trim_matches(|c| c == '.' || c == ' ');
    if trimmed.is_empty() || is_reserved_windows_name(trimmed) {
        "Naptop".into()
    } else {
        trimmed.into()
    }
}

/// A folder under `wallpapers` that does not exist yet, named after a title.
pub fn free_folder(wallpapers: &Path, title: &str) -> PathBuf {
    let base = file_title(title);
    let first = wallpapers.join(&base);
    if !first.exists() {
        return first;
    }
    for n in 2u32.. {
        let candidate = wallpapers.join(format!("{base} {n}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    first
}

fn recycle_sta(target: &Path) -> windows_core::Result<()> {
    // SAFETY: Initializing STA COM on this thread for `IFileOperation`.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
    struct ComGuard;
    impl Drop for ComGuard {
        fn drop(&mut self) {
            // SAFETY: Balances the successful `CoInitializeEx` above on the same thread.
            unsafe { CoUninitialize() };
        }
    }
    let _com = ComGuard;

    // SAFETY: Creating the standard Shell `FileOperation` COM object on an STA thread.
    let op: IFileOperation = unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }?;
    let flags =
        FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT;
    // SAFETY: Setting standard delete flags on our `IFileOperation` instance.
    unsafe { op.SetOperationFlags(flags) }?;

    let path_str = HSTRING::from(target.as_os_str());
    // SAFETY: Creating an `IShellItem` from a valid null-terminated file system path.
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&path_str, None) }?;
    // SAFETY: Queueing deletion of `item` with no progress sink.
    unsafe { op.DeleteItem(&item, None) }?;
    // SAFETY: Executing the queued recycle operation.
    unsafe { op.PerformOperations() }?;
    // SAFETY: Querying whether the operation was aborted.
    if unsafe { op.GetAnyOperationsAborted() }?.as_bool() {
        return Err(Error::from(E_ABORT));
    }
    Ok(())
}

fn strip_verbatim(path: PathBuf) -> PathBuf {
    let Some(s) = path.to_str() else {
        return path;
    };
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

/// Moves a folder to the recycle bin.
pub fn recycle(folder: &Path) -> windows_core::Result<()> {
    let wallpapers = data()
        .ok_or_else(|| Error::from(E_INVALIDARG))?
        .join("Wallpapers");
    let root = wallpapers
        .canonicalize()
        .map_err(|_| Error::from(E_INVALIDARG))?;
    let meta = fs::symlink_metadata(folder).map_err(|_| Error::from(E_INVALIDARG))?;
    if !meta.is_dir()
        || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0
        || meta.file_type().is_symlink()
    {
        return Err(Error::from(E_INVALIDARG));
    }
    let canon = folder
        .canonicalize()
        .map_err(|_| Error::from(E_INVALIDARG))?;
    if canon.parent() != Some(root.as_path()) || !canon.is_dir() {
        return Err(Error::from(E_INVALIDARG));
    }
    // Shell parsing APIs reject `\\?\` verbatim paths.
    let shell_path = strip_verbatim(canon);

    // On a thread of its own: it handles window messages while it waits, and the settings window
    // must not get any in the middle of its work.
    thread::spawn(move || recycle_sta(&shell_path))
        .join()
        .map_err(|_| Error::from(E_ABORT))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use windows::Win32::Foundation::E_INVALIDARG;

    fn folder(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-library")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct ZipEntry<'a> {
        name: &'a str,
        data: &'a [u8],
        ext_attr: u32,
        declared_size: Option<u32>,
    }

    impl<'a> ZipEntry<'a> {
        fn file(name: &'a str, data: &'a [u8]) -> Self {
            Self {
                name,
                data,
                ext_attr: 0o100644 << 16,
                declared_size: None,
            }
        }
    }

    fn build_zip(entries: &[ZipEntry<'_>]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for e in entries {
            let offset = out.len() as u32;
            let name = e.name.as_bytes();
            let mut crc = flate2::Crc::new();
            crc.update(e.data);
            let crc = crc.sum();
            let comp = e.data.len() as u32;
            let uncomp = e.declared_size.unwrap_or(comp);

            // Local file header
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0x0800u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&comp.to_le_bytes());
            out.extend_from_slice(&uncomp.to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name);
            out.extend_from_slice(e.data);

            // Central directory header
            cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            cd.extend_from_slice(&0x0314u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0x0800u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&comp.to_le_bytes());
            cd.extend_from_slice(&uncomp.to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&e.ext_attr.to_le_bytes());
            cd.extend_from_slice(&offset.to_le_bytes());
            cd.extend_from_slice(name);
        }
        let cd_offset = out.len() as u32;
        let cd_size = cd.len() as u32;
        out.extend_from_slice(&cd);

        // End of central directory
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn vdf_finds_all_steam_libraries_and_wallpapers() {
        let vdf = r#"
"libraryfolders"
{
    "0"
    {
        "path"      "C:\\Program Files (x86)\\Steam"
        "label"     ""
    }
    "1"
    {
        "path"      "D:\\SteamLibrary"
    }
}
"#;
        assert_eq!(
            parse_library_folders(vdf),
            vec![
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from(r"D:\SteamLibrary"),
            ]
        );

        let dir = folder("steam-mock");
        let lib1 = dir.join("lib1");
        let lib2 = dir.join("lib2");
        let eng = lib2
            .join("steamapps")
            .join("common")
            .join("wallpaper_engine");
        fs::create_dir_all(eng.join("assets")).unwrap();
        let w1 = lib1.join(r"steamapps\workshop\content\431960\100");
        let w2 = lib2.join(r"steamapps\workshop\content\431960\200");
        let w3 = eng.join(r"projects\myprojects\mine");
        let w4 = eng.join(r"projects\defaultprojects\def");
        let empty = lib1.join(r"steamapps\workshop\content\431960\empty");
        for d in [&w1, &w2, &w3, &w4, &empty] {
            fs::create_dir_all(d).unwrap();
        }
        for d in [&w1, &w2, &w3, &w4] {
            fs::write(d.join("project.json"), "{}").unwrap();
        }
        let libs = vec![lib1.clone(), lib2.clone(), lib1];
        assert_eq!(engine_in(&libs), Some(eng.clone()));
        let found = engine_wallpapers_in(&libs, Some(&eng));
        assert_eq!(found.len(), 4);
    }

    #[test]
    fn free_folder_sanitizes_reserves_and_numbers() {
        let dir = folder("free-folder");
        assert_eq!(
            free_folder(&dir, r#"a<b>c:d"e/f\g|h?i*j"#)
                .file_name()
                .unwrap(),
            "abcdefghij"
        );
        assert_eq!(free_folder(&dir, "CON").file_name().unwrap(), "Naptop");
        assert_eq!(free_folder(&dir, "prn.txt").file_name().unwrap(), "Naptop");
        assert_eq!(free_folder(&dir, "COM1").file_name().unwrap(), "Naptop");
        assert_eq!(free_folder(&dir, "LPT9").file_name().unwrap(), "Naptop");
        assert_eq!(free_folder(&dir, "  ...  ").file_name().unwrap(), "Naptop");

        let long = "đ".repeat(80);
        let cut = free_folder(&dir, &long);
        assert_eq!(
            cut.file_name().unwrap().to_str().unwrap().chars().count(),
            60
        );

        let first = free_folder(&dir, "Ocean");
        assert_eq!(first.file_name().unwrap(), "Ocean");
        fs::create_dir_all(&first).unwrap();
        let second = free_folder(&dir, "Ocean");
        assert_eq!(second.file_name().unwrap(), "Ocean 2");
        fs::create_dir_all(&second).unwrap();
        let third = free_folder(&dir, "Ocean");
        assert_eq!(third.file_name().unwrap(), "Ocean 3");
    }

    #[test]
    fn unpack_rejects_bad_names_links_size_and_leaves_nothing() {
        let dir = folder("unpack-bad");
        let dst = dir.join("wallpapers");
        fs::create_dir_all(&dst).unwrap();

        for bad in ["../x", "C:/x", "/x", r"a\..\..\x", "a:stream", "a/LPT1"] {
            let zip = dir.join("bad.zip");
            fs::write(&zip, build_zip(&[ZipEntry::file(bad, b"x")])).unwrap();
            assert!(
                matches!(unpack(&zip, &dst), Err(Trouble::Unsafe(_))),
                "{bad}"
            );
            assert!(fs::read_dir(&dst).unwrap().next().is_none(), "{bad}");
        }

        // Unix symlink
        let zip = dir.join("link.zip");
        fs::write(
            &zip,
            build_zip(&[ZipEntry {
                name: "sub/link",
                data: b"target",
                ext_attr: 0o120777 << 16,
                declared_size: None,
            }]),
        )
        .unwrap();
        assert!(matches!(unpack(&zip, &dst), Err(Trouble::Unsafe(_))));
        assert!(fs::read_dir(&dst).unwrap().next().is_none());

        // Declared total over 4 GB (two 2.5 GB entries = 5 GB)
        let zip = dir.join("huge.zip");
        let two_half_gb = 2_500_000_000u32;
        fs::write(
            &zip,
            build_zip(&[
                ZipEntry {
                    name: "a.bin",
                    data: b"x",
                    ext_attr: 0,
                    declared_size: Some(two_half_gb),
                },
                ZipEntry {
                    name: "b.bin",
                    data: b"x",
                    ext_attr: 0,
                    declared_size: Some(two_half_gb),
                },
            ]),
        )
        .unwrap();
        assert_eq!(unpack(&zip, &dst), Err(Trouble::TooLarge));
        assert!(fs::read_dir(&dst).unwrap().next().is_none());

        // Zip64 writes this number when the real one does not fit.
        let zip = dir.join("zip64.zip");
        fs::write(
            &zip,
            build_zip(&[ZipEntry {
                declared_size: Some(u32::MAX),
                ..ZipEntry::file("a.bin", b"x")
            }]),
        )
        .unwrap();
        assert_eq!(unpack(&zip, &dst), Err(Trouble::TooLarge));

        // Other sizes than announced, other bytes than announced, cut short, not an archive.
        let good = build_zip(&[ZipEntry::file("a.bin", b"the bytes of a file")]);
        let lies = |size| {
            build_zip(&[ZipEntry {
                declared_size: Some(size),
                ..ZipEntry::file("a.bin", b"the bytes of a file")
            }])
        };
        let mut changed = good.clone();
        changed[40] ^= 1;
        let mut torn = good.clone();
        torn.drain(20..40);
        let some = [lies(18), lies(20), changed, torn, b"PK".to_vec(), vec![]];
        for (i, bytes) in some.iter().enumerate() {
            let zip = dir.join("damaged.zip");
            fs::write(&zip, bytes).unwrap();
            assert!(matches!(unpack(&zip, &dst), Err(Trouble::Tool(_))), "{i}");
            assert!(fs::read_dir(&dst).unwrap().next().is_none(), "{i}");
        }
        for len in 0..good.len() {
            let zip = dir.join("cut.zip");
            fs::write(&zip, &good[..len]).unwrap();
            assert!(unpack(&zip, &dst).is_err(), "{len}");
        }

        // Empty zip
        let zip = dir.join("empty.zip");
        fs::write(&zip, build_zip(&[])).unwrap();
        assert_eq!(unpack(&zip, &dst), Err(Trouble::Empty));

        // Too many entries (> 20000)
        let zip = dir.join("many.zip");
        let names: Vec<String> = (0..20_001).map(|i| format!("f{i}")).collect();
        let entries: Vec<ZipEntry<'_>> = names.iter().map(|n| ZipEntry::file(n, b"")).collect();
        fs::write(&zip, build_zip(&entries)).unwrap();
        assert_eq!(unpack(&zip, &dst), Err(Trouble::TooLarge));

        // naptop.json with unsafe layer file
        let zip = dir.join("evil.naptop");
        fs::write(
            &zip,
            build_zip(&[ZipEntry::file(
                "naptop.json",
                br#"{"title":"Evil","layers":[{"type":"video","file":"..\\secret.mp4"}]}"#,
            )]),
        )
        .unwrap();
        assert!(matches!(unpack(&zip, &dst), Err(Trouble::Unsafe(_))));
        assert!(fs::read_dir(&dst).unwrap().next().is_none());

        // Post-extraction size limit exceeded
        let zip = dir.join("small_limit.zip");
        fs::write(&zip, build_zip(&[ZipEntry::file("a.bin", &[42u8; 512])])).unwrap();
        assert_eq!(unpack_with_limit(&zip, &dst, 100), Err(Trouble::TooLarge));
        assert!(fs::read_dir(&dst).unwrap().next().is_none());
    }

    #[test]
    fn unpack_unwraps_single_folder_and_accepts_windows_slashes() {
        let dir = folder("unpack-unwrap");
        let dst = dir.join("wallpapers");
        fs::create_dir_all(&dst).unwrap();
        let zip = dir.join("My Lively.zip");
        fs::write(
            &zip,
            build_zip(&[
                ZipEntry {
                    name: "root\\",
                    data: b"",
                    ext_attr: 0o040755 << 16,
                    declared_size: None,
                },
                ZipEntry::file(
                    "root\\LivelyInfo.json",
                    br#"{"Title":"Hi","FileName":"index.html","Type":1}"#,
                ),
                ZipEntry::file("root\\index.html", b"<html>ok</html>"),
            ]),
        )
        .unwrap();
        let out = unpack(&zip, &dst).unwrap();
        assert_eq!(out.file_name().unwrap(), "My Lively");
        assert!(out.join("LivelyInfo.json").is_file());
        assert_eq!(
            fs::read(out.join("index.html")).unwrap(),
            b"<html>ok</html>"
        );
    }

    #[test]
    fn unpack_handles_vietnamese_entry_names_and_special_paths() {
        let dir = folder("unpack-vi");
        let dst = dir.join("Nền #1 100% đẹp");
        fs::create_dir_all(&dst).unwrap();
        let zip = dir.join("Biển đẹp.zip");
        fs::write(
            &zip,
            build_zip(&[
                ZipEntry::file("ảnh nền.png", b"vi-image-bytes"),
                ZipEntry::file("naptop.json", r#"{"title":"Biển","layers":[]}"#.as_bytes()),
            ]),
        )
        .unwrap();
        let out = unpack(&zip, &dst).unwrap();
        assert_eq!(out.file_name().unwrap(), "Biển đẹp");
        assert_eq!(
            fs::read(out.join("ảnh nền.png")).unwrap(),
            b"vi-image-bytes"
        );

        // Into the same folder a second time.
        let ascii_zip = dir.join("Nền #2 100%.zip");
        fs::write(
            &ascii_zip,
            build_zip(&[ZipEntry::file("index.html", b"ok")]),
        )
        .unwrap();
        let out2 = unpack(&ascii_zip, &dst).unwrap();
        assert_eq!(fs::read(out2.join("index.html")).unwrap(), b"ok");
    }

    #[test]
    fn pack_and_unpack_round_trip_vietnamese_and_external_files() {
        let dir = folder("pack-round-trip");
        let src = dir.join("src");
        let ext = dir.join("external");
        let dst = dir.join("wallpapers");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&ext).unwrap();
        fs::create_dir_all(&dst).unwrap();

        let ext_vid = ext.join("Biển ngoài.mp4");
        fs::write(&ext_vid, b"external-video-bytes").unwrap();
        fs::write(src.join("ảnh nền.png"), b"local-image-bytes").unwrap();
        fs::write(src.join("chu.ttf"), b"font-bytes").unwrap();
        fs::write(src.join("script.js"), b"function update(){}").unwrap();
        fs::write(src.join("preview.jpg"), b"preview-bytes").unwrap();
        fs::write(src.join("unused.txt"), b"should-not-be-packed").unwrap();

        let original_json = serde_json::json!({
            "naptop": 1,
            "title": "Đồng hồ trên biển",
            "layers": [
                { "name": "vid", "type": "video", "file": ext_vid.to_string_lossy() },
                { "name": "pic", "type": "image", "file": "ảnh nền.png" },
                { "name": "clk", "type": "clock", "font": "chu.ttf" },
                { "name": "sys", "type": "clock", "font": "Segoe UI Light" },
                { "name": "new", "type": "picture", "file": "" }
            ],
            "script": "script.js"
        })
        .to_string();
        fs::write(src.join("naptop.json"), &original_json).unwrap();

        let archive = dir.join("Biển đẹp.naptop");
        pack(&src, &archive).unwrap();
        // Original folder untouched
        assert_eq!(
            fs::read_to_string(src.join("naptop.json")).unwrap(),
            original_json
        );

        let unpacked = unpack(&archive, &dst).unwrap();
        assert_eq!(unpacked.file_name().unwrap(), "Biển đẹp");
        assert_eq!(
            fs::read(unpacked.join("ảnh nền.png")).unwrap(),
            b"local-image-bytes"
        );
        assert_eq!(fs::read(unpacked.join("chu.ttf")).unwrap(), b"font-bytes");
        assert_eq!(
            fs::read(unpacked.join("script.js")).unwrap(),
            b"function update(){}"
        );
        assert_eq!(
            fs::read(unpacked.join("preview.jpg")).unwrap(),
            b"preview-bytes"
        );
        assert!(!unpacked.join("unused.txt").exists());
        assert_eq!(
            fs::read(unpacked.join("files").join("1.mp4")).unwrap(),
            b"external-video-bytes"
        );
        let packed_json: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(unpacked.join("naptop.json")).unwrap())
                .unwrap();
        assert_eq!(packed_json["layers"][0]["file"], "files/1.mp4");
        assert_eq!(packed_json["layers"][3]["font"], "Segoe UI Light");

        // Missing referenced file -> Trouble::Tool
        let broken = dir.join("broken");
        fs::create_dir_all(&broken).unwrap();
        fs::write(
            broken.join("naptop.json"),
            r#"{"title":"Missing","layers":[{"type":"video","file":"gone.mp4"}]}"#,
        )
        .unwrap();
        let bad_out = dir.join("bad.naptop");
        assert!(
            matches!(pack(&broken, &bad_out), Err(Trouble::Tool(msg)) if msg.contains("gone.mp4"))
        );
        assert!(!bad_out.exists());

        // A stranger's wallpaper that wants a private file, or one on another computer
        let secret = ext.join("secret.txt");
        fs::write(&secret, b"secret").unwrap();
        for file in [secret.to_str().unwrap(), "\\\\naptop.invalid\\a\\b.mp4"] {
            let json = serde_json::json!({ "layers": [{ "type": "picture", "file": file }] });
            fs::write(broken.join("naptop.json"), json.to_string()).unwrap();
            assert_eq!(pack(&broken, &bad_out), Err(Trouble::Tool(file.into())));
        }

        // Lively folder packed whole
        let lively = dir.join("lively");
        fs::create_dir_all(&lively).unwrap();
        fs::write(
            lively.join("LivelyInfo.json"),
            r#"{"Title":"L","FileName":"index.html","Type":1}"#,
        )
        .unwrap();
        let big_html = format!("<html>{}</html>", "hello lively wallpaper! ".repeat(500));
        fs::write(lively.join("index.html"), &big_html).unwrap();
        let lively_zip = dir.join("LivelyPack.zip");
        pack(&lively, &lively_zip).unwrap();
        let lively_out = unpack(&lively_zip, &dst).unwrap();
        assert_eq!(
            fs::read_to_string(lively_out.join("index.html")).unwrap(),
            big_html
        );

        // An archive of another program, whose files are compressed.
        let made = dir.join("Made by Windows.zip");
        let status = std::process::Command::new(r"C:\Windows\System32\tar.exe")
            .args(["--format=zip", "-cf"])
            .args([&made, Path::new("-C"), &lively, Path::new(".")])
            .status();
        assert!(status.unwrap().success());
        assert!(fs::metadata(&made).unwrap().len() < big_html.len() as u64 / 4);
        let out = unpack(&made, &dst).unwrap();
        assert_eq!(
            fs::read_to_string(out.join("index.html")).unwrap(),
            big_html
        );
    }

    #[test]
    fn recycle_refuses_anything_outside_data_wallpapers() {
        let dir = folder("recycle-guard");
        let err = recycle(&dir).unwrap_err();
        assert_eq!(err.code(), E_INVALIDARG);
        if let Some(d) = data() {
            assert_eq!(recycle(&d).unwrap_err().code(), E_INVALIDARG);
            assert_eq!(
                recycle(&d.join("Wallpapers")).unwrap_err().code(),
                E_INVALIDARG
            );
            assert_eq!(
                recycle(&d.join("Wallpapers").join("a").join("b"))
                    .unwrap_err()
                    .code(),
                E_INVALIDARG
            );
        }
    }

    #[test]
    #[ignore]
    fn real_pc_engine_and_wallpapers_count() {
        let has = engine().is_some();
        let count = engine_wallpapers().len();
        println!("engine_found={has} wallpapers={count}");
    }
}
