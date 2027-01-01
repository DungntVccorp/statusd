//! A file as memory: only the parts that are read take memory, and the kernel can take them back. The file must not
//! change while it is mapped; a new one is put in its place by renaming (install.sh does).
use std::os::fd::AsRawFd;
use std::{fs, io, ptr, slice};

extern "C" {
    fn mmap(at: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut u8;
    fn munmap(at: *mut u8, len: usize) -> i32;
}

pub struct Map {
    at: *mut u8,
    len: usize,
}

// It is only read
unsafe impl Send for Map {}
unsafe impl Sync for Map {}

impl Map {
    pub fn open(path: &str) -> io::Result<Map> {
        let f = fs::File::open(path)?;
        let len = f.metadata()?.len() as usize;
        if len == 0 {
            return Ok(Map { at: ptr::null_mut(), len });
        }
        let at = unsafe { mmap(ptr::null_mut(), len, 1, 2, f.as_raw_fd(), 0) }; // PROT_READ, MAP_PRIVATE
        if at as isize == -1 { Err(io::Error::last_os_error()) } else { Ok(Map { at, len }) }
    }

    /// For as long as the program runs.
    pub fn leak(self) -> &'static [u8] {
        let (at, len) = (self.at, self.len);
        std::mem::forget(self);
        if len == 0 { &[] } else { unsafe { slice::from_raw_parts(at, len) } }
    }
}

impl AsRef<[u8]> for Map {
    fn as_ref(&self) -> &[u8] {
        if self.len == 0 { &[] } else { unsafe { slice::from_raw_parts(self.at, self.len) } }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        if self.len > 0 {
            unsafe { munmap(self.at, self.len) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_file_as_memory() {
        let p = format!("{}/statusd-map-{}", std::env::temp_dir().display(), std::process::id());
        assert!(Map::open(&p).is_err());
        fs::write(&p, "").unwrap();
        assert!(Map::open(&p).unwrap().as_ref().is_empty() && Map::open(&p).unwrap().leak().is_empty());
        fs::write(&p, "một hai").unwrap();
        let m = Map::open(&p).unwrap();
        fs::remove_file(&p).unwrap(); // an update puts another file there; this one stays as it is
        assert_eq!(m.as_ref(), "một hai".as_bytes());
    }
}
