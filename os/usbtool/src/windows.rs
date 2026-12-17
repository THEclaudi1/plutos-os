//! Windows backend (compiles in Task 36's CI job; its real run is Task 38). Lists physical
//! drives that are USB or removable, marks the drive Windows runs from, and for writing locks
//! and dismounts every volume on the drive before opening `\\.\PhysicalDriveN`.

use crate::devices::{Devices, UsbDevice};
use crate::write::Target;
use std::io::{self, Read, Seek, SeekFrom, Write};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_BEGIN, FILE_FLAG_NO_BUFFERING, FILE_FLAG_WRITE_THROUGH, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FlushFileBuffers, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, OPEN_EXISTING,
    ReadFile, SetFilePointerEx, WriteFile,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, GET_LENGTH_INFORMATION, IOCTL_DISK_GET_LENGTH_INFO,
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_PROPERTY_QUERY, StorageDeviceProperty, VOLUME_DISK_EXTENTS,
};
use windows::core::PCWSTR;

const BUS_TYPE_USB: i32 = 7;
const MAX_DRIVES: u32 = 32;
const SECTOR: usize = 512;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open_path(
    path: &str,
    access: u32,
    share: bool,
    flags: windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES,
) -> io::Result<HANDLE> {
    let w = wide(path);
    let sharing = if share {
        FILE_SHARE_READ | FILE_SHARE_WRITE
    } else {
        windows::Win32::Storage::FileSystem::FILE_SHARE_MODE(0)
    };
    // SAFETY: `w` is NUL-terminated and outlives the call.
    unsafe {
        CreateFileW(
            PCWSTR(w.as_ptr()),
            access,
            sharing,
            None,
            OPEN_EXISTING,
            flags,
            None,
        )
    }
    .map_err(|e| io::Error::other(e.to_string()))
}

/// Which physical drives hold this volume.
fn volume_disks(volume: HANDLE) -> Vec<u32> {
    let mut buf = vec![0u8; 1024];
    let mut got = 0u32;
    // SAFETY: the buffer is valid for its length for the duration of the call.
    let ok = unsafe {
        DeviceIoControl(
            volume,
            IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
            None,
            0,
            Some(buf.as_mut_ptr().cast()),
            buf.len() as u32,
            Some(&mut got),
            None,
        )
    };
    if ok.is_err() {
        return Vec::new();
    }
    // SAFETY: the driver filled a VOLUME_DISK_EXTENTS followed by `NumberOfDiskExtents` extents.
    unsafe {
        let head = &*(buf.as_ptr() as *const VOLUME_DISK_EXTENTS);
        let first = head.Extents.as_ptr();
        (0..head.NumberOfDiskExtents as usize)
            .map(|i| (*first.add(i)).DiskNumber)
            .collect::<Vec<_>>()
    }
}

fn system_disks() -> Vec<u32> {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    match open_path(&format!(r"\\.\{drive}"), 0, true, Default::default()) {
        Ok(h) => {
            let d = volume_disks(h);
            // SAFETY: `h` was opened above and is closed once.
            unsafe { CloseHandle(h).ok() };
            d
        }
        // If we cannot tell, every drive counts as the system's: fail closed.
        Err(_) => (0..MAX_DRIVES).collect(),
    }
}

fn describe(n: u32, system: &[u32]) -> Option<UsbDevice> {
    let id = format!(r"\\.\PhysicalDrive{n}");
    let h = open_path(&id, 0, true, Default::default()).ok()?;
    let mut result = None;
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut buf = vec![0u8; 1024];
    let mut got = 0u32;
    // SAFETY: input and output buffers are valid for the given lengths.
    let ok = unsafe {
        DeviceIoControl(
            h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&query as *const STORAGE_PROPERTY_QUERY).cast()),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(buf.as_mut_ptr().cast()),
            buf.len() as u32,
            Some(&mut got),
            None,
        )
    };
    if ok.is_ok() {
        // SAFETY: the driver wrote a STORAGE_DEVICE_DESCRIPTOR at the start of the buffer.
        let desc = unsafe { &*(buf.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR) };
        let text = |off: u32| -> String {
            if off == 0 || off as usize >= buf.len() {
                return String::new();
            }
            let s = &buf[off as usize..];
            let end = s.iter().position(|b| *b == 0).unwrap_or(s.len());
            String::from_utf8_lossy(&s[..end]).trim().to_string()
        };
        let removable = desc.RemovableMedia || desc.BusType.0 == BUS_TYPE_USB;
        let mut len = GET_LENGTH_INFORMATION::default();
        let mut got2 = 0u32;
        // SAFETY: `len` is a plain struct valid for its size.
        let size_ok = unsafe {
            DeviceIoControl(
                h,
                IOCTL_DISK_GET_LENGTH_INFO,
                None,
                0,
                Some((&mut len as *mut GET_LENGTH_INFORMATION).cast()),
                size_of::<GET_LENGTH_INFORMATION>() as u32,
                Some(&mut got2),
                None,
            )
        };
        if removable && size_ok.is_ok() {
            let label = format!(
                "{} {}",
                text(desc.VendorIdOffset),
                text(desc.ProductIdOffset)
            );
            let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
            result = Some(UsbDevice {
                name: if label.is_empty() { id.clone() } else { label },
                id,
                size_bytes: len.Length.max(0) as u64,
                removable: true,
                is_system: system.contains(&n),
            });
        }
    }
    // SAFETY: `h` was opened above and is closed once.
    unsafe { CloseHandle(h).ok() };
    result
}

