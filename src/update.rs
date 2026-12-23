//! Asks GitHub for a newer Naptop, downloads it, checks it and starts its installer.
#![allow(unsafe_code)]

use serde_json::Value;
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{self, Write};
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;
use windows::Win32::Networking::WinHttp::{
    HTTP_STATUS_NOT_FOUND, HTTP_STATUS_OK, INTERNET_DEFAULT_HTTPS_PORT,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};
use windows::Win32::Security::Cryptography::{
    BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash,
    BCryptFinishHash, BCryptHashData,
};
use windows_core::{HSTRING, PCWSTR, w};

const API_HOST: &str = "api.github.com";
const API_PATH: &str = "/repos/ductruongvu23/naptop/releases/latest";
const DOWNLOAD_HOST: &str = "github.com";
const PAGE_PREFIX: &str = "https://github.com/ductruongvu23/naptop/";
const DOWNLOAD_PREFIX: &str = "https://github.com/ductruongvu23/naptop/releases/download/";
const INSTALLER_PREFIX: &str = "Naptop-Setup-";
const API_HEADER: &str = "Accept: application/vnd.github+json\r\n";
const TIMEOUT_MS: i32 = 15_000;
const MAX_API_BYTES: usize = 4 * 1024 * 1024;
const MAX_INSTALLER_BYTES: u64 = 200 * 1024 * 1024;
const CHUNK_BYTES: usize = 64 * 1024;

pub type Version = [u32; 3];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// The page that says what is new.
    pub page: String,
    pub url: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Offline,
    NoRelease,
    /// What arrived is not what GitHub announced.
    Changed,
    Cancelled,
    File(i32),
}

struct Target<'a> {
    #[cfg(test)]
    https: bool,
    host: &'a str,
    port: u16,
    path: &'a str,
}

impl<'a> Target<'a> {
    fn https(host: &'a str, path: &'a str) -> Target<'a> {
        Target {
            #[cfg(test)]
            https: true,
            host,
            port: INTERNET_DEFAULT_HTTPS_PORT,
            path,
        }
    }
}

struct WinHttpHandle(*mut c_void);

impl WinHttpHandle {
    fn new(raw: *mut c_void) -> Result<WinHttpHandle, Trouble> {
        if raw.is_null() {
            Err(Trouble::Offline)
        } else {
            Ok(WinHttpHandle(raw))
        }
    }
}

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        // SAFETY: `self.0` is an owned non-null WinHTTP handle.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

struct Response {
    // Dropped in declaration order so child handles close before their parents.
    request: WinHttpHandle,
    _connect: WinHttpHandle,
    _session: WinHttpHandle,
    status: u32,
}

impl Response {
    fn open(target: &Target<'_>, header: Option<&str>) -> Result<Response, Trouble> {
        let agent = HSTRING::from(format!("Naptop/{}", version_text(current())));
        // SAFETY: `agent` is a live null-terminated wide string; null proxy strings follow Windows' proxy settings.
        let session = WinHttpHandle::new(unsafe {
            WinHttpOpen(
                &agent,
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        })?;
        // SAFETY: `session.0` is a valid WinHTTP session handle.
        unsafe { WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS) }
            .map_err(|_| Trouble::Offline)?;

        let host = HSTRING::from(target.host);
        // SAFETY: `session.0` is valid and `host` lives across the call.
        let connect =
            WinHttpHandle::new(unsafe { WinHttpConnect(session.0, &host, target.port, 0) })?;

        let path = HSTRING::from(target.path);
        #[cfg(test)]
        let flags = if target.https {
            WINHTTP_FLAG_SECURE
        } else {
            windows::Win32::Networking::WinHttp::WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        #[cfg(not(test))]
        let flags = WINHTTP_FLAG_SECURE;

        // SAFETY: `connect.0` is valid; verb and path live across the call; null referrer and accept types use defaults.
        let request = WinHttpHandle::new(unsafe {
            WinHttpOpenRequest(
                connect.0,
                w!("GET"),
                &path,
                PCWSTR::null(),
                PCWSTR::null(),
                ptr::null(),
                flags,
            )
        })?;

        let header_wide: Option<Vec<u16>> = header.map(|h| h.encode_utf16().collect());
        // SAFETY: `request.0` is valid and `header_wide`, if present, lives across the call.
        unsafe { WinHttpSendRequest(request.0, header_wide.as_deref(), None, 0, 0, 0) }
            .map_err(|_| Trouble::Offline)?;
        // SAFETY: `request.0` is a valid sent WinHTTP request handle.
        unsafe { WinHttpReceiveResponse(request.0, ptr::null_mut()) }
            .map_err(|_| Trouble::Offline)?;

        let mut status = 0u32;
        let mut len = size_of::<u32>() as u32;
        // SAFETY: `request.0` has received its headers and `status` holds a 4-byte `DWORD` for `WINHTTP_QUERY_FLAG_NUMBER`.
        unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut status as *mut u32).cast()),
                &mut len,
                ptr::null_mut(),
            )
        }
        .map_err(|_| Trouble::Offline)?;

        Ok(Response {
            request,
            _connect: connect,
            _session: session,
            status,
        })
    }

    fn read(&self, buf: &mut [u8]) -> Result<usize, Trouble> {
        let mut got = 0u32;
        let want = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        // SAFETY: `self.request.0` has received its response and `buf` is writable for `want` bytes.
        unsafe { WinHttpReadData(self.request.0, buf.as_mut_ptr().cast(), want, &mut got) }
            .map_err(|_| Trouble::Offline)?;
        Ok(got as usize)
    }
}

