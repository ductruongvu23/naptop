//! The files a wallpaper names: packed into one package, or loose in a few folders.

use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Opens a loose file by its name inside the wallpaper. The locked process cannot open files itself,
/// so there this asks the parent.
pub type Ask = Box<dyn Fn(&str) -> Option<File>>;

/// More than any single picture, model or script needs. Videos are not read whole.
const MAX_READ: u64 = 512 << 20;
const MAX_NAME: u32 = 4096;

pub struct Files {
    ask: Ask,
    package: Option<Package>,
    built_in: HashMap<&'static str, &'static [u8]>,
}

struct Package {
    file: RefCell<File>,
    parts: HashMap<String, (u64, u64)>,
}

/// The name with `/` as the only separator, or None when it could leave the wallpaper's folder.
pub fn clean(name: &str) -> Option<String> {
    let name = name.replace('\\', "/");
    let ok = |part: &str| !matches!(part, "" | "." | "..") && !part.contains([':', '\0']);
    name.split('/').all(ok).then_some(name)
}

/// Opens files in the first of these folders that has them. A link inside a folder must not lead out
/// of it: the wallpaper may come from a stranger.
pub fn from_folders(folders: Vec<PathBuf>) -> Ask {
    let folders: Vec<PathBuf> = folders
        .iter()
        .filter_map(|f| f.canonicalize().ok())
        .collect();
    Box::new(move |name| {
        let name = clean(name)?;
        folders.iter().find_map(|folder| {
            let path = folder.join(Path::new(&name)).canonicalize().ok()?;
            (path.starts_with(folder) && path.is_file())
                .then(|| File::open(path).ok())
                .flatten()
        })
    })
}

