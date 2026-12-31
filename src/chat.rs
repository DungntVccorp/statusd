//! The Claude page: the conversation, the field to write in, permission requests and questions as a card,
//! and the list of sessions. claude.rs runs Claude Code; the keyboard and the PIN are in ui.rs.
use crate::claude::{self, Ask, Claude, Event, Item, Session, State, Tell};
use crate::ime::Ime;
use crate::ui::{centered, fit, inside, round, text, width, wrap, Rect, H, OFFERS_Y, PANEL, PRESSED, W};
use crate::{Rgb, Screen, BG, BLUE, GREEN, GREY, RED, TRACK, WHITE, YELLOW};
use ab_glyph::FontVec;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const TOP: f32 = 130.0; // below the header
const PX: f32 = 31.0;
const LINE: f32 = 43.0;
const CARD_LINE: f32 = 39.0;
const BUTTON: f32 = 94.0;
const ROW: f32 = 120.0;
const LIST: f32 = 150.0;
const SIDE: Rect = (510.0, 20.0, 190.0, 100.0);
const ACTION: Rgb = (40, 100, 210);
const MINE: Rgb = (34, 52, 92);
const CODE: Rgb = (24, 24, 31);
const GUARD: Duration = Duration::from_millis(700); // a card that just appeared under the finger takes no tap
const IDLE: Duration = Duration::from_secs(30 * 60); // then Claude Code is closed; the session goes on when it is used again
const KEEP: usize = 300; // messages on the page

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tap {
    Sessions,
    Field,
    Send,
    Stop,
    Allow,
    Session,
    Deny,
    Option(usize),
    Done,
    Other,
    New,
    Open(usize),
    Body,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Mine,
    Plain,
    Head,
    Code,
    Tool(State),
    Note(bool),
    Gap,
}

struct Line(String, Kind);

struct Entry {
    item: Item,
    lines: Vec<Line>, // empty until drawn
}

pub struct Chat {
    tell: Option<Tell>,
    run: u32, // events of older runs are ignored
    claude: Option<Claude>,
    session: Option<String>,
    items: Vec<Entry>,
    live: String, // the text that is coming in
    live_lines: Vec<Line>,
    asks: Vec<Ask>,
    answers: Vec<String>, // to the questions of the first ask, so far
    picked: Vec<usize>,
    other: bool, // the next text sent answers the question
    card: Vec<String>,
    card_of: (String, usize),
    card_scroll: f32,
    since: Instant,
    ready: bool,
    busy: bool,
    stopping: Option<Instant>,
    limit: String,
    unread: bool,
    pub ime: Option<Ime>,
    pub typing: bool, // the keyboard is open
    pub visible: bool,
    scroll: f32, // up from the end
    height: f32,
    list: Option<Vec<Session>>,
    list_scroll: f32,
    used: Instant,
}

fn hit(taps: Vec<(Tap, Rect)>, x: f32, y: f32) -> Option<Tap> {
    taps.into_iter().find(|t| inside(t.1, x, y)).map(|t| t.0)
}

/// Without the marks of inline markdown, and with line breaks and tabs the page can draw.
fn plain(s: &str) -> String {
    s.replace("**", "").replace('`', "").replace('\t', "  ")
}

fn lines(f: &FontVec, item: &Item) -> Vec<Line> {
    let w = W - 60.0;
    let mut out = Vec::new();
    match item {
        Item::User(t) => out.extend(wrap(f, PX, &t.replace('\t', "  "), w - 20.0).into_iter().map(|l| Line(l, Kind::Mine))),
        Item::Tool { what, state, .. } => out.push(Line(fit(f, 27.0, what, w - 36.0), Kind::Tool(*state))),
        Item::Note(t, bad) => out.extend(wrap(f, 27.0, t, w).into_iter().map(|l| Line(l, Kind::Note(*bad)))),
        Item::Text(t) => {
            out.push(Line(String::new(), Kind::Gap));
            let mut code = false;
            for l in t.split('\n') {
                if l.trim_start().starts_with("```") {
                    code = !code;
                } else if code {
                    out.extend(wrap(f, 27.0, &l.replace('\t', "  "), w - 16.0).into_iter().map(|l| Line(l, Kind::Code)));
                } else if l.starts_with('#') {
                    out.extend(wrap(f, PX, plain(l).trim_start_matches('#').trim(), w).into_iter().map(|l| Line(l, Kind::Head)));
                } else {
                    let i = l.len() - l.trim_start().len();
                    let l = match l[i..].strip_prefix("- ").or(l[i..].strip_prefix("* ")) {
                        Some(rest) => format!("{}• {}", &l[..i], plain(rest)),
                        None => plain(l),
                    };
                    out.extend(wrap(f, PX, &l, w).into_iter().map(|l| Line(l, Kind::Plain)));
                }
            }
        }
    }
    if !matches!(item, Item::Tool { .. }) {
        out.push(Line(String::new(), Kind::Gap));
    }
    out
}

