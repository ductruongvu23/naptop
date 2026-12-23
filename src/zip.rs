//! Reads and writes .zip files. Every name and every number in them may come from a stranger.

use crate::library::{Trouble, is_reserved_windows_name};
use crate::scene::files::clean;
use flate2::CrcReader;
use flate2::read::DeflateDecoder;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const MAX_ENTRIES: u16 = 20_000;
const MAX_LIST: u32 = 64 << 20;
/// The end of the list, and the longest comment behind it.
const END: usize = 22;
const MAX_END: u64 = END as u64 + u16::MAX as u64;
const LINK: u32 = 0xA000;

struct Entry {
    /// Empty for the folder that holds all others.
    name: String,
    folder: bool,
    method: u16,
    crc: u32,
    packed: u32,
    size: u32,
    at: u32,
}

fn failed(e: io::Error) -> Trouble {
    Trouble::Tool(e.to_string())
}

fn broken() -> Trouble {
    Trouble::Tool("not a .zip file, or it is damaged".into())
}

fn short(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn long(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// What the archive holds. Together it is not larger than `limit`.
fn list(file: &mut File, limit: u64) -> Result<Vec<Entry>, Trouble> {
    let len = file.metadata().map_err(failed)?.len();
    let start = len.saturating_sub(MAX_END);
    file.seek(SeekFrom::Start(start)).map_err(failed)?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail).map_err(failed)?;
    let end = tail
        .windows(END)
        .rposition(|b| b.starts_with(b"PK\x05\x06"))
        .ok_or_else(broken)?;
    let end = &tail[end..end + END];
    let (count, size, at) = (short(end, 10), long(end, 12), long(end, 16));
    match count {
        0 => return Err(Trouble::Empty),
        // Zip64 writes these when the archive needs larger numbers.
        _ if count > MAX_ENTRIES || at == u32::MAX => return Err(Trouble::TooLarge),
        _ if size > MAX_LIST => return Err(broken()),
        _ => {}
    }
    file.seek(SeekFrom::Start(at.into())).map_err(failed)?;
    let mut all = vec![0; size as usize];
    file.read_exact(&mut all).map_err(failed)?;

    let mut rest = &all[..];
    let mut total = 0;
    let mut entries = Vec::new();
    for _ in 0..count {
        let (b, more) = rest.split_at_checked(46).ok_or_else(broken)?;
        if !b.starts_with(b"PK\x01\x02") {
            return Err(broken());
        }
        let (name, more) = more
            .split_at_checked(short(b, 28).into())
            .ok_or_else(broken)?;
        let extra = usize::from(short(b, 30)) + usize::from(short(b, 32));
        rest = more.get(extra..).ok_or_else(broken)?;
        let (packed, size, at) = (long(b, 20), long(b, 24), long(b, 42));
        if [packed, size, at].contains(&u32::MAX) {
            return Err(Trouble::TooLarge);
        }
        total += u64::from(size);
        if total > limit {
            return Err(Trouble::TooLarge);
        }
        let written = String::from_utf8_lossy(name).replace('\\', "/");
        if long(b, 38) >> 16 & 0xF000 == LINK {
            return Err(Trouble::Unsafe(written));
        }
        let name = written.strip_prefix("./").unwrap_or(&written);
        let name = match name.strip_suffix('/').unwrap_or(name) {
            "" | "." => String::new(),
            name => clean(name)
                .filter(|n| !n.split('/').any(is_reserved_windows_name))
                .ok_or(Trouble::Unsafe(written.clone()))?,
        };
        entries.push(Entry {
            folder: name.is_empty() || written.ends_with('/'),
            name,
            method: short(b, 10),
            crc: long(b, 16),
            packed,
            size,
            at,
        });
    }
    Ok(entries)
}

/// Unpacks an archive of not more than `limit` bytes into an empty folder.
pub fn unpack(archive: &Path, to: &Path, limit: u64) -> Result<(), Trouble> {
    let mut file = File::open(archive).map_err(failed)?;
    for e in list(&mut file, limit)? {
        let target = to.join(&e.name);
        if e.folder {
            fs::create_dir_all(&target).map_err(failed)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(failed)?;
        }
        file.seek(SeekFrom::Start(e.at.into())).map_err(failed)?;
        let mut head = [0; 30];
        file.read_exact(&mut head).map_err(failed)?;
        if !head.starts_with(b"PK\x03\x04") {
            return Err(broken());
        }
        let skip = i64::from(short(&head, 26)) + i64::from(short(&head, 28));
        file.seek(SeekFrom::Current(skip)).map_err(failed)?;
        let packed = (&mut file).take(e.packed.into());
        let from: Box<dyn Read + '_> = match e.method {
            0 => Box::new(packed),
            8 => Box::new(DeflateDecoder::new(packed)),
            m => {
                return Err(Trouble::Tool(format!(
                    "packed in a way Naptop cannot read ({m})"
                )));
            }
        };
        // One byte more than announced is enough to see that the number is wrong.
        let mut from = CrcReader::new(from.take(u64::from(e.size) + 1));
        let mut out = File::create(&target).map_err(failed)?;
        let size = io::copy(&mut from, &mut out).map_err(failed)?;
        if size != u64::from(e.size) || from.crc().sum() != e.crc {
            return Err(broken());
        }
    }
    Ok(())
}

