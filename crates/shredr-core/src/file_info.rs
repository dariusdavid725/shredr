//! Optional Windows 11 metadata query. Fall back to the handle API on older systems.
use std::{ffi::c_void, os::windows::ffi::OsStrExt, path::Path, sync::LazyLock};
use windows::Win32::{
    Storage::FileSystem::BY_HANDLE_FILE_INFORMATION,
    System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
};
use windows::core::{s, w};

// Windows SDK 10.0.26100, winnt.h FILE_STAT_BASIC_INFORMATION.
// This SDK call is absent from windows 0.62, so look it up once at runtime.
#[repr(C)]
#[derive(Default)]
struct StatBasic {
    id: u64,
    created: u64,
    accessed: u64,
    written: u64,
    changed: u64,
    allocated: u64,
    size: u64,
    attributes: u32,
    reparse_tag: u32,
    links: u32,
    device: u32,
    characteristics: u32,
    reserved: u32,
    volume: u64,
    id128: [u8; 16],
}
const FILE_STAT_BASIC_BY_NAME_INFO: i32 = 3;
type Query = unsafe extern "system" fn(*const u16, i32, *mut c_void, u32) -> i32;
static QUERY: LazyLock<Option<Query>> = LazyLock::new(|| unsafe {
    // kernel32 remains loaded for the process lifetime. Signature from WinBase.h.
    let module = GetModuleHandleW(w!("kernel32.dll")).ok()?;
    let proc = GetProcAddress(module, s!("GetFileInformationByName"))?;
    Some(std::mem::transmute::<
        unsafe extern "system" fn() -> isize,
        Query,
    >(proc))
});

pub(super) fn query(path: &Path) -> Option<BY_HANDLE_FILE_INFORMATION> {
    let query = (*QUERY)?;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut stat = StatBasic::default();
    // name is NUL terminated and stat is writable for exactly the requested byte count.
    if unsafe {
        query(
            name.as_ptr(),
            FILE_STAT_BASIC_BY_NAME_INFO,
            (&raw mut stat).cast(),
            size_of::<StatBasic>() as u32,
        )
    } == 0
        || stat.links == 0
    {
        return None;
    }
    let time = |v: u64| windows::Win32::Foundation::FILETIME {
        dwHighDateTime: (v >> 32) as u32,
        dwLowDateTime: v as u32,
    };
    Some(BY_HANDLE_FILE_INFORMATION {
        dwFileAttributes: stat.attributes,
        ftCreationTime: time(stat.created),
        ftLastWriteTime: time(stat.written),
        ftLastAccessTime: time(stat.accessed),
        dwVolumeSerialNumber: stat.volume as u32,
        nNumberOfLinks: stat.links,
        nFileSizeLow: stat.size as u32,
        nFileSizeHigh: (stat.size >> 32) as u32,
        nFileIndexLow: stat.id as u32,
        nFileIndexHigh: (stat.id >> 32) as u32,
    })
}