fn high(l: &Line) -> f32 {
    match l.1 {
        Kind::Gap => 14.0,
        Kind::Tool(_) | Kind::Code => 38.0,
        _ => LINE,
    }
}

fn ago(t: SystemTime) -> String {
    match t.elapsed().map_or(0, |d| d.as_secs()) / 60 {
        0 => "vừa xong".into(),
        m if m < 60 => format!("{m} phút trước"),
        m if m < 48 * 60 => format!("{} giờ trước", m / 60),
        m => format!("{} ngày trước", m / 1440),
    }
}

impl Chat {
    pub fn new() -> Chat {
        let now = Instant::now();
        Chat { tell: None, run: 0, claude: None, session: None, items: Vec::new(), live: String::new(), live_lines: Vec::new(),
            asks: Vec::new(), answers: Vec::new(), picked: Vec::new(), other: false, card: Vec::new(), card_of: (String::new(), 0),
            card_scroll: 0.0, since: now, ready: false, busy: false, stopping: None, limit: String::new(), unread: false, ime: None,
            typing: false, visible: false, scroll: 0.0, height: 0.0, list: None, list_scroll: 0.0, used: now }
    }

    pub fn listen(&mut self, tell: Tell) {
        self.tell = Some(tell);
    }

    /// The page comes up.
    pub fn show(&mut self) {
        self.visible = true;
        self.unread = false;
        self.since = Instant::now();
        self.start();
    }

    pub fn hide(&mut self) {
        self.visible = false;
        self.typing = false;
    }

    /// For the button on the status page; true: somebody has to answer.
    pub fn status(&self) -> (&'static str, Rgb) {
        if !self.asks.is_empty() {
            ("Cần bạn trả lời", YELLOW)
        } else if self.busy {
            ("Đang làm việc…", BLUE)
        } else if self.unread {
            ("Đã xong, có tin mới", GREEN)
        } else {
            ("Chạm để mở", GREY)
        }
    }

    /// Runs Claude Code if it does not run. A session that is open elsewhere goes on as a copy.
    fn start(&mut self) {
        if let (None, Some(tell)) = (&self.claude, &self.tell) {
            let copy = self.session.as_deref().is_some_and(claude::is_live);
            self.run += 1;
            self.ready = false;
            self.used = Instant::now();
            self.claude = Some(Claude::start(self.run, self.session.as_deref().map(|s| (s, copy)), tell.clone()));
            if copy {
                self.push(Item::Note("Phiên này đang mở ở nơi khác, nên ở đây tiếp tục trên một bản sao.".into(), false));
            }
        }
    }

    /// Ends the run; the session can go on later.
    fn end(&mut self) {
        self.claude = None;
        self.run += 1;
        self.flush();
        self.asks.clear();
        self.next_question();
        (self.ready, self.busy, self.stopping) = (false, false, None);
    }

    /// Close Claude Code when it was not used for long.
    pub fn tick(&mut self) {
        if self.claude.is_some() && !self.busy && !self.visible && self.asks.is_empty() && self.used.elapsed() > IDLE {
            self.end();
        }
    }

    /// Another session, or a new one.
    fn switch(&mut self, to: Option<&Session>) {
        self.end();
        self.items.clear();
        self.scroll = 0.0;
        self.session = to.map(|s| s.id.clone());
        self.start();
        if let (Some(id), Some(tell)) = (self.session.clone(), self.tell.clone()) {
            let run = self.run;
            thread::spawn(move || tell(run, Event::History(claude::load(&id))));
        }
    }

    fn refresh(&mut self) {
        self.list = None;
        self.list_scroll = 0.0;
        if let Some(tell) = self.tell.clone() {
            thread::spawn(move || tell(0, Event::Sessions(claude::sessions())));
        }
    }