fn files_in(folder: &Path, name: &str, to: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = format!("{name}{}", entry.file_name().to_string_lossy());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            files_in(&entry.path(), &format!("{name}/"), to)?;
        } else if kind.is_file() {
            to.push((name, entry.path()));
        }
    }
    Ok(())
}

/// What the head of a file and its line in the list have in common: version 2.0, names in UTF-8,
/// not packed, the first day that the format knows, then the numbers.
fn numbers(name: &str, crc: u32, size: u32) -> Result<Vec<u8>, Trouble> {
    let len = u16::try_from(name.len()).map_err(|_| Trouble::Tool(name.into()))?;
    let mut b = vec![20, 0, 0, 8, 0, 0, 0, 0, 0x21, 0];
    for n in [crc, size, size, len.into()] {
        b.extend(n.to_le_bytes());
    }
    Ok(b)
}

/// Packs all files of a folder. They stay as they are: pictures and videos are packed already.
pub fn pack(folder: &Path, archive: &Path) -> Result<(), Trouble> {
    let mut files = Vec::new();
    files_in(folder, "", &mut files).map_err(failed)?;
    files.sort();
    let count = u16::try_from(files.len()).map_err(|_| Trouble::TooLarge)?;
    let mut out = File::create(archive).map_err(failed)?;
    let mut list = Vec::new();
    let mut at = 0;
    for (name, path) in &files {
        let head = |crc, size| -> Result<Vec<u8>, Trouble> {
            let numbers = numbers(name, crc, size)?;
            Ok([b"PK\x03\x04", &numbers[..], name.as_bytes()].concat())
        };
        // Its numbers are known when the file has been copied.
        out.write_all(&head(0, 0)?).map_err(failed)?;
        let mut from = CrcReader::new(File::open(path).map_err(failed)?);
        let size = io::copy(&mut from, &mut out).map_err(failed)?;
        let size = u32::try_from(size).map_err(|_| Trouble::TooLarge)?;
        let crc = from.crc().sum();
        out.seek(SeekFrom::Start(at)).map_err(failed)?;
        out.write_all(&head(crc, size)?).map_err(failed)?;
        let start = u32::try_from(at).map_err(|_| Trouble::TooLarge)?;
        at = out.seek(SeekFrom::End(0)).map_err(failed)?;
        list.extend(b"PK\x01\x02\x14\0");
        list.extend(numbers(name, crc, size)?);
        list.extend([0; 10]);
        list.extend(start.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let at = u32::try_from(at).map_err(|_| Trouble::TooLarge)?;
    let size = list.len() as u32;
    list.extend(b"PK\x05\x06\0\0\0\0");
    list.extend([count, count].map(u16::to_le_bytes).concat());
    list.extend([size, at].map(u32::to_le_bytes).concat());
    list.extend([0; 2]);
    out.write_all(&list).map_err(failed)
}
