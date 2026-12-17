//! Writing the image: refuse system and fixed disks, require the typed name, write, flush,
//! read the whole image back and compare sha256.

use crate::devices::UsbDevice;
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

const CHUNK: usize = 1 << 20;

/// What the person typed to confirm. Must equal the device's name exactly.
#[derive(Debug, Clone)]
pub struct Confirm {
    pub typed_device_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteError {
    /// The computer runs from (or keeps its files on) this disk. Always refused.
    SystemDisk,
    /// Not a removable disk. Always refused.
    NotRemovable,
    /// The typed name is not the device's name.
    NameMismatch,
    /// The disk is not in the list of removable disks right now (or changed since it was listed).
    UnknownDevice,
    TooSmall {
        image: u64,
        disk: u64,
    },
    Io(String),
    /// What was read back is not what was written.
    ReadbackMismatch,
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::SystemDisk => write!(
                f,
                "This is the disk the computer runs from. Plutos never writes to it."
            ),
            WriteError::NotRemovable => write!(
                f,
                "This is not a USB stick or other removable disk, so Plutos will not write to it."
            ),
            WriteError::NameMismatch => write!(
                f,
                "The name you typed is not exactly the name of the disk. Nothing was written."
            ),
            WriteError::UnknownDevice => write!(
                f,
                "That disk is not in the list of USB sticks right now. Nothing was written."
            ),
            WriteError::TooSmall { .. } => write!(f, "The image does not fit on this disk."),
            WriteError::Io(e) => write!(f, "Writing failed: {e}"),
            WriteError::ReadbackMismatch => write!(
                f,
                "What was written to the stick does not match the image. Try another stick."
            ),
        }
    }
}

impl std::error::Error for WriteError {}

fn io(e: io::Error) -> WriteError {
    WriteError::Io(e.to_string())
}

/// An open disk (or, in tests, a stand-in).
pub trait Target: Read + Write + Seek {
    /// Flushes to the device itself (fsync).
    fn sync(&mut self) -> io::Result<()>;
    /// Throws away anything the OS holds in memory for this disk, so the next read comes from
    /// the device itself. Called on the readback handle before reading; an error stops the
    /// write (an unverified stick is never reported as good).
    fn drop_cache(&mut self) -> io::Result<()>;
    /// Reads and writes must be multiples of this (512 for a raw Windows drive).
    fn sector(&self) -> usize {
        1
    }
    /// The buffer address must be a multiple of this (unbuffered Windows I/O needs it).
    fn align(&self) -> usize {
        1
    }
}

impl Target for File {
    fn sync(&mut self) -> io::Result<()> {
        self.sync_all()
    }
    fn drop_cache(&mut self) -> io::Result<()> {
        drop_file_cache(self)
    }
}