    fn push(&mut self, item: Item) {
        self.items.push(Entry { item, lines: Vec::new() });
        let n = self.items.len().saturating_sub(KEEP);
        self.items.drain(..n);
    }

    /// Text that never came as a whole message, because it was stopped.
    fn flush(&mut self) {
        let t = std::mem::take(&mut self.live);
        if !t.trim().is_empty() {
            self.push(Item::Text(t.trim().into()));
        }
    }

    fn next_question(&mut self) {
        self.answers.clear();
        self.picked.clear();
        self.other = false;
        self.since = Instant::now();
    }

    /// True: Claude now waits for the user.
    pub fn event(&mut self, run: u32, e: Event) -> bool {
        if let Event::Sessions(l) = e {
            self.list = Some(l);
            return false;
        }
        if run != self.run {
            return false;
        }
        self.used = Instant::now();
        match e {
            Event::Ready => self.ready = true,
            Event::Session(id) => {
                self.session = Some(id);
                self.busy = true; // comes at the start of each turn
            }
            Event::Delta(t) => self.live += &t,
            Event::Item(i) => {
                if matches!(i, Item::Text(_)) {
                    self.live.clear(); // the same text, now as a whole
                }
                self.push(i);
            }
            Event::ToolDone(id, ok) => {
                for e in self.items.iter_mut().rev() {
                    if matches!(&e.item, Item::Tool { id: i, .. } if *i == id) {
                        claude::done(std::slice::from_mut(&mut e.item), &id, ok);
                        e.lines.clear();
                        break;
                    }
                }
            }
            Event::Ask(a) => {
                self.asks.push(*a);
                if self.asks.len() == 1 {
                    self.next_question();
                    self.typing = false; // the card takes the place of the keyboard; the draft stays
                }
                return true;
            }
            Event::Cancel(id) => {
                let first = self.asks.first().is_some_and(|a| a.id == id);
                self.asks.retain(|a| a.id != id);
                if first {
                    self.next_question();
                }
            }
            Event::Turn(error) => {
                self.flush();
                self.busy = false;
                self.unread = !self.visible;
                match (self.stopping.take(), error) {
                    (Some(_), _) => self.push(Item::Note("Đã dừng.".into(), false)),
                    (None, Some(e)) => self.push(Item::Note(e, true)),
                    _ => {}
                }
            }
            Event::Limit(t) => {
                if t != self.limit {
                    self.push(Item::Note(t.clone(), t.contains("hết")));
                    self.limit = t;
                }
            }
            Event::Exit(why) => {
                self.end();
                self.push(Item::Note(format!("Claude Code đã đóng ({why}). Gửi tin để mở lại."), true));
            }
            Event::History(h) => {
                let new = std::mem::take(&mut self.items);
                h.into_iter().for_each(|i| self.push(i));
                self.items.extend(new);
            }
            Event::Sessions(_) => {}
        }
        false
    }

    /// Where the conversation ends: the top of the field or the card.
    fn bottom(&self, f: &FontVec) -> f32 {
        if self.has_card() { self.card_box().0 } else { self.field(f).1 - 12.0 }
    }

    fn field_lines(&self, f: &FontVec) -> Vec<String> {
        let mut l = wrap(f, 34.0, &self.ime.as_ref().map(|i| i.text()).unwrap_or_default(), 500.0);
        let n = if self.typing { 4 } else { 1 };
        l.split_off(l.len().saturating_sub(n))
    }

    fn field(&self, f: &FontVec) -> Rect {
        let h = self.field_lines(f).len() as f32 * 46.0 + 40.0;
        let end = if self.typing { OFFERS_Y } else { H - 16.0 };
        (16.0, end - h, 556.0, h)
    }

    fn has_card(&self) -> bool {
        !self.asks.is_empty() && !self.other
    }

    /// The buttons of the card, top to bottom.
    fn buttons(&self) -> Vec<(Tap, String, Rgb)> {
        let Some(a) = self.asks.first() else { return Vec::new() };
        let Some(q) = a.questions.get(self.answers.len()) else {
            let mut b = vec![(Tap::Allow, "Cho phép".to_string(), ACTION)];
            b.extend(a.session.as_ref().map(|s| (Tap::Session, s.0.to_string(), TRACK)));
            b.push((Tap::Deny, "Từ chối".into(), (120, 45, 45)));
            return b;
        };
        let mut b: Vec<_> = q.options.iter().enumerate()
            .map(|(i, o)| (Tap::Option(i), o.0.clone(), if self.picked.contains(&i) { ACTION } else { TRACK })).collect();
        if q.many && !self.picked.is_empty() {
            b.push((Tap::Done, "Xong".into(), (40, 120, 70)));
        }
        b.push((Tap::Other, "Trả lời khác…".into(), PANEL));
        b
    }

