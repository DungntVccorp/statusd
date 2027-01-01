//! An app that draws itself (apps.rs): a process with a picture in memory both sides see, and lines of text both ways.
//! sdk/HUONG-DAN.md has the protocol. Nothing here waits for the app, whatever it does, and no memory grows with what
//! it says: lines are short, a frame counts once until it was taken, and tell may keep the thread that reads waiting.
use crate::apps::Entry;
use crate::touch::Touch;
use crate::ui::{H, W};
use crate::Screen;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use std::{fs, ptr, thread};

pub const TOP: usize = 92; // below the header
const WIDTH: usize = W as usize;
pub const HEIGHT: usize = H as usize - TOP;
const LINE: usize = WIDTH * 4;
const WAITING: usize = 256; // lines the app has not read yet; then fingers that only move are left out
const FULL: usize = 4096; // then everything is
const LONGEST: usize = 64; // of a line from the app

pub type Tell = Arc<dyn Fn(u32, Event) -> bool + Send + Sync>;

#[derive(Debug, PartialEq)]
pub enum Event {
    Frame,
    Keyboard(bool),
    Exit(Option<String>), // None: it ended by itself and well
}

extern "C" {
    fn memfd_create(name: *const u8, flags: u32) -> i32;
    fn fcntl(fd: i32, what: i32, ...) -> i32;
    fn mmap(at: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut u8;
    fn munmap(at: *mut u8, len: usize) -> i32;
    fn setsid() -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
}

/// The picture: WIDTH x HEIGHT pixels of 4 bytes, B G R X.
struct Picture {
    at: *mut u8,
    fd: OwnedFd,
}

impl Picture {
    fn new() -> io::Result<Picture> {
        let fd = unsafe { memfd_create(b"picture\0".as_ptr(), 3) }; // MFD_CLOEXEC | MFD_ALLOW_SEALING
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let f = unsafe { fs::File::from_raw_fd(fd) };
        f.set_len((LINE * HEIGHT) as u64)?;
        // The app cannot make it shorter: reading past its end would end statusd (F_ADD_SEALS: seal, shrink, grow)
        if unsafe { fcntl(fd, 1033, 7) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let at = unsafe { mmap(ptr::null_mut(), LINE * HEIGHT, 1, 1, fd, 0) }; // PROT_READ, MAP_SHARED
        if at as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(Picture { at, fd: f.into() })
    }

    fn paint(&self, sc: &mut Screen, lines: usize) {
        let n = LINE.min(sc.w * 4);
        for y in 0..lines.min(HEIGHT).min(sc.h.saturating_sub(TOP)) {
            let to = &mut sc.buf[(TOP + y) * sc.stride..][..n];
            // The app may write at the same time: then it is a wrong pixel, no more
            unsafe { ptr::copy_nonoverlapping(self.at.add(y * LINE), to.as_mut_ptr(), n) };
        }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe { munmap(self.at, LINE * HEIGHT) };
    }
}

pub struct Window {
    pub app: Entry,
    run: u32,
    group: i32, // its processes; 0: none was started
    gone: Arc<AtomicBool>,
    to: mpsc::Sender<String>,
    waiting: Arc<AtomicUsize>,
    picture: Option<Picture>,
    asked: Arc<AtomicBool>, // it drew a frame that was not taken yet
    pub painted: bool, // its first frame was taken
    seen: usize, // how much of the picture was to be seen then
    pub keyboard: bool,
    sent: String, // what of the text field went to the app
    finger: bool, // it went down on the picture
    pub ended: Option<String>, // why, when it ended by itself
}

/// Calls each with every line of r; a line that is too long is left out.
fn lines(mut r: impl Read, mut each: impl FnMut(&str) -> bool) {
    let (mut b, mut l, mut long) = ([0u8; 1024], Vec::with_capacity(LONGEST), false);
    while let Ok(n @ 1..) = r.read(&mut b) {
        for c in &b[..n] {
            if *c == b'\n' {
                if !long && !each(String::from_utf8_lossy(&l).trim_end()) {
                    return;
                }
                l.clear();
                long = false;
            } else if l.len() < LONGEST {
                l.push(*c);
            } else {
                long = true;
            }
        }
    }
}

impl Window {
    /// run tells its events from those of the apps before. tell returns false to stop.
    pub fn start(app: Entry, run: u32, tell: Tell) -> Window {
        let (to, rx) = mpsc::channel();
        let mut w = Window { app, run, group: 0, gone: Arc::default(), to, waiting: Arc::default(), picture: None, asked: Arc::default(),
            painted: false, seen: 0, keyboard: false, sent: String::new(), finger: false, ended: None };
        if let Err(e) = w.spawn(rx, tell) {
            w.ended = Some(e);
        }
        w
    }

    fn spawn(&mut self, rx: mpsc::Receiver<String>, tell: Tell) -> Result<(), String> {
        if let Some(w) = &self.app.wrong {
            return Err(w.clone());
        }
        let picture = Picture::new().map_err(|e| format!("picture: {e}"))?;
        let fd = picture.fd.as_raw_fd();
        let mut c = self.app.command()?;
        c.env("PATH", crate::claude::PATH).env("LANG", "C.UTF-8").env("APP_FD", fd.to_string())
            .env("APP_WIDTH", WIDTH.to_string()).env("APP_HEIGHT", HEIGHT.to_string()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        unsafe {
            // A group of its own, and the picture stays open in it (F_SETFD without FD_CLOEXEC)
            c.pre_exec(move || if setsid() < 0 || fcntl(fd, 2, 0) < 0 { Err(io::Error::last_os_error()) } else { Ok(()) })
        };
        let mut child = c.spawn().map_err(|e| e.to_string())?;
        self.group = child.id() as i32;
        let (mut stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let waiting = self.waiting.clone();
        small("app in", move || {
            for l in rx {
                waiting.fetch_sub(1, Ordering::SeqCst);
                let l: String = l;
                if stdin.write_all(l.as_bytes()).is_err() {
                    break;
                }
            }
        });
        let (run, gone, asked) = (self.run, self.gone.clone(), self.asked.clone());
        small("app out", move || {
            lines(stdout, |l| match l {
                "frame" => asked.swap(true, Ordering::SeqCst) || tell(run, Event::Frame),
                "keyboard on" => tell(run, Event::Keyboard(true)),
                "keyboard off" => tell(run, Event::Keyboard(false)),
                _ => true,
            });
            let s = child.wait();
            gone.store(true, Ordering::SeqCst);
            tell(run, Event::Exit(match s {
                Ok(s) if s.success() => None,
                Ok(s) => Some(s.to_string()),
                Err(e) => Some(e.to_string()),
            }));
        });
        self.picture = Some(picture);
        self.send(format!("size {WIDTH} {HEIGHT}"));
        Ok(())
    }

    fn send(&self, line: String) {
        let n = self.waiting.load(Ordering::SeqCst);
        if self.picture.is_some() && n < if line.starts_with("move") { WAITING } else { FULL } {
            self.waiting.fetch_add(1, Ordering::SeqCst);
            let _ = self.to.send(line + "\n");
        }
    }

    /// How much of the picture is to be seen.
    pub fn height(&self) -> usize {
        if self.keyboard { crate::cli::KEYS_Y as usize - crate::cli::OFFERS_H as usize - TOP } else { HEIGHT }
    }

    /// True: the finger is the app's.
    pub fn touch(&mut self, t: Touch) -> bool {
        let (Touch::Down(x, y) | Touch::Move(x, y) | Touch::Up(x, y)) = t;
        let (y, h) = (y - TOP as f32, self.height() as f32);
        if let Touch::Down(..) = t {
            self.finger = self.ended.is_none() && (0.0..h).contains(&y);
        }
        if !self.finger {
            return false;
        }
        let what = match t { Touch::Down(..) => "down", Touch::Move(..) => "move", Touch::Up(..) => "up" };
        self.send(format!("{what} {} {}", x.clamp(0.0, W - 1.0) as i32, y.clamp(0.0, h - 1.0) as i32));
        self.finger &= !matches!(t, Touch::Up(..));
        true
    }

    /// Returns whether the page has to be drawn.
    pub fn event(&mut self, run: u32, e: Event) -> bool {
        if run != self.run {
            return false;
        }
        match e {
            Event::Frame => {}
            Event::Keyboard(on) => {
                self.keyboard = on;
                self.sent.clear();
                self.send(format!("size {WIDTH} {}", self.height()));
            }
            Event::Exit(why) => {
                self.ended = Some(why.unwrap_or_default());
                (self.keyboard, self.painted, self.picture) = (false, false, None);
            }
        }
        true
    }

    /// The text field holds this now: tell the app what changed.
    pub fn text(&mut self, new: &str) {
        let same: usize = self.sent.chars().zip(new.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
        let gone = self.sent[same..].chars().count();
        if gone > 0 {
            self.send(format!("erase {gone}"));
        }
        if same < new.len() {
            self.send(format!("type {}", &new[same..]));
        }
        self.sent = new.into();
    }

    /// A letter while there is no Telex yet.
    pub fn letter(&mut self, c: char) {
        self.send(format!("type {c}"));
    }

    /// Delete before the text that is known here.
    pub fn erase(&mut self) {
        self.send("erase 1".into());
    }

    /// A new line, or done: the app knows. The text field starts anew.
    pub fn enter(&mut self) {
        self.send("enter".into());
        self.sent.clear();
    }

    /// Draws a new frame, if there is one, over the one before. False: there never was one.
    pub fn paint(&mut self, sc: &mut Screen) -> bool {
        let h = self.height();
        // First no longer asked, then painted: a frame that comes meanwhile is asked for again
        if let Some(p) = self.picture.as_ref().filter(|_| self.asked.swap(false, Ordering::SeqCst)) {
            p.paint(sc, h);
            self.painted = true;
            self.send("shown".into());
        } else if self.painted && h > self.seen {
            sc.blank(TOP + self.seen, TOP + h); // the keyboard was there
        }
        self.seen = h;
        self.painted
    }

    /// The memory of its first process in MB: what is resident, and how much of that is its own.
    pub fn memory(&self) -> Option<(f64, f64)> {
        let s = fs::read_to_string(format!("/proc/{}/status", self.group)).ok()?;
        let of = |n: &str| s.lines().find_map(|l| l.strip_prefix(n))?.trim().strip_suffix(" kB")?.parse::<f64>().ok();
        Some((of("VmRSS:")? / 1024.0, of("RssAnon:")? / 1024.0))
    }

    /// The last lines it wrote to stderr.
    pub fn log(&self) -> String {
        let path = format!("{}/app.log", self.app.dir);
        let mut s = Vec::new();
        if let Some(mut f) = fs::symlink_metadata(&path).ok().filter(|m| m.is_file()).and_then(|_| fs::File::open(&path).ok()) {
            let _ = f.seek(SeekFrom::End(-4096)); // a shorter one is read from its start
            let _ = f.take(4096).read_to_end(&mut s);
        }
        let s = String::from_utf8_lossy(&s);
        let l: Vec<&str> = s.trim_end().lines().collect();
        l[l.len().saturating_sub(8)..].join("\n")
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let (group, gone) = (self.group, self.gone.clone());
        if group > 0 && !gone.load(Ordering::SeqCst) {
            unsafe { kill(-group, 15) };
            small("app end", move || {
                for _ in 0..20 {
                    thread::sleep(Duration::from_millis(100));
                    if gone.load(Ordering::SeqCst) {
                        return;
                    }
                }
                unsafe { kill(-group, 9) };
            });
        }
    }
}

/// A thread that needs little.
fn small(name: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = thread::Builder::new().name(name.into()).stack_size(64 * 1024).spawn(f) {
        eprintln!("statusd: {name}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::tests::Place;
    use std::time::Instant;

    const LONG: Duration = Duration::from_secs(5);

    /// An app that is this shell script.
    fn app(p: &Place, script: &str) -> Entry {
        p.app("x", r#"{"run": "sh ./run"}"#);
        fs::write(format!("{}/x/run", p.0), script).unwrap();
        let mut e = crate::apps::load(&format!("{}/x", p.0));
        assert_eq!(e.wrong.take(), None);
        e
    }
    fn start(e: Entry) -> (Window, mpsc::Receiver<(u32, Event)>) {
        let (tx, rx) = mpsc::channel();
        (Window::start(e, 7, Arc::new(move |r, e| tx.send((r, e)).is_ok())), rx)
    }
    fn screen() -> Screen {
        Screen { w: 720, h: 1280, stride: 2880, buf: vec![9; 2880 * 1280] }
    }
    fn wait(what: &str, mut is: impl FnMut() -> bool) {
        let end = Instant::now() + LONG;
        while !is() {
            assert!(Instant::now() < end, "{what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_picture_and_a_finger() {
        let p = Place::new("picture");
        // It fills the first lines of the picture, and writes down what it is told. Opened with <>: > would make it shorter
        let (mut w, rx) = start(app(&p, "head -c 5760 /dev/zero | tr '\\0' '\\377' 1<>/proc/self/fd/$APP_FD; echo nonsense; echo frame; echo frame\n\
            while read -r l; do echo \"$l\" >> told; done"));
        let mut sc = screen();
        assert_eq!(rx.recv_timeout(LONG).unwrap(), (7, Event::Frame));
        assert!(w.event(7, Event::Frame) && !w.event(6, Event::Frame) && w.paint(&mut sc));
        let at = |sc: &Screen, y: usize| sc.buf[y * 2880];
        assert_eq!((at(&sc, TOP - 1), at(&sc, TOP), at(&sc, TOP + 1), at(&sc, TOP + 2), at(&sc, 1279)), (9, 255, 255, 0, 0));
        assert!(!w.touch(Touch::Down(300.0, 50.0)) && !w.touch(Touch::Up(300.0, 500.0))); // the header
        assert!(w.touch(Touch::Down(300.4, 192.0)) && w.touch(Touch::Move(900.0, 20.0)) && w.touch(Touch::Up(5.0, 2000.0)));
        w.event(7, Event::Keyboard(true));
        assert!(!w.touch(Touch::Down(300.0, 900.0))); // a key
        for t in ["v", "vi", "viê", "việt n"] {
            w.text(t);
        }
        w.enter();
        w.text("a");
        w.erase();
        let told = || fs::read_to_string(format!("{}/x/told", p.0)).unwrap_or_default();
        let all = "size 720 1188\nshown\ndown 300 100\nmove 719 0\nup 5 1187\nsize 720 706\ntype v\ntype i\ntype ê\nerase 1\ntype ệt n\nenter\ntype a\nerase 1\n";
        wait("all told", || told().len() >= all.len());
        assert_eq!(told(), all);
    }
    #[test]
    fn it_ends_when_it_is_left() {
        let p = Place::new("left");
        // One that does not want to end, with a child of its own
        let (w, rx) = start(app(&p, "trap '' TERM; sleep 1000 & echo $! > pids; echo $$ >> pids; echo frame; while :; do wait; sleep 1; done"));
        assert_eq!(rx.recv_timeout(LONG).unwrap().1, Event::Frame);
        let pids = fs::read_to_string(format!("{}/x/pids", p.0)).unwrap();
        let t = Instant::now();
        drop(w);
        assert!(t.elapsed() < Duration::from_millis(100)); // nobody waits for it
        let alive = |p: &str| fs::read_to_string(format!("/proc/{p}/stat")).is_ok_and(|s| !s.contains(") Z"));
        wait("all gone", || !pids.lines().any(alive));
    }
    #[test]
    fn it_ends_by_itself() {
        let p = Place::new("itself");
        let (mut w, rx) = start(app(&p, "yes | head -c 100000 >&2; echo; echo oh >&2; echo no >&2; exit 3"));
        let (run, e) = rx.recv_timeout(LONG).unwrap();
        assert!(w.event(run, e) && w.ended.as_ref().unwrap().contains('3'));
        assert_eq!(w.log(), "y\ny\ny\ny\ny\ny\noh\nno");
        assert!(!w.touch(Touch::Down(300.0, 300.0)) && !w.paint(&mut screen()));
        let (_w, rx) = start(app(&p, "exit 0"));
        assert_eq!(rx.recv_timeout(LONG).unwrap().1, Event::Exit(None));
        let (_w, rx) = start(Entry { run: "./none".into(), ..app(&p, "") });
        assert!(matches!(rx.recv_timeout(LONG).unwrap().1, Event::Exit(Some(_))));
    }
    #[test]
    fn nothing_waits_for_it() {
        let p = Place::new("deaf");
        let (mut w, rx) = start(app(&p, "sleep 1000"));
        let t = Instant::now();
        w.touch(Touch::Down(300.0, 300.0));
        for i in 0..200_000 {
            w.touch(Touch::Move(i as f32 % 700.0, 300.0));
        }
        assert!(w.touch(Touch::Up(300.0, 300.0)));
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        assert!(w.waiting.load(Ordering::SeqCst) <= WAITING + 2);
        assert!(rx.try_recv().is_err());
        drop(w);
        // One that never stops talking: a frame counts once
        let (mut w, rx) = start(app(&p, "yes frame & yes | tr -d '\\n'"));
        assert_eq!(rx.recv_timeout(LONG).unwrap().1, Event::Frame);
        thread::sleep(Duration::from_millis(200));
        assert!(rx.try_recv().is_err());
        assert!(w.paint(&mut screen()));
        assert_eq!(rx.recv_timeout(LONG).unwrap().1, Event::Frame);
    }
    #[test]
    fn the_picture_keeps_its_size() {
        let p = Place::new("size");
        let (mut w, rx) = start(app(&p, "(: > /proc/self/fd/$APP_FD); truncate -s 10 /proc/self/fd/$APP_FD; echo frame; cat"));
        assert_eq!(rx.recv_timeout(LONG).unwrap().1, Event::Frame);
        assert!(w.paint(&mut screen())); // it would not come back from this
    }
}
