//! An app for statusd's home screen that draws itself: a picture 720 wide, fingers, and a keyboard with Telex.
//! It draws straight into the memory statusd shows, so an app needs about 1 MB of its own. ../HUONG-DAN.md has the rest.
//!
//! ```no_run
//! use app::{App, Event, BG, WHITE};
//! let mut a = App::new();
//! loop {
//!     a.clear(BG);
//!     a.centered(360.0, 300.0, 60.0, "Xin chào", WHITE);
//!     a.show();
//!     if a.next().is_none() {
//!         break;
//!     }
//! }
//! ```
use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, Write};
use std::os::fd::AsRawFd;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

pub type Color = (u8, u8, u8); // red, green, blue
pub type Rect = (f32, f32, f32, f32); // x, y, width, height
pub const WIDTH: f32 = 720.0;
pub const BG: Color = (12, 12, 16);
pub const PANEL: Color = (30, 30, 38);
pub const PRESSED: Color = (75, 75, 92);
pub const WHITE: Color = (235, 235, 235);
pub const GREY: Color = (140, 140, 140);
pub const BLUE: Color = (110, 170, 255);
pub const GREEN: Color = (90, 220, 120);
pub const YELLOW: Color = (240, 200, 80);
pub const RED: Color = (240, 90, 80);

const FONT: &str = "/usr/share/fonts/inter/InterVariable.ttf";
const MOST: usize = 600; // drawn characters that are kept

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Down(f32, f32),
    Move(f32, f32),
    Up(f32, f32),
    /// Typed: put it at the end of the text.
    Type(String),
    /// Take this many characters from the end of the text. Telex does it: "a", then erase 1 and type "á".
    Erase(usize),
    Enter,
    /// App::height changed: the keyboard came or went. Draw again.
    Size,
    /// Nothing happened for as long as App::wait was told.
    Time,
}