struct Sha256(BCRYPT_HASH_HANDLE);

impl Sha256 {
    fn new() -> Result<Sha256, Trouble> {
        let mut handle = BCRYPT_HASH_HANDLE::default();
        // SAFETY: `BCRYPT_SHA256_ALG_HANDLE` is a Windows 10+ pseudo-handle; `None` lets BCrypt manage the hash object buffer.
        unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut handle, None, None, 0) }
            .ok()
            .map_err(|e| Trouble::File(e.code().0))?;
        Ok(Sha256(handle))
    }

    fn update(&mut self, data: &[u8]) -> Result<(), Trouble> {
        // SAFETY: `self.0` is a valid BCrypt hash handle and `data` is readable for its length.
        unsafe { BCryptHashData(self.0, data, 0) }
            .ok()
            .map_err(|e| Trouble::File(e.code().0))
    }

    fn finish(self) -> Result<[u8; 32], Trouble> {
        let mut out = [0u8; 32];
        // SAFETY: `self.0` is a valid SHA-256 hash handle and `out` is 32 bytes.
        unsafe { BCryptFinishHash(self.0, &mut out, 0) }
            .ok()
            .map_err(|e| Trouble::File(e.code().0))?;
        Ok(out)
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        // SAFETY: `self.0` is an owned BCrypt hash handle created by `BCryptCreateHash`.
        let _ = unsafe { BCryptDestroyHash(self.0) };
    }
}

struct PartFile {
    path: PathBuf,
    file: Option<File>,
    keep: bool,
}

impl PartFile {
    fn create(path: PathBuf) -> Result<PartFile, Trouble> {
        let file = File::create(&path).map_err(file_trouble)?;
        Ok(PartFile {
            path,
            file: Some(file),
            keep: false,
        })
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), Trouble> {
        let Some(file) = self.file.as_mut() else {
            return Err(Trouble::File(0));
        };
        file.write_all(bytes).map_err(file_trouble)
    }

    fn finish(mut self, target: &Path) -> Result<(), Trouble> {
        if let Some(mut file) = self.file.take() {
            file.flush().map_err(file_trouble)?;
        }
        fs::rename(&self.path, target).map_err(file_trouble)?;
        self.keep = true;
        Ok(())
    }
}

