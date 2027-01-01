//! A program on a terminal of its own (a pty), as its session leader.
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use std::{io, thread};

const O_NOCTTY: i32 = 0o400;
const O_RDWR_NOCTTY_CLOEXEC: i32 = 2 | O_NOCTTY | 0o2000000;
const TIOCSPTLCK: u64 = 0x4004_5431;
const TIOCGPTPEER: u64 = 0x5441;
const TIOCSWINSZ: u64 = 0x5414;
const TIOCSCTTY: u64 = 0x540e;

extern "C" {
    fn setsid() -> i32;
    fn prctl(option: i32, arg: u64, ...) -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
}

pub enum Event {
    Out(Vec<u8>),
    Exit(String),
}

/// Dropping it hangs up: the program gets SIGHUP, and SIGKILL when it is still there two seconds later.
pub struct Pty {
    pid: Arc<AtomicI32>, // 0: it is being started; -1: it ended
    master: Arc<File>,
    to: mpsc::Sender<Vec<u8>>,
}

impl Drop for Pty {
    fn drop(&mut self) {
        // The reading thread keeps the master open, so the kernel does not do it
        let pid = self.pid.clone();
        let tell = move |signal| {
            let n = pid.load(Ordering::SeqCst);
            if n > 0 {
                unsafe { kill(-n, signal) }; // it leads a group
            }
            n
        };
        let mut told = tell(1);
        if told < 0 {
            return;
        }
        thread::spawn(move || {
            for _ in 0..20 {
                thread::sleep(Duration::from_millis(100));
                match tell(if told == 0 { 1 } else { 0 }) {
                    -1 => return,
                    n => told = n,
                }
            }
            tell(9);
        });
    }
}

fn set_size(f: &File, (cols, rows): (u16, u16)) {
    let size = [rows, cols, 0u16, 0];
    unsafe { crate::ioctl(f.as_raw_fd(), TIOCSWINSZ, size.as_ptr()) };
}

fn open() -> io::Result<(File, File)> {
    // Rust opens with O_CLOEXEC, so no other child gets hold of the master
    let master = File::options().read(true).write(true).custom_flags(O_NOCTTY).open("/dev/ptmx")?;
    let peer = unsafe {
        let unlock = 0i32;
        if crate::ioctl(master.as_raw_fd(), TIOCSPTLCK, &unlock as *const i32) < 0 {
            return Err(io::Error::last_os_error());
        }
        crate::ioctl(master.as_raw_fd(), TIOCGPTPEER, O_RDWR_NOCTTY_CLOEXEC)
    };
    if peer < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((master, unsafe { File::from_raw_fd(peer) }))
}