extern "C" {
    fn mmap(at: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut u8;
}

/// write: shared with statusd; otherwise only read.
fn map(fd: i32, len: usize, write: bool) -> *mut u8 {
    let at = unsafe { mmap(std::ptr::null_mut(), len, if write { 3 } else { 1 }, if write { 1 } else { 2 }, fd, 0) };
    if at as isize == -1 {
        fail(&format!("mmap: {}", std::io::Error::last_os_error()));
    }
    at
}

fn fail(why: &str) -> ! {
    eprintln!("{why}");
    std::process::exit(1)
}

struct Glyph {
    x: i32, // from the pen
    y: i32,
    w: usize,
    cover: Vec<u8>,
}

pub struct App {
    /// How much is to be seen: less while the keyboard is open. Nothing is drawn below.
    pub height: f32,
    full: usize, // lines of the picture
    picture: *mut u8,
    rx: mpsc::Receiver<String>,
    queue: VecDeque<Event>,
    over: bool,
    shown: bool, // the last frame was taken
    font: FontRef<'static>,
    glyphs: HashMap<(char, u32), Glyph>,
}

impl App {
    /// Call it first. The program must have been started by statusd (or statusd --try).
    #[allow(clippy::new_without_default)]
    pub fn new() -> App {
        let number = |n: &str| std::env::var(n).ok().and_then(|v| v.parse::<usize>().ok());
        let (Some(fd), Some(full), Some(720)) = (number("APP_FD"), number("APP_HEIGHT"), number("APP_WIDTH")) else {
            fail("statusd starts this program: statusd --try DIRECTORY, or its icon on the home screen");
        };
        let font = std::fs::File::open(FONT).and_then(|f| Ok((f.as_raw_fd(), f.metadata()?.len() as usize, f)));
        let (at, len) = match &font {
            Ok((fd, len, _)) => (map(*fd, *len, false), *len),
            Err(e) => fail(&format!("{FONT}: {e}")),
        };
        let font = FontRef::try_from_slice(unsafe { std::slice::from_raw_parts(at, len) }).unwrap_or_else(|e| fail(&format!("{FONT}: {e}")));
        let (tx, rx) = mpsc::channel();
        let read = move || {
            for l in std::io::stdin().lock().lines() {
                if l.is_err() || tx.send(l.unwrap_or_default()).is_err() {
                    break;
                }
            }
        };
        std::thread::Builder::new().stack_size(64 * 1024).spawn(read).unwrap_or_else(|e| fail(&e.to_string()));
        App { height: full as f32, full, picture: map(fd as i32, WIDTH as usize * 4 * full, true), rx, queue: VecDeque::new(), over: false, shown: true,
            font, glyphs: HashMap::new() }
    }

    /// Waits for what happens next. None: the page was closed, and the program has to end.
    /// (statusd also ends it with SIGTERM: save what must be kept when it changes, not at the end.)
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<Event> {
        self.until(None)
    }

    /// The same, but with Event::Time when nothing happened for this long.
    pub fn wait(&mut self, time: Duration) -> Option<Event> {
        self.until(Some(Instant::now() + time))
    }

    fn until(&mut self, end: Option<Instant>) -> Option<Event> {
        loop {
            while let Ok(l) = self.rx.try_recv() {
                self.hear(&l);
            }
            if let Some(e) = self.queue.pop_front() {
                return Some(e);
            }
            if self.over {
                return None;
            }
            let l = match end {
                None => self.rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(t) => self.rx.recv_timeout(t.saturating_duration_since(Instant::now())),
            };
            match l {
                Ok(l) => self.hear(&l),
                Err(RecvTimeoutError::Timeout) => return Some(Event::Time),
                Err(_) => self.over = true,
            }
        }
    }

    /// A line from statusd.
    fn hear(&mut self, l: &str) {
        let (what, rest) = l.split_once(' ').unwrap_or((l, "")); // not trimmed: a space may have been typed
        let mut n = rest.split(' ').map(|n| n.parse::<f32>().unwrap_or(0.0));
        let mut two = || (n.next().unwrap_or(0.0), n.next().unwrap_or(0.0));
        let e = match what {
            "down" => { let (x, y) = two(); Event::Down(x, y) }
            "up" => { let (x, y) = two(); Event::Up(x, y) }
            "move" => {
                let (x, y) = two();
                if let Some(Event::Move(a, b)) = self.queue.back_mut() {
                    (*a, *b) = (x, y); // only where it is now counts
                    return;
                }
                Event::Move(x, y)
            }
            "type" => Event::Type(rest.into()),
            "erase" => Event::Erase(two().0 as usize),
            "enter" => Event::Enter,
            "size" => {
                let h = two().1.min(self.full as f32);
                if h == self.height {
                    return;
                }
                self.height = h;
                Event::Size
            }
            "shown" => return self.shown = true,
            _ => return, // of a newer statusd
        };
        self.queue.push_back(e);
    }

    /// The picture is done: show it. Returns when statusd took it, so the next one can be drawn.
    pub fn show(&mut self) {
        self.shown = false;
        say("frame");
        let end = Instant::now() + Duration::from_secs(1);
        while !self.shown && !self.over {
            match self.rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(l) => self.hear(&l),
                Err(RecvTimeoutError::Timeout) => return,
                Err(_) => self.over = true,
            }
        }
    }

    /// Opens or closes the keyboard. Event::Size tells when it is there.
    pub fn keyboard(&mut self, on: bool) {
        say(if on { "keyboard on" } else { "keyboard off" });
    }

    // Drawing. Nothing is seen before show().

    pub fn clear(&mut self, c: Color) {
        self.rect((0.0, 0.0, WIDTH, self.height), c);
    }

    fn line_of(&mut self, y: usize, x: usize, n: usize) -> &mut [u8] {
        debug_assert!(y < self.full && x + n <= WIDTH as usize);
        unsafe { std::slice::from_raw_parts_mut(self.picture.add((y * WIDTH as usize + x) * 4), n * 4) }
    }

    /// The pixels of a box that are in the picture: x, y, x end, y end.
    fn cut(&self, r: Rect) -> (usize, usize, usize, usize) {
        let c = |v: f32, max: f32| v.clamp(0.0, max) as usize;
        (c(r.0.floor(), WIDTH), c(r.1.floor(), self.height), c((r.0 + r.2).ceil(), WIDTH), c((r.1 + r.3).ceil(), self.height))
    }

    pub fn rect(&mut self, r: Rect, c: Color) {
        let (x, y, x1, y1) = self.cut((r.0.round(), r.1.round(), r.2.round(), r.3.round()));
        if x < x1 {
            let l = [c.2, c.1, c.0, 0].repeat(x1 - x);
            (y..y1).for_each(|y| self.line_of(y, x, x1 - x).copy_from_slice(&l));
        }
    }

    /// Mixes the colour into a pixel; a from 0 to 1.
    pub fn dot(&mut self, x: i32, y: i32, c: Color, a: f32) {
        if a > 0.0 && x >= 0 && y >= 0 && x < WIDTH as i32 && y < self.height as i32 {
            let p = self.line_of(y as usize, x as usize, 1);
            for (p, c) in p.iter_mut().zip([c.2, c.1, c.0]) {
                *p = (*p as f32 + (c as f32 - *p as f32) * a.min(1.0)).round() as u8;
            }
        }
    }

    /// Any shape in a box, with smooth edges. d: how far a point is from the shape's edge, negative inside.
    pub fn shape(&mut self, r: Rect, c: Color, d: impl Fn(f32, f32) -> f32) {
        let (x0, y0, x1, y1) = self.cut(r);
        for y in y0..y1 {
            for x in x0..x1 {
                self.dot(x as i32, y as i32, c, 0.5 - d(x as f32 + 0.5, y as f32 + 0.5));
            }
        }
    }

    /// A box with round corners.
    pub fn round(&mut self, r: Rect, radius: f32, c: Color) {
        let (cx, cy, rad) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0, radius.min(r.2 / 2.0).min(r.3 / 2.0));
        self.shape(r, c, |x, y| {
            let (dx, dy) = ((x - cx).abs() - r.2 / 2.0 + rad, (y - cy).abs() - r.3 / 2.0 + rad);
            dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - rad
        });
    }

    pub fn circle(&mut self, x: f32, y: f32, radius: f32, c: Color) {
        self.round((x - radius, y - radius, radius * 2.0, radius * 2.0), radius, c);
    }

    /// A line with round ends.
    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), thick: f32, c: Color) {
        let (r, dx, dy) = (thick / 2.0, b.0 - a.0, b.1 - a.1);
        let long = (dx * dx + dy * dy).max(0.001);
        let area = (a.0.min(b.0) - r, a.1.min(b.1) - r, dx.abs() + thick, dy.abs() + thick);
        self.shape(area, c, |x, y| {
            let t = (((x - a.0) * dx + (y - a.1) * dy) / long).clamp(0.0, 1.0);
            (x - a.0 - t * dx).hypot(y - a.1 - t * dy) - r
        });
    }

    fn scale(&self, px: f32) -> PxScale {
        PxScale::from(px * self.font.height_unscaled() / self.font.units_per_em().unwrap_or(2048.0))
    }

    /// How wide the text will be.
    pub fn width(&self, px: f32, s: &str) -> f32 {
        let f = self.font.as_scaled(self.scale(px));
        s.chars().map(|c| f.h_advance(f.glyph_id(c))).sum()
    }

    /// Text with its left end at x; y is the line the letters stand on, px their size. Pictures (emoji) are not in the font.
    pub fn text(&mut self, mut x: f32, y: f32, px: f32, s: &str, color: Color) {
        let scale = self.scale(px);
        for c in s.chars() {
            let key = (c, px.to_bits());
            if !self.glyphs.contains_key(&key) {
                let mut g = Glyph { x: 0, y: 0, w: 1, cover: Vec::new() };
                if let Some(o) = self.font.outline_glyph(self.font.glyph_id(c).with_scale_and_position(scale, point(0.0, 0.0))) {
                    let b = o.px_bounds();
                    (g.x, g.y, g.w) = (b.min.x as i32, b.min.y as i32, (b.width() as usize).max(1));
                    o.draw(|_, _, v| g.cover.push((v * 255.0) as u8)); // row by row
                }
                if self.glyphs.len() >= MOST {
                    self.glyphs.clear();
                }
                self.glyphs.insert(key, g);
            }
            let g = self.glyphs.remove(&key).unwrap_or(Glyph { x: 0, y: 0, w: 1, cover: Vec::new() });
            for (i, v) in g.cover.iter().enumerate() {
                self.dot(x.round() as i32 + g.x + (i % g.w) as i32, y.round() as i32 + g.y + (i / g.w) as i32, color, *v as f32 / 255.0);
            }
            self.glyphs.insert(key, g);
            x += self.font.as_scaled(scale).h_advance(self.font.glyph_id(c));
        }
    }

    /// Text with its middle at x.
    pub fn centered(&mut self, x: f32, y: f32, px: f32, s: &str, c: Color) {
        self.text(x - self.width(px, s) / 2.0, y, px, s, c);
    }

    /// The text in lines that are at most this wide, broken at spaces where it can be.
    pub fn wrap(&self, px: f32, s: &str, max: f32) -> Vec<String> {
        let mut out = Vec::new();
        for p in s.split('\n') {
            let (mut l, mut w) = (String::new(), 0.0);
            for c in p.chars() {
                l.push(c);
                w += self.width(px, c.encode_utf8(&mut [0; 4]));
                if w > max && c != ' ' && l.chars().count() > 1 {
                    let at = l.trim_end().rfind(' ').map_or(l.len() - c.len_utf8(), |i| i + 1);
                    let rest = l.split_off(at);
                    out.push(std::mem::replace(&mut l, rest));
                    w = self.width(px, &l);
                }
            }
            out.push(l);
        }
        out
    }

    /// A box with text in its middle. inside() tells whether a finger is on it.
    pub fn button(&mut self, r: Rect, label: &str, held: bool) {
        self.round(r, 20.0, if held { PRESSED } else { PANEL });
        let px = (r.3 * 0.42).min(40.0);
        self.centered(r.0 + r.2 / 2.0, r.1 + r.3 / 2.0 + px * 0.36, px, label, WHITE);
    }
}

pub fn inside(r: Rect, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

/// A change of typed text: Type, Erase, and Enter as a new line. True: it was one.
pub fn edit(text: &mut String, e: &Event) -> bool {
    match e {
        Event::Type(s) => text.push_str(s),
        Event::Erase(n) => (0..*n).for_each(|_| { text.pop(); }),
        Event::Enter => text.push('\n'),
        _ => return false,
    }
    true
}

/// A line for statusd. It is gone: so is this program.
fn say(l: &str) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{l}").and_then(|_| out.flush()).is_err() {
        std::process::exit(0);
    }
}