    /// The top of the card, and the top and height of its text.
    fn card_box(&self) -> (f32, f32, f32) {
        let buttons = H - 20.0 - self.buttons().len() as f32 * BUTTON;
        let h = (self.card.len() as f32 * CARD_LINE + 12.0).min(buttons - 330.0).max(CARD_LINE);
        (buttons - 16.0 - h - 84.0, buttons - 16.0 - h, h)
    }

    fn card_max(&self) -> f32 {
        (self.card.len() as f32 * CARD_LINE + 12.0 - self.card_box().2).max(0.0)
    }

    fn taps(&self, f: &FontVec) -> Vec<(Tap, Rect)> {
        let mut t = vec![(Tap::Sessions, SIDE)];
        if self.has_card() {
            let y = H - 20.0 - self.buttons().len() as f32 * BUTTON;
            t.extend(self.buttons().into_iter().enumerate().map(|(i, b)| (b.0, (24.0, y + i as f32 * BUTTON, W - 48.0, BUTTON))));
        } else {
            let r = self.field(f);
            t.push((self.action(), (r.0 + r.2, r.1 - 6.0, W - r.0 - r.2, r.3 + 12.0)));
            t.push((Tap::Field, r));
        }
        t.push((Tap::Body, (0.0, TOP, W, H - TOP)));
        t
    }

    fn action(&self) -> Tap {
        let empty = self.ime.as_ref().is_none_or(|i| i.text().trim().is_empty());
        if self.busy && empty && !self.other { Tap::Stop } else { Tap::Send }
    }

    pub fn target(&self, f: &FontVec, x: f32, y: f32) -> Option<Tap> {
        let t = hit(self.taps(f), x, y)?;
        let early = self.since.elapsed() < GUARD && !matches!(t, Tap::Sessions | Tap::Field | Tap::Send | Tap::Stop | Tap::Body);
        (!early).then_some(t)
    }

    pub fn list_target(&self, x: f32, y: f32) -> Option<Tap> {
        if !inside((0.0, LIST, W, H - LIST), x, y) {
            return None;
        }
        let i = ((y - LIST + self.list_scroll) / ROW) as usize;
        if i == 0 { Some(Tap::New) } else { (i <= self.list.as_ref()?.len()).then_some(Tap::Open(i - 1)) }
    }

    /// The scroll position of what the finger is on: the list, the card or the conversation.
    pub fn grab(&self, list: bool, y: f32) -> f32 {
        if list { self.list_scroll } else if self.on_card(y) { self.card_scroll } else { self.scroll }
    }

    fn on_card(&self, y: f32) -> bool {
        self.has_card() && y >= self.card_box().0
    }

    /// The finger went down at y with that position, and has moved by dy.
    pub fn drag(&mut self, list: bool, y: f32, was: f32, dy: f32) {
        if list {
            let n = self.list.as_ref().map_or(0, Vec::len) + 1;
            self.list_scroll = (was - dy).clamp(0.0, (n as f32 * ROW - (H - LIST)).max(0.0));
        } else if self.on_card(y) {
            self.card_scroll = (was - dy).clamp(0.0, self.card_max());
        } else {
            self.scroll = (was + dy).max(0.0); // the end is found when drawing
        }
    }

    pub fn look(&self) -> f32 {
        self.scroll + self.card_scroll * 3.0 + self.list_scroll
    }