pub struct WindowsDevices;

impl Devices for WindowsDevices {
    fn removable(&self) -> Vec<UsbDevice> {
        let system = system_disks();
        (0..MAX_DRIVES)
            .filter_map(|n| describe(n, &system))
            .collect()
    }
}

/// An open physical drive plus the locked volumes that keep Windows from using it meanwhile.
struct Drive {
    handle: HANDLE,
    volumes: Vec<HANDLE>,
}

impl Drop for Drive {
    fn drop(&mut self) {
        // SAFETY: every handle here was opened by us and is closed once.
        unsafe {
            CloseHandle(self.handle).ok();
            for v in &self.volumes {
                CloseHandle(*v).ok();
            }
        }
    }
}

fn io_err(e: windows::core::Error) -> io::Error {
    io::Error::other(e.to_string())
}

impl Read for Drive {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut n = 0u32;
        // SAFETY: `buf` is valid for its length.
        unsafe { ReadFile(self.handle, Some(buf), Some(&mut n), None) }.map_err(io_err)?;
        Ok(n as usize)
    }
}

impl Write for Drive {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut n = 0u32;
        // SAFETY: `buf` is valid for its length.
        unsafe { WriteFile(self.handle, Some(buf), Some(&mut n), None) }.map_err(io_err)?;
        Ok(n as usize)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for Drive {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let SeekFrom::Start(p) = to else {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "only absolute seeks",
            ));
        };
        // SAFETY: plain call on our handle.
        unsafe { SetFilePointerEx(self.handle, p as i64, None, FILE_BEGIN) }.map_err(io_err)?;
        Ok(p)
    }
}

impl Target for Drive {
    fn sync(&mut self) -> io::Result<()> {
        // SAFETY: plain call on our handle.
        unsafe { FlushFileBuffers(self.handle) }.map_err(io_err)
    }
    fn sector(&self) -> usize {
        SECTOR
    }
    fn drop_cache(&mut self) -> io::Result<()> {
        // Nothing to drop: `open_physical` opens every raw drive handle with
        // FILE_FLAG_NO_BUFFERING, which bypasses the cache manager, so reads come from the
        // device itself. (FILE_FLAG_WRITE_THROUGH alone would not do that for reads.)
        Ok(())
    }
    fn align(&self) -> usize {
        // NO_BUFFERING needs sector-aligned buffer addresses; a page boundary satisfies any
        // sector size up to 4096.
        4096
    }
}

/// Opens `\\.\PhysicalDriveN` after locking and dismounting every volume on it (when writing).
pub fn open_physical(dev: &UsbDevice, write: bool) -> io::Result<Box<dyn Target>> {
    let n: u32 = dev
        .id
        .strip_prefix(r"\\.\PhysicalDrive")
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a physical drive"))?;
    let mut volumes = Vec::new();
    if write {
        for letter in 'A'..='Z' {
            let Ok(v) = open_path(
                &format!(r"\\.\{letter}:"),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                true,
                Default::default(),
            ) else {
                continue;
            };
            if volume_disks(v).contains(&n) {
                let mut got = 0u32;
                // SAFETY: control codes without buffers on a handle we own.
                let locked = unsafe {
                    DeviceIoControl(v, FSCTL_LOCK_VOLUME, None, 0, None, 0, Some(&mut got), None)
                };
                if locked.is_err() {
                    unsafe { CloseHandle(v).ok() };
                    for h in &volumes {
                        unsafe { CloseHandle(*h).ok() };
                    }
                    return Err(io::Error::other(format!(
                        "{letter}: is in use; close what is using it"
                    )));
                }
                unsafe {
                    DeviceIoControl(
                        v,
                        FSCTL_DISMOUNT_VOLUME,
                        None,
                        0,
                        None,
                        0,
                        Some(&mut got),
                        None,
                    )
                    .ok()
                };
                volumes.push(v);
            } else {
                unsafe { CloseHandle(v).ok() };
            }
        }
    }
    let access = if write {
        GENERIC_READ.0 | GENERIC_WRITE.0
    } else {
        GENERIC_READ.0
    };
    let handle = open_path(
        &dev.id,
        access,
        true,
        FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH,
    )?;
    Ok(Box::new(Drive { handle, volumes }))
}
