//! The few calls to Windows. Everything here only reads.

use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_FOR_BACKUP_INTENT, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT, FileFullDirectoryInformation,
    FileIdExtdDirectoryInformation, NtCreateFile, NtQueryDirectoryFile,
};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Cryptography::{BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::{DeviceIoControl, IO_STATUS_BLOCK};
use windows_sys::Win32::System::Ioctl::{DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_PROPERTY_QUERY, StorageDeviceSeekPenaltyProperty};

pub struct Handle(pub(crate) HANDLE);
// SAFETY: a file handle may be used from any thread; listing keeps its position in the kernel, and one thread lists one handle.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

pub fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}

/// `p` with the prefix that lifts the 260-character limit and takes every name literally.
pub fn long(p: &Path) -> Vec<u16> {
    let mut raw = wide(p);
    raw.iter_mut().filter(|c| **c == b'/' as u16).for_each(|c| *c = b'\\' as u16);
    let has = |s: &str| raw.iter().zip(s.encode_utf16()).filter(|(a, b)| **a == *b).count() == s.len();
    let (prefix, skip) = match () {
        _ if has(r"\\?\") || has(r"\\.\") => ("", 0),
        _ if has(r"\\") => (r"\\?\UNC", 1),
        _ => (r"\\?\", 0),
    };
    prefix.encode_utf16().chain(raw[skip..].iter().copied()).collect()
}

/// Opens the folder to scan. It is followed when it is a link itself: the user asked for this very folder.
pub fn open_root(p: &Path) -> io::Result<Handle> {
    let w = long(p);
    let h = unsafe { CreateFileW(w.as_ptr(), FILE_LIST_DIRECTORY | SYNCHRONIZE, SHARE_ALL, null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, null_mut()) };
    if h == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(Handle(h)) }
}

/// Opens the folder `name` in the open folder `parent`. Windows then looks up one name instead of the whole path, which is most of the
/// work of opening a folder deep in a tree. `Err` is the NTSTATUS.
pub fn open_child(parent: &Handle, name: &mut [u16]) -> Result<Handle, NTSTATUS> {
    let bytes = size_of_val(name) as u16;
    let us = UNICODE_STRING { Length: bytes, MaximumLength: bytes, Buffer: name.as_mut_ptr() };
    let oa = OBJECT_ATTRIBUTES { Length: size_of::<OBJECT_ATTRIBUTES>() as u32, RootDirectory: parent.0, ObjectName: &us, Attributes: 0, SecurityDescriptor: null(), SecurityQualityOfService: null() };
    let (mut h, mut io): (HANDLE, _) = (null_mut(), IO_STATUS_BLOCK::default());
    // FILE_OPEN_FOR_BACKUP_INTENT grants nothing unless the backup privilege is on, which nothing here does. The folder was no link
    // when it was listed; FILE_OPEN_REPARSE_POINT keeps one put in its place meanwhile from being followed.
    let options = FILE_DIRECTORY_FILE | FILE_SYNCHRONOUS_IO_NONALERT | FILE_OPEN_FOR_BACKUP_INTENT | FILE_OPEN_REPARSE_POINT;
    let s = unsafe { NtCreateFile(&mut h, FILE_LIST_DIRECTORY | SYNCHRONIZE, &oa, &mut io, null(), 0, SHARE_ALL, FILE_OPEN, options, null(), 0) };
    if s < 0 { Err(s) } else { Ok(Handle(h)) }
}

/// One entry of a listing. The name is UTF-16, little-endian.
pub struct Found<'a> {
    pub name: &'a [u8],
    pub attrs: u32,
    pub size: u64,
    pub alloc: u64,
    /// The file id (0 when the file system does not say it here).
    pub id: u128,
    pub tag: u32,
    pub written: i64,
}

/// Lists an open folder, `.` and `..` left out. `f` answers false to stop.
pub fn list(dir: &Handle, buf: &mut [u64], mut f: impl FnMut(Found) -> bool) -> Result<(), NTSTATUS> {
    let bytes = size_of_val(buf);
    let mut class = FileIdExtdDirectoryInformation;
    let mut first = true;
    loop {
        let mut io = IO_STATUS_BLOCK::default();
        let s = unsafe { NtQueryDirectoryFile(dir.0, null_mut(), None, null(), &mut io, buf.as_mut_ptr() as *mut c_void, bytes as u32, class, false, null(), first) };
        if s == STATUS_NO_MORE_FILES || (first && s == STATUS_NO_SUCH_FILE) {
            return Ok(());
        }
        if s < 0 {
            // (FAT, exFAT and some network drives do not know file ids)
            if first && class == FileIdExtdDirectoryInformation && [STATUS_INVALID_INFO_CLASS, STATUS_INVALID_PARAMETER, STATUS_NOT_SUPPORTED, STATUS_NOT_IMPLEMENTED, STATUS_INVALID_DEVICE_REQUEST].contains(&s) {
                class = FileFullDirectoryInformation;
                continue;
            }
            return Err(s);
        }
        first = false;
        // SAFETY: the buffer's memory, as bytes.
        let b = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, bytes) };
        let b = &b[..(io.Information).min(bytes)];
        if !each(b, class == FileIdExtdDirectoryInformation, &mut f) {
            return Ok(());
        }
    }
}

