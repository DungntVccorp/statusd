//! A page with a program on a terminal, drawn as it is: the installed `claude`, a shell, or an app (apps.rs). Nothing here depends on what
//! it shows, so it can be updated freely; only the dot on Claude's icon takes hints from its title and a hook.
//! pty.rs runs it, ui.rs has the keyboard and the PIN.
use crate::apps::{self, Entry};
use crate::claude::{DIR, HOME, PATH};
use crate::hear::{self, Hear};
use crate::ime::{Ime, Words};
use crate::pty::{Event, Pty};
use crate::ui::{centered, inside, microphone, round, scale, text, typeface, Rect, H, PANEL, PRESSED, Typeface, W};
use crate::{Rgb, Screen, BG, BLUE, GREEN, GREY, RED, WHITE, YELLOW};
use ab_glyph::{point, Font, ScaleFont};
use alacritty_terminal::event::{Event as Said, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor, Rgb as Rgb8};
use std::collections::HashMap;
use std::process::Command;
use std::sync::{mpsc, Arc};
use std::time::Instant;
use std::fs;

const MONO: &str = "/usr/share/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf";
const BOLD: &str = "/usr/share/fonts/jetbrains-mono/JetBrainsMono-Bold.ttf";
const OTHER: &str = "/usr/local/share/statusd/DejaVuSans.ttf"; // for the signs the first two lack
const ZOOM: &str = "/var/lib/statusd/zoom";
const HEAR: &str = "/usr/local/bin/hear"; // speech to text; STATUSD_HEAR says otherwise
// The hook makes this file when Claude Code asks for permission. Claude Code does not run as root here,
// so the service makes the directory and gives it to that user.
const ASKS: &str = "/run/statusd/claude.ask";
// Starts the installed claude as its user, with the token of /opt/work/.env; arguments go on to claude.
const START: &str = "/opt/work/start_claude.command";

/// What runs on the page.
#[derive(Clone, PartialEq, Debug)]
pub enum Program {
    Claude,
    Shell,
    Own(Option<Box<Entry>>), // None: no app is open
}

impl Program {
    fn name(&self) -> &str {
        match self {
            Program::Claude => "Claude Code",
            Program::Shell => "Terminal",
            Program::Own(e) => e.as_ref().map_or("", |e| &e.name),
        }
    }

    fn command(&self, ask_file: &str) -> Result<Command, String> {
        let mut c = match self {
            Program::Claude => {
                let hook = format!(r#"{{"hooks":{{"PermissionRequest":[{{"hooks":[{{"type":"command","command":": > {ask_file}"}}]}}]}}}}"#);
                let mut c = Command::new(std::env::var("STATUSD_CLAUDE").unwrap_or(START.into()));
                c.args(["--settings", &hook]).env("HOME", HOME).env("SHELL", "/bin/sh").current_dir(DIR);
                apps::child(&mut c, b"0", false);
                c
            }
            Program::Shell => {
                let mut c = apps::as_user(LINE)?;
                apps::child(&mut c, b"0", false);
                c
            }
            Program::Own(e) => e.as_ref().ok_or("không có app nào")?.command()?,
        };
        c.env("PATH", PATH).env("TERM", "xterm-256color").env("COLORTERM", "truecolor").env("LANG", "C.UTF-8");
        Ok(c)
    }
}

/// The user's own shell in their home directory. Not a login shell: /etc/profile would set another PATH, without claude.
const LINE: &str = "cd; exec \"$SHELL\"";

const CELLS: [usize; 6] = [12, 13, 15, 16, 18, 20]; // cell widths: 60, 55, 48, 45, 40, 36 columns
const TOP: f32 = 92.0; // below the header
const ROW_H: f32 = 76.0; // Esc, Tab, ...
pub const OFFERS_H: f32 = 66.0;
pub const KEY_H: f32 = 104.0;
pub const KEYS_Y: f32 = H - 4.0 * KEY_H;
// From the top: the terminal, the suggested words, the row with Esc, the keys. The row sits on the keys, with no
// gap when nothing is suggested.
pub const OFFERS_Y: f32 = KEYS_Y - ROW_H - OFFERS_H;
pub const SMALLER: Rect = (500.0, 8.0, 100.0, 76.0);
pub const LARGER: Rect = (608.0, 8.0, 100.0, 76.0);

pub type Tell = Arc<dyn Fn(u32, Event) -> bool + Send + Sync>;
pub type TellHeard = Arc<dyn Fn(u32, hear::Event) -> bool + Send + Sync>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Esc,
    Tab,
    BackTab,
    Ctrl,
    Left,
    Up,
    Down,
    Right,
    Mic,
}

const KEYS: [(Key, &str); 9] = [(Key::Esc, "Esc"), (Key::Tab, "Tab"), (Key::BackTab, "⇧Tab"), (Key::Ctrl, "Ctrl"),
    (Key::Left, "←"), (Key::Up, "↑"), (Key::Down, "↓"), (Key::Right, "→"), (Key::Mic, "")];

struct Size(usize, usize); // columns and rows

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.1
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn columns(&self) -> usize {
        self.0
    }
}

struct Say(mpsc::Sender<Said>);

impl EventListener for Say {
    fn send_event(&self, e: Said) {
        let _ = self.0.send(e);
    }
}

/// What is on the terminal.
struct Model {
    term: Term<Say>,
    vte: Processor,
    said: mpsc::Receiver<Said>,
    title: String,
}

/// The color with this number: 16 basic ones, a 6x6x6 cube, greys, then the text, the background and the cursor.
fn palette(i: usize) -> Rgb {
    const BASIC: [Rgb; 16] = [(40, 40, 48), (224, 85, 85), (90, 200, 110), (222, 184, 80), (95, 150, 245), (200, 120, 220), (80, 195, 205),
        (204, 204, 204), (118, 118, 128), (255, 115, 115), (125, 230, 140), (250, 215, 110), (130, 180, 255), (225, 155, 245), (115, 225, 235), (245, 245, 245)];
    let step = |v: usize| if v == 0 { 0 } else { (55 + 40 * v) as u8 };
    match i {
        0..=15 => BASIC[i],
        16..=231 => (step((i - 16) / 36), step((i - 16) / 6 % 6), step((i - 16) % 6)),
        232..=255 => [(8 + 10 * (i - 232)) as u8; 3].into(),
        257 => BG,
        259..=266 => dim(BASIC[i - 259]),
        268 => dim(WHITE),
        _ => WHITE,
    }
}

fn dim(c: Rgb) -> Rgb {
    let d = |a: u8, b: u8| ((a as u16 * 3 + b as u16 * 2) / 5) as u8;
    (d(c.0, BG.0), d(c.1, BG.1), d(c.2, BG.2))
}