    /// True: the list of sessions is to be shown, or, from the list, the conversation.
    pub fn press(&mut self, t: Tap) -> bool {
        self.used = Instant::now();
        match t {
            Tap::Sessions => {
                self.typing = false;
                self.refresh();
                return true;
            }
            Tap::New => {
                self.switch(None);
                return true;
            }
            Tap::Open(i) => {
                if let Some(s) = self.list.as_ref().and_then(|l| l.get(i)).cloned() {
                    if self.session.as_ref() != Some(&s.id) || self.items.is_empty() {
                        self.switch(Some(&s));
                    }
                    return true;
                }
            }
            Tap::Field => self.typing = true,
            Tap::Body => self.typing = false,
            Tap::Send => self.send(),
            Tap::Stop => match (&self.claude, self.stopping) {
                (Some(_), Some(t)) if t.elapsed() > Duration::from_secs(5) => {
                    self.end();
                    self.push(Item::Note("Đã đóng Claude Code vì không dừng được. Gửi tin để mở lại.".into(), true));
                }
                (Some(c), None) => {
                    c.stop();
                    self.stopping = Some(Instant::now());
                }
                _ => {}
            },
            Tap::Allow | Tap::Session | Tap::Deny => {
                if let (Some(c), false) = (&self.claude, self.asks.is_empty()) {
                    let a = self.asks.remove(0);
                    if t == Tap::Deny { c.deny(&a) } else { c.allow(&a, t == Tap::Session) }
                    self.next_question();
                }
            }
            Tap::Option(i) => {
                let Some(q) = self.asks.first().and_then(|a| a.questions.get(self.answers.len())) else { return false };
                if q.many {
                    match self.picked.iter().position(|p| *p == i) {
                        Some(at) => drop(self.picked.remove(at)),
                        None => self.picked.push(i),
                    }
                } else if let Some(o) = q.options.get(i) {
                    let a = o.0.clone();
                    self.answer(a);
                }
            }
            Tap::Done => {
                let Some(q) = self.asks.first().and_then(|a| a.questions.get(self.answers.len())) else { return false };
                self.picked.sort();
                let a: Vec<_> = self.picked.iter().filter_map(|i| q.options.get(*i)).map(|o| o.0.clone()).collect();
                self.answer(a.join(", "));
            }
            Tap::Other => (self.other, self.typing) = (true, true),
        }
        false
    }

    /// The answer to the question on the card; after the last one they all go to Claude.
    fn answer(&mut self, text: String) {
        let mut all = std::mem::take(&mut self.answers);
        all.push(text);
        self.next_question();
        if self.asks.first().is_some_and(|a| all.len() < a.questions.len()) {
            self.answers = all;
        } else if let (Some(c), false) = (&self.claude, self.asks.is_empty()) {
            let a = self.asks.remove(0);
            c.choose(&a, &all);
            let said = a.questions.iter().zip(&all).map(|(q, a)| format!("{}\n→ {a}", q.text)).collect::<Vec<_>>().join("\n");
            self.push(Item::User(said));
        }
    }

    fn send(&mut self) {
        let Some(ime) = &mut self.ime else { return };
        ime.finish();
        let t = ime.text().trim().to_string();
        if t.is_empty() {
            return;
        }
        ime.clear();
        self.typing = false;
        self.scroll = 0.0;
        if self.other && !self.asks.is_empty() {
            return self.answer(t);
        }
        self.start();
        if let Some(c) = &self.claude {
            c.say(&t);
            self.busy = true;
            self.push(Item::User(t));
        }
    }

    /// Break new text into lines; call before draw.
    pub fn layout(&mut self, f: &FontVec) {
        for e in &mut self.items {
            if e.lines.is_empty() {
                e.lines = lines(f, &e.item);
            }
        }
        self.live_lines = if self.live.trim().is_empty() { Vec::new() } else { lines(f, &Item::Text(self.live.trim_start().into())) };
        if let Some(a) = self.asks.first() {
            let of = (a.id.clone(), self.answers.len());
            if of != self.card_of {
                let t = match a.questions.get(self.answers.len()) {
                    Some(q) => q.options.iter().filter(|o| !o.1.is_empty()).fold(q.text.clone(), |t, o| format!("{t}\n• {}: {}", o.0, o.1)),
                    None => a.detail.clone(),
                };
                self.card = wrap(f, 28.0, &t.replace('\t', "  "), W - 96.0);
                self.card_of = of;
                self.card_scroll = 0.0;
            }
        }
        let was = self.height;
        self.height = self.items.iter().flat_map(|e| &e.lines).chain(&self.live_lines).map(high).sum();
        if self.scroll > 0.0 {
            self.scroll += self.height - was; // new text does not move what is being read
        }
        self.scroll = self.scroll.clamp(0.0, (self.height + 20.0 - (self.bottom(f) - TOP)).max(0.0));
    }

    fn header(&self) -> (String, Rgb) {
        if !self.asks.is_empty() {
            ("Chờ bạn trả lời".into(), YELLOW)
        } else if self.stopping.is_some() {
            ("Đang dừng…".into(), YELLOW)
        } else if self.claude.is_some() && !self.ready {
            ("Đang khởi động…".into(), GREY)
        } else if self.busy {
            ("Đang làm việc…".into(), BLUE)
        } else if self.claude.is_none() {
            ("Đã đóng".into(), GREY)
        } else {
            ("Sẵn sàng".into(), GREEN)
        }
    }