/// The entries of one filled buffer: FILE_ID_EXTD_DIR_INFORMATION, or FILE_FULL_DIR_INFORMATION, which is the same up to its name.
fn each(b: &[u8], ids: bool, f: &mut impl FnMut(Found) -> bool) -> bool {
    let name_at = if ids { 88 } else { 68 };
    let mut at = 0;
    while let Some(e) = b.get(at..).filter(|e| e.len() >= name_at) {
        let u32_at = |o: usize| u32::from_le_bytes(e[o..o + 4].try_into().unwrap());
        let u64_at = |o: usize| u64::from_le_bytes(e[o..o + 8].try_into().unwrap());
        let Some(name) = e.get(name_at..name_at + u32_at(60) as usize) else { return true };
        if name != [b'.', 0] && name != [b'.', 0, b'.', 0] {
            let attrs = u32_at(56);
            let tag = if attrs & FILE_ATTRIBUTE_REPARSE_POINT == 0 { 0 } else if ids { u32_at(68) } else { u32_at(64) };
            let id = if ids { u128::from_le_bytes(e[72..88].try_into().unwrap()) } else { 0 };
            if !f(Found { name, attrs, size: u64_at(40), alloc: u64_at(48), id, tag, written: u64_at(24) as i64 }) {
                return false;
            }
        }
        match u32_at(0) {
            0 => break,
            next => at += next as usize,
        }
    }
    true
}

/// What the scan has to know about the volume a folder is on.
#[derive(Debug, Clone, Default)]
pub struct Volume {
    pub fs: String,
    pub local: bool,
    pub cluster: u64,
}

pub fn volume(p: &Path) -> Volume {
    let (src, mut root, mut fs) = (wide(p), [0u16; 261], [0u16; 32]);
    let mut v = Volume::default();
    unsafe {
        if GetVolumePathNameW(src.as_ptr(), root.as_mut_ptr(), root.len() as u32) == 0 {
            return v;
        }
        const DRIVE_REMOTE: u32 = 4;
        v.local = GetDriveTypeW(root.as_ptr()) != DRIVE_REMOTE;
        if GetVolumeInformationW(root.as_ptr(), null_mut(), 0, null_mut(), null_mut(), null_mut(), fs.as_mut_ptr(), fs.len() as u32) != 0 {
            v.fs = String::from_utf16_lossy(&fs[..fs.iter().position(|&c| c == 0).unwrap_or(0)]);
        }
        let (mut spc, mut bps) = (0, 0);
        if GetDiskFreeSpaceW(root.as_ptr(), &mut spc, &mut bps, null_mut(), null_mut()) != 0 {
            v.cluster = spc as u64 * bps as u64;
        }
    }
    v
}

/// The serial number of the volume an open folder is on; 0 when it does not say.
pub fn serial(h: &Handle) -> u32 {
    let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(h.0, &mut i) } != 0 { i.dwVolumeSerialNumber } else { 0 }
}

/// What a file takes on the disk, asked of the file itself.
pub fn size_on_disk(p: &Path) -> Option<u64> {
    let (w, mut high) = (long(p), 0);
    let low = unsafe { GetCompressedFileSizeW(w.as_ptr(), &mut high) };
    (low != INVALID_FILE_SIZE || unsafe { GetLastError() } == 0).then_some((high as u64) << 32 | low as u64)
}

/// A file's size, when it was last written to (a FILETIME) and its attributes, without opening it.
pub struct Looked {
    pub size: u64,
    pub written: u64,
    pub attrs: u32,
}

pub fn look(p: &Path) -> Option<Looked> {
    let (w, mut d) = (long(p), WIN32_FILE_ATTRIBUTE_DATA::default());
    let ok = unsafe { GetFileAttributesExW(w.as_ptr(), GetFileExInfoStandard, (&raw mut d).cast()) } != 0;
    ok.then(|| Looked { size: (d.nFileSizeHigh as u64) << 32 | d.nFileSizeLow as u64, written: time(d.ftLastWriteTime), attrs: d.dwFileAttributes })
}