impl Model {
    fn new(size: Size) -> Model {
        let (tx, said) = mpsc::channel();
        let config = Config { scrolling_history: 2000, kitty_keyboard: true, ..Config::default() };
        Model { term: Term::new(config, &size, Say(tx)), vte: Processor::new(), said, title: String::new() }
    }

    /// Returns the answers to what the program asked its terminal.
    fn feed(&mut self, b: &[u8]) -> Vec<u8> {
        self.vte.advance(&mut self.term, b);
        self.hear()
    }

    fn hear(&mut self) -> Vec<u8> {
        let mut out = String::new();
        while let Ok(e) = self.said.try_recv() {
            match e {
                Said::PtyWrite(s) => out += &s,
                Said::ColorRequest(i, say) => {
                    let (r, g, b) = palette(i);
                    out += &say(Rgb8 { r, g, b });
                }
                Said::Title(t) => self.title = t,
                Said::ResetTitle => self.title.clear(),
                _ => {}
            }
        }
        out.into_bytes()
    }

    fn color(&self, c: Color) -> Rgb {
        let i = match c {
            Color::Spec(c) => return (c.r, c.g, c.b),
            Color::Indexed(i) => i as usize,
            Color::Named(n) => n as usize,
        };
        self.term.colors()[i].map_or(palette(i), |c| (c.r, c.g, c.b))
    }

    fn has(&self, m: TermMode) -> bool {
        self.term.mode().intersects(m)
    }
}

/// The fonts at one size, with every character drawn so far.
struct Face {
    fonts: [Typeface; 3], // regular, bold, and one with more signs
    cells: HashMap<(char, bool, bool), Vec<u8>>,
    w: usize,
    h: usize,
}

/// Characters made of boxes, in eighths of the cell: left, top, right, bottom.
fn boxes(c: char) -> Option<Vec<(u8, u8, u8, u8)>> {
    let quarters = |n: u8| {
        let all = [(0, 0, 4, 4), (4, 0, 8, 4), (0, 4, 4, 8), (4, 4, 8, 8)];
        all.into_iter().enumerate().filter(|(i, _)| n >> i & 1 == 1).map(|q| q.1).collect()
    };
    Some(match c as u32 {
        0x2580 => vec![(0, 0, 8, 4)],
        n @ 0x2581..=0x2588 => vec![(0, 8 - (n - 0x2580) as u8, 8, 8)],
        n @ 0x2589..=0x258f => vec![(0, 0, 8 - (n - 0x2588) as u8, 8)],
        0x2590 => vec![(4, 0, 8, 8)],
        0x2594 => vec![(0, 0, 8, 1)],
        0x2595 => vec![(7, 0, 8, 8)],
        n @ 0x2596..=0x259f => quarters([4, 8, 1, 13, 9, 7, 11, 2, 6, 14][(n - 0x2596) as usize]),
        _ => return None,
    })
}

impl Face {
    fn load(w: usize) -> Option<Face> {
        let font = |p: &str| {
            let f = typeface(p);
            if f.is_none() {
                eprintln!("statusd: no {p}");
            }
            f
        };
        let h = (w as f32 * 2.0).round() as usize;
        Some(Face { fonts: [font(MONO)?, font(BOLD)?, font(OTHER)?], cells: HashMap::new(), w, h })
    }

    fn resize(&mut self, w: usize) {
        (self.w, self.h) = (w, w * 2);
        self.cells.clear();
    }

    /// Where letters stand, from the top of the cell.
    fn base(&self) -> f32 {
        let em = self.w as f32 / 0.6;
        (self.h as f32 - 1.32 * em) / 2.0 + 1.02 * em
    }

    /// Signs that no font here has, drawn as a distance: positive outside, in pixels.
    fn sign(&self, c: char) -> Option<Box<dyn Fn(f32, f32) -> f32>> {
        let (w, base) = (self.w as f32, self.base());
        let (cx, cy, r) = (w / 2.0, base - 0.62 * w, w * 0.42);
        let bar = move |x: f32, y: f32, l: f32, t: f32, r: f32, b: f32| (l - x).max(x - r).max(t - y).max(y - b);
        Some(match c {
            '⏺' => Box::new(move |x, y| (x - cx).hypot(y - cy) - r),
            '⏹' => Box::new(move |x, y| bar(x, y, cx - r, cy - r, cx + r, cy + r)),
            '⏸' => Box::new(move |x, y| bar(x, y, cx - r, cy - r, cx - r * 0.3, cy + r).min(bar(x, y, cx + r * 0.3, cy - r, cx + r, cy + r))),
            '⏵' => Box::new(move |x, y| (cx - r * 0.8 - x).max((x - cx) * 0.51 + (y - cy).abs() * 0.86 - r * 0.45)),
            '⎿' => Box::new(move |x, y| bar(x, y, cx - 1.0, 0.0, cx + 1.0, cy + 1.0).min(bar(x, y, cx - 1.0, cy - 1.0, w, cy + 1.0))),
            _ => return None,
        })
    }

    /// The font for a character; None: a box is drawn.
    fn font(&self, c: char, bold: bool) -> Option<usize> {
        [bold as usize, 0, 2].into_iter().find(|i| self.fonts[*i].glyph_id(c).0 != 0)
    }

    /// How much of each pixel of its cell the character covers.
    fn cell(&mut self, c: char, bold: bool, wide: bool) -> &[u8] {
        if !self.cells.contains_key(&(c, bold, wide)) {
            let v = self.make(c, bold, wide);
            self.cells.insert((c, bold, wide), v);
        }
        &self.cells[&(c, bold, wide)]
    }

