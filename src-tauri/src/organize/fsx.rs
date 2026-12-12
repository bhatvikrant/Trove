//! File operations Organize needs and std doesn't give: compare two files,
//! fingerprint one cheaply, rename without ever overwriting, and read from the
//! disk rather than the cache.

use std::fs::File;
use std::hash::Hasher;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Size plus three 64 KB samples. Only compared among files of one size, and a
/// match is always confirmed byte for byte, so a collision costs a read.
pub fn fingerprint(path: &Path, size: u64) -> io::Result<u64> {
    const CHUNK: u64 = 64 * 1024;
    let mut f = File::open(path)?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write_u64(size);
    let mut buf = vec![0u8; CHUNK as usize];
    for off in [0, size.saturating_sub(CHUNK) / 2, size.saturating_sub(CHUNK)] {
        f.seek(SeekFrom::Start(off))?;
        let n = read_full(&mut f, &mut buf)?;
        h.write(&buf[..n]);
    }
    Ok(h.finish())
}

fn read_full(f: &mut File, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// Ask the OS to read this file from the disk, not from memory. Used when
/// checking a copy: what's in the cache is what we wrote, not what landed.
pub fn no_cache(f: &File) {
    #[cfg(target_os = "macos")]
    unsafe {
        use std::os::fd::AsRawFd;
        libc::fcntl(f.as_raw_fd(), libc::F_NOCACHE, 1);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = f;
}

/// Whether two files hold the same bytes. An error reading either is an error,
/// not a "no": the caller needs to tell unreadable from different.
pub fn same_bytes(a: &Path, b: &Path, uncached_b: bool) -> io::Result<bool> {
    let mut fa = File::open(a)?;
    let mut fb = File::open(b)?;
    if fa.metadata()?.len() != fb.metadata()?.len() {
        return Ok(false);
    }
    if uncached_b {
        no_cache(&fb);
    }
    let len = (fa.metadata()?.len() as usize).clamp(1, 1 << 20);
    let mut ba = vec![0u8; len];
    let mut bb = vec![0u8; len];
    loop {
        let na = read_full(&mut fa, &mut ba)?;
        let nb = read_full(&mut fb, &mut bb)?;
        if na != nb || ba[..na] != bb[..nb] {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
    }
}

/// Rename `from` to `to`, failing with `AlreadyExists` instead of replacing a
/// file that is there. Plain rename(2) silently overwrites.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let f = CString::new(from.as_os_str().as_bytes())?;
        let t = CString::new(to.as_os_str().as_bytes())?;
        let r = unsafe { libc::renamex_np(f.as_ptr(), t.as_ptr(), libc::RENAME_EXCL) };
        if r == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        // exFAT and FAT can't do an exclusive rename. Check, then rename: the
        // organize lock keeps other Troves out of the gap between the two.
        if matches!(e.raw_os_error(), Some(libc::ENOTSUP) | Some(libc::EINVAL)) {
            if to.symlink_metadata().is_ok() {
                return Err(io::Error::from(io::ErrorKind::AlreadyExists));
            }
            return std::fs::rename(from, to);
        }
        Err(e)
    }
    #[cfg(not(target_os = "macos"))]
    {
        if to.symlink_metadata().is_ok() {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        std::fs::rename(from, to)
    }
}

/// `name (2).ext`, `name (3).ext`… for the nth try.
pub fn numbered(path: &Path, n: u32) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let name = match path.extension() {
        Some(e) => format!("{stem} ({n}).{}", e.to_string_lossy()),
        None => format!("{stem} ({n})"),
    };
    path.with_file_name(name)
}

/// The device a path lives on: a move within one device is a rename.
pub fn device(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| m.dev())
}

/// A file whose contents live only in iCloud (or another File Provider) and
/// haven't been downloaded. Reading it starts a download.
pub fn dataless(md: &std::fs::Metadata) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        const SF_DATALESS: u32 = 0x4000_0000;
        md.st_flags() & SF_DATALESS != 0
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = md;
        false
    }
}

/// Bytes free for this user on the disk holding `path`.
pub fn free_space(path: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut st) } == 0).then(|| st.f_bavail as u64 * st.f_frsize as u64)
}