    /// Everything but the back button, the suggestions and the keyboard.
    pub fn draw(&self, sc: &mut Screen, f: &FontVec, held: Option<Tap>) {
        let end = self.bottom(f);
        let mut y = end - 10.0 + self.scroll - self.height;
        if self.height + 20.0 < end - TOP {
            y = TOP + 10.0; // a short conversation starts at the top
        }
        for l in self.items.iter().flat_map(|e| &e.lines).chain(&self.live_lines) {
            let h = high(l);
            if y + h > TOP && y < end {
                draw_line(sc, f, l, y, h);
            }
            y += h;
        }
        if self.items.is_empty() && self.live.is_empty() {
            centered(sc, f, W / 2.0, 330.0, 40.0, "Bạn muốn làm gì?", WHITE);
            centered(sc, f, W / 2.0, 385.0, 28.0, "Claude làm việc trong /opt/work trên máy này", GREY);
        }
        sc.rect(0, 0, W as usize, TOP as usize, BG);
        sc.rect(0, end as usize, W as usize, (H - end) as usize, BG);
        text(sc, f, 100.0, 70.0, 42.0, "Claude", WHITE);
        let (t, c) = self.header();
        text(sc, f, 100.0, 110.0, 27.0, &t, c);
        round(sc, (530.0, 36.0, 166.0, 72.0), 20.0, if held == Some(Tap::Sessions) { PRESSED } else { PANEL });
        centered(sc, f, 613.0, 83.0, 32.0, "Phiên", WHITE);
        if self.has_card() { self.draw_card(sc, f, held) } else { self.draw_field(sc, f, held) }
    }

    fn draw_field(&self, sc: &mut Screen, f: &FontVec, held: Option<Tap>) {
        let r = self.field(f);
        round(sc, r, 22.0, if held == Some(Tap::Field) { PRESSED } else { PANEL });
        let empty = self.ime.as_ref().is_none_or(|i| i.text().is_empty());
        let l = self.field_lines(f);
        for (i, s) in l.iter().enumerate() {
            let y = r.1 + 54.0 + i as f32 * 46.0;
            text(sc, f, 40.0, y, 34.0, &fit(f, 34.0, s, 516.0), WHITE);
            if self.typing && i + 1 == l.len() {
                sc.rect((42.0 + width(f, 34.0, s)) as usize, y as usize - 32, 3, 42, BLUE);
            }
        }
        if empty {
            text(sc, f, 52.0, r.1 + 54.0, 34.0, if self.other { "Câu trả lời của bạn" } else { "Nhắn Claude…" }, GREY);
        }
        let t = self.action();
        let b = (r.0 + r.2 + 10.0, r.1 + r.3 - 86.0, W - r.0 - r.2 - 26.0, 86.0);
        let (label, c) = match t {
            Tap::Stop => ("Dừng", (150, 50, 50)),
            _ if empty => ("Gửi", PANEL),
            _ => ("Gửi", ACTION),
        };
        round(sc, b, 22.0, if held == Some(t) { PRESSED } else { c });
        centered(sc, f, b.0 + b.2 / 2.0, b.1 + 55.0, 34.0, label, if empty && t == Tap::Send { GREY } else { WHITE });
    }