    fn make(&self, c: char, bold: bool, wide: bool) -> Vec<u8> {
        let (w, h) = (if wide { self.w * 2 } else { self.w }, self.h);
        let mut out = vec![0u8; w * h];
        let mut each = |cover: &dyn Fn(f32, f32) -> f32| {
            for (i, o) in out.iter_mut().enumerate() {
                *o = (cover((i % w) as f32 + 0.5, (i / w) as f32 + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
            }
        };
        if let Some(b) = boxes(c) {
            let at = |v: u8, n: usize| (v as f32 * n as f32 / 8.0).round();
            each(&|x, y| b.iter().any(|b| x > at(b.0, w) && x < at(b.2, w) && y > at(b.1, h) && y < at(b.3, h)) as u8 as f32);
            return out;
        }
        if let Some(d) = self.sign(c) {
            each(&|x, y| 0.5 - d(x, y));
            return out;
        }
        let Some(i) = self.font(c, bold) else {
            let (w, h) = (w as f32, h as f32);
            each(&|x, y| (x > 2.0 && x < w - 2.0 && y > h * 0.2 && y < h * 0.8 && !(x > 3.5 && x < w - 3.5 && y > h * 0.2 + 1.5 && y < h * 0.8 - 1.5)) as u8 as f32);
            return out;
        };
        let f = &self.fonts[i];
        let mut px = self.w as f32 / 0.6;
        let mut x0 = 0.0;
        if i == 2 {
            // Not made for cells of one width: smaller if it must, and in the middle
            let a = f.as_scaled(scale(f, px)).h_advance(f.glyph_id(c));
            px *= (w as f32 / a.max(1.0)).min(1.0);
            x0 = ((w as f32 - f.as_scaled(scale(f, px)).h_advance(f.glyph_id(c))) / 2.0).max(0.0);
        }
        if let Some(o) = f.outline_glyph(f.glyph_id(c).with_scale_and_position(scale(f, px), point(x0, self.base().round()))) {
            let b = o.px_bounds();
            o.draw(|x, y, v| {
                let (x, y) = (b.min.x as i32 + x as i32, b.min.y as i32 + y as i32);
                if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                    out[y as usize * w + x as usize] = (v.min(1.0) * 255.0) as u8;
                }
            });
        }
        out
    }
}

/// Lay a character over what is there.
fn stamp(sc: &mut Screen, cover: &[u8], x: usize, y: usize, w: usize, c: Rgb) {
    for (row, line) in cover.chunks(w).enumerate() {
        let at = (y + row) * sc.stride + x * 4;
        let Some(to) = sc.buf.get_mut(at..at + w * 4) else { return };
        for (p, v) in to.chunks_mut(4).zip(line) {
            if *v > 0 {
                for (p, c) in p.iter_mut().zip([c.2, c.1, c.0]) {
                    *p = (*p as i32 + (c as i32 - *p as i32) * (*v as i32 + 1) / 256) as u8;
                }
            }
        }
    }
}

/// The keys that turn the old text before the cursor into the new one.
fn edit(old: &str, new: &str) -> Vec<u8> {
    let same: usize = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
    let mut out = vec![0x7f; old[same..].chars().count()];
    out.extend_from_slice(&new.as_bytes()[same..]);
    out
}

pub struct Cli {
    program: Program,
    tell: Option<Tell>,
    run: u32, // events of older runs are ignored
    pty: Option<Pty>,
    model: Model,
    face: Option<Face>,
    file: String, // keeps the zoom
    zoom: usize,
    pub ime: Option<Ime>, // None until the word lists are loaded
    telex: bool, // whether ime types Vietnamese, while there is none
    sent: String, // what of the text in ime went to the program
    pub ctrl: bool, // the next key goes with Ctrl
    pub typing: bool, // the keyboard is open
    visible: bool,
    dragged: i32, // lines, since the finger went down
    silent: bool, // it did not say anything yet
    ended: Option<String>,
    working: bool,
    asks: bool,
    ask_file: String, // ASKS
    unread: bool,
    tell_heard: Option<TellHeard>,
    hear_run: u32, // as run, for hear
    hear: Option<Hear>,
    level: Option<u8>, // how loud it is, while the microphone is on; it takes 0.2 s to come on
    reading: bool, // the recording is over, words may still come
    heard: String, // words not given to the program yet
    note: Option<&'static str>, // about the microphone
}

impl Cli {
    pub fn new(program: Program, file: &str) -> Cli {
        let zoom = fs::read_to_string(file).ok().and_then(|s| s.trim().parse().ok()).filter(|z| *z < CELLS.len()).unwrap_or(2);
        let telex = program == Program::Claude;
        let mut c = Cli { program, tell: None, run: 0, pty: None, model: Model::new(Size(1, 1)), face: None, file: file.into(), zoom, ime: None, telex,
            sent: String::new(), ctrl: false, typing: true, visible: false, dragged: 0, silent: true, ended: None, working: false, asks: false, ask_file: ASKS.into(), unread: false,
            tell_heard: None, hear_run: 0, hear: None, level: None, reading: false, heard: String::new(), note: None };
        let (w, h) = c.size();
        c.model = Model::new(Size(w, h)); // at once in its size: a grid that grows by one line takes memory for 1000
        c
    }

    /// The pages there are; CLAUDE, SHELL and OWN are their places.
    pub fn all() -> [Cli; 3] {
        let more = |p, name| Cli::new(p, &format!("{ZOOM}.{name}"));
        let mut all = [Cli::new(Program::Claude, ZOOM), more(Program::Shell, "shell"), more(Program::Own(None), "app")];
        all.iter_mut().for_each(Cli::end);
        all
    }

    /// What show() starts from now on.
    pub fn set_app(&mut self, e: Entry) {
        self.end();
        self.program = Program::Own(Some(Box::new(e)));
    }

    /// Unlike Claude and the shell, an app ends when its page is left; so does the memory this page took.
    pub fn end(&mut self) {
        if let Program::Own(app) = &mut self.program {
            *app = None;
            self.run += 1; // what it still says does not count
            (self.pty, self.ended, self.model) = (None, None, Model::new(Size(1, 1)));
            self.forget();
            (self.typing, self.telex) = (true, false);
            if let Some(i) = &mut self.ime {
                i.set_vi(false);
            }
            if let Some(f) = &mut self.face {
                f.cells = HashMap::new();
            }
        }
    }

    /// The word lists are loaded, or go again (None). Commands are no Vietnamese, so the shell starts without Telex.
    pub fn set_words(&mut self, w: Option<&Words>) {
        if let Some(i) = self.ime.take() {
            self.telex = i.vi;
        }
        self.sent.clear();
        self.ime = w.map(Ime::new);
        if let Some(i) = &mut self.ime {
            i.set_vi(self.telex);
        }
    }

    pub fn listen(&mut self, tell: Tell, heard: TellHeard) {
        (self.tell, self.tell_heard) = (Some(tell), Some(heard));
    }

    pub fn show(&mut self) {
        (self.visible, self.unread, self.ctrl) = (true, false, false);
        if self.face.is_none() {
            self.face = Face::load(CELLS[self.zoom]); // only now: a page that is never opened costs no memory
        }
        if self.pty.is_none() {
            self.start();
        }
    }

    pub fn hide(&mut self) {
        self.visible = false;
        self.deaf();
    }

    /// For the icon on the home screen.
    pub fn status(&self) -> (&'static str, Rgb) {
        if self.asks {
            ("Cần bạn trả lời", YELLOW)
        } else if self.working {
            ("Đang làm việc…", BLUE)
        } else if self.unread {
            ("Đã xong, có tin mới", GREEN)
        } else {
            ("Chạm để mở", GREY)
        }
    }

