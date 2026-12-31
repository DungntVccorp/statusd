//! The PIN that guards the Claude page: Claude runs as root and the phone has no other lock.
//! Forgotten: delete FILE over SSH; the next visit sets a new one.
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};
use std::{fs, io};

pub const FILE: &str = "/var/lib/statusd/pin";
pub const MIN: usize = 4;
const TRIES: u32 = 5;
const PAUSE: Duration = Duration::from_secs(60);

pub struct Pin {
    file: String,
    wrong: u32,
    until: Option<Instant>, // no tries before this
}

fn hash(salt: &str, pin: &str) -> String {
    let mut h = format!("{salt}{pin}").into_bytes();
    for _ in 0..20_000 {
        h = Sha256::digest(&h).to_vec();
    }
    h.iter().map(|b| format!("{b:02x}")).collect()
}

impl Pin {
    pub fn new(file: &str) -> Pin {
        Pin { file: file.into(), wrong: 0, until: None }
    }

    pub fn is_set(&self) -> bool {
        fs::metadata(&self.file).is_ok() // even an unreadable one: only a deleted file allows a new PIN
    }

    pub fn set(&self, pin: &str) -> io::Result<()> {
        let mut r = [0u8; 16];
        fs::File::open("/dev/urandom")?.read_exact(&mut r)?;
        let salt: String = r.iter().map(|b| format!("{b:02x}")).collect();
        let new = format!("{}.new", self.file);
        let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
        write!(f, "{salt}:{}", hash(&salt, pin))?;
        f.sync_all()?;
        fs::rename(new, &self.file)
    }

    /// Seconds until the next try is allowed.
    pub fn pause(&self) -> u64 {
        self.until.map_or(0, |t| t.saturating_duration_since(Instant::now()).as_secs_f32().ceil() as u64)
    }

    pub fn check(&mut self, pin: &str) -> bool {
        if self.pause() > 0 {
            return false;
        }
        let ok = fs::read_to_string(&self.file).is_ok_and(|s| s.split_once(':').is_some_and(|(salt, h)| hash(salt, pin) == h));
        if ok {
            self.wrong = 0;
            self.until = None;
        } else {
            self.wrong += 1;
            if self.wrong >= TRIES {
                self.until = Some(Instant::now() + PAUSE);
            }
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    #[test]
    fn pin() {
        let file = format!("{}/statusd-pin-test-{}", std::env::temp_dir().display(), std::process::id());
        let mut p = Pin::new(&file);
        assert!(!p.is_set() && !p.check("1234"));
        p.set("1234").unwrap();
        assert!(p.is_set() && p.check("1234") && !p.check("12345"));
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!fs::read_to_string(&file).unwrap().contains("1234:"));
        for _ in 0..4 {
            assert!(!p.check(""));
        }
        assert!(p.pause() > 50 && !p.check("1234")); // even the right one has to wait
        p.until = Some(Instant::now());
        assert!(p.check("1234") && p.pause() == 0);
        fs::write(&file, "").unwrap();
        assert!(p.is_set() && !p.check("")); // a damaged file opens nothing
        fs::remove_file(&file).unwrap();
    }
}
