//! The pages: the home screen (drawn by home.rs), settings, the wifi list, the password keyboard, a page to try
//! Vietnamese typing, the header of the information page (main.rs draws the rest), the PIN, and the frame and keyboard
//! of Claude Code and the terminal (cli.rs), of the older chat page (chat.rs) and of the apps (apps.rs) that draw
//! themselves (window.rs). Portrait, 720 wide.
use crate::apps::{self, Apps, Entry};
use crate::chat::{Chat, Tap};
use crate::cli::{self, Cli};
use crate::home::{self, App, Bar};
use crate::ime::{Ime, Words};
use crate::map::Map;
use crate::pin::{self, Pin};
use crate::touch::Touch;
use crate::wifi::{good_secret, Fail, Job, Net, Sec, View};
use crate::window::{self, Window};
use crate::{Rgb, Screen, BG, BLUE, GREEN, GREY, RED, TRACK, WHITE};
use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const CLAUDE: usize = 0; // places in Ui::cli
pub const SHELL: usize = 1;
pub const OWN: usize = 2; // for the app that is open
const FONT: &str = "/usr/share/fonts/inter/InterVariable.ttf";
pub const W: f32 = 720.0;
pub const H: f32 = 1280.0;
pub const PANEL: Rgb = (30, 30, 38);
pub const PRESSED: Rgb = (75, 75, 92);
const LIST_Y: f32 = 230.0;
const ROW: f32 = 104.0;
const KEYS_Y: f32 = 760.0;
const KEY_H: f32 = 120.0;
const TAP: f32 = 24.0; // a finger that moves further than this scrolls
const SLIDE: f32 = 50.0; // a key still counts when the finger slides this far before it lifts
pub const OFFERS_Y: f32 = 674.0; // the row of suggested words
const OFFERS_H: f32 = 78.0;
const TEXT: Rect = (24.0, 150.0, 672.0, 512.0);
const LINE: f32 = 54.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Layer {
    Letters,
    Digits,
    Symbols,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Shift {
    Off,
    Once,
    Lock,
}

#[derive(Clone, PartialEq, Debug)]
enum Page {
    Home,
    Settings,
    Info,
    Wifi,
    Password { ssid: Vec<u8>, text: String },
    Try,
    Pin { app: App, first: Option<String>, text: String }, // app: what it opens; first: a new PIN, to be typed again
    Cli(usize), // the place in Ui::cli
    Own, // the app in Ui::window
    Chat,
    Sessions,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Target {
    App(App),
    PinOk,
    Chat(Tap),
    Terminal,
    Again,
    Special(cli::Key),
    Zoom(bool), // true: larger
    Back,
    WifiRow,
    TryRow,
    InfoRow,
    Clear,
    Vi,
    Offer(usize),
    Rescan,
    Net(usize),
    Key(char),
    Shift,
    Delete,
    Layer(Layer),
    Eye,
    Connect,
    Nothing,
}

pub type Rect = (f32, f32, f32, f32);
const BACK: Rect = (0.0, 0.0, 150.0, 140.0);
const BACK_CLI: Rect = (0.0, 0.0, 400.0, 90.0);
const WIFI_ROW: Rect = (24.0, 160.0, 672.0, 110.0);
const TRY_ROW: Rect = (24.0, 290.0, 672.0, 110.0);
const INFO_ROW: Rect = (24.0, 420.0, 672.0, 110.0);
const RESCAN: Rect = (510.0, 20.0, 190.0, 100.0);
const FIELD: Rect = (24.0, 230.0, 672.0, 110.0);
const EYE: Rect = (546.0, 230.0, 150.0, 110.0);
const CONNECT: Rect = (24.0, 380.0, 672.0, 110.0);

pub fn inside(r: Rect, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

pub struct Ui {
    font: Option<Typeface>,
    page: Page,
    bar: Bar, // the row on top of the home screen, as it was drawn
    pub view: View,
    note: Option<(String, bool)>, // the message on the wifi pages; true: an error
    layer: Layer,
    shift: Shift,
    show: bool,
    scroll: f32,
    held: Target,
    from: Option<(f32, f32, f32)>, // where the finger went down, and the scroll position then
    repeat: Option<Instant>, // when Delete, held down, deletes again
    ime: Option<Ime>, // None until the word lists are loaded
    asked: bool, // they are being loaded
    offers: Vec<String>,
    pub cli: [Cli; 3], // CLAUDE, SHELL and OWN
    pub apps: Apps,
    window: Option<Window>,
    tell: Option<window::Tell>,
    runs: u32, // of windows
    pub chat: Chat,
    old: bool, // Claude's icon opens the chat page: STATUSD_CHAT=1
    pin: Pin,
    unlocked: bool, // the PIN was typed since the screen came on
}

/// The first page: without the font nothing but the information page can be read.
fn front(font: &Option<Typeface>) -> Page {
    if font.is_some() { Page::Home } else { Page::Info }
}

/// A font that stays in its file (map.rs).
pub type Typeface = FontRef<'static>;

pub fn typeface(path: &str) -> Option<Typeface> {
    Map::open(path).ok().and_then(|m| FontRef::try_from_slice(m.leak()).ok())
}

pub fn font() -> Option<Typeface> {
    typeface(FONT)
}

fn name(ssid: &[u8]) -> String {
    String::from_utf8_lossy(ssid).chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

impl Ui {
    pub fn new() -> Ui {
        let font = font();
        if font.is_none() {
            eprintln!("statusd: no {FONT}, so only the information page");
        }
        let page = front(&font);
        let mut apps = Apps::new(apps::DIR);
        apps.look();
        Ui { font, page, bar: Bar::default(), view: View::default(), note: None, layer: Layer::Letters, shift: Shift::Off,
            show: false, scroll: 0.0, held: Target::Nothing, from: None, repeat: None, ime: None, asked: false, offers: Vec::new(),
            cli: Cli::all(), apps, window: None, tell: None, runs: 0, chat: Chat::new(), old: std::env::var_os("STATUSD_CHAT").is_some(), pin: Pin::new(pin::FILE), unlocked: false }
    }

    pub fn listen(&mut self, tell: window::Tell) {
        self.tell = Some(tell);
    }

    /// A page with a keyboard is open and there are no word lists yet: load them. They take some 10 MB, so not before.
    pub fn wants_words(&mut self) -> bool {
        let keys = matches!(self.page, Page::Try | Page::Chat | Page::Cli(_)) || self.window.as_ref().is_some_and(|w| w.keyboard);
        let want = keys && self.ime.is_none() && !self.asked;
        self.asked |= want;
        want
    }

    pub fn set_words(&mut self, w: Option<&Words>) {
        self.asked = false;
        self.ime = w.map(Ime::new);
        self.chat.ime = w.map(Ime::new);
        self.cli.iter_mut().for_each(|c| c.set_words(w));
    }

    /// The text field of this page.
    fn field(&mut self) -> Option<&mut Ime> {
        match self.page { Page::Chat => self.chat.ime.as_mut(), Page::Cli(i) => self.cli[i].ime.as_mut(), _ => self.ime.as_mut() }
    }

    /// An app that draws itself.
    pub fn on_own(&self) -> bool {
        self.page == Page::Own
    }

    /// A page to read and wait on: the screen stays on longer.
    pub fn lasting(&self) -> bool {
        self.on_claude() || self.on_own()
    }

    /// Claude's pages and the terminal.
    pub fn on_claude(&self) -> bool {
        self.on_cli() || self.on_chat()
    }

    pub fn on_cli(&self) -> bool {
        matches!(self.page, Page::Cli(_))
    }

    /// The place of the terminal page that is open; of Claude's when there is none.
    pub fn at(&self) -> usize {
        if let Page::Cli(i) = self.page { i } else { CLAUDE }
    }

    fn on_chat(&self) -> bool {
        matches!(self.page, Page::Chat | Page::Sessions)
    }

    /// The PIN page counts down.
    pub fn counting(&self) -> bool {
        matches!(self.page, Page::Pin { .. }) && self.pin.pause() > 0
    }

    /// Changes when a moving finger changes what is on the screen.
    pub fn look(&self) -> (f32, bool) {
        (self.scroll + self.chat.look(), self.held == Target::Nothing)
    }

    /// Delete or an arrow is held down: call tick often.
    pub fn repeating(&self) -> bool {
        self.repeat.is_some()
    }

    /// The same again while the key is held; true when it did.
    pub fn tick(&mut self) -> bool {
        let due = self.repeat.is_some_and(|t| Instant::now() >= t);
        if due {
            self.press(self.held);
            self.repeat = Some(Instant::now() + Duration::from_millis(70));
            self.from = None; // lifting the finger does not count once more
        }
        due
    }

    pub fn on_home(&self) -> bool {
        self.page == Page::Home
    }

    /// The information page: main.rs draws what is on it, and that starts programs.
    pub fn on_info(&self) -> bool {
        self.page == Page::Info
    }

    pub fn open_info(&mut self) {
        self.open(Page::Info);
    }

    /// The home screen shows an older time, Wi-Fi or battery, or other apps than there are.
    pub fn stale(&mut self) -> bool {
        // Not under a finger: the icon would move away from it
        let apps = self.on_home() && self.held == Target::Nothing && self.apps.look();
        self.on_home() && (apps || self.bar != Bar::now(self.view.current.is_some()))
    }

    /// Back to the home screen; forgets a typed password and asks for the PIN again.
    pub fn reset(&mut self) {
        self.unlocked = false;
        if self.ime.is_some() && !self.old {
            self.set_words(None); // the memory they take; the chat page would lose what was typed there
        }
        self.open(front(&self.font));
        self.note = None;
        self.held = Target::Nothing;
        self.from = None;
        self.repeat = None;
    }

    fn open(&mut self, p: Page) {
        // An app ends when its page is left
        if p != Page::Own {
            self.window = None;
        }
        if p != Page::Cli(OWN) {
            self.cli[OWN].end();
        }
        if p == Page::Home {
            self.apps.look();
        }
        self.page = p;
        self.layer = Layer::Letters;
        self.shift = Shift::Off;
        self.show = false;
        self.offers.clear();
        if let Some(i) = &mut self.ime {
            i.clear();
        }
        if self.page == Page::Chat { self.chat.show() } else { self.chat.hide() }
        for (i, c) in self.cli.iter_mut().enumerate() {
            if self.page == Page::Cli(i) { c.show() } else { c.hide() }
        }
    }

    fn open_app(&mut self, a: App) {
        self.open(match a {
            App::Settings => Page::Settings,
            App::Claude if self.old => Page::Chat,
            App::Claude => Page::Cli(CLAUDE),
            App::Terminal => Page::Cli(SHELL),
            App::Own(_) => match a.entry(&self.apps.list).cloned() {
                Some(e) => return self.launch(e),
                None => Page::Home, // it is gone
            },
        });
    }

    /// Starts an app. One whose app.json is wrong has a page too: it says so.
    pub fn launch(&mut self, e: Entry) {
        if e.terminal && e.wrong.is_none() {
            self.cli[OWN].set_app(e);
            return self.open(Page::Cli(OWN));
        }
        self.open(Page::Own);
        self.runs += 1;
        self.window = self.tell.clone().map(|t| Window::start(e, self.runs, t));
    }

    /// The app that is open.
    pub fn window(&mut self) -> Option<&mut Window> {
        self.window.as_mut()
    }

    /// True: the finger is for the app that is open, and nothing here changes.
    pub fn give(&mut self, t: Touch) -> bool {
        self.window.as_mut().is_some_and(|w| w.touch(t))
    }

    /// The app said something. True: the page has to be drawn.
    pub fn own_event(&mut self, run: u32, e: window::Event) -> bool {
        let keys = matches!(e, window::Event::Keyboard(_));
        let Some(w) = self.window.as_mut() else { return false };
        if !w.event(run, e) {
            return false;
        }
        let done = w.ended.as_ref().is_some_and(|why| why.is_empty());
        if keys {
            (self.layer, self.shift) = (Layer::Letters, Shift::Off);
            self.offers.clear();
            if let Some(i) = &mut self.ime {
                i.clear();
            }
        }
        if done {
            self.open(Page::Home);
        }
        true
    }

    /// A key for the app. Telex works on what was typed since the last Enter; the app is told what changes.
    fn own_key(&mut self, t: Target) {
        let Some(w) = self.window.as_mut() else { return };
        match (t, &mut self.ime) {
            (Target::Key('\n'), ime) => {
                if let Some(i) = ime {
                    i.finish();
                    w.text(&i.text());
                    i.clear();
                }
                w.enter();
            }
            (Target::Key(c), None) => w.letter(c),
            (Target::Key(c), Some(i)) => {
                i.key(c);
                w.text(&i.text());
            }
            (Target::Delete, Some(i)) if !i.text().is_empty() => {
                i.backspace();
                w.text(&i.text());
            }
            (Target::Delete, _) => w.erase(),
            (Target::Offer(n), Some(i)) => {
                i.pick(n);
                w.text(&i.text());
            }
            _ => {}
        }
        self.offers = self.ime.as_mut().map(|i| i.suggestions()).unwrap_or_default();
        if self.shift == Shift::Once && matches!(t, Target::Key(_)) {
            self.shift = Shift::Off;
        }
    }

    /// The PIN was typed.
    fn enter_pin(&mut self) {
        let Page::Pin { app, first, text } = &mut self.page else { return };
        let (app, first, text) = (*app, first.take(), std::mem::take(text));
        let bad = |t: String| Some((t, true));
        if self.pin.is_set() {
            if self.pin.check(&text) {
                self.unlocked = true;
            } else {
                self.note = bad("Sai mã PIN".into());
            }
        } else if text.len() < pin::MIN {
            self.note = bad(format!("Cần ít nhất {} số", pin::MIN));
        } else if first.is_none() {
            self.note = None;
            self.page = Page::Pin { app, first: Some(text), text: String::new() };
        } else if first.as_ref() != Some(&text) {
            self.note = bad("Hai lần không giống nhau, nhập lại từ đầu".into());
        } else {
            match self.pin.set(&text) {
                Ok(()) => self.unlocked = true,
                Err(e) => self.note = bad(format!("Không lưu được: {e}")),
            }
        }
        if self.unlocked {
            self.note = None;
            self.open_app(app);
        }
    }

    pub fn set_view(&mut self, v: View) {
        self.view = v;
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }

    /// A connection attempt ended.
    pub fn done(&mut self, ssid: Vec<u8>, r: Result<(), Fail>) {
        let Err(e) = r else {
            self.note = Some((format!("Đã kết nối {}", name(&ssid)), false));
            return;
        };
        let back = self.view.current.as_ref().map(|c| format!(", đã quay lại {}", name(c))).unwrap_or_default();
        self.note = Some((format!("{}{back}", e.text()), true));
        if e == Fail::WrongKey && self.page == Page::Wifi {
            self.open(Page::Password { ssid, text: String::new() });
        }
    }

    fn max_scroll(&self) -> f32 {
        (self.view.nets.len() as f32 * ROW - (H - LIST_Y)).max(0.0)
    }

    fn target(&self, x: f32, y: f32) -> Target {
        let t = |r, t| inside(r, x, y).then_some(t);
        match &self.page {
            Page::Home => home::app_at(&self.apps.list, x, y).map(Target::App),
            Page::Own => t(BACK_CLI, Target::Back).or((self.stopped() && y >= window::TOP as f32).then_some(Target::Again))
                .or_else(|| self.key_at(x, y)).or_else(|| self.offer_at(x, y)),
            Page::Info => t(BACK, Target::Back),
            Page::Pin { .. } => t(BACK, Target::Back).or_else(|| self.key_at(x, y)),
            Page::Cli(i) => t(BACK_CLI, Target::Back).or(t(cli::SMALLER, Target::Zoom(false))).or(t(cli::LARGER, Target::Zoom(true)))
                .or(self.cli[*i].on_terminal(y).then_some(Target::Terminal)).or_else(|| self.cli[*i].key_at(x, y).map(Target::Special))
                .or_else(|| self.key_at(x, y)).or_else(|| self.offer_at(x, y)),
            Page::Sessions => t(BACK, Target::Back).or_else(|| self.chat.list_target(x, y).map(Target::Chat)),
            Page::Chat if self.chat.typing && y >= OFFERS_Y => self.key_at(x, y).or_else(|| self.offer_at(x, y)),
            Page::Chat => t(BACK, Target::Back).or_else(|| self.chat.target(self.font.as_ref()?, x, y).map(Target::Chat)),
            Page::Settings => t(BACK, Target::Back).or(t(WIFI_ROW, Target::WifiRow)).or(t(TRY_ROW, Target::TryRow))
                .or(t(INFO_ROW, Target::InfoRow)),
            Page::Wifi => t(BACK, Target::Back).or(t(RESCAN, Target::Rescan)).or_else(|| {
                let i = ((y - LIST_Y + self.scroll) / ROW) as usize;
                (y >= LIST_Y && i < self.view.nets.len()).then_some(Target::Net(i))
            }),
            Page::Password { .. } => t(BACK, Target::Back).or(t(EYE, Target::Eye)).or(t(CONNECT, Target::Connect))
                .or_else(|| self.key_at(x, y)),
            Page::Try => t(BACK, Target::Back).or(t(RESCAN, Target::Clear)).or_else(|| self.key_at(x, y))
                .or_else(|| self.offer_at(x, y)),
        }.unwrap_or(Target::Nothing)
    }

    /// The app ended by itself, or could not start.
    fn stopped(&self) -> bool {
        self.window.as_ref().is_some_and(|w| w.ended.is_some())
    }

    fn keys(&self) -> Vec<(Target, String, Rect)> {
        let vi = match self.page {
            Page::Pin { .. } => return pinpad(),
            Page::Try => self.ime.as_ref().map(|i| i.vi),
            Page::Chat => self.chat.ime.as_ref().map(|i| i.vi),
            Page::Own if self.window.as_ref().is_some_and(|w| w.keyboard) =>
                return keys(self.layer, self.shift, self.ime.as_ref().map(|i| i.vi).or(Some(false)), (cli::KEYS_Y, cli::KEY_H)),
            Page::Own => return Vec::new(),
            Page::Cli(i) if !self.cli[i].typing => return Vec::new(),
            Page::Cli(i) => return keys(self.layer, self.shift, self.cli[i].ime.as_ref().map(|i| i.vi).or(Some(false)), (cli::KEYS_Y, cli::KEY_H)),
            _ => None,
        };
        keys(self.layer, self.shift, vi, (KEYS_Y, KEY_H))
    }

    fn offer_at(&self, x: f32, y: f32) -> Option<Target> {
        self.offer_cells().into_iter().find(|c| inside(c.1, x, y)).map(|c| Target::Offer(c.0))
    }

    fn key_at(&self, x: f32, y: f32) -> Option<Target> {
        self.keys().into_iter().find(|k| inside(k.2, x, y)).map(|k| k.0)
    }

    /// The suggested words that fit in their row.
    fn offer_cells(&self) -> Vec<(usize, Rect)> {
        let Some(f) = &self.font else { return Vec::new() };
        let (y, h) = match self.page {
            Page::Cli(_) => (cli::OFFERS_Y, cli::OFFERS_H),
            Page::Own => (cli::KEYS_Y - cli::OFFERS_H, cli::OFFERS_H),
            _ => (OFFERS_Y, OFFERS_H),
        };
        if self.on_cli() && !self.cli[self.at()].typing {
            return Vec::new();
        }
        let mut x = 20.0;
        self.offers.iter().enumerate().map_while(|(i, s)| {
            let w = (width(f, 36.0, s) + 44.0).max(96.0);
            let r = (x, y, w, h);
            x += w;
            (x <= W - 20.0).then_some((i, r))
        }).collect()
    }

    pub fn touch(&mut self, t: Touch) -> Option<Job> {
        self.font.as_ref()?;
        match t {
            Touch::Down(x, y) => {
                self.held = self.target(x, y);
                let list = self.page == Page::Sessions;
                self.from = Some((x, y, if self.on_chat() { self.chat.grab(list, y) } else { self.scroll }));
                self.cli[self.at()].grab();
                let again = matches!(self.held, Target::Delete | Target::Special(cli::Key::Left | cli::Key::Right | cli::Key::Up | cli::Key::Down));
                self.repeat = again.then(|| Instant::now() + Duration::from_millis(450));
            }
            Touch::Move(x, y) => {
                let (fx, fy, s) = self.from?;
                if (x - fx).hypot(y - fy) > TAP && matches!(self.held, Target::Net(_) | Target::Nothing | Target::Chat(_) | Target::Terminal) {
                    self.held = Target::Nothing;
                }
                if self.on_chat() && self.held == Target::Nothing && (x - fx).hypot(y - fy) > TAP
                    && !(self.page == Page::Chat && self.chat.typing && fy >= OFFERS_Y) {
                    self.chat.drag(self.page == Page::Sessions, fy, s, y - fy);
                }
                if self.on_cli() && self.held == Target::Nothing && self.cli[self.at()].on_terminal(fy) {
                    self.cli[self.at()].drag(x, y, y - fy);
                }
                if self.page == Page::Wifi && self.held == Target::Nothing {
                    self.scroll = (s + fy - y).clamp(0.0, self.max_scroll());
                }
            }
            Touch::Up(x, y) => {
                let held = std::mem::replace(&mut self.held, Target::Nothing);
                self.repeat = None;
                let (fx, fy, _) = self.from.take()?;
                let top = if self.on_cli() { cli::OFFERS_Y } else { KEYS_Y };
                let slid = fy >= top && !matches!(held, Target::Chat(_) | Target::App(_) | Target::Terminal) && (x - fx).hypot(y - fy) < SLIDE;
                if held != Target::Nothing && (slid || held == self.target(x, y)) {
                    return self.press(held);
                }
            }
        }
        None
    }

    fn press(&mut self, t: Target) -> Option<Job> {
        match t {
            Target::App(app) => {
                self.apps.look(); // what it is now counts, not what was drawn
                if self.unlocked || !app.guarded(&self.apps.list) {
                    self.open_app(app);
                } else {
                    self.open(Page::Pin { app, first: None, text: String::new() });
                }
            }
            Target::Again => {
                let app = App::Own(self.window.as_ref()?.app.id);
                return self.press(Target::App(app));
            }
            Target::Key(_) | Target::Delete | Target::Offer(_) if self.on_own() => self.own_key(t),
            Target::PinOk => self.enter_pin(),
            Target::Terminal => self.cli[self.at()].tap(),
            Target::Zoom(larger) => self.cli[self.at()].zoom(larger),
            Target::Special(k) => {
                self.cli[self.at()].special(k);
                self.offers.clear();
            }
            Target::Offer(n) if self.on_cli() => {
                self.cli[self.at()].pick(n);
                self.cli_offers();
            }
            Target::Delete if self.on_cli() => {
                self.cli[self.at()].backspace();
                self.cli_offers();
            }
            Target::Key(c) if self.on_cli() => {
                self.cli[self.at()].key(c, self.shift != Shift::Off); // Shift and Enter: a new line
                self.cli_offers();
                if self.shift == Shift::Once {
                    self.shift = Shift::Off;
                }
            }
            Target::Chat(t) => {
                let typed = matches!(t, Tap::Send);
                if self.chat.press(t) {
                    self.open(if self.page == Page::Sessions { Page::Chat } else { Page::Sessions });
                } else if typed {
                    self.offers.clear();
                    self.shift = Shift::Off;
                    self.layer = Layer::Letters;
                }
            }
            Target::Back => {
                let p = match self.page {
                    Page::Sessions => Page::Chat,
                    Page::Password { .. } => Page::Wifi,
                    Page::Wifi | Page::Try | Page::Info => Page::Settings,
                    _ => front(&self.font),
                };
                self.note = None;
                self.open(p);
            }
            Target::TryRow => self.open(Page::Try),
            Target::InfoRow => self.open_info(),
            Target::Clear => {
                if let Some(i) = &mut self.ime {
                    i.clear();
                }
                self.offers.clear();
            }
            Target::Vi => {
                if let Some(i) = self.field() {
                    i.set_vi(!i.vi);
                    self.offers = i.suggestions();
                }
            }
            Target::Offer(n) => {
                if let Some(i) = self.field() {
                    i.pick(n);
                    self.offers = i.suggestions();
                }
            }
            Target::WifiRow => {
                self.open(Page::Wifi);
                self.scroll = 0.0;
                return Some(Job::Scan);
            }
            Target::Rescan if !self.view.scanning && self.view.connecting.is_none() => {
                self.note = None;
                return Some(Job::Scan);
            }
            Target::Net(i) if self.view.connecting.is_none() => return self.choose(self.view.nets.get(i)?.clone()),
            Target::Eye => self.show = !self.show,
            Target::Layer(l) => self.layer = l,
            Target::Shift => self.shift = match self.shift { Shift::Off => Shift::Once, Shift::Once => Shift::Lock, Shift::Lock => Shift::Off },
            Target::Key(c) => {
                if let Page::Password { text, .. } = &mut self.page {
                    if text.len() < 64 {
                        text.push(c);
                    }
                } else if let Page::Pin { text, .. } = &mut self.page {
                    if text.len() < 12 {
                        text.push(c);
                    }
                } else if let Some(i) = self.field() {
                    i.key(c);
                    self.offers = i.suggestions();
                }
                if self.shift == Shift::Once {
                    self.shift = Shift::Off;
                }
            }
            Target::Delete => {
                if let Page::Password { text, .. } | Page::Pin { text, .. } = &mut self.page {
                    text.pop();
                } else if let Some(i) = self.field() {
                    i.backspace();
                    self.offers = i.suggestions();
                }
            }
            Target::Connect => {
                let Page::Password { ssid, text } = &self.page else { return None };
                if !good_secret(text) || self.view.connecting.is_some() {
                    return None;
                }
                let job = Job::Connect { ssid: ssid.clone(), sec: Sec::Psk, secret: Some(text.clone()) };
                self.note = None;
                self.open(Page::Wifi);
                return Some(job);
            }
            _ => {}
        }
        None
    }

    /// Something about what the user says to the program on the terminal page there.
    pub fn hear_event(&mut self, at: usize, run: u32, e: crate::hear::Event) {
        self.cli[at].hear_event(run, e);
        if self.on_cli() {
            self.cli_offers();
        }
    }

    fn cli_offers(&mut self) {
        self.offers = self.cli[self.at()].ime.as_mut().map(|i| i.suggestions()).unwrap_or_default();
    }

    fn choose(&mut self, n: Net) -> Option<Job> {
        self.note = None;
        if self.view.current.as_ref() == Some(&n.ssid) {
            self.note = Some((format!("Đang dùng {}", name(&n.ssid)), false));
        } else if n.sec == Sec::Unsupported {
            self.note = Some(("Kiểu bảo mật này chưa được hỗ trợ".into(), true));
        } else if n.sec == Sec::Open || self.view.saved.contains(&n.ssid) {
            return Some(Job::Connect { ssid: n.ssid, sec: n.sec, secret: None });
        } else {
            self.open(Page::Password { ssid: n.ssid, text: String::new() });
        }
        None
    }

    /// The dot on Claude's icon: the colour of what it does, none while there is nothing to say.
    pub fn news(&self) -> Option<Rgb> {
        let (_, c) = if self.old { self.chat.status() } else { self.cli[CLAUDE].status() };
        (c != GREY).then_some(c)
    }

    pub fn draw(&mut self, sc: &mut Screen) {
        if self.on_own() {
            return self.draw_own(sc);
        }
        sc.clear();
        if self.on_home() {
            self.bar = Bar::now(self.view.current.is_some());
        }
        if let (Page::Chat, Some(f)) = (&self.page, &self.font) {
            self.chat.layout(f);
        }
        let Some(f) = &self.font else { return };
        let bg = |t: Target| if self.held == t { PRESSED } else { PANEL };
        if let Page::Wifi = self.page {
            self.draw_list(sc, f);
        }
        let held = match self.held { Target::Chat(t) => Some(t), _ => None };
        let title = match &self.page {
            Page::Home => {
                let held = match self.held { Target::App(a) => Some(a), _ => None };
                return home::draw(sc, f, &self.bar, &self.apps.list, held, self.news());
            }
            Page::Info => "Thông tin máy".into(),
            Page::Own => String::new(),
            Page::Cli(i) => {
                self.cli[*i].draw(sc, f, match self.held { Target::Special(k) => Some(k), _ => None });
                self.draw_offers(sc, f);
                self.draw_keys(sc, f);
                String::new()
            }
            Page::Pin { app, .. } => app.name(&self.apps.list).into(),
            Page::Chat => {
                self.chat.draw(sc, f, held);
                if self.chat.typing {
                    self.draw_offers(sc, f);
                    self.draw_keys(sc, f);
                }
                String::new()
            }
            Page::Sessions => {
                self.chat.draw_list(sc, f, held);
                String::new()
            }
            Page::Settings => "Cài đặt".into(),
            Page::Wifi => "Wi-Fi".into(),
            Page::Password { ssid, .. } => name(ssid),
            Page::Try => "Gõ thử".into(),
        };
        text(sc, f, 34.0, if self.on_cli() { 72.0 } else { 92.0 }, 72.0, "‹", if self.held == Target::Back { WHITE } else { BLUE });
        let room = if self.page == Page::Wifi { 380.0 } else { 580.0 };
        text(sc, f, 100.0, 88.0, 48.0, &fit(f, 48.0, &title, room), WHITE);
        if matches!(self.page, Page::Wifi | Page::Password { .. }) {
            let (t, c) = if let Some(s) = &self.view.connecting {
                (format!("Đang kết nối {}…", name(s)), BLUE)
            } else if let Some((t, bad)) = &self.note {
                (t.clone(), if *bad { RED } else { GREEN })
            } else if !self.view.ready {
                ("Wi-Fi chưa sẵn sàng".into(), RED)
            } else if self.view.scanning {
                ("Đang dò mạng…".into(), GREY)
            } else if self.view.nets.is_empty() {
                ("Không thấy mạng nào".into(), GREY)
            } else {
                (String::new(), GREY)
            };
            text(sc, f, 34.0, 188.0, 30.0, &fit(f, 30.0, &t, 652.0), c);
        }
        match &self.page {
            Page::Settings => {
                round(sc, WIFI_ROW, 20.0, bg(Target::WifiRow));
                text(sc, f, 54.0, 229.0, 40.0, "Wi-Fi", WHITE);
                let v = self.view.current.as_ref().map_or("Chưa kết nối".into(), |c| name(c));
                let v = fit(f, 34.0, &v, 380.0);
                text(sc, f, 630.0 - width(f, 34.0, &v), 227.0, 34.0, &v, GREY);
                text(sc, f, 648.0, 230.0, 48.0, "›", GREY);
                round(sc, TRY_ROW, 20.0, bg(Target::TryRow));
                text(sc, f, 54.0, 359.0, 40.0, "Gõ thử tiếng Việt", WHITE);
                text(sc, f, 648.0, 360.0, 48.0, "›", GREY);
                round(sc, INFO_ROW, 20.0, bg(Target::InfoRow));
                text(sc, f, 54.0, 489.0, 40.0, "Thông tin máy", WHITE);
                text(sc, f, 648.0, 490.0, 48.0, "›", GREY);
            }
            Page::Try => self.draw_try(sc, f),
            Page::Cli(_) | Page::Chat | Page::Sessions => {}
            Page::Pin { first, text: pin, .. } => {
                let new = !self.pin.is_set();
                let t = match (new, first) { (false, _) => "Nhập mã PIN", (true, None) => "Đặt mã PIN mới", _ => "Nhập lại mã PIN" };
                centered(sc, f, W / 2.0, 250.0, 46.0, t, WHITE);
                centered(sc, f, W / 2.0, 370.0, 70.0, &"•".repeat(pin.len()), WHITE);
                let pause = self.pin.pause();
                if pause > 0 {
                    centered(sc, f, W / 2.0, 460.0, 30.0, &format!("Sai nhiều lần, thử lại sau {pause} giây"), RED);
                } else if let Some((t, _)) = &self.note {
                    centered(sc, f, W / 2.0, 460.0, 30.0, t, RED);
                } else if new {
                    centered(sc, f, W / 2.0, 460.0, 27.0, "Claude và Terminal có toàn quyền trên máy này,", GREY);
                    centered(sc, f, W / 2.0, 498.0, 27.0, "nên cần mã PIN mỗi khi màn hình vừa tắt.", GREY);
                }
                self.draw_keys(sc, f);
            }
            Page::Wifi => {
                round(sc, (530.0, 36.0, 166.0, 72.0), 20.0, bg(Target::Rescan));
                let on = !self.view.scanning && self.view.connecting.is_none();
                centered(sc, f, 613.0, 83.0, 32.0, "Dò lại", if on { WHITE } else { GREY });
            }
            Page::Password { text: pw, .. } => {
                round(sc, FIELD, 20.0, PANEL);
                if pw.is_empty() {
                    text(sc, f, 50.0, 298.0, 36.0, "Mật khẩu", GREY);
                } else {
                    let mut s = if self.show { pw.clone() } else { "•".repeat(pw.len()) };
                    while width(f, 38.0, &s) > 480.0 {
                        s.remove(0); // the end stays visible while typing
                    }
                    text(sc, f, 50.0, 298.0, 38.0, &s, WHITE);
                }
                centered(sc, f, 621.0, 297.0, 32.0, if self.show { "Ẩn" } else { "Hiện" }, BLUE);
                let ok = good_secret(pw);
                round(sc, CONNECT, 20.0, if !ok { TRACK } else if self.held == Target::Connect { PRESSED } else { (40, 100, 210) });
                centered(sc, f, 360.0, 449.0, 40.0, "Kết nối", if ok { WHITE } else { GREY });
                if !ok {
                    centered(sc, f, 360.0, 540.0, 28.0, "Mật khẩu cần ít nhất 8 ký tự", GREY);
                }
                self.draw_keys(sc, f);
            }
            Page::Home | Page::Info | Page::Own => {}
        }
    }

    /// The header, and below it the picture of the app; it stays in sc until there is a new one.
    fn draw_own(&mut self, sc: &mut Screen) {
        let (Some(f), Some(w)) = (&self.font, &mut self.window) else { return sc.clear() };
        if !w.painted || sc.buf.is_empty() {
            sc.clear();
        }
        let (there, low) = (w.paint(sc), w.keyboard.then(|| window::TOP + w.height()));
        sc.blank(0, window::TOP);
        text(sc, f, 34.0, 72.0, 72.0, "‹", if self.held == Target::Back { WHITE } else { BLUE });
        text(sc, f, 100.0, 64.0, 40.0, &fit(f, 40.0, &w.app.name, 580.0), WHITE);
        if let Some(why) = &w.ended {
            centered(sc, f, W / 2.0, 200.0, 40.0, if w.app.wrong.is_some() { "app.json có lỗi" } else { "App đã dừng" }, WHITE);
            let mut y = 260.0;
            for (s, px, c) in [(why, 30.0, RED), (&w.log(), 24.0, GREY)] {
                for l in wrap(f, px, s, W - 80.0).iter().take(16) {
                    text(sc, f, 40.0, y, px, l, c);
                    y += px * 1.4;
                }
                y += 20.0;
            }
            round(sc, (180.0, 1120.0, 360.0, 96.0), 20.0, if self.held == Target::Again { PRESSED } else { PANEL });
            centered(sc, f, W / 2.0, 1180.0, 34.0, "Chạm để mở lại", WHITE);
        } else if !there {
            centered(sc, f, W / 2.0, 640.0, 34.0, "Đang mở…", GREY);
        }
        if let Some(y) = low {
            sc.blank(y, H as usize);
            self.draw_offers(sc, f);
            self.draw_keys(sc, f);
        }
    }

    fn draw_keys(&self, sc: &mut Screen, f: &Typeface) {
        for (t, label, r) in self.keys() {
            let lit = t == Target::Shift && self.shift != Shift::Off;
            let r = (r.0 + 4.0, r.1 + 5.0, r.2 - 8.0, r.3 - 10.0);
            round(sc, r, 12.0, if lit { (40, 100, 210) } else if self.held == t { PRESSED } else { PANEL });
            let px = if label.chars().count() > 1 { 30.0 } else { 42.0 };
            centered(sc, f, r.0 + r.2 / 2.0, r.1 + r.3 / 2.0 + px * 0.34, px, &label, WHITE);
            if t == Target::Shift && self.shift == Shift::Lock {
                round(sc, (r.0 + r.2 / 2.0 - 16.0, r.1 + r.3 - 18.0, 32.0, 5.0), 2.0, WHITE);
            }
        }
    }

    fn draw_try(&self, sc: &mut Screen, f: &Typeface) {
        round(sc, (530.0, 36.0, 166.0, 72.0), 20.0, if self.held == Target::Clear { PRESSED } else { PANEL });
        centered(sc, f, 613.0, 83.0, 32.0, "Xóa hết", WHITE);
        round(sc, TEXT, 20.0, PANEL);
        let Some(ime) = &self.ime else {
            text(sc, f, 50.0, 212.0, 36.0, "Đang tải bộ gõ…", GREY);
            return;
        };
        let s = ime.text();
        let mut lines = wrap(f, 38.0, &s, TEXT.2 - 56.0);
        let fits = (TEXT.3 / LINE) as usize;
        let lines = lines.split_off(lines.len().saturating_sub(fits)); // the end stays visible
        for (i, l) in lines.iter().enumerate() {
            let y = TEXT.1 + 52.0 + i as f32 * LINE;
            text(sc, f, 50.0, y, 38.0, l, WHITE);
            if i + 1 == lines.len() {
                sc.rect((52.0 + width(f, 38.0, l)) as usize, y as usize - 36, 3, 46, BLUE); // the cursor
            }
        }
        if s.is_empty() {
            text(sc, f, 62.0, TEXT.1 + 52.0, 38.0, "Gõ Telex, ví dụ: tieengs Vieetj", GREY);
        }
        self.draw_offers(sc, f);
        self.draw_keys(sc, f);
    }

    fn draw_offers(&self, sc: &mut Screen, f: &Typeface) {
        for (i, r) in self.offer_cells() {
            round(sc, (r.0 + 4.0, r.1 + 5.0, r.2 - 8.0, r.3 - 10.0), 14.0, if self.held == Target::Offer(i) { PRESSED } else { TRACK });
            centered(sc, f, r.0 + r.2 / 2.0, r.1 + r.3 / 2.0 + 12.0, 36.0, &self.offers[i], WHITE);
        }
    }

    fn draw_list(&self, sc: &mut Screen, f: &Typeface) {
        for (i, n) in self.view.nets.iter().enumerate() {
            let y = LIST_Y + i as f32 * ROW - self.scroll;
            if y + ROW < LIST_Y || y > H {
                continue;
            }
            let used = self.view.current.as_ref() == Some(&n.ssid);
            round(sc, (24.0, y + 4.0, 672.0, ROW - 8.0), 18.0, if self.held == Target::Net(i) { PRESSED } else { PANEL });
            if used {
                line(sc, (46.0, y + 54.0), (56.0, y + 64.0), 5.0, GREEN);
                line(sc, (56.0, y + 64.0), (76.0, y + 40.0), 5.0, GREEN);
            }
            let saved = !used && self.view.saved.contains(&n.ssid);
            let c = if used { GREEN } else if n.sec == Sec::Unsupported { GREY } else { WHITE };
            text(sc, f, 94.0, y + 64.0, 36.0, &fit(f, 36.0, &name(&n.ssid), if saved { 350.0 } else { 450.0 }), c);
            if saved {
                text(sc, f, 470.0, y + 62.0, 26.0, "Đã lưu", GREY);
            }
            if n.sec != Sec::Open {
                lock(sc, 590.0, y + 52.0);
            }
            let bars = match n.signal { s if s >= -55 => 4, s if s >= -67 => 3, s if s >= -78 => 2, _ => 1 };
            for b in 0..4 {
                let h = 10.0 + 9.0 * b as f32;
                round(sc, (624.0 + 13.0 * b as f32, y + 70.0 - h, 9.0, h), 2.0, if b < bars { WHITE } else { TRACK });
            }
        }
        sc.rect(0, 0, W as usize, LIST_Y as usize, BG); // rows scroll under the header
    }
}

/// Lines no wider than max, broken at spaces; a longer word is broken anywhere.
pub fn wrap(f: &Typeface, px: f32, s: &str, max: f32) -> Vec<String> {
    let mut out = Vec::new();
    for p in s.split('\n') {
        let (mut l, mut w) = (String::new(), 0.0);
        for c in p.chars() {
            l.push(c);
            w += width(f, px, c.encode_utf8(&mut [0; 4]));
            if w > max && c != ' ' {
                let at = l.trim_end().rfind(' ').map_or(l.len() - c.len_utf8(), |i| i + 1);
                let rest = l.split_off(at);
                out.push(std::mem::replace(&mut l, rest));
                w = width(f, px, &l);
            }
        }
        out.push(l);
    }
    out
}

fn pinpad() -> Vec<(Target, String, Rect)> {
    let digit = |c: char| (Target::Key(c), c.to_string());
    let mut k: Vec<_> = ('1'..='9').map(digit).collect();
    k.extend([(Target::Delete, "Xóa".into()), digit('0'), (Target::PinOk, "OK".into())]);
    k.into_iter().enumerate().map(|(i, (t, l))| (t, l, ((i % 3) as f32 * 240.0, KEYS_Y - 120.0 + (i / 3) as f32 * 150.0, 240.0, 150.0))).collect()
}

/// The keyboard: what a key does, its label and its cell. Cells touch, so there are no dead gaps.
/// vi: for a text field, whether it types Vietnamese; None for a password. top: where it starts; high: a row.
fn keys(layer: Layer, shift: Shift, vi: Option<bool>, (top, high): (f32, f32)) -> Vec<(Target, String, Rect)> {
    let rows = match layer {
        Layer::Letters => ["qwertyuiop", "asdfghjkl", "zxcvbnm"],
        Layer::Digits => ["1234567890", "-/:;()$&@\"", ".,?!'"],
        Layer::Symbols => ["[]{}#%^*+=", "_\\|~<>`", ".,?!'"],
    };
    let mut out = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        let y = top + i as f32 * high;
        let side = if i == 2 { 108.0 } else { 0.0 };
        let w = if i == 2 { (W - 2.0 * side) / r.len() as f32 } else { W / 10.0 };
        let x0 = (W - w * r.len() as f32) / 2.0;
        for (k, c) in r.chars().enumerate() {
            let c = if shift == Shift::Off { c } else { c.to_ascii_uppercase() };
            out.push((Target::Key(c), c.to_string(), (x0 + k as f32 * w, y, w, high)));
        }
    }
    let y = top + 2.0 * high;
    out.push(match layer {
        Layer::Letters => (Target::Shift, "⇧".into(), (0.0, y, 108.0, high)),
        Layer::Digits => (Target::Layer(Layer::Symbols), "#+=".into(), (0.0, y, 108.0, high)),
        Layer::Symbols => (Target::Layer(Layer::Digits), "123".into(), (0.0, y, 108.0, high)),
    });
    out.push((Target::Delete, "Xóa".into(), (W - 108.0, y, 108.0, high)));
    let y = y + high;
    let (l, t) = if layer == Layer::Letters { (Layer::Digits, "123") } else { (Layer::Letters, "ABC") };
    let row = match vi {
        None => vec![(Target::Layer(l), t, 180.0), (Target::Key(' '), "Dấu cách", W - 180.0)],
        Some(vi) => vec![(Target::Layer(l), t, 108.0), (Target::Vi, if vi { "VI" } else { "EN" }, 100.0), (Target::Key(','), ",", 72.0),
            (Target::Key(' '), "Dấu cách", 260.0), (Target::Key('.'), ".", 72.0), (Target::Key('\n'), "↵", 108.0)],
    };
    let mut x = 0.0;
    for (t, label, w) in row {
        out.push((t, label.into(), (x, y, w, high)));
        x += w;
    }
    out
}

pub fn scale(f: &Typeface, px: f32) -> PxScale {
    PxScale::from(px * f.height_unscaled() / f.units_per_em().unwrap_or(2048.0)) // px is the em size
}

pub fn width(f: &Typeface, px: f32, s: &str) -> f32 {
    s.chars().map(|c| glyph(f, px, c, |g| g.advance)).sum()
}

pub fn fit(f: &Typeface, px: f32, s: &str, max: f32) -> String {
    if width(f, px, s) <= max {
        return s.into();
    }
    let mut c: Vec<char> = s.chars().collect();
    while c.pop().is_some() {
        let t = format!("{}…", c.iter().collect::<String>().trim_end());
        if width(f, px, &t) <= max {
            return t;
        }
    }
    String::new()
}

fn blend(sc: &mut Screen, x: i32, y: i32, c: Rgb, a: f32) {
    if x < 0 || y < 0 || x as usize >= sc.w || y as usize >= sc.h || a <= 0.0 {
        return;
    }
    let i = y as usize * sc.stride + x as usize * 4;
    let a = (a.min(1.0) * 256.0) as i32;
    for (k, v) in [c.2, c.1, c.0].into_iter().enumerate() {
        let d = sc.buf[i + k] as i32;
        sc.buf[i + k] = (d + ((v as i32 - d) * a >> 8)) as u8;
    }
}

/// A drawn character: its place next to the pen, its width, how much of each pixel it covers, and the advance.
struct Glyph {
    x: i32,
    y: i32,
    w: usize,
    cover: Vec<u8>,
    advance: f32,
}

thread_local!(static GLYPHS: RefCell<HashMap<(char, u32), Glyph>> = RefCell::default());

/// The character at this size; drawn once and kept, as drawing outlines is slow. There is one font.
fn glyph<R>(f: &Typeface, px: f32, ch: char, go: impl FnOnce(&Glyph) -> R) -> R {
    GLYPHS.with_borrow_mut(|m| go(m.entry((ch, px.to_bits())).or_insert_with(|| {
        let sf = f.as_scaled(scale(f, px));
        let id = match sf.glyph_id(ch) { i if i.0 == 0 => sf.glyph_id('□'), i => i }; // not in the font
        let mut g = Glyph { x: 0, y: 0, w: 0, cover: Vec::new(), advance: sf.h_advance(id) };
        if let Some(o) = f.outline_glyph(id.with_scale_and_position(sf.scale(), point(0.0, 0.0))) {
            let b = o.px_bounds();
            (g.x, g.y, g.w) = (b.min.x as i32, b.min.y as i32, b.width() as usize);
            o.draw(|_, _, v| g.cover.push((v * 255.0) as u8)); // row by row
        }
        g
    })))
}

/// y is the baseline.
pub fn text(sc: &mut Screen, f: &Typeface, mut x: f32, y: f32, px: f32, s: &str, c: Rgb) {
    for ch in s.chars() {
        glyph(f, px, ch, |g| {
            for (i, v) in g.cover.iter().enumerate() {
                blend(sc, x.round() as i32 + g.x + (i % g.w) as i32, y.round() as i32 + g.y + (i / g.w) as i32, c, *v as f32 / 255.0);
            }
            x += g.advance;
        });
    }
}

pub fn centered(sc: &mut Screen, f: &Typeface, cx: f32, y: f32, px: f32, s: &str, c: Rgb) {
    text(sc, f, cx - width(f, px, s) / 2.0, y, px, s, c);
}

/// Every pixel in a box, with how much of it the shape covers; d is the distance to its edge, negative inside.
pub fn shape(sc: &mut Screen, r: Rect, c: Rgb, d: impl Fn(f32, f32) -> f32) {
    for y in r.1.floor() as i32..(r.1 + r.3).ceil() as i32 {
        for x in r.0.floor() as i32..(r.0 + r.2).ceil() as i32 {
            blend(sc, x, y, c, (0.5 - d(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0));
        }
    }
}

pub fn round(sc: &mut Screen, r: Rect, rad: f32, c: Rgb) {
    let (cx, cy) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
    let d = |x: f32, y: f32| {
        let (qx, qy) = ((x - cx).abs() - r.2 / 2.0 + rad, (y - cy).abs() - r.3 / 2.0 + rad);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad
    };
    // Only the corners and the outermost pixels need the distance; the inside is filled
    let (x0, y0, x1, y1) = (r.0.floor(), r.1.floor(), (r.0 + r.2).ceil(), (r.1 + r.3).ceil());
    let (e, m) = (rad.ceil() + 1.0, 2.0);
    if x1 - x0 <= 2.0 * e || y1 - y0 <= 2.0 * e {
        return shape(sc, r, c, d);
    }
    for (y, h, side) in [(y0, m, x1 - x0), (y0 + m, e - m, e), (y0 + e, y1 - y0 - 2.0 * e, m), (y1 - e, e - m, e), (y1 - m, m, x1 - x0)] {
        if side == x1 - x0 {
            shape(sc, (x0, y, side, h), c, d);
        } else {
            shape(sc, (x0, y, side, h), c, d);
            shape(sc, (x1 - side, y, side, h), c, d);
            sc.rect((x0 + side) as usize, y as usize, (x1 - x0 - 2.0 * side) as usize, h as usize, c);
        }
    }
}

pub fn line(sc: &mut Screen, a: (f32, f32), b: (f32, f32), w: f32, c: Rgb) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let r = (a.0.min(b.0) - w, a.1.min(b.1) - w, dx.abs() + 2.0 * w, dy.abs() + 2.0 * w);
    shape(sc, r, c, |x, y| {
        let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (x - a.0 - t * dx).hypot(y - a.1 - t * dy) - w / 2.0
    });
}

pub fn microphone(sc: &mut Screen, cx: f32, cy: f32, c: Rgb) {
    round(sc, (cx - 7.5, cy - 21.0, 15.0, 27.0), 7.5, c);
    let y0 = cy - 2.0; // the holder: a half ring below, on a stand
    shape(sc, (cx - 15.0, y0, 30.0, 16.0), c, |x, y| (((x - cx).hypot(y - y0) - 12.5).abs() - 1.5).max(y0 - y));
    shape(sc, (cx - 2.0, cy + 11.0, 4.0, 7.0), c, |x, _| (x - cx).abs() - 1.5);
    round(sc, (cx - 8.0, cy + 17.0, 16.0, 3.0), 1.5, c);
}

pub fn gear(sc: &mut Screen, cx: f32, cy: f32, r: f32, c: Rgb) {
    shape(sc, (cx - r - 1.0, cy - r - 1.0, 2.0 * r + 2.0, 2.0 * r + 2.0), c, |x, y| {
        let (d, a) = ((x - cx).hypot(y - cy), (y - cy).atan2(x - cx));
        let edge = r * (0.86 + 0.14 * ((a * 8.0).cos() * 3.0).clamp(-1.0, 1.0));
        (d - edge).max(r * 0.38 - d)
    });
}

fn lock(sc: &mut Screen, cx: f32, cy: f32) {
    shape(sc, (cx - 9.0, cy - 17.0, 18.0, 16.0), GREY, |x, y| ((x - cx).hypot((y - cy + 6.0).min(0.0)) - 7.0).abs() - 1.6);
    round(sc, (cx - 11.0, cy - 3.0, 22.0, 18.0), 4.0, GREY);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ui(nets: Vec<Net>, current: Option<&[u8]>, saved: &[&[u8]]) -> Ui {
        let mut u = Ui::new();
        u.view = View { ready: true, nets, current: current.map(|c| c.to_vec()), saved: saved.iter().map(|s| s.to_vec()).collect(), ..View::default() };
        u
    }
    fn net(s: &str, sec: Sec) -> Net {
        Net { ssid: s.into(), signal: -50, sec }
    }
    fn tap(u: &mut Ui, x: f32, y: f32) -> Option<Job> {
        assert!(u.touch(Touch::Down(x, y)).is_none());
        u.touch(Touch::Up(x, y))
    }
    fn place(own: &[Entry], a: App) -> (f32, f32) {
        let all = (0..H as i32).step_by(20).flat_map(|y| (0..W as i32).step_by(20).map(move |x| (x as f32, y as f32)));
        all.filter(|p| home::app_at(own, p.0, p.1) == Some(a)).nth(20).unwrap()
    }
    fn open_app(u: &mut Ui, a: App) {
        assert!(u.on_home());
        let (x, y) = place(&u.apps.list, a);
        assert!(tap(u, x, y).is_none());
    }
    fn press_key(u: &mut Ui, t: Target) {
        let r = u.keys().into_iter().find(|k| k.0 == t).unwrap_or_else(|| panic!("{t:?}")).2;
        assert!(tap(u, r.0 + r.2 / 2.0, r.1 + r.3 / 2.0).is_none());
    }
    #[test]
    fn every_password_character_can_be_typed() {
        for c in ' '..='~' {
            let mut u = ui(vec![], None, &[]);
            u.open(Page::Password { ssid: b"x".to_vec(), text: String::new() });
            if c.is_ascii_uppercase() {
                press_key(&mut u, Target::Shift);
            } else if !c.is_ascii_lowercase() {
                press_key(&mut u, Target::Layer(Layer::Digits));
                if !u.keys().iter().any(|k| k.0 == Target::Key(c)) {
                    press_key(&mut u, Target::Layer(Layer::Symbols));
                }
            }
            press_key(&mut u, Target::Key(c));
            assert_eq!(u.page, Page::Password { ssid: b"x".to_vec(), text: c.to_string() });
        }
    }
    #[test]
    fn labels_are_in_the_font() {
        let f = Ui::new().font.unwrap();
        let mut s = "‹›…•□→·+−←↑↓⇧Cài đặt Chưa kết nối Dò lại Mật khẩu Hiện Ẩn Đang dò mạng nghe, chạm để dừng chuyển thành chữ… Không thấy sẵn sàng đã quay Thông tin máy Claude Terminal phải thuộc một user thường 0123456789:%".to_string();
        for l in [Layer::Letters, Layer::Digits, Layer::Symbols] {
            s.extend(keys(l, Shift::Off, Some(true), (KEYS_Y, KEY_H)).into_iter().map(|k| k.1));
        }
        let vi = "aàáảãạăằắẳẵặâầấẩẫậeèéẻẽẹêềếểễệiìíỉĩịoòóỏõọôồốổỗộơờớởỡợuùúủũụưừứửữựyỳýỷỹỵđ";
        s = s + vi + &vi.to_uppercase();
        assert_eq!(s.chars().filter(|c| f.glyph_id(*c).0 == 0).collect::<String>(), "");
    }
    #[test]
    fn from_home_and_back() {
        let mut u = ui(vec![], None, &[]);
        let mut sc = Screen { w: 720, h: 1280, stride: 2880, buf: vec![0; 2880 * 1280] };
        let back = |u: &mut Ui| tap(u, 60.0, 70.0);
        open_app(&mut u, App::Settings);
        assert_eq!(u.page, Page::Settings);
        tap(&mut u, 300.0, 470.0);
        assert!(u.on_info() && !u.on_home() && !u.stale());
        u.draw(&mut sc);
        back(&mut u);
        assert_eq!(u.page, Page::Settings);
        back(&mut u);
        assert!(u.on_home());
        open_app(&mut u, App::Claude);
        assert!(matches!(u.page, Page::Pin { .. }));
        back(&mut u);
        assert!(u.on_home() && !u.on_claude());
        // A finger that leaves the icon opens nothing, wherever it lifts
        let (a, b) = (place(&[], App::Settings), place(&[], App::Claude));
        for to in [b, (a.0, 1200.0)] {
            u.touch(Touch::Down(a.0, a.1));
            u.touch(Touch::Move(to.0, to.1));
            u.touch(Touch::Up(to.0, to.1));
            assert!(u.on_home() && u.held == Target::Nothing);
        }
    }
    #[test]
    fn home_is_drawn_only_when_something_changed() {
        let mut u = ui(vec![], None, &[]);
        let mut sc = Screen { w: 720, h: 1280, stride: 2880, buf: vec![0; 2880 * 1280] };
        assert!(u.stale()); // not drawn yet
        // The minute may end between drawing and looking: then once more
        assert!((0..2).any(|_| { u.draw(&mut sc); !u.stale() }));
        u.view.current = Some(b"Home".to_vec());
        assert!(u.stale());
        assert!((0..2).any(|_| { u.draw(&mut sc); !u.stale() }));
        u.open(Page::Settings);
        u.view.current = None;
        assert!(!u.stale()); // only the home screen has that row
    }
    #[test]
    fn without_the_font_there_is_the_information_page() {
        let mut u = ui(vec![], None, &[]);
        u.font = None;
        u.reset();
        assert!(u.on_info() && !u.on_home());
        assert!(tap(&mut u, 60.0, 70.0).is_none() && u.on_info());
        let mut sc = Screen { w: 720, h: 1280, stride: 2880, buf: vec![9; 2880 * 1280] };
        u.draw(&mut sc);
        assert_eq!(sc.buf[..4], crate::px(BG)); // what was there before is gone
    }
    #[test]
    fn choosing_a_network() {
        let nets = vec![net("Home", Sec::Psk), net("old", Sec::Psk), net("new", Sec::Psk), net("cafe", Sec::Open), net("w3", Sec::Unsupported)];
        let mut u = ui(nets, Some(b"Home"), &[b"Home", b"old"]);
        let row = |i: usize| LIST_Y + ROW * (i as f32 + 0.5);
        open_app(&mut u, App::Settings);
        assert!(matches!(tap(&mut u, 300.0, 200.0), Some(Job::Scan)));
        assert!(tap(&mut u, 300.0, row(0)).is_none() && u.page == Page::Wifi);
        assert!(matches!(tap(&mut u, 300.0, row(1)), Some(Job::Connect { secret: None, .. })));
        assert!(matches!(tap(&mut u, 300.0, row(3)), Some(Job::Connect { secret: None, sec: Sec::Open, .. })));
        assert!(tap(&mut u, 300.0, row(4)).is_none() && u.page == Page::Wifi);
        assert!(tap(&mut u, 300.0, row(2)).is_none());
        for c in "passwor".chars() {
            press_key(&mut u, Target::Key(c));
        }
        assert!(tap(&mut u, 300.0, 430.0).is_none()); // seven characters: too short
        press_key(&mut u, Target::Key('d'));
        let Some(Job::Connect { ssid, secret, .. }) = tap(&mut u, 300.0, 430.0) else { panic!() };
        assert_eq!((ssid.as_slice(), secret.as_deref()), (&b"new"[..], Some("password")));
        u.view.connecting = Some(b"new".to_vec());
        assert!(tap(&mut u, 300.0, row(1)).is_none()); // one attempt at a time
        u.view.connecting = None;
        u.done(b"new".to_vec(), Err(Fail::WrongKey));
        assert_eq!(u.page, Page::Password { ssid: b"new".to_vec(), text: String::new() });
        assert_eq!(u.note, Some(("Sai mật khẩu, đã quay lại Home".into(), true)));
        u.reset();
        assert!(u.on_home() && u.note.is_none());
    }
    #[test]
    fn a_request_replaces_the_keyboard() {
        use crate::claude::{Ask, Event};
        let mut u = ui(vec![], None, &[]);
        u.set_words(Some(&Words::load()));
        u.open(Page::Chat);
        tap(&mut u, 200.0, 1220.0);
        "chaof".chars().for_each(|c| press_key(&mut u, Target::Key(c)));
        let ask = Ask { id: "a".into(), title: "t".into(), detail: "ls".into(), input: Default::default(), session: None, questions: vec![] };
        assert!(u.chat.event(0, Event::Ask(Box::new(ask))));
        u.draw(&mut Screen { w: 720, h: 1280, stride: 2880, buf: vec![0; 2880 * 1280] });
        assert_eq!(u.target(300.0, 1125.0), Target::Nothing); // too soon after it came up
        std::thread::sleep(Duration::from_millis(720));
        assert_eq!(u.target(300.0, 1125.0), Target::Chat(Tap::Allow));
        assert_eq!(u.target(300.0, 1215.0), Target::Chat(Tap::Deny));
        assert_eq!(u.chat.ime.as_ref().unwrap().text(), "chào"); // the draft is kept
    }
    #[test]
    fn the_pin_guards_the_chat() {
        let file = format!("{}/statusd-ui-pin-{}", std::env::temp_dir().display(), std::process::id());
        let mut u = ui(vec![], None, &[]);
        u.pin = Pin::new(&file);
        let digits = |u: &mut Ui, s: &str| {
            s.chars().for_each(|c| press_key(u, Target::Key(c)));
            press_key(u, Target::PinOk);
        };
        let claude = |u: &mut Ui| open_app(u, App::Claude);
        let at = |u: &Ui, i: usize| u.page == Page::Cli(i);
        claude(&mut u);
        digits(&mut u, "123"); // too short
        digits(&mut u, "1234");
        digits(&mut u, "1235"); // not the same: from the start
        assert!(!u.pin.is_set() && !u.on_claude());
        digits(&mut u, "1234");
        digits(&mut u, "1234");
        assert!(u.pin.is_set() && u.on_cli() && u.on_claude());
        tap(&mut u, 60.0, 70.0);
        claude(&mut u);
        assert!(at(&u, CLAUDE)); // the screen stayed on
        tap(&mut u, 60.0, 70.0);
        open_app(&mut u, App::Terminal); // one PIN for both
        assert!(at(&u, SHELL) && u.on_claude());
        u.reset(); // it went dark
        assert!(u.on_home());
        claude(&mut u);
        digits(&mut u, "1111");
        assert!(!u.on_claude() && u.note.is_some());
        digits(&mut u, "1234");
        assert!(at(&u, CLAUDE));
        u.reset();
        open_app(&mut u, App::Terminal);
        assert!(!u.on_cli()); // it asks here too
        digits(&mut u, "1234");
        assert!(at(&u, SHELL)); // and opens what was tapped
        std::fs::remove_file(&file).unwrap();
    }
    #[test]
    fn the_terminal_page() {
        let mut u = ui(vec![], None, &[]);
        u.set_words(Some(&Words::load()));
        u.open(Page::Cli(CLAUDE));
        // Every place on the page does one thing, with and without the keyboard
        for typing in [true, false] {
            u.cli[CLAUDE].typing = typing;
            assert_eq!(u.target(60.0, 40.0), Target::Back);
            assert_eq!(u.target(550.0, 40.0), Target::Zoom(false));
            assert_eq!(u.target(650.0, 40.0), Target::Zoom(true));
            assert_eq!(u.target(360.0, 400.0), Target::Terminal);
            let y = if typing { 826.0 } else { 1242.0 };
            assert_eq!(u.target(40.0, y), Target::Special(cli::Key::Esc));
            assert_eq!(u.target(620.0, y), Target::Special(cli::Key::Right));
            assert_eq!(u.target(700.0, y), Target::Special(cli::Key::Mic));
            assert_eq!(u.keys().is_empty(), !typing);
        }
        u.cli[CLAUDE].typing = true;
        let mut low = 0f32;
        for (t, _, r) in u.keys() {
            assert_eq!(u.target(r.0 + r.2 / 2.0, r.1 + r.3 / 2.0), t);
            low = low.max(r.1 + r.3);
        }
        assert_eq!(low, H);
        press_key(&mut u, Target::Vi);
        assert!(!u.cli[CLAUDE].ime.as_ref().unwrap().vi && u.chat.ime.as_ref().unwrap().vi);
        u.open(Page::Cli(SHELL)); // commands: without Telex, until it is asked for
        assert!(!u.cli[SHELL].ime.as_ref().unwrap().vi && u.offers.is_empty());
        press_key(&mut u, Target::Vi);
        assert!(u.cli[SHELL].ime.as_ref().unwrap().vi && !u.cli[CLAUDE].ime.as_ref().unwrap().vi);
        u.set_words(None);
        u.set_words(Some(&Words::load())); // the choice outlives the word lists
        assert!(u.cli[SHELL].ime.as_ref().unwrap().vi && !u.cli[CLAUDE].ime.as_ref().unwrap().vi);
        u.open(Page::Cli(CLAUDE));
        // A drag on the terminal is no tap; an arrow held down repeats, and lifting it does not count
        u.touch(Touch::Down(300.0, 300.0));
        u.touch(Touch::Move(300.0, 500.0));
        u.touch(Touch::Up(300.0, 500.0));
        assert!(u.cli[CLAUDE].typing);
        u.touch(Touch::Down(500.0, 826.0));
        assert!(u.repeating());
        u.touch(Touch::Up(500.0, 826.0));
        assert!(!u.repeating());
        u.reset();
        assert!(u.on_home());
    }
    /// Takes what the apps say until it is so.
    fn until(u: &mut Ui, rx: &std::sync::mpsc::Receiver<(u32, window::Event)>, what: &str, mut is: impl FnMut(&mut Ui) -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !is(u) {
            assert!(Instant::now() < end, "{what}");
            if let Ok((run, e)) = rx.recv_timeout(Duration::from_millis(20)) {
                u.own_event(run, e);
            }
        }
    }
    #[test]
    fn an_app_that_draws() {
        let p = apps::tests::Place::new("ui");
        let mut u = ui(vec![], None, &[]);
        let (tx, rx) = std::sync::mpsc::channel();
        u.listen(std::sync::Arc::new(move |run, e| tx.send((run, e)).is_ok()));
        u.apps = Apps::new(&p.0);
        let mut sc = Screen { w: 720, h: 1280, stride: 2880, buf: vec![0; 2880 * 1280] };
        u.draw(&mut sc);
        p.app("so", r#"{"name": "Sổ", "run": "sh ./run"}"#);
        std::fs::write(format!("{}/so/run", p.0), "echo $$ > pid; head -c 2880 /dev/zero | tr '\\0' '\\377' 1<>/proc/self/fd/$APP_FD; echo keyboard on; echo frame
            while read -r l; do echo \"$l\" >> told; case $l in enter) exit 5;; esac; done").unwrap();
        assert!(u.stale()); // it came while the home screen was open
        u.draw(&mut sc);
        let at = |sc: &Screen, y: usize| sc.buf[y * 2880 + 1000];
        assert_ne!(at(&sc, window::TOP), 255);
        let app = App::Own(u.apps.list[0].id);
        open_app(&mut u, app); // without the PIN
        assert!(u.on_own() && u.lasting() && !u.on_home());
        until(&mut u, &rx, "keyboard", |u| u.window().unwrap().keyboard && u.wants_words());
        u.set_words(Some(&Words::load()));
        until(&mut u, &rx, "picture", |u| { u.draw(&mut sc); at(&sc, window::TOP) == 255 });
        u.draw(&mut sc);
        assert_eq!(at(&sc, window::TOP), 255); // it stays without a new frame
        // The picture is the app's, the rest is not
        assert!(u.give(Touch::Down(300.0, 200.0)) && u.give(Touch::Up(300.0, 200.0)) && !u.give(Touch::Down(300.0, 1000.0)));
        for c in "chaof".chars() {
            press_key(&mut u, Target::Key(c));
        }
        assert!(!u.offers.is_empty());
        for (i, r) in u.offer_cells() {
            assert_eq!(u.target(r.0 + 5.0, r.1 + 5.0), Target::Offer(i));
        }
        press_key(&mut u, Target::Delete);
        press_key(&mut u, Target::Key('\n'));
        let told = || std::fs::read_to_string(format!("{}/so/told", p.0)).unwrap();
        until(&mut u, &rx, "its end", |u| u.stopped());
        let t = told();
        assert!(t.contains("down 300 108\nup 300 108\n") && t.contains("type c\ntype h\n") && t.ends_with("erase 1\nenter\n") && t.contains("type ào\n"), "{t}");
        u.draw(&mut sc);
        tap(&mut u, 360.0, 1160.0); // again
        assert!(u.on_own() && !u.stopped());
        until(&mut u, &rx, "its second start", |u| u.window().unwrap().keyboard);
        let pid = std::fs::read_to_string(format!("{}/so/pid", p.0)).unwrap().trim().to_string();
        u.reset(); // the screen went off: nothing of it stays
        let end = Instant::now() + Duration::from_secs(5);
        while std::fs::metadata(format!("/proc/{pid}")).is_ok() {
            assert!(Instant::now() < end, "still runs");
            std::thread::sleep(Duration::from_millis(20));
        }
        // One that ends well: back to the home screen. One with a mistake says so, and never runs
        std::fs::write(format!("{}/so/run", p.0), "exit 0").unwrap();
        open_app(&mut u, app);
        until(&mut u, &rx, "home", |u| u.on_home());
        p.app("so", r#"{"nam": "Sổ", "run": "sh ./run", "root": true}"#);
        open_app(&mut u, app);
        assert!(u.stopped() && u.window().unwrap().ended.as_ref().unwrap().contains("nam"));
        u.draw(&mut sc);
        tap(&mut u, 60.0, 40.0);
        std::fs::remove_dir_all(format!("{}/so", p.0)).unwrap();
        let (x, y) = place(&u.apps.list, app);
        tap(&mut u, x, y); // it is gone, but was still to be seen
        assert!(!u.on_own() && !u.on_cli());
    }
    #[test]
    fn an_app_on_the_terminal_page() {
        let p = apps::tests::Place::new("ui-terminal");
        let pin = format!("{}/pin", p.0);
        let mut u = ui(vec![], None, &[]);
        u.pin = Pin::new(&pin);
        u.pin.set("1234").unwrap();
        u.apps = Apps::new(&p.0);
        p.app("top", r#"{"name": "Tiến trình", "run": "htop", "kind": "terminal"}"#);
        p.app("open", r#"{"run": "htop", "kind": "terminal", "pin": false}"#);
        assert!(u.stale());
        let (open, top) = (App::Own(u.apps.list[0].id), App::Own(u.apps.list[1].id));
        open_app(&mut u, open);
        assert!(u.on_cli() && u.at() == OWN);
        tap(&mut u, 60.0, 40.0);
        open_app(&mut u, top);
        assert!(matches!(u.page, Page::Pin { .. }));
        u.draw(&mut Screen { w: 720, h: 1280, stride: 2880, buf: vec![0; 2880 * 1280] });
        for c in "1234".chars() {
            press_key(&mut u, Target::Key(c));
        }
        press_key(&mut u, Target::PinOk);
        assert!(u.on_cli() && u.at() == OWN && u.lasting());
        // Another app in its place under a lifting finger: the one that was touched opens
        tap(&mut u, 60.0, 40.0);
        let (x, y) = place(&u.apps.list, top);
        u.touch(Touch::Down(x, y));
        std::fs::remove_dir_all(format!("{}/open", p.0)).unwrap();
        assert!(!u.apps.list.is_empty() && { u.stale(); u.apps.list.len() == 2 }); // nothing moves under a finger
        u.touch(Touch::Up(x, y));
        assert!(u.at() == OWN && u.on_cli());
    }
    #[test]
    fn trying_vietnamese() {
        let mut u = ui(vec![], None, &[]);
        u.set_words(Some(&Words::load()));
        open_app(&mut u, App::Settings);
        tap(&mut u, 300.0, 340.0);
        assert_eq!(u.page, Page::Try);
        press_key(&mut u, Target::Shift);
        press_key(&mut u, Target::Key('T'));
        "ieengs vieetj, ki".chars().for_each(|c| press_key(&mut u, Target::Key(c)));
        assert_eq!(u.ime.as_ref().unwrap().text(), "Tiếng việt, ki");
        let (word, r) = (u.offers[0].clone(), u.offer_cells()[0].1);
        tap(&mut u, r.0 + 20.0, r.1 + 20.0);
        assert_eq!(u.ime.as_ref().unwrap().text(), format!("Tiếng việt, {word} "));
        press_key(&mut u, Target::Vi);
        "aa".chars().for_each(|c| press_key(&mut u, Target::Key(c)));
        assert!(u.ime.as_ref().unwrap().text().ends_with(" aa"));
        // Delete held down goes on deleting; lifting the finger does not delete once more
        let r = u.keys().into_iter().find(|k| k.0 == Target::Delete).unwrap().2;
        u.touch(Touch::Down(r.0 + 9.0, r.1 + 9.0));
        assert!(u.repeating() && !u.tick());
        std::thread::sleep(Duration::from_millis(460));
        assert!(u.tick() && !u.tick());
        u.touch(Touch::Up(r.0 + 9.0, r.1 + 9.0));
        assert!(!u.repeating() && u.ime.as_ref().unwrap().text().ends_with(" a"));
        u.reset(); // the memory of the word lists goes, and they come back with the next keyboard
        assert!(u.ime.is_none() && !u.wants_words());
        u.open(Page::Try);
        assert!(u.wants_words() && !u.wants_words());
        u.set_words(Some(&Words::load()));
        assert!(u.ime.as_ref().unwrap().text().is_empty() && !u.wants_words());
    }
    #[test]
    fn filled_boxes_look_the_same() {
        for (r, rad) in [((4.0, 5.0, 64.0, 110.0), 12.0), ((3.3, 7.6, 91.7, 68.4), 14.0), ((1.0, 2.0, 9.0, 37.0), 2.0), ((5.0, 5.0, 32.0, 5.0), 2.0)] {
            let mut a = Screen { w: 120, h: 130, stride: 480, buf: vec![0; 480 * 130] };
            a.clear();
            let mut b = Screen { w: 120, h: 130, stride: 480, buf: a.buf.clone() };
            round(&mut a, r, rad, WHITE);
            let (cx, cy) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
            shape(&mut b, r, WHITE, |x, y| {
                let (qx, qy) = ((x - cx).abs() - r.2 / 2.0 + rad, (y - cy).abs() - r.3 / 2.0 + rad);
                qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad
            });
            assert!(a.buf == b.buf, "{r:?}");
        }
    }
    #[test]
    fn wrapping() {
        let f = Ui::new().font.unwrap();
        let s = "một hai ba bốn năm sáu bảy tám chín mười\n\n".to_string() + &"x".repeat(80);
        let l = wrap(&f, 38.0, &s, 400.0);
        assert_eq!(l.concat(), s.replace('\n', ""));
        assert!(l.iter().all(|l| width(&f, 38.0, l.trim_end()) <= 400.0) && l.contains(&String::new()));
        assert_eq!(wrap(&f, 38.0, "", 400.0), [""]);
    }
    #[test]
    fn scrolling_is_not_a_tap() {
        let mut u = ui((0..30).map(|i| net(&format!("n{i}"), Sec::Psk)).collect(), None, &[]);
        u.open(Page::Wifi);
        u.touch(Touch::Down(300.0, 900.0));
        u.touch(Touch::Move(300.0, 500.0));
        assert!(u.touch(Touch::Up(300.0, 500.0)).is_none());
        assert_eq!((u.scroll, &u.page), (400.0, &Page::Wifi));
        assert_eq!(u.target(300.0, LIST_Y + 1.0), Target::Net(3));
        u.set_view(View::default());
        assert_eq!(u.scroll, 0.0);
    }
}