    fn start(&mut self) {
        let Some(tell) = self.tell.clone() else { return };
        self.run += 1;
        let run = self.run;
        if self.program == Program::Claude {
            let _ = fs::remove_file(&self.ask_file);
        }
        self.deaf();
        let size = self.size();
        self.model = Model::new(Size(size.0, size.1));
        self.forget();
        (self.silent, self.working, self.asks, self.ended) = (true, false, false, None);
        let start = |c| Pty::start(c, (size.0 as u16, size.1 as u16), move |e| tell(run, e)).map_err(|e| e.to_string());
        match self.program.command(&self.ask_file).and_then(start) {
            Ok(p) => self.pty = Some(p),
            Err(e) => self.ended = Some(e),
        }
    }

    pub fn event(&mut self, run: u32, e: Event) {
        if run != self.run {
            return;
        }
        match e {
            Event::Out(b) => {
                self.silent = false;
                let answers = self.model.feed(&b);
                self.write(answers);
                let was = self.working;
                // At rest the title starts with ✳, at work with a sign that moves
                self.working = self.program == Program::Claude && self.model.title.chars().next().is_some_and(|c| c != '✳' && !c.is_ascii());
                if self.working && !was {
                    self.asks = false; // it got its answer
                }
                self.unread |= was && !self.working && !self.visible;
            }
            Event::Exit(why) => {
                self.pty = None;
                self.deaf();
                (self.working, self.asks, self.ended) = (false, false, Some(why));
            }
        }
    }

    /// Call it often. True: Claude Code now waits for the user.
    pub fn tick(&mut self) -> bool {
        if self.model.vte.sync_timeout().sync_timeout().is_some_and(|t| Instant::now() >= t) {
            self.model.vte.stop_sync(&mut self.model.term); // the program began a drawing and never ended it
            let answers = self.model.hear();
            self.write(answers);
        }
        let new = self.program == Program::Claude && self.pty.is_some() && fs::remove_file(&self.ask_file).is_ok();
        self.asks |= new;
        self.insert();
        new
    }

    fn write(&self, b: Vec<u8>) {
        if let Some(p) = &self.pty {
            p.write(b);
        }
    }

    /// The bottom of the terminal.
    fn bottom(&self) -> f32 {
        if self.typing { OFFERS_Y } else { H - ROW_H }
    }

    /// The top of the row with Esc: on the keys, or at the bottom of the screen without them.
    fn row_y(&self) -> f32 {
        if self.typing { KEYS_Y - ROW_H } else { H - ROW_H }
    }

    /// Columns and rows that fit.
    fn size(&self) -> (usize, usize) {
        let (w, h) = (CELLS[self.zoom], CELLS[self.zoom] * 2);
        (W as usize / w, (self.bottom() - TOP) as usize / h)
    }

    fn fit(&mut self) {
        let s = self.size();
        if (self.model.term.columns(), self.model.term.screen_lines()) != s {
            self.model.term.resize(Size(s.0, s.1));
            if let Some(p) = &self.pty {
                p.resize((s.0 as u16, s.1 as u16));
            }
        }
    }

    pub fn zoom(&mut self, larger: bool) {
        let z = if larger { (self.zoom + 1).min(CELLS.len() - 1) } else { self.zoom.saturating_sub(1) };
        if z != self.zoom {
            self.zoom = z;
            if let Some(f) = &mut self.face {
                f.resize(CELLS[z]);
            }
            self.fit();
            if let Err(e) = fs::write(&self.file, z.to_string()) {
                eprintln!("statusd: {}: {e}", self.file);
            }
        }
    }

    /// A tap on the terminal.
    pub fn tap(&mut self) {
        if self.pty.is_none() {
            self.start();
        } else {
            self.typing = !self.typing;
            self.fit();
        }
    }

    pub fn grab(&mut self) {
        self.dragged = 0;
    }

    /// The finger is at x, y now, and has moved down by dy since it went down.
    pub fn drag(&mut self, x: f32, y: f32, dy: f32) {
        let cell = CELLS[self.zoom] as f32;
        let lines = (dy / (cell * 2.0)) as i32;
        let n = lines - self.dragged;
        self.dragged = lines;
        if n == 0 {
            return;
        }
        let times = n.unsigned_abs() as usize;
        if self.model.has(TermMode::MOUSE_MODE) && self.model.has(TermMode::SGR_MOUSE) {
            let (cols, rows) = self.size();
            let at = |v: f32, n: usize| (v.max(0.0) as usize).min(n - 1) + 1;
            let (col, row) = (at(x / cell, cols), at((y - TOP) / cell / 2.0, rows));
            self.write(format!("\x1b[<{};{col};{row}M", if n > 0 { 64 } else { 65 }).repeat(times).into_bytes());
        } else if self.model.has(TermMode::ALT_SCREEN) {
            self.write(self.arrow(if n > 0 { 'A' } else { 'B' }).repeat(times).into_bytes());
        } else {
            self.model.term.scroll_display(Scroll::Delta(n));
        }
    }

    /// The program asked for keys as numbers (the kitty keyboard protocol). Then Enter cannot be taken for a part of
    /// pasted text, which happens to \r when it arrives together with letters.
    fn numbers(&self) -> bool {
        self.model.has(TermMode::DISAMBIGUATE_ESC_CODES)
    }

    fn arrow(&self, c: char) -> String {
        format!("\x1b{}{c}", if self.model.has(TermMode::APP_CURSOR) { 'O' } else { '[' })
    }

    /// The text before the cursor is no longer known here: Telex starts anew.
    fn forget(&mut self) {
        if let Some(i) = &mut self.ime {
            i.clear();
        }
        self.sent.clear();
    }

    /// Send what a key changed in the text.
    fn sync(&mut self) {
        let Some(i) = &self.ime else { return };
        let new = i.text();
        let b = edit(&self.sent, &new);
        self.sent = new;
        self.write(b);
    }

    /// The microphone is off, and nothing said before counts any more.
    fn deaf(&mut self) {
        (self.hear, self.level, self.note) = (None, None, None);
        self.heard.clear();
    }

    /// The microphone key: on, and off again.
    fn mic(&mut self) {
        self.note = None;
        if let Some(h) = &mut self.hear {
            return h.stop();
        }
        let Some(tell) = self.tell_heard.clone().filter(|_| self.pty.is_some()) else { return };
        if self.asks {
            self.note = Some("Trả lời Claude trước đã");
            return;
        }
        // No sound card that records (the iPhone 6 under Linux, so far): say so, instead of an error two seconds later.
        if std::env::var_os("STATUSD_HEAR").is_none() && !fs::read_to_string("/proc/asound/pcm").is_ok_and(|p| p.contains("capture")) {
            self.note = Some("Máy này chưa có micro");
            return;
        }
        self.hear_run += 1;
        let run = self.hear_run;
        let mut c = Command::new(std::env::var("STATUSD_HEAR").unwrap_or(HEAR.into()));
        apps::child(&mut c, b"500", false);
        match Hear::start(c, move |e| tell(run, e)) {
            Ok(h) => (self.hear, self.reading) = (Some(h), false),
            Err(e) => {
                eprintln!("statusd: {HEAR}: {e}");
                self.note = Some("Chưa cài phần nghe");
            }
        }
    }