impl Pty {
    /// size: columns and rows. `tell` returns false to stop.
    pub fn start(mut c: Command, size: (u16, u16), tell: impl Fn(Event) -> bool + Clone + Send + 'static) -> io::Result<Pty> {
        let (master, peer) = open()?;
        set_size(&master, size);
        c.stdin(peer.try_clone()?).stdout(peer.try_clone()?).stderr(peer);
        unsafe {
            c.pre_exec(|| {
                // Its own session with this terminal; SIGTERM when statusd ends (PR_SET_PDEATHSIG)
                if setsid() < 0 || crate::ioctl(0, TIOCSCTTY, 0) < 0 || prctl(1, 15) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            })
        };
        let master = Arc::new(master);
        let (to, rx) = mpsc::channel::<Vec<u8>>();
        let (m, t) = (master.clone(), tell);
        let pid = Arc::new(AtomicI32::new(0));
        let p = pid.clone();
        // This thread lives as long as the child: the signal above also comes when the thread that started it ends
        thread::spawn(move || {
            let r = c.spawn();
            drop(c); // it holds the program's side of the terminal open
            let mut child = match r {
                Ok(c) => c,
                Err(e) => {
                    p.store(-1, Ordering::SeqCst);
                    t(Event::Exit(e.to_string()));
                    return;
                }
            };
            p.store(child.id() as i32, Ordering::SeqCst);
            let out = thread::spawn({
                let t = t.clone();
                move || {
                    let mut b = vec![0; 32 * 1024];
                    while let Ok(n @ 1..) = (&*m).read(&mut b) {
                        if !t(Event::Out(b[..n].to_vec())) {
                            break;
                        }
                    }
                }
            });
            let status = child.wait().map(|s| s.to_string()).unwrap_or_default();
            p.store(-1, Ordering::SeqCst);
            // Its last words come first; a program it left behind may keep the terminal open for ever
            for _ in 0..20 {
                if out.is_finished() {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            t(Event::Exit(status));
        });
        let m = Arc::downgrade(&master);
        thread::spawn(move || {
            for b in rx {
                let Some(m) = m.upgrade() else { break };
                if (&*m).write_all(&b).is_err() {
                    break;
                }
            }
        });
        Ok(Pty { pid, master, to })
    }

    /// Never blocks.
    pub fn write(&self, b: Vec<u8>) {
        if !b.is_empty() {
            let _ = self.to.send(b);
        }
    }

    pub fn resize(&self, size: (u16, u16)) {
        set_size(&self.master, size); // the kernel tells the program with SIGWINCH
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    fn sh(script: &str) -> (Pty, mpsc::Receiver<Event>) {
        let (tx, rx) = mpsc::channel();
        let mut c = Command::new("/bin/sh");
        c.args(["-c", script]);
        (Pty::start(c, (48, 20), move |e| tx.send(e).is_ok()).unwrap(), rx)
    }
    /// What it prints until that text, or its end.
    fn until(rx: &mpsc::Receiver<Event>, what: &str) -> String {
        let (mut s, end) = (String::new(), Instant::now() + Duration::from_secs(5));
        while !s.contains(what) {
            match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Event::Out(b)) => s += &String::from_utf8_lossy(&b),
                Ok(Event::Exit(e)) => return s + "<" + &e + ">",
                Err(e) => panic!("{e}: {s}"),
            }
        }
        s
    }
    #[test]
    fn size_input_and_end() {
        let (p, rx) = sh("stty size; read a; stty size; echo got $a; tty; exit 3");
        until(&rx, "20 48");
        p.resize((60, 30));
        p.write("tiếng\r".into());
        let s = until(&rx, "<");
        assert!(s.contains("30 60") && s.contains("got tiếng") && s.contains("/dev/pts/") && s.ends_with("<exit status: 3>"), "{s}");
    }
    #[test]
    fn hanging_up_ends_it() {
        let (p, rx) = sh("echo pid $$ end; exec sleep 60");
        let s = until(&rx, "end");
        let pid = s.split_whitespace().nth(1).unwrap().to_string();
        assert!(std::fs::metadata(format!("/proc/{pid}")).is_ok());
        drop(p);
        let end = Instant::now() + Duration::from_secs(3);
        while std::fs::metadata(format!("/proc/{pid}")).is_ok() {
            assert!(Instant::now() < end, "still runs");
            thread::sleep(Duration::from_millis(20));
        }
    }
    #[test]
    fn one_that_does_not_want_to_end() {
        let (p, rx) = sh("trap '' HUP; echo pid $$ end; while :; do sleep 1; done");
        let s = until(&rx, "end");
        let pid = s.split_whitespace().nth(1).unwrap().to_string();
        drop(p);
        let end = Instant::now() + Duration::from_secs(5);
        while std::fs::metadata(format!("/proc/{pid}")).is_ok() {
            assert!(Instant::now() < end, "still runs");
            thread::sleep(Duration::from_millis(20));
        }
        drop(sh("sleep 60").0); // maybe not started yet: it does not stay either
    }
    #[test]
    fn no_such_program() {
        let (tx, rx) = mpsc::channel();
        let _p = Pty::start(Command::new("/no/such"), (48, 20), move |e| tx.send(e).is_ok()).unwrap();
        assert!(until(&rx, "<").contains("No such file"));
    }
    #[test]
    fn other_children_do_not_get_the_terminal() {
        let (_p, _rx) = sh("sleep 5");
        let o = Command::new("/bin/ls").args(["-l", "/proc/self/fd"]).output().unwrap();
        let s = String::from_utf8_lossy(&o.stdout).into_owned();
        assert!(!s.contains("ptmx"), "{s}");
    }
}