#[cfg(target_os = "linux")]
fn drop_file_cache(f: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::FileTypeExt;
    unsafe extern "C" {
        fn posix_fadvise(fd: i32, offset: i64, len: i64, advice: i32) -> i32;
        fn ioctl(fd: i32, request: u64, ...) -> i32;
    }
    const POSIX_FADV_DONTNEED: i32 = 4;
    const BLKFLSBUF: u64 = 0x1261;
    let fd = f.as_raw_fd();
    // SAFETY: plain syscalls on a file descriptor we own; no pointers are passed.
    let rc = unsafe { posix_fadvise(fd, 0, 0, POSIX_FADV_DONTNEED) };
    if rc != 0 {
        return Err(io::Error::from_raw_os_error(rc));
    }
    if f.metadata()?.file_type().is_block_device() {
        // Empties the block device's page cache; must work on a real disk.
        if unsafe { ioctl(fd, BLKFLSBUF, 0usize) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Other Unix hosts (tests only; the tool writes disks on Linux and Windows).
#[cfg(all(unix, not(target_os = "linux")))]
fn drop_file_cache(f: &File) -> io::Result<()> {
    use std::os::unix::fs::FileTypeExt;
    if f.metadata()?.file_type().is_block_device() {
        return Err(io::Error::other(
            "cannot drop the disk cache on this system",
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn drop_file_cache(_: &File) -> io::Result<()> {
    Ok(())
}

/// How `write_with` opens the disk; `true` asks for write access.
pub type Opener<'a> = &'a dyn Fn(&UsbDevice, bool) -> io::Result<Box<dyn Target>>;

/// Writes `iso` to `dev`, checking everything first. The device must still be listed as a
/// removable, non-system disk when this runs (the struct passed in is never trusted alone).
pub fn write(
    iso: &Path,
    dev: &UsbDevice,
    confirm: &Confirm,
    p: &dyn Fn(u64),
) -> Result<(), WriteError> {
    check_device(dev, confirm)?;
    let fresh = crate::devices::os_devices()
        .removable()
        .into_iter()
        .find(|d| d.id == dev.id)
        .ok_or(WriteError::UnknownDevice)?;
    check_device(&fresh, confirm)?;
    if fresh.size_bytes != dev.size_bytes {
        return Err(WriteError::UnknownDevice);
    }
    write_with(iso, &fresh, confirm, p, &os_open)
}

#[cfg(unix)]
fn os_open(dev: &UsbDevice, write: bool) -> io::Result<Box<dyn Target>> {
    if !dev.id.starts_with("/dev/") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a device path",
        ));
    }
    Ok(Box::new(
        std::fs::OpenOptions::new()
            .read(true)
            .write(write)
            .open(&dev.id)?,
    ))
}

#[cfg(windows)]
fn os_open(dev: &UsbDevice, write: bool) -> io::Result<Box<dyn Target>> {
    crate::windows::open_physical(dev, write)
}

/// The refusals that never depend on the disk or the image.
pub fn check_device(dev: &UsbDevice, confirm: &Confirm) -> Result<(), WriteError> {
    if dev.is_system {
        return Err(WriteError::SystemDisk);
    }
    if !dev.removable {
        return Err(WriteError::NotRemovable);
    }
    if confirm.typed_device_name != dev.name {
        return Err(WriteError::NameMismatch);
    }
    Ok(())
}

/// `write` with the way of opening the disk supplied (tests, and the CLI's file hook).
pub fn write_with(
    iso: &Path,
    dev: &UsbDevice,
    confirm: &Confirm,
    p: &dyn Fn(u64),
    open: Opener,
) -> Result<(), WriteError> {
    check_device(dev, confirm)?;
    let mut src = File::open(iso).map_err(io)?;
    let len = src.metadata().map_err(io)?.len();
    if len > dev.size_bytes {
        return Err(WriteError::TooSmall {
            image: len,
            disk: dev.size_bytes,
        });
    }

    let mut out = open(dev, true).map_err(io)?;
    let sector = out.sector().max(1);
    out.seek(SeekFrom::Start(0)).map_err(io)?;
    let mut want = Sha256::new();
    // Unbuffered handles also need the buffer address aligned, which a plain Vec does not
    // promise: over-allocate and slice from the first aligned byte.
    let align = out.align().max(1);
    let mut raw = vec![0u8; CHUNK + align];
    let off = raw.as_ptr().align_offset(align);
    let buf = &mut raw[off..off + CHUNK];
    let mut done = 0u64;
    while done < len {
        let n = read_full(&mut src, buf).map_err(io)?;
        if n == 0 {
            return Err(WriteError::Io("the image ended early".into()));
        }
        want.update(&buf[..n]);
        let padded = n.div_ceil(sector) * sector;
        buf[n..padded].fill(0);
        out.write_all(&buf[..padded]).map_err(io)?;
        done += n as u64;
        p(done);
    }
    out.flush().map_err(io)?;
    out.sync().map_err(io)?;
    drop(out);
    let want = want.finalize();

    // Read back through a fresh handle with the OS cache dropped, so the data comes from the
    // stick itself and not from pages we just wrote.
    let mut back = open(dev, false).map_err(io)?;
    back.drop_cache().map_err(io)?;
    back.seek(SeekFrom::Start(0)).map_err(io)?;
    let mut got = Sha256::new();
    let mut left = len;
    while left > 0 {
        let want_n = (left as usize).min(CHUNK);
        let padded = want_n.div_ceil(sector) * sector;
        let n = read_full(&mut *back, &mut buf[..padded]).map_err(io)?;
        if n < want_n {
            return Err(WriteError::ReadbackMismatch);
        }
        got.update(&buf[..want_n]);
        left -= want_n as u64;
    }
    if got.finalize() == want {
        Ok(())
    } else {
        Err(WriteError::ReadbackMismatch)
    }
}

fn read_full(r: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}