    pub fn hear_event(&mut self, run: u32, e: hear::Event) {
        if run != self.hear_run || self.hear.is_none() {
            return;
        }
        match e {
            hear::Event::Level(n) => self.level = Some(n).filter(|_| !self.reading),
            hear::Event::End => (self.level, self.reading) = (None, true),
            hear::Event::Text(t) => {
                self.heard.extend(t.chars().filter(|c| !c.is_control()));
                self.heard.push(' '); // so that typing can go on
                self.note = Some("");
                self.insert();
            }
            hear::Event::Over(why) => {
                (self.hear, self.level) = (None, None);
                if let Some(why) = why {
                    eprintln!("statusd: hear: {why}");
                    self.note = Some("Micro gặp lỗi, thử lại nhé");
                } else if self.note.is_none() {
                    self.note = Some("Không nghe thấy tiếng nói");
                }
            }
        }
    }

    /// The words heard go to the program as pasted text, never with Enter: the user reads them first. While it asks
    /// something they wait, so they cannot answer.
    fn insert(&mut self) {
        // The file may be there before tick() saw it
        let asks = || self.asks || (self.program == Program::Claude && fs::exists(&self.ask_file).unwrap_or(true));
        if self.heard.is_empty() || asks() {
            return;
        }
        if let Some(i) = &mut self.ime {
            i.finish();
        }
        self.sync();
        let space = if self.sent.is_empty() || self.sent.ends_with(char::is_whitespace) { "" } else { " " };
        let (a, b) = if self.model.has(TermMode::BRACKETED_PASTE) { ("\x1b[200~", "\x1b[201~") } else { ("", "") };
        self.write(format!("{a}{space}{}{b}", self.heard).into_bytes());
        self.heard.clear();
        self.forget();
        self.model.term.scroll_display(Scroll::Bottom);
    }

    /// A key goes to the program. answer: it may answer what the program asks; an arrow only looks around.
    fn used(&mut self, answer: bool) {
        self.asks &= !answer;
        self.model.term.scroll_display(Scroll::Bottom);
    }

    /// A key of the keyboard. new_line: Enter starts a new line and does not send.
    pub fn key(&mut self, c: char, new_line: bool) {
        self.used(true);
        if self.pty.is_none() {
            return if c == '\n' { self.start() };
        }
        if std::mem::take(&mut self.ctrl) {
            self.forget();
            let b = match c.to_ascii_lowercase() {
                c if self.numbers() => format!("\x1b[{};5u", c as u32).into_bytes(),
                c @ ('a'..='z' | '[' | '\\' | ']' | '^' | '_' | '@') => vec![c as u8 & 0x1f],
                ' ' => vec![0],
                c => c.to_string().into_bytes(),
            };
            self.write(b);
        } else if c == '\n' {
            if let Some(i) = &mut self.ime {
                i.finish();
            }
            self.sync();
            let b = match (self.numbers(), new_line) { (true, false) => "\x1b[13u", (true, true) => "\x1b[13;2u", (false, false) => "\r", (false, true) => "\n" };
            self.write(b.into());
            self.forget();
        } else if let Some(i) = &mut self.ime {
            i.key(c);
            self.sync();
        } else {
            self.write(c.to_string().into_bytes());
        }
    }

    pub fn backspace(&mut self) {
        self.used(false);
        self.ctrl = false;
        match &mut self.ime {
            Some(i) if !self.sent.is_empty() => {
                i.backspace();
                self.sync();
            }
            _ => self.write(vec![0x7f]),
        }
    }

    /// One of the suggested words.
    pub fn pick(&mut self, n: usize) {
        self.used(false);
        if let Some(i) = &mut self.ime {
            i.pick(n);
        }
        self.sync();
    }

    pub fn special(&mut self, k: Key) {
        if k == Key::Mic {
            return self.mic();
        }
        if k == Key::Esc && self.hear.is_some() {
            return self.deaf(); // it takes back what is being said, no more
        }
        self.used(k == Key::Esc);
        if k == Key::Ctrl {
            self.ctrl = !self.ctrl;
            return;
        }
        self.ctrl = false;
        self.forget();
        let s = match k {
            Key::Esc if self.numbers() => "\x1b[27u".into(),
            Key::Esc => "\x1b".into(),
            Key::Tab => "\t".into(),
            Key::BackTab => "\x1b[Z".into(),
            Key::Left => self.arrow('D'),
            Key::Up => self.arrow('A'),
            Key::Down => self.arrow('B'),
            Key::Right => self.arrow('C'),
            Key::Ctrl | Key::Mic => return,
        };
        self.write(s.into_bytes());
    }

    fn key_cells(&self) -> impl Iterator<Item = (Key, &'static str, Rect)> {
        let (y, w) = (self.row_y(), W / KEYS.len() as f32);
        KEYS.into_iter().enumerate().map(move |(i, k)| (k.0, k.1, (i as f32 * w, y, w, ROW_H)))
    }

    pub fn key_at(&self, x: f32, y: f32) -> Option<Key> {
        self.key_cells().find(|k| inside(k.2, x, y)).map(|k| k.0)
    }

    pub fn on_terminal(&self, y: f32) -> bool {
        (TOP..self.bottom()).contains(&y)
    }

