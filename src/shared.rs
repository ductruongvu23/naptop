//! Memory that two processes see at the same time, as numbers of 32 bits.
#![allow(unsafe_code)]

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::AtomicU32;
use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    PAGE_READWRITE, UnmapViewOfFile,
};
use windows_core::{Error, Result};

pub struct Shared {
    pub handle: OwnedHandle,
    at: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

// SAFETY: The memory is only reached as atomic numbers, and it is given back once.
unsafe impl Send for Shared {}
// SAFETY: As above.
unsafe impl Sync for Shared {}

impl Shared {
    /// Room for `len` numbers, all of them 0.
    pub fn new(len: usize) -> Result<Shared> {
        let bytes = len as u64 * 4;
        let (high, low) = ((bytes >> 32) as u32, bytes as u32);
        // SAFETY: Memory without a file. The handle has its owner at once.
        let handle = unsafe {
            let h =
                CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, high, low, None)?;
            OwnedHandle::from_raw_handle(h.0)
        };
        Shared::open(handle, len, true)
    }

    /// Memory of another process. Fails when it is smaller than this.
    pub fn open(handle: OwnedHandle, len: usize, write: bool) -> Result<Shared> {
        let access = if write { FILE_MAP_WRITE } else { FILE_MAP_READ };
        // SAFETY: Asks for exactly this many bytes, and Windows checks that they are there.
        let at = unsafe { MapViewOfFile(HANDLE(handle.as_raw_handle()), access, 0, 0, len * 4) };
        if at.Value.is_null() {
            return Err(Error::from_thread());
        }
        Ok(Shared { handle, at, len })
    }

    pub fn numbers(&self) -> &[AtomicU32] {
        // SAFETY: There are `len` numbers, they start at a page, and they stay as long as `self`.
        // Without the right to write, the other side only loads them.
        unsafe { std::slice::from_raw_parts(self.at.Value.cast(), self.len) }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: Nothing refers to the memory any more, `numbers` borrows from `self`.
        let _ = unsafe { UnmapViewOfFile(self.at) };
    }
}