    fn draw_card(&self, sc: &mut Screen, f: &FontVec, held: Option<Tap>) {
        let Some(a) = self.asks.first() else { return };
        let (top, y0, h) = self.card_box();
        let back = (34, 34, 46);
        round(sc, (8.0, top, W - 16.0, H - top - 6.0), 26.0, back);
        for (i, l) in self.card.iter().enumerate() {
            let y = y0 + i as f32 * CARD_LINE - self.card_scroll;
            if y + CARD_LINE > y0 && y < y0 + h {
                text(sc, f, 48.0, y + 30.0, 28.0, l, WHITE);
            }
        }
        sc.rect(30, top as usize + 24, W as usize - 60, (y0 - top) as usize - 24, back); // text scrolls under the title
        text(sc, f, 40.0, top + 56.0, 33.0, &fit(f, 33.0, &a.title, W - 80.0), YELLOW);
        let b = self.buttons();
        let y = H - 20.0 - b.len() as f32 * BUTTON;
        sc.rect(30, (y0 + h) as usize, W as usize - 60, (y - y0 - h) as usize + 4, back);
        if self.card_scroll < self.card_max() - 1.0 {
            round(sc, (200.0, y0 + h - 40.0, 320.0, 44.0), 20.0, ACTION);
            centered(sc, f, W / 2.0, y0 + h - 9.0, 26.0, "Kéo lên để xem hết", WHITE);
        }
        for (i, (t, label, c)) in b.iter().enumerate() {
            let r = (24.0, y + i as f32 * BUTTON + 5.0, W - 48.0, BUTTON - 10.0);
            round(sc, r, 20.0, if held == Some(*t) { PRESSED } else { *c });
            centered(sc, f, W / 2.0, r.1 + 54.0, 34.0, &fit(f, 34.0, label, r.2 - 40.0), WHITE);
        }
    }

    pub fn draw_list(&self, sc: &mut Screen, f: &FontVec, held: Option<Tap>) {
        let row = |sc: &mut Screen, i: usize, t: Tap| {
            let y = LIST + i as f32 * ROW - self.list_scroll;
            let seen = y + ROW > LIST && y < H;
            if seen {
                round(sc, (24.0, y + 5.0, W - 48.0, ROW - 10.0), 18.0, if held == Some(t) { PRESSED } else { PANEL });
            }
            seen.then_some(y)
        };
        if let Some(y) = row(sc, 0, Tap::New) {
            text(sc, f, 50.0, y + 72.0, 36.0, "+  Phiên mới", BLUE);
        }
        for (i, s) in self.list.iter().flatten().enumerate() {
            let Some(y) = row(sc, i + 1, Tap::Open(i)) else { continue };
            let mine = self.session.as_ref() == Some(&s.id);
            text(sc, f, 50.0, y + 52.0, 32.0, &fit(f, 32.0, &s.title, W - 100.0), if mine { GREEN } else { WHITE });
            let t = if mine { " · đang xem" } else if s.live { " · đang mở ở nơi khác" } else { "" };
            text(sc, f, 50.0, y + 92.0, 25.0, &format!("{}{t}", ago(s.when)), GREY);
        }
        if self.list.is_none() {
            centered(sc, f, W / 2.0, LIST + ROW + 70.0, 30.0, "Đang tìm các phiên…", GREY);
        }
        sc.rect(0, 0, W as usize, LIST as usize, BG);
        text(sc, f, 100.0, 88.0, 48.0, "Các phiên", WHITE);
    }
}

fn draw_line(sc: &mut Screen, f: &FontVec, l: &Line, y: f32, h: f32) {
    let fill = |sc: &mut Screen, c| {
        let top = y.max(0.0);
        sc.rect(18, top as usize, W as usize - 36, (y + h - top).max(0.0).ceil() as usize, c);
    };
    match l.1 {
        Kind::Mine => {
            fill(sc, MINE);
            text(sc, f, 36.0, y + 32.0, PX, &l.0, WHITE);
        }
        Kind::Plain => text(sc, f, 30.0, y + 32.0, PX, &l.0, WHITE),
        Kind::Head => text(sc, f, 30.0, y + 32.0, PX, &l.0, BLUE),
        Kind::Code => {
            fill(sc, CODE);
            text(sc, f, 34.0, y + 27.0, 27.0, &l.0, (190, 215, 190));
        }
        Kind::Tool(s) => {
            let c = match s { State::Running => BLUE, State::Ok => GREEN, State::Failed => RED };
            round(sc, (32.0, y + 12.0, 14.0, 14.0), 7.0, c);
            text(sc, f, 60.0, y + 28.0, 27.0, &l.0, GREY);
        }
        Kind::Note(bad) => text(sc, f, 30.0, y + 30.0, 27.0, &l.0, if bad { RED } else { YELLOW }),
        Kind::Gap => {}
    }
}