    /// Everything but the back button, the suggestions and the keyboard.
    pub fn draw(&mut self, sc: &mut Screen, f: &Typeface, held: Option<Key>) {
        text(sc, f, 100.0, 46.0, 34.0, self.program.name(), WHITE);
        let (t, c) = match self.status() {
            _ if self.level.is_some() => ("Đang nghe, chạm lại để dừng", RED),
            _ if self.hear.is_some() && self.reading => ("Đang chuyển thành chữ…", BLUE),
            _ if self.hear.is_some() => ("Đang mở micro…", GREY),
            _ if self.note.is_some_and(|n| !n.is_empty()) => (self.note.unwrap_or_default(), YELLOW),
            _ if self.ended.is_some() => ("Đã đóng", GREY),
            (_, GREY | GREEN) => ("Sẵn sàng", GREEN),
            s => s,
        };
        text(sc, f, 100.0, 78.0, 24.0, t, c);
        for (r, t, on) in [(SMALLER, "A−", self.zoom > 0), (LARGER, "A+", self.zoom + 1 < CELLS.len())] {
            round(sc, r, 16.0, PANEL);
            centered(sc, f, r.0 + r.2 / 2.0, r.1 + 49.0, 32.0, t, if on { WHITE } else { GREY });
        }
        self.draw_terminal(sc);
        let middle = TOP + (self.bottom() - TOP) / 2.0;
        if self.face.is_none() {
            centered(sc, f, W / 2.0, middle, 30.0, "Thiếu font chữ của terminal", GREY);
        } else if let Some(why) = &self.ended {
            let r = (60.0, middle - 70.0, W - 120.0, 140.0);
            round(sc, r, 20.0, PANEL);
            centered(sc, f, W / 2.0, middle - 10.0, 34.0, &format!("Chạm để mở lại {}", self.program.name()), WHITE);
            centered(sc, f, W / 2.0, middle + 36.0, 24.0, &crate::ui::fit(f, 24.0, why, W - 180.0), GREY);
        } else if self.silent {
            centered(sc, f, W / 2.0, middle, 34.0, "Đang khởi động…", GREY);
        }
        for (k, t, r) in self.key_cells() {
            let on = k == Key::Ctrl && self.ctrl || k == Key::Mic && self.reading && self.hear.is_some();
            let c = if k == Key::Mic && self.level.is_some() { (110, 30, 30) } else if on { (40, 100, 210) } else if held == Some(k) { PRESSED } else { PANEL };
            round(sc, (r.0 + 4.0, r.1 + 5.0, r.2 - 8.0, r.3 - 10.0), 12.0, c);
            centered(sc, f, r.0 + r.2 / 2.0, r.1 + 48.0, if k == Key::BackTab { 23.0 } else { 28.0 }, t, WHITE);
            if k == Key::Mic {
                if let Some(n) = self.level.filter(|n| *n > 0) {
                    let h = (r.3 - 10.0) * n.min(9) as f32 / 9.0; // fills up as it gets louder
                    round(sc, (r.0 + 4.0, r.1 + r.3 - 5.0 - h, r.2 - 8.0, h), h.min(24.0) / 2.0, (215, 60, 50));
                }
                microphone(sc, r.0 + r.2 / 2.0, r.1 + r.3 / 2.0, WHITE);
            }
        }
    }