impl Drop for PartFile {
    fn drop(&mut self) {
        self.file.take();
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn file_trouble(err: io::Error) -> Trouble {
    Trouble::File(windows_core::Error::from(err).code().0)
}

fn version_text(v: Version) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}

fn installer_name(v: Version) -> String {
    format!("{INSTALLER_PREFIX}{}.exe", version_text(v))
}

fn safe_url(url: &str, prefix: &str) -> bool {
    url.starts_with(prefix)
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
        && !url.contains("..")
        && !url.contains('\\')
        && !url.contains('#')
        && !url.to_ascii_lowercase().contains("%2e")
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn sha256_digest(text: &str) -> Option<[u8; 32]> {
    let hex = text.strip_prefix("sha256:")?;
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (slot, &[hi, lo]) in out.iter_mut().zip(hex.as_bytes().as_chunks::<2>().0) {
        *slot = (hex_nibble(hi)? << 4) | hex_nibble(lo)?;
    }
    Some(out)
}

fn parse_release(json: &str, newer_than: Option<Version>) -> Result<Option<Release>, Trouble> {
    let v: Value = serde_json::from_str(json).map_err(|_| Trouble::NoRelease)?;
    if !v.is_object() {
        return Err(Trouble::NoRelease);
    }
    if v.get("draft").is_some_and(|x| x.as_bool() != Some(false))
        || v.get("prerelease")
            .is_some_and(|x| x.as_bool() != Some(false))
    {
        return Err(Trouble::NoRelease);
    }
    let ver = v["tag_name"]
        .as_str()
        .and_then(version)
        .ok_or(Trouble::NoRelease)?;
    if let Some(now) = newer_than
        && ver <= now
    {
        return Ok(None);
    }
    let page = v["html_url"]
        .as_str()
        .filter(|s| safe_url(s, PAGE_PREFIX))
        .ok_or(Trouble::NoRelease)?
        .to_string();
    let expected = installer_name(ver);
    let assets = v["assets"].as_array().ok_or(Trouble::NoRelease)?;
    let asset = assets
        .iter()
        .find(|a| a["name"].as_str() == Some(expected.as_str()))
        .ok_or(Trouble::NoRelease)?;
    let url = asset["browser_download_url"]
        .as_str()
        .filter(|s| safe_url(s, DOWNLOAD_PREFIX))
        .ok_or(Trouble::NoRelease)?
        .to_string();
    let size = asset["size"]
        .as_u64()
        .filter(|&n| (1..=MAX_INSTALLER_BYTES).contains(&n))
        .ok_or(Trouble::NoRelease)?;
    let sha256 = asset["digest"]
        .as_str()
        .and_then(sha256_digest)
        .ok_or(Trouble::NoRelease)?;
    Ok(Some(Release {
        version: ver,
        page,
        url,
        size,
        sha256,
    }))
}

fn clean_old_downloads(folder: &Path) -> Result<(), Trouble> {
    for entry in fs::read_dir(folder).map_err(file_trouble)? {
        let entry = entry.map_err(file_trouble)?;
        let is_setup = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(INSTALLER_PREFIX));
        if is_setup && entry.file_type().is_ok_and(|t| t.is_file()) {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// `v0.2.0` or `0.2.0`, nothing else.
pub fn version(text: &str) -> Option<Version> {
    let rest = text.strip_prefix('v').unwrap_or(text);
    let mut parts = rest.split('.');
    let mut out = [0u32; 3];
    for slot in &mut out {
        let part = parts.next()?;
        if !(1..=9).contains(&part.len()) || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// The version of this program.
pub fn current() -> Version {
    version(env!("CARGO_PKG_VERSION")).unwrap_or([0, 0, 0])
}

/// What GitHub says about the newest release.
pub fn read(json: &str) -> Result<Release, Trouble> {
    parse_release(json, None)?.ok_or(Trouble::NoRelease)
}

/// None when this is the newest.
pub fn newer() -> Result<Option<Release>, Trouble> {
    newer_from(&Target::https(API_HOST, API_PATH), current())
}

fn newer_from(target: &Target<'_>, now: Version) -> Result<Option<Release>, Trouble> {
    let response = Response::open(target, Some(API_HEADER))?;
    if response.status == HTTP_STATUS_NOT_FOUND {
        return Ok(None);
    }
    if response.status != HTTP_STATUS_OK {
        return Err(Trouble::Offline);
    }
    let mut body = Vec::new();
    let mut chunk = vec![0u8; CHUNK_BYTES];
    loop {
        let n = response.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        if body.len().saturating_add(n) > MAX_API_BYTES {
            return Err(Trouble::NoRelease);
        }
        body.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8(body).map_err(|_| Trouble::NoRelease)?;
    parse_release(&text, Some(now))
}

/// `tell` hears how many bytes have arrived and answers false to cancel.
pub fn download(
    release: &Release,
    folder: &Path,
    tell: &dyn Fn(u64) -> bool,
) -> Result<PathBuf, Trouble> {
    if !safe_url(&release.url, DOWNLOAD_PREFIX) {
        return Err(Trouble::NoRelease);
    }
    let path = release
        .url
        .strip_prefix("https://github.com")
        .ok_or(Trouble::NoRelease)?;
    download_from(&Target::https(DOWNLOAD_HOST, path), release, folder, tell)
}

fn download_from(
    target: &Target<'_>,
    release: &Release,
    folder: &Path,
    tell: &dyn Fn(u64) -> bool,
) -> Result<PathBuf, Trouble> {
    if !(1..=MAX_INSTALLER_BYTES).contains(&release.size) {
        return Err(Trouble::NoRelease);
    }
    fs::create_dir_all(folder).map_err(file_trouble)?;
    clean_old_downloads(folder)?;

    let response = Response::open(target, None)?;
    if response.status != HTTP_STATUS_OK {
        return Err(Trouble::Offline);
    }

    let final_name = installer_name(release.version);
    let final_path = folder.join(&final_name);
    let part_path = folder.join(format!("{final_name}.part"));
    let mut part = PartFile::create(part_path)?;
    let mut hash = Sha256::new()?;

    let mut total = 0u64;
    let mut chunk = vec![0u8; CHUNK_BYTES];
    loop {
        let n = response.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        total = total.checked_add(n as u64).ok_or(Trouble::Changed)?;
        if total > release.size {
            return Err(Trouble::Changed);
        }
        let slice = &chunk[..n];
        part.write_all(slice)?;
        hash.update(slice)?;
        if !tell(total) {
            return Err(Trouble::Cancelled);
        }
    }

    if total != release.size || hash.finish()? != release.sha256 {
        return Err(Trouble::Changed);
    }
    part.finish(&final_path)?;
    Ok(final_path)
}

fn install_command(file: &Path) -> Command {
    let mut cmd = Command::new(file);
    cmd.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/UPDATE"]);
    if let Some(dir) = file.parent().filter(|p| !p.as_os_str().is_empty()) {
        cmd.current_dir(dir);
    }
    cmd
}

/// Starts the installer without questions. It closes Naptop, replaces it and starts it again.
pub fn install(file: &Path) -> windows_core::Result<()> {
    install_command(file)
        .spawn()
        .map(|_| ())
        .map_err(windows_core::Error::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    const ZERO_HASH_HEX: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    fn sha256_bytes(data: &[u8]) -> [u8; 32] {
        let mut h = Sha256::new().unwrap();
        h.update(data).unwrap();
        h.finish().unwrap()
    }

    fn hex(bytes: &[u8; 32]) -> String {
        let mut s = String::with_capacity(64);
        for b in bytes {
            use std::fmt::Write as _;
            let _ = write!(s, "{b:02x}");
        }
        s
    }

    struct ScratchDir {
        path: PathBuf,
    }

    impl ScratchDir {
        fn new(name: &str) -> Self {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join(format!("test-update-{name}"));
            let _ = fs::remove_dir_all(&path);
            Self { path }
        }

        fn entries(&self) -> Vec<String> {
            let Ok(rd) = fs::read_dir(&self.path) else {
                return Vec::new();
            };
            let mut names: Vec<String> = rd
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn sample_release(tag: &str, ver: &str, size: u64, digest: &str) -> Value {
        serde_json::json!({
            "tag_name": tag,
            "html_url": format!("{PAGE_PREFIX}releases/tag/{tag}"),
            "draft": false,
            "prerelease": false,
            "assets": [
                {
                    "name": "checksums.txt",
                    "browser_download_url": format!("{DOWNLOAD_PREFIX}{tag}/checksums.txt"),
                    "size": 128,
                    "digest": format!("sha256:{ZERO_HASH_HEX}")
                },
                {
                    "name": format!("{INSTALLER_PREFIX}{ver}.exe"),
                    "browser_download_url": format!("{DOWNLOAD_PREFIX}{tag}/{INSTALLER_PREFIX}{ver}.exe"),
                    "size": size,
                    "digest": digest
                }
            ]
        })
    }

    fn serve_once(response: Vec<u8>) -> (u16, mpsc::Receiver<String>, thread::JoinHandle<()>) {
        serve_many(vec![response])
    }

    fn serve_many(
        responses: Vec<Vec<u8>>,
    ) -> (u16, mpsc::Receiver<String>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            for response in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let _ = tx.send(String::from_utf8_lossy(&req).into_owned());
                let _ = stream.write_all(&response);
                let _ = stream.flush();
            }
        });
        (port, rx, handle)
    }

    fn http_response(status: &str, body: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    fn closed_port() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    }

    fn local(port: u16, path: &str) -> Target<'_> {
        Target {
            https: false,
            host: "127.0.0.1",
            port,
            path,
        }
    }

    #[test]
    fn version_accepts_three_numeric_groups_only() {
        assert_eq!(version("0.2.0"), Some([0, 2, 0]));
        assert_eq!(version("v0.2.0"), Some([0, 2, 0]));
        assert_eq!(version("v1.10.3"), Some([1, 10, 3]));
        assert_eq!(version("999999999.0.1"), Some([999_999_999, 0, 1]));
        assert!(version("0.10.0") > version("0.9.9"));
        assert_eq!(Some(current()), version(env!("CARGO_PKG_VERSION")));

        for bad in [
            "",
            "v",
            "0.2",
            "0.2.0-beta",
            "1.2.3.4",
            "V0.2.0",
            "vv0.2.0",
            "+0.2.0",
            "v+0.2.0",
            "0.+2.0",
            "0.-2.0",
            " 0.2.0",
            "0.2.0 ",
            "1000000000.0.0",
            "0..0",
            ".0.2.0",
            "0.2.0.",
        ] {
            assert_eq!(version(bad), None, "{bad}");
        }
    }

    #[test]
    fn read_validates_release_metadata() {
        // SHA-256 matches NIST test vectors.
        assert_eq!(
            hex(&sha256_bytes(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(&sha256_bytes(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let hash = sha256_bytes(b"naptop installer");
        let digest = format!("sha256:{}", hex(&hash));
        let base = sample_release("v0.2.0", "0.2.0", 1024, &digest);

        assert_eq!(
            read(&base.to_string()).unwrap(),
            Release {
                version: [0, 2, 0],
                page: format!("{PAGE_PREFIX}releases/tag/v0.2.0"),
                url: format!("{DOWNLOAD_PREFIX}v0.2.0/Naptop-Setup-0.2.0.exe"),
                size: 1024,
                sha256: hash,
            }
        );

        // Uppercase hex digest and boundary sizes (1 byte and 200 MB).
        let upper = format!("sha256:{}", hex(&hash).to_ascii_uppercase());
        assert!(read(&sample_release("0.2.0", "0.2.0", 1, &upper).to_string()).is_ok());
        assert!(
            read(&sample_release("0.2.0", "0.2.0", MAX_INSTALLER_BYTES, &digest).to_string())
                .is_ok()
        );

        let bad_with = |label: &str, edit: fn(&mut Value)| {
            let mut v = base.clone();
            edit(&mut v);
            assert_eq!(read(&v.to_string()), Err(Trouble::NoRelease), "{label}");
        };
        bad_with("draft", |v| v["draft"] = serde_json::json!(true));
        bad_with("prerelease", |v| v["prerelease"] = serde_json::json!(true));
        bad_with("other page repo", |v| {
            v["html_url"] = serde_json::json!("https://github.com/other/naptop/releases/tag/v0.2.0")
        });
        bad_with("http page", |v| {
            v["html_url"] =
                serde_json::json!("http://github.com/ductruongvu23/naptop/releases/tag/v0.2.0")
        });
        bad_with("page traversal", |v| {
            v["html_url"] =
                serde_json::json!("https://github.com/ductruongvu23/naptop/../../other/naptop")
        });
        bad_with("other download repo", |v| {
            v["assets"][1]["browser_download_url"] = serde_json::json!(
                "https://github.com/other/naptop/releases/download/v0.2.0/Naptop-Setup-0.2.0.exe"
            )
        });
        bad_with("http download", |v| {
            v["assets"][1]["browser_download_url"] = serde_json::json!(
                "http://github.com/ductruongvu23/naptop/releases/download/v0.2.0/Naptop-Setup-0.2.0.exe"
            )
        });
        bad_with("download traversal", |v| {
            v["assets"][1]["browser_download_url"] = serde_json::json!(
                "https://github.com/ductruongvu23/naptop/releases/download/../../other/x.exe"
            )
        });
        bad_with("filename with v", |v| {
            v["assets"][1]["name"] = serde_json::json!("Naptop-Setup-v0.2.0.exe")
        });
        bad_with("wrong version file", |v| {
            v["assets"][1]["name"] = serde_json::json!("Naptop-Setup-0.2.1.exe")
        });
        bad_with("zero size", |v| {
            v["assets"][1]["size"] = serde_json::json!(0)
        });
        bad_with("over 200 MB", |v| {
            v["assets"][1]["size"] = serde_json::json!(MAX_INSTALLER_BYTES + 1)
        });
        bad_with("empty digest", |v| {
            v["assets"][1]["digest"] = serde_json::json!("")
        });
        bad_with("wrong digest alg", |v| {
            v["assets"][1]["digest"] = serde_json::json!(format!("sha512:{ZERO_HASH_HEX}"))
        });
        bad_with("short digest", |v| {
            v["assets"][1]["digest"] = serde_json::json!("sha256:abcd")
        });
        bad_with("missing digest", |v| {
            v["assets"][1].as_object_mut().unwrap().remove("digest");
        });
        bad_with("prerelease tag", |v| {
            v["tag_name"] = serde_json::json!("v0.2.0-rc1")
        });
        assert_eq!(read("not json"), Err(Trouble::NoRelease));
        assert_eq!(read("{}"), Err(Trouble::NoRelease));
    }

    #[test]
    fn newer_checks_headers_statuses_limits_and_versions() {
        let digest = format!("sha256:{ZERO_HASH_HEX}");
        let body = sample_release("v9.9.9", "9.9.9", 512, &digest).to_string();

        // Newer release + inspect exact headers sent.
        let (port, rx, handle) = serve_once(http_response("200 OK", body.as_bytes()));
        let got = newer_from(&local(port, "/releases/latest"), [0, 1, 0])
            .unwrap()
            .unwrap();
        assert_eq!(got.version, [9, 9, 9]);
        let req = rx.recv().unwrap();
        handle.join().unwrap();
        let [maj, min, patch] = current();
        let expected_ua = format!("User-Agent: Naptop/{maj}.{min}.{patch}\r\n");
        assert!(req.contains(&expected_ua), "request was:\n{req}");
        assert!(
            req.contains("Accept: application/vnd.github+json\r\n"),
            "request was:\n{req}"
        );
        for line in req.lines().skip(1).take_while(|l| !l.is_empty()) {
            let name = line.split(':').next().unwrap_or("");
            assert!(
                matches!(name, "Host" | "Connection" | "User-Agent" | "Accept"),
                "unexpected header in request: {line}"
            );
        }

        // Not newer, even when it has no installer -> Ok(None).
        let no_installer = serde_json::json!({
            "tag_name": "v0.1.0",
            "html_url": "https://github.com/ductruongvu23/naptop/releases/tag/v0.1.0",
            "draft": false,
            "prerelease": false,
            "assets": []
        })
        .to_string();
        let (port, _, handle) = serve_once(http_response("200 OK", no_installer.as_bytes()));
        assert_eq!(
            newer_from(&local(port, "/releases/latest"), [0, 1, 0]),
            Ok(None)
        );
        handle.join().unwrap();

        let (port, _, handle) = serve_once(http_response("200 OK", no_installer.as_bytes()));
        assert_eq!(
            newer_from(&local(port, "/releases/latest"), [0, 2, 0]),
            Ok(None)
        );
        handle.join().unwrap();

        // Newer release with no installer -> NoRelease.
        let (port, _, handle) = serve_once(http_response("200 OK", no_installer.as_bytes()));
        assert_eq!(
            newer_from(&local(port, "/releases/latest"), [0, 0, 9]),
            Err(Trouble::NoRelease)
        );
        handle.join().unwrap();

        // 404 means no published release -> Ok(None).
        let (port, _, handle) = serve_once(http_response("404 Not Found", b"{}"));
        assert_eq!(
            newer_from(&local(port, "/releases/latest"), [0, 1, 0]),
            Ok(None)
        );
        handle.join().unwrap();

        // Other HTTP status -> Offline.
        let (port, _, handle) = serve_once(http_response("503 Service Unavailable", b""));
        assert_eq!(
            newer_from(&local(port, "/releases/latest"), [0, 1, 0]),
            Err(Trouble::Offline)
        );
        handle.join().unwrap();

        // Over 4 MB -> NoRelease.
        let huge = vec![b' '; 4 * 1024 * 1024 + 1];
        let (port, _, handle) = serve_once(http_response("200 OK", &huge));
        assert_eq!(
            newer_from(&local(port, "/releases/latest"), [0, 1, 0]),
            Err(Trouble::NoRelease)
        );
        handle.join().unwrap();

        // No server -> Offline.
        assert_eq!(
            newer_from(&local(closed_port(), "/releases/latest"), [0, 1, 0]),
            Err(Trouble::Offline)
        );
    }

    #[test]
    fn download_streams_verifies_cleans_and_follows_redirects() {
        let payload: Vec<u8> = (0..150_000u32)
            .map(|i| (i.wrapping_mul(31) % 251) as u8)
            .collect();
        let release = Release {
            version: [0, 2, 0],
            page: "https://github.com/ductruongvu23/naptop/releases/tag/v0.2.0".into(),
            url: "https://github.com/ductruongvu23/naptop/releases/download/v0.2.0/Naptop-Setup-0.2.0.exe".into(),
            size: payload.len() as u64,
            sha256: sha256_bytes(&payload),
        };

        // Good multi-chunk download, folder creation, selective cleanup of old Naptop-Setup-* files.
        let dir = ScratchDir::new("good");
        fs::create_dir_all(&dir.path).unwrap();
        fs::write(dir.path.join("Naptop-Setup-0.1.0.exe"), b"old").unwrap();
        fs::write(dir.path.join("Naptop-Setup-0.1.0.exe.part"), b"part").unwrap();
        fs::write(dir.path.join("keep.txt"), b"stay").unwrap();

        let (port, _, handle) = serve_once(http_response("200 OK", &payload));
        let seen = RefCell::new(Vec::new());
        let file = download_from(&local(port, "/file"), &release, &dir.path, &|n| {
            seen.borrow_mut().push(n);
            true
        })
        .unwrap();
        handle.join().unwrap();

        assert_eq!(file, dir.path.join("Naptop-Setup-0.2.0.exe"));
        assert_eq!(fs::read(&file).unwrap(), payload);
        assert_eq!(dir.entries(), vec!["Naptop-Setup-0.2.0.exe", "keep.txt"]);
        let progress = seen.into_inner();
        assert!(progress.len() >= 3, "expected <=64 KB chunks: {progress:?}");
        assert!(progress.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(progress.last().copied(), Some(payload.len() as u64));

        // Redirect (302) -> followed automatically.
        let dir_redir = ScratchDir::new("redirect");
        let redir_resp = b"HTTP/1.1 302 Found\r\nLocation: /storage/setup.exe\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec();
        let (port, _, handle) = serve_many(vec![redir_resp, http_response("200 OK", &payload)]);
        let file = download_from(
            &local(port, "/download"),
            &release,
            &dir_redir.path,
            &|_| true,
        )
        .unwrap();
        handle.join().unwrap();
        assert_eq!(fs::read(&file).unwrap(), payload);
    }

    #[test]
    fn download_rejects_tampering_cancellation_and_offline() {
        let payload: Vec<u8> = (0..150_000u32).map(|i| (i % 251) as u8).collect();
        let release = Release {
            version: [0, 2, 0],
            page: "https://github.com/ductruongvu23/naptop/releases/tag/v0.2.0".into(),
            url: "https://github.com/ductruongvu23/naptop/releases/download/v0.2.0/Naptop-Setup-0.2.0.exe".into(),
            size: payload.len() as u64,
            sha256: sha256_bytes(&payload),
        };

        // One byte flipped -> Changed, folder empty.
        let mut flipped = payload.clone();
        flipped[12345] ^= 1;
        let dir = ScratchDir::new("flipped");
        let (port, _, handle) = serve_once(http_response("200 OK", &flipped));
        assert_eq!(
            download_from(&local(port, "/file"), &release, &dir.path, &|_| true),
            Err(Trouble::Changed)
        );
        handle.join().unwrap();
        assert!(dir.entries().is_empty());

        // Shorter than announced -> Changed, folder empty.
        let dir = ScratchDir::new("short");
        let (port, _, handle) = serve_once(http_response("200 OK", &payload[..payload.len() - 1]));
        assert_eq!(
            download_from(&local(port, "/file"), &release, &dir.path, &|_| true),
            Err(Trouble::Changed)
        );
        handle.join().unwrap();
        assert!(dir.entries().is_empty());

        // Longer than announced -> stops early with Changed, folder empty.
        let mut longer = payload.clone();
        longer.extend_from_slice(&[0u8; 200_000]);
        let dir = ScratchDir::new("long");
        let (port, _, handle) = serve_once(http_response("200 OK", &longer));
        let max_seen = RefCell::new(0u64);
        assert_eq!(
            download_from(&local(port, "/file"), &release, &dir.path, &|n| {
                *max_seen.borrow_mut() = n;
                true
            }),
            Err(Trouble::Changed)
        );
        handle.join().unwrap();
        assert!(*max_seen.borrow() <= release.size);
        assert!(dir.entries().is_empty());

        // HTTP 404 -> Offline, folder empty.
        let dir = ScratchDir::new("not_found");
        let (port, _, handle) = serve_once(http_response("404 Not Found", b""));
        assert_eq!(
            download_from(&local(port, "/file"), &release, &dir.path, &|_| true),
            Err(Trouble::Offline)
        );
        handle.join().unwrap();
        assert!(dir.entries().is_empty());

        // Cancelled mid-download -> Cancelled, folder empty.
        let dir = ScratchDir::new("cancel");
        let (port, _, handle) = serve_once(http_response("200 OK", &payload));
        assert_eq!(
            download_from(&local(port, "/file"), &release, &dir.path, &|_| false),
            Err(Trouble::Cancelled)
        );
        handle.join().unwrap();
        assert!(dir.entries().is_empty());

        // No server -> Offline, folder empty.
        let dir = ScratchDir::new("offline");
        assert_eq!(
            download_from(&local(closed_port(), "/file"), &release, &dir.path, &|_| {
                true
            }),
            Err(Trouble::Offline)
        );
        assert!(dir.entries().is_empty());

        // Non-GitHub URL in public download() -> rejected before touching disk or network.
        let mut bad = release.clone();
        bad.url = "https://example.com/Naptop-Setup-0.2.0.exe".into();
        let dir = ScratchDir::new("bad_url");
        assert_eq!(
            download(&bad, &dir.path, &|_| true),
            Err(Trouble::NoRelease)
        );
        assert!(!dir.path.exists());
    }

    #[test]
    fn install_uses_silent_flags_and_parent_folder() {
        let exe = Path::new(r"C:\Temp\Update\Naptop-Setup-0.2.0.exe");
        let cmd = install_command(exe);
        assert_eq!(cmd.get_program(), exe.as_os_str());
        let args: Vec<&str> = cmd.get_args().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(
            args,
            ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/UPDATE"]
        );
        assert_eq!(cmd.get_current_dir(), Some(Path::new(r"C:\Temp\Update")));

        let missing = ScratchDir::new("missing_installer");
        assert!(install(&missing.path.join("Naptop-Setup-0.2.0.exe")).is_err());
    }

    #[test]
    #[ignore]
    fn github_answers() {
        assert!(newer().is_ok());
    }
}