/// Passes events on to the main loop.
pub fn tell(f: impl Fn(u32, Event) -> bool + Send + Sync + 'static) -> Tell {
    Arc::new(f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::Question;
    use serde_json::json;
    fn asked(id: &str, questions: Vec<Question>) -> Event {
        Event::Ask(Box::new(Ask { id: id.into(), title: "t".into(), detail: "d\n".repeat(99), input: json!({}), session: None, questions }))
    }
    fn font() -> FontVec {
        crate::ui::font().unwrap()
    }
    #[test]
    fn a_turn() {
        let mut c = Chat::new();
        for e in [Event::Ready, Event::Session("s".into()), Event::Delta("xin ".into()), Event::Delta("chào".into())] {
            assert!(!c.event(0, e));
        }
        assert!(c.busy && c.live == "xin chào");
        c.event(0, Event::Item(Item::Text("xin chào".into())));
        c.event(0, Event::Item(Item::Tool { id: "t".into(), what: "Bash".into(), state: State::Running }));
        c.layout(&font());
        c.event(0, Event::ToolDone("t".into(), true));
        assert!(c.live.is_empty() && c.items.len() == 2);
        assert!(matches!(&c.items[1].item, Item::Tool { state: State::Ok, .. }));
        c.event(0, Event::Delta("half".into()));
        c.stopping = Some(Instant::now());
        c.event(0, Event::Turn(Some("diagnostic".into())));
        assert!(!c.busy && c.unread && c.items[2].item == Item::Text("half".into()) && c.items[3].item == Item::Note("Đã dừng.".into(), false));
        c.event(7, Event::Delta("of another run".into()));
        assert!(c.live.is_empty());
        c.event(0, Event::History(vec![Item::User("old".into())]));
        assert!(c.items[0].item == Item::User("old".into()) && c.items.len() == 5);
        c.event(0, Event::Exit("x".into()));
        assert!(!c.busy && matches!(c.items.last().unwrap().item, Item::Note(_, true)));
    }
    #[test]
    fn requests() {
        let mut c = Chat::new();
        let f = font();
        assert!(c.event(0, asked("a", vec![])) && c.event(0, asked("b", vec![])));
        c.layout(&f);
        let (top, _, h) = c.card_box();
        assert!(top >= TOP && h > 100.0 && c.card_max() > 0.0);
        let allow = c.taps(&f).into_iter().find(|t| t.0 == Tap::Allow).unwrap().1;
        assert_eq!(c.target(&f, allow.0 + 5.0, allow.1 + 5.0), None); // it only just appeared
        c.since = Instant::now() - GUARD;
        assert_eq!(c.target(&f, allow.0 + 5.0, allow.1 + 5.0), Some(Tap::Allow));
        c.card_scroll = 50.0;
        c.event(0, Event::Cancel("a".into()));
        c.layout(&f);
        assert!(c.asks.len() == 1 && c.card_scroll == 0.0 && c.since.elapsed() < GUARD);
        assert_eq!(c.status().0, "Cần bạn trả lời");
    }
    #[test]
    fn several_questions() {
        let q = |many| Question { text: "?".into(), options: vec![("x".into(), "X".into()), ("y".into(), String::new())], many };
        let mut c = Chat::new();
        c.event(0, asked("a", vec![q(false), q(true)]));
        c.press(Tap::Option(1));
        assert_eq!(c.answers, ["y"]);
        c.press(Tap::Option(1));
        c.press(Tap::Option(0));
        assert!(c.answers.len() == 1 && c.buttons().iter().any(|b| b.0 == Tap::Done));
        c.layout(&font());
        assert_eq!(c.card, ["?", "• x: X"]);
    }
    #[test]
    fn markdown() {
        let l = lines(&font(), &Item::Text("# Tiêu đề\n- **đậm** `mã`\n```sh\nls **\n```\nxong".into()));
        let s: Vec<_> = l.iter().map(|l| l.0.as_str()).collect();
        assert_eq!(s, ["", "Tiêu đề", "• đậm mã", "ls **", "xong", ""]);
        assert!(l[1].1 == Kind::Head && l[3].1 == Kind::Code);
    }
    #[test]
    fn reading_while_text_comes_in() {
        let (mut c, f) = (Chat::new(), font());
        c.event(0, Event::Item(Item::Text("dòng\n".repeat(80))));
        c.layout(&f);
        c.drag(false, 500.0, 0.0, 300.0);
        c.layout(&f);
        assert_eq!(c.scroll, 300.0);
        c.event(0, Event::Delta("a\nb".into()));
        c.layout(&f);
        assert_eq!(c.scroll, 300.0 + 2.0 * LINE + 28.0);
        c.scroll = 0.0;
        c.event(0, Event::Delta("\nc".into()));
        c.layout(&f);
        assert_eq!(c.scroll, 0.0); // at the end it stays at the end
    }
}