fn time(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

/// Opens a file to read it (`contents`), or only to ask who it is. Others may read, write and delete it meanwhile, and nothing is fetched
/// from the cloud for it.
pub fn open_file(p: &Path, contents: bool) -> Option<std::fs::File> {
    use std::os::windows::{ffi::OsStringExt, fs::OpenOptionsExt};
    let w = long(p);
    let p = std::ffi::OsString::from_wide(&w[..w.len() - 1]);
    let access = if contents { FILE_GENERIC_READ } else { FILE_READ_ATTRIBUTES };
    std::fs::OpenOptions::new().access_mode(access).share_mode(SHARE_ALL).custom_flags(FILE_FLAG_SEQUENTIAL_SCAN | FILE_FLAG_OPEN_NO_RECALL).open(p).ok()
}

/// Who an open file is.
pub struct Known {
    pub id: crate::tree::FileId,
    /// How many names it has on its drive.
    pub names: u32,
    pub size: u64,
    pub written: u64,
    /// When it came to be where it is: a copy is younger than what it was copied from.
    pub made: u64,
}

pub fn known(f: &std::fs::File) -> Option<Known> {
    use std::os::windows::io::AsRawHandle;
    let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut i) } != 0;
    ok.then(|| Known {
        id: crate::tree::FileId { volume: i.dwVolumeSerialNumber, file: (i.nFileIndexHigh as u64) << 32 | i.nFileIndexLow as u64 },
        names: i.nNumberOfLinks,
        size: (i.nFileSizeHigh as u64) << 32 | i.nFileSizeLow as u64,
        written: time(i.ftLastWriteTime),
        made: time(i.ftCreationTime),
    })
}

/// SHA-256, Windows' own.
pub struct Sha(BCRYPT_HASH_HANDLE);

impl Sha {
    pub fn new() -> Option<Sha> {
        let mut h = null_mut();
        let s = unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, null_mut(), 0, null(), 0, 0) };
        (s >= 0).then_some(Sha(h))
    }

    pub fn add(&mut self, b: &[u8]) -> Option<()> {
        (unsafe { BCryptHashData(self.0, b.as_ptr(), b.len() as u32, 0) } >= 0).then_some(())
    }

    pub fn end(self) -> Option<[u8; 32]> {
        let mut out = [0; 32];
        (unsafe { BCryptFinishHash(self.0, out.as_mut_ptr(), 32, 0) } >= 0).then_some(out)
    }
}

impl Drop for Sha {
    fn drop(&mut self) {
        unsafe { BCryptDestroyHash(self.0) };
    }
}

/// Is the drive of this path one with heads that have to move (a hard disk)? `None` where it does not say.
pub fn has_heads(p: &Path) -> Option<bool> {
    let Some(std::path::Component::Prefix(d)) = p.components().next() else { return None };
    let (std::path::Prefix::Disk(letter) | std::path::Prefix::VerbatimDisk(letter)) = d.kind() else { return None };
    let w: Vec<u16> = format!(r"\\.\{}:", letter as char).encode_utf16().chain([0]).collect();
    // (no rights are needed for a question about its kind)
    let h = unsafe { CreateFileW(w.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut()) };
    if h == INVALID_HANDLE_VALUE {
        return None;
    }
    let h = Handle(h);
    let ask = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceSeekPenaltyProperty, QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
    let (mut said, mut n) = (DEVICE_SEEK_PENALTY_DESCRIPTOR::default(), 0);
    let ok = unsafe {
        DeviceIoControl(h.0, IOCTL_STORAGE_QUERY_PROPERTY, (&raw const ask).cast(), size_of_val(&ask) as u32, (&raw mut said).cast(), size_of_val(&said) as u32, &mut n, null_mut())
    } != 0;
    ok.then_some(said.IncursSeekPenalty)
}

pub fn lower_priority() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

/// A FILETIME (100 ns since 1601) as seconds since 1970; 0 for a date before that.
pub fn unix(filetime: i64) -> u32 {
    (filetime / 10_000_000 - 11_644_473_600).clamp(0, u32::MAX as i64) as u32
}

/// Is this reparse tag another name for something elsewhere (a symbolic link, a junction)? Cloud files, deduplicated and compressed
/// ones carry tags as well, and are files like any other.
pub fn is_link_tag(tag: u32) -> bool {
    tag & 0x2000_0000 != 0
}

pub const CLOUD_ATTRS: u32 = FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
pub use windows_sys::Win32::Foundation::STATUS_ACCESS_DENIED;
pub use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT};