    fn draw_terminal(&mut self, sc: &mut Screen) {
        let Some(face) = &mut self.face else { return };
        let (cw, ch, base) = (face.w, face.h, face.base() as usize);
        let x0 = (W as usize - self.model.term.columns() * cw) / 2;
        let content = self.model.term.renderable_content();
        let shown = content.display_offset as i32;
        let cursor = (content.cursor.shape != CursorShape::Hidden && self.pty.is_some()).then_some(content.cursor.point);
        for i in content.display_iter {
            let (cell, at) = (i.cell, i.point);
            if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let (mut fg, mut bg) = (self.model.color(cell.fg), self.model.color(cell.bg));
            if cell.flags.contains(Flags::DIM) && !matches!(cell.fg, Color::Named(n) if n as usize >= NamedColor::DimBlack as usize) {
                fg = dim(fg);
            }
            if cell.flags.contains(Flags::INVERSE) != (cursor == Some(at)) {
                (fg, bg) = (bg, fg);
            }
            let wide = cell.flags.contains(Flags::WIDE_CHAR);
            let (x, y, w) = (x0 + at.column.0 * cw, TOP as usize + (at.line.0 + shown).max(0) as usize * ch, if wide { 2 * cw } else { cw });
            if bg != BG {
                sc.rect(x, y, w, ch, bg);
            }
            if cell.flags.contains(Flags::HIDDEN) {
                continue;
            }
            for c in std::iter::once(cell.c).chain(cell.zerowidth().into_iter().flatten().copied()) {
                if c != ' ' && !c.is_control() && !('\u{fe00}'..='\u{fe0f}').contains(&c) && c != '\u{200d}' {
                    stamp(sc, face.cell(c, cell.flags.contains(Flags::BOLD), wide), x, y, w, fg);
                }
            }
            if cell.flags.intersects(Flags::ALL_UNDERLINES) {
                sc.rect(x, y + base + 3, w, 2, fg);
            }
            if cell.flags.contains(Flags::STRIKEOUT) {
                sc.rect(x, y + base - cw / 2, w, 2, fg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::LazyLock;

    /// The rows of the terminal as text.
    fn rows(m: &Model) -> Vec<String> {
        let mut out = vec![String::new(); m.term.screen_lines()];
        for i in m.term.renderable_content().display_iter {
            out[i.point.line.0 as usize].push(i.cell.c);
        }
        out.iter().map(|r| r.trim_end().replace('\u{a0}', " ")).collect()
    }
    /// Recorded with script(1), which writes a line of its own first.
    fn recorded(name: &str) -> Vec<u8> {
        let b = fs::read(format!("tests/{name}.raw")).unwrap();
        b[b.iter().position(|c| *c == b'\n').unwrap() + 1..].to_vec()
    }
    #[test]
    fn a_recorded_start() {
        let b = recorded("claude-start");
        let mut m = Model::new(Size(56, 26));
        let answers = String::from_utf8(m.feed(&b)).unwrap();
        let r = rows(&m);
        assert!(r.iter().any(|l| l.contains("Claude Code v2.1.358")), "{r:#?}");
        assert!(r.contains(&"❯ mark tiếng việt".to_string()), "{r:#?}");
        assert!(answers.contains("\x1b[?6c") && answers.contains("]11;rgb:0c0c/0c0c/1010"), "{answers:?}");
        assert!(m.title.starts_with('✳') && m.has(TermMode::MOUSE_MODE) && m.has(TermMode::ALT_SCREEN));
        let mut cut = Model::new(Size(56, 26)); // cut in the middle of characters and sequences
        b.iter().for_each(|b| drop(cut.feed(&[*b])));
        assert_eq!(rows(&cut), r);
    }
    #[test]
    fn every_sign_has_a_shape() {
        let f = Face::load(15).unwrap();
        let mut s: String = ["claude-start", "claude-ask"].iter().map(|n| String::from_utf8_lossy(&recorded(n)).into_owned()).collect();
        s += "●⏺⎿❯✻✽✶✳✢·⏵⏸◉○◐◑◒◓☐☒☑✔✓✗✘→←↑↓↳╭╮╰╯─│┌┐└┘├┤┬┴┼═║▐▛█▜▌▝▘▄▀░▎▏◯∴…»•◆◇▶▸▪■□⚠ℹ★☆≡⠂⠐⠋⠙⠹↻↵∙⟳⟶–—“”‘’✦⏹₫";
        s += "aàáảãạăằắẳẵặâầấẩẫậeèéẻẽẹêềếểễệiìíỉĩịoòóỏõọôồốổỗộơờớởỡợuùúủũụưừứửữựyỳýỷỹỵđ";
        let lost: String = s.chars().filter(|c| !c.is_ascii() && *c != '\u{a0}' && boxes(*c).is_none() && f.sign(*c).is_none() && f.font(*c, false).is_none()).collect();
        assert_eq!(lost, "");
        for c in "█⏺⎿⏵⏸✻◐aệ─漢".chars() {
            let v = f.make(c, false, false);
            assert!(v.len() == 15 * 30 && v.iter().any(|v| *v > 100), "{c}");
        }
        assert!(f.make('█', false, false).iter().all(|v| *v == 255));
        assert_eq!(f.make('▀', false, false).iter().filter(|v| **v == 255).count(), 15 * 15);
    }
    #[test]
    fn corrections() {
        for (old, new, keys) in [("", "a", "a"), ("tieng", "tiếng", "\x7f\x7f\x7fếng"), ("việt", "việ", "\x7f"), ("ab", "ab", ""), ("ế", "", "\x7f"), ("đa", "da", "\x7f\x7fda")] {
            assert_eq!(edit(old, new), keys.as_bytes(), "{old} {new}");
        }
    }

    /// A page with a shell that shows the bytes it gets; the text that came back so far.
    fn page() -> (Cli, mpsc::Receiver<(u32, Event)>) {
        static WORDS: LazyLock<Words> = LazyLock::new(Words::load);
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut c = Cli::new(Program::Claude, &format!("{}/statusd-zoom-{}-{n}", std::env::temp_dir().display(), std::process::id()));
        c.ime = Some(Ime::new(&WORDS));
        c.ask_file = format!("{}/statusd-ask-{}-{n}", std::env::temp_dir().display(), std::process::id());
        let (tx, rx) = mpsc::channel();
        let mut p = Command::new("/bin/sh");
        p.args(["-c", "stty raw -echo; echo ready; while :; do dd bs=4096 count=1 2>/dev/null | cat -v; done"]);
        c.pty = Some(Pty::start(p, (48, 20), move |e| tx.send((0, e)).is_ok()).unwrap());
        until(&mut c, &rx, "ready");
        c.model = Model::new(Size(48, 20));
        (c, rx)
    }
    fn until(c: &mut Cli, rx: &mpsc::Receiver<(u32, Event)>, what: &str) {
        let end = Instant::now() + std::time::Duration::from_secs(5);
        while !rows(&c.model).concat().contains(what) {
            let (run, e) = rx.recv_timeout(end.saturating_duration_since(Instant::now())).unwrap_or_else(|_| panic!("no {what:?}: {:?}", rows(&c.model)[0]));
            c.event(run, e);
        }
    }
    fn typed(c: &mut Cli, s: &str) {
        s.chars().for_each(|k| c.key(k, false));
    }
    /// The bytes the program got, as cat -v shows them.
    fn got(c: &mut Cli, rx: &mpsc::Receiver<(u32, Event)>) -> String {
        c.write(b"END".to_vec());
        until(c, rx, "END");
        let s = rows(&c.model).concat();
        c.model = Model::new(Size(48, 20));
        s.strip_suffix("END").unwrap().to_string()
    }
    #[test]
    fn keys_become_bytes() {
        let (mut c, rx) = page();
        typed(&mut c, "ab\n");
        assert_eq!(got(&mut c, &rx), "ab^M");
        c.special(Key::Esc);
        c.special(Key::BackTab);
        c.special(Key::Up);
        assert_eq!(got(&mut c, &rx), "^[^[[Z^[[A");
        c.special(Key::Tab); // cat -v leaves these two as they are
        c.key('\n', true);
        c.write(b"END".to_vec());
        until(&mut c, &rx, "END");
        assert_eq!(rows(&c.model)[..2], ["", "        END"]);
        c.model = Model::new(Size(48, 20));
        c.special(Key::Ctrl);
        typed(&mut c, "cc"); // only the first one goes with Ctrl
        assert_eq!(got(&mut c, &rx), "^Cc");
        c.model.feed(b"\x1b[?1h");
        c.special(Key::Left);
        assert_eq!(got(&mut c, &rx), "^[OD");
        c.model.feed(b"\x1b[>1u"); // it wants numbers
        typed(&mut c, "a\n");
        c.key('\n', true);
        c.special(Key::Esc);
        c.special(Key::Ctrl);
        typed(&mut c, "C");
        assert_eq!(got(&mut c, &rx), "a^[[13u^[[13;2u^[[27u^[[99;5u");
        let _ = fs::remove_file(&c.file);
    }
    #[test]
    fn telex_never_touches_older_text() {
        let (mut c, rx) = page();
        typed(&mut c, "tieengs");
        c.write(b"|".to_vec());
        let s = got(&mut c, &rx);
        assert!(s.ends_with("ng|"), "{s}");
        for k in [Key::Esc, Key::Tab, Key::Left] {
            typed(&mut c, "aa");
            c.special(k);
            got(&mut c, &rx);
            typed(&mut c, "s"); // alone: it is no mark for the word before
            assert_eq!(got(&mut c, &rx), "s", "{k:?}");
            c.forget();
        }
        typed(&mut c, "xin\n");
        got(&mut c, &rx);
        c.backspace(); // nothing known before the cursor: just the key
        assert_eq!(got(&mut c, &rx), "^?");
    }
    /// As if the microphone key was pressed; nothing records.
    fn listening(c: &mut Cli) {
        c.hear_run += 1;
        (c.hear, c.reading, c.note) = (Some(Hear::start(Command::new("cat"), |_| true).unwrap()), false, None);
        c.hear_event(c.hear_run, hear::Event::Level(0));
    }
    fn said(c: &mut Cli, s: &str) {
        c.hear_event(c.hear_run, hear::Event::Text(s.into()));
    }

    #[test]
    fn what_is_said_becomes_text() {
        let (mut c, rx) = page();
        listening(&mut c);
        said(&mut c, "Chào.\x1b\r");
        said(&mut c, "Hai");
        assert_eq!(got(&mut c, &rx), "ChM-CM- o. Hai "); // no control characters, so no Enter
        typed(&mut c, "s"); // it is no mark for a word that was said
        assert_eq!(got(&mut c, &rx), "s");
        c.forget();
        typed(&mut c, "xin");
        said(&mut c, "a");
        assert_eq!(got(&mut c, &rx), "xin a ");
        c.model.feed(b"\x1b[?2004h");
        said(&mut c, "a");
        assert_eq!(got(&mut c, &rx), "^[[200~a ^[[201~");
        c.hear_event(c.hear_run, hear::Event::Over(None));
        assert!(c.hear.is_none() && c.note == Some(""));
    }

    #[test]
    fn what_is_said_answers_no_question() {
        let (mut c, rx) = page();
        listening(&mut c);
        fs::write(&c.ask_file, "").unwrap(); // the hook just ran, and no tick came yet
        said(&mut c, "Một");
        assert_eq!(got(&mut c, &rx), "");
        assert!(c.tick() && c.asks);
        c.tick();
        assert_eq!(got(&mut c, &rx), "");
        c.key('1', false); // the answer
        c.tick();
        assert_eq!(got(&mut c, &rx), "1 MM-aM-;M-^Yt ");
        c.asks = true;
        c.hear = None;
        c.tell_heard = Some(Arc::new(|_, _| panic!()));
        c.special(Key::Mic);
        assert!(c.hear.is_none() && c.note == Some("Trả lời Claude trước đã"));
    }

    #[test]
    fn listening_ends() {
        let (mut c, rx) = page();
        listening(&mut c);
        let old = c.hear_run;
        c.special(Key::Esc); // the program does not get this one
        assert!(c.hear.is_none() && c.level.is_none());
        listening(&mut c);
        c.hear_event(old, hear::Event::Text("old".into()));
        c.asks = true;
        said(&mut c, "a");
        c.hide();
        c.asks = false;
        c.tick();
        said(&mut c, "b");
        assert_eq!(got(&mut c, &rx), "");
        assert!(c.hear.is_none());
        listening(&mut c);
        c.hear_event(c.hear_run, hear::Event::Level(7));
        assert_eq!(c.level, Some(7));
        c.special(Key::Mic);
        c.hear_event(c.hear_run, hear::Event::End);
        c.hear_event(c.hear_run, hear::Event::Level(7));
        assert!(c.hear.is_some() && c.level.is_none());
        c.hear_event(c.hear_run, hear::Event::Over(None));
        assert_eq!((c.hear.is_none(), c.note), (true, Some("Không nghe thấy tiếng nói")));
        listening(&mut c);
        c.event(0, Event::Exit("exit status: 0".into()));
        assert!(c.hear.is_none());
    }

    #[test]
    fn dragging_scrolls() {
        let (mut c, rx) = page();
        c.model.feed(b"\x1b[?1049h");
        c.drag(100.0, 300.0, 61.0);
        assert_eq!(got(&mut c, &rx), "^[[A^[[A"); // a program without a mouse
        c.model.feed(b"\x1b[?1049h\x1b[?1000h\x1b[?1006h");
        c.grab();
        c.drag(7.0, TOP + 40.0, 31.0);
        c.drag(7.0, TOP + 40.0, 35.0); // not another line yet
        c.drag(7.0, TOP + 40.0, -31.0);
        assert_eq!(got(&mut c, &rx), "^[[<64;1;2M^[[<65;1;2M^[[<65;1;2M");
    }
    #[test]
    fn hints_from_the_title() {
        let mut c = Cli::new(Program::Claude, "/nonexistent/zoom");
        let title = |c: &mut Cli, t: &str| c.event(0, Event::Out(format!("\x1b]0;{t}\x07").into_bytes()));
        title(&mut c, "✳ Claude Code");
        assert_eq!(c.status().0, "Chạm để mở");
        title(&mut c, "◐ Claude Code");
        assert_eq!(c.status().0, "Đang làm việc…");
        c.asks = true;
        title(&mut c, "◑ Claude Code");
        title(&mut c, "✳ Claude Code");
        c.special(Key::Down);
        assert_eq!(c.status().0, "Cần bạn trả lời");
        title(&mut c, "◐ Claude Code");
        title(&mut c, "✳ Claude Code");
        assert_eq!(c.status().0, "Đã xong, có tin mới");
        c.show();
        c.hide();
        assert_eq!(c.status().0, "Chạm để mở");
        c.event(0, Event::Exit("exit status: 1".into()));
        assert!(c.ended.is_some() && c.pty.is_none());
    }
    #[test]
    fn a_shell() {
        let mut c = Cli::new(Program::Shell, "/nonexistent/zoom");
        c.ask_file = format!("{}/statusd-shell-ask-{}", std::env::temp_dir().display(), std::process::id());
        let (tx, rx) = mpsc::channel();
        c.pty = Some(Pty::start(apps::su("root", LINE), (48, 20), move |e| tx.send((0, e)).is_ok()).unwrap());
        // BusyBox's shell asks where the cursor is after each prompt and loses what is typed before the answer:
        // wait until it has nothing more to say
        let prompt = |c: &mut Cli, what: &str| {
            until(c, &rx, what);
            while let Ok((run, e)) = rx.recv_timeout(std::time::Duration::from_millis(200)) {
                c.event(run, e);
            }
        };
        prompt(&mut c, "~ #");
        typed(&mut c, "tty >&2 && echo $PWD-$((40+2))\n");
        prompt(&mut c, "/root-42~ #");
        // What Claude Code says with its title and its file means nothing here
        c.event(0, Event::Out("\x1b]0;◐ việc\x07".into()));
        fs::write(&c.ask_file, "").unwrap();
        assert!(!c.tick() && fs::exists(&c.ask_file).unwrap());
        assert_eq!(c.status().1, GREY);
        fs::remove_file(&c.ask_file).unwrap();
        typed(&mut c, "exit 3\n");
        while c.ended.is_none() {
            let (run, e) = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            c.event(run, e);
        }
        assert!(c.pty.is_none() && c.ended.as_ref().unwrap().contains('3'));
    }
    #[test]
    fn zooming_and_the_keyboard_change_the_size() {
        let (mut c, _rx) = page();
        c.fit();
        assert_eq!(c.size(), (48, 21));
        c.typing = false;
        assert_eq!(c.size(), (48, 37));
        c.zoom(true);
        assert_eq!((c.size(), c.model.term.columns()), ((45, 34), 45));
        (0..9).for_each(|_| c.zoom(false));
        assert_eq!(c.size().0, 60);
        assert_eq!(Cli::new(Program::Claude, &c.file).size().0, 60); // kept
        let mut sc = Screen { w: 720, h: 1280, stride: 2880, buf: vec![0; 2880 * 1280] };
        c.model.feed("\x1b[7m\x1b[1mẾ漢\x1b[0m ⏺".as_bytes());
        c.draw(&mut sc, &crate::ui::font().unwrap(), None);
        assert!(sc.buf.iter().any(|b| *b > 200));
        let _ = fs::remove_file(&c.file);
    }
}