fn number(f: &mut impl Read) -> io::Result<u32> {
    let mut b = [0; 4];
    f.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn name(f: &mut impl Read) -> io::Result<String> {
    let len = number(f)?;
    if len > MAX_NAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut b = vec![0; len as usize];
    f.read_exact(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

impl Package {
    fn open(file: File) -> io::Result<Package> {
        let len = file.metadata()?.len();
        let mut f = io::BufReader::new(file);
        if !name(&mut f)?.starts_with("PKGV") {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut list = Vec::new();
        for _ in 0..number(&mut f)? {
            list.push((name(&mut f)?, number(&mut f)?, number(&mut f)?));
        }
        let base = f.stream_position()?;
        let parts = list
            .into_iter()
            .map(|(n, at, size)| (n.to_lowercase(), (base + u64::from(at), u64::from(size))))
            .filter(|(_, (at, size))| at + size <= len)
            .collect();
        Ok(Package {
            file: RefCell::new(f.into_inner()),
            parts,
        })
    }
}

impl Files {
    pub fn new(ask: Ask) -> Files {
        Files {
            ask,
            package: None,
            built_in: HashMap::new(),
        }
    }

    /// Adds a file that comes with Naptop. It wins over one of the wallpaper with the same name.
    pub fn build_in(&mut self, name: &'static str, content: &'static [u8]) {
        self.built_in.insert(name, content);
    }

    /// Looks into this package first from now on. False when there is none, as with a wallpaper that
    /// its author is still working on.
    pub fn mount(&mut self, package: &str) -> io::Result<bool> {
        let Some(file) = (self.ask)(package) else {
            return Ok(false);
        };
        self.package = Some(Package::open(file)?);
        Ok(true)
    }

    /// Where a file lies: the file on the disk, the start in it and the size.
    pub fn part(&self, name: &str) -> Option<(File, u64, u64)> {
        let name = clean(name)?;
        if let Some(p) = &self.package
            && let Some(&(at, size)) = p.parts.get(&name.to_lowercase())
        {
            return Some((p.file.borrow().try_clone().ok()?, at, size));
        }
        let file = (self.ask)(&name)?;
        let size = file.metadata().ok()?.len();
        Some((file, 0, size))
    }

    pub fn has(&self, name: &str) -> bool {
        self.built_in.contains_key(name) || self.part(name).is_some()
    }

    /// The first `most` bytes of a file and its whole size.
    pub fn head(&self, name: &str, most: u64) -> Option<(Vec<u8>, u64)> {
        if let Some(b) = self.built_in.get(name) {
            return Some((b[..b.len().min(most as usize)].to_vec(), b.len() as u64));
        }
        let (mut file, at, size) = self.part(name)?;
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut b = Vec::new();
        file.take(size.min(most)).read_to_end(&mut b).ok()?;
        Some((b, size))
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let (b, size) = self.head(name, MAX_READ)?;
        (b.len() as u64 == size).then_some(b)
    }

    pub fn text(&self, name: &str) -> Option<String> {
        self.read(name).map(|b| plain(&b))
    }

    pub fn json(&self, name: &str) -> Option<Value> {
        serde_json::from_str(&self.text(name)?).ok()
    }
}

/// Text without the marks some editors leave: the one in front, and `\r` at the end of lines.
pub fn plain(bytes: &[u8]) -> String {
    let b = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    String::from_utf8_lossy(b).replace('\r', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-files")
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn package(files: &[(&str, &[u8])]) -> Vec<u8> {
        let text = |s: &str| [&(s.len() as u32).to_le_bytes()[..], s.as_bytes()].concat();
        let mut head = text("PKGV0019");
        head.extend((files.len() as u32).to_le_bytes());
        let mut body = Vec::new();
        for (n, content) in files {
            head.extend(text(n));
            head.extend((body.len() as u32).to_le_bytes());
            head.extend((content.len() as u32).to_le_bytes());
            body.extend(*content);
        }
        [head, body].concat()
    }

    #[test]
    fn a_package_comes_before_loose_files() {
        let dir = folder("package");
        let one = "\u{feff}{\"a\":1}\r\n";
        let pkg = package(&[
            ("scene.json", one.as_bytes()),
            ("materials/Hình.tex", b"xyz"),
        ]);
        std::fs::write(dir.join("scene.pkg"), pkg).unwrap();
        std::fs::write(dir.join("scene.json"), "{}").unwrap();
        std::fs::write(dir.join("loose.txt"), "loose").unwrap();
        let mut f = Files::new(from_folders(vec![dir]));
        assert!(!f.mount("none.pkg").unwrap());
        assert_eq!(f.text("scene.json").as_deref(), Some("{}"));
        assert!(f.mount("scene.pkg").unwrap());
        assert_eq!(f.json("scene.json").unwrap()["a"], 1);
        assert_eq!(f.read("Materials\\Hình.tex").as_deref(), Some(&b"xyz"[..]));
        assert_eq!(f.head("materials/Hình.tex", 2), Some((b"xy".to_vec(), 3)));
        assert_eq!(f.text("loose.txt").as_deref(), Some("loose"));
        assert!(f.has("loose.txt") && !f.has("nothing.txt"));
        f.build_in("loose.txt", b"ours");
        assert_eq!(f.text("loose.txt").as_deref(), Some("ours"));
    }

    #[test]
    fn a_package_cut_short_never_breaks_the_app() {
        let dir = folder("cut-package");
        let pkg = package(&[("a.json", &[7; 90]), ("b/c.tex", &[8; 40])]);
        for end in (0..pkg.len()).step_by(7) {
            std::fs::write(dir.join("scene.pkg"), &pkg[..end]).unwrap();
            let mut f = Files::new(from_folders(vec![dir.clone()]));
            let _ = f.mount("scene.pkg");
            assert!(f.read("b/c.tex").is_none(), "{end}");
        }
        // A count and lengths that no file of this size can hold.
        let mut wild = package(&[("a.json", b"{}")]);
        wild[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        std::fs::write(dir.join("scene.pkg"), &wild).unwrap();
        let mut f = Files::new(from_folders(vec![dir]));
        assert!(f.mount("scene.pkg").is_err());
    }

    #[test]
    fn names_cannot_leave_the_folder() {
        for bad in [
            "../a", "a/../b", "/a", "\\a", "C:/a", "a/C:b", "a//b", "", ".", "a:stream",
        ] {
            assert_eq!(clean(bad), None, "{bad}");
        }
        assert_eq!(clean("a\\b.c").as_deref(), Some("a/b.c"));
    }

    #[test]
    fn a_link_does_not_lead_out() {
        let dir = folder("links");
        let (inside, outside) = (dir.join("in"), dir.join("out"));
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "s").unwrap();
        // A junction needs no special right, unlike a symbolic link.
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([inside.join("way"), outside.clone()])
            .output()
            .unwrap();
        assert!(made.status.success());
        assert!(inside.join("way").join("secret.txt").is_file());
        let ask = from_folders(vec![inside.clone()]);
        assert!(ask("way/secret.txt").is_none());
        std::fs::remove_dir(inside.join("way")).unwrap();
    }
}
