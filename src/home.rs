//! The home screen: the time, Wi-Fi and the battery in a row on top, and the apps below in a grid.
//! statusd's own apps are in APPS, with a name and an icon here and a page of their own that ui.rs opens (Target::App).
//! The others come after them, as apps.rs finds them.
//! Its first line is the first of the panel, also where the other pages have a margin above (Screen::show).
//! Looking whether something changed starts no program, and nothing is drawn while nothing did.
use crate::apps::Entry;
use crate::ui::{centered, fit, gear, inside, line, round, shape, text, width, Rect, Typeface, H, W};
use crate::{clock, num, rd, Rgb, Screen, BAT, BG, GREEN, GREY, RED, WHITE};
use ab_glyph::Font;
use std::f32::consts::TAU;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum App {
    Settings,
    Claude,
    Terminal,
    Own(usize), // one of apps.rs: Entry::id
}

/// In the order of the grid, row by row.
pub const APPS: [App; 3] = [App::Settings, App::Claude, App::Terminal];

const COLUMNS: usize = 4;
const ROWS: usize = 6;
const SIDE: f32 = 24.0;
const TOP: f32 = 122.0;
const CELL: (f32, f32) = ((W - 2.0 * SIDE) / COLUMNS as f32, 184.0);
const ICON: f32 = 124.0;
/// How many apps of apps.rs have room.
pub const MORE: usize = COLUMNS * ROWS - APPS.len();
const _: () = assert!(TOP + CELL.1 * ROWS as f32 <= H); // there is one page

impl App {
    /// own: the apps of apps.rs, here and below.
    pub fn entry(self, own: &[Entry]) -> Option<&Entry> {
        own.iter().find(|e| self == App::Own(e.id))
    }

    pub fn name(self, own: &[Entry]) -> &str {
        match self {
            App::Settings => "Cài đặt",
            App::Claude => "Claude",
            App::Terminal => "Terminal",
            App::Own(_) => self.entry(own).map_or("", |e| &e.name),
        }
    }

    /// It opens with the PIN: Claude and the terminal can do everything on this phone.
    pub fn guarded(self, own: &[Entry]) -> bool {
        match self {
            App::Settings => false,
            App::Own(_) => self.entry(own).map_or(true, |e| e.pin),
            _ => true,
        }
    }

    fn colour(self, own: &[Entry]) -> Rgb {
        match self {
            App::Settings => (98, 98, 108),
            App::Claude => (217, 119, 87),
            App::Terminal => (46, 50, 62),
            App::Own(_) => self.entry(own).map_or(BG, |e| e.colour),
        }
    }

    /// What is on the tile, around its middle.
    fn sign(self, sc: &mut Screen, f: &Typeface, own: &[Entry], x: f32, y: f32) {
        match self {
            App::Settings => gear(sc, x, y, 42.0, WHITE),
            App::Claude => {
                for i in 0..12 {
                    let (s, c) = (i as f32 * TAU / 12.0).sin_cos();
                    let far = if i % 2 == 0 { 42.0 } else { 35.0 };
                    line(sc, (x + 9.0 * c, y + 9.0 * s), (x + far * c, y + far * s), 7.0, (255, 244, 236));
                }
            }
            App::Terminal => {
                line(sc, (x - 34.0, y - 26.0), (x - 8.0, y), 9.0, GREEN);
                line(sc, (x - 8.0, y), (x - 34.0, y + 26.0), 9.0, GREEN);
                line(sc, (x + 4.0, y + 26.0), (x + 36.0, y + 26.0), 9.0, WHITE);
            }
            App::Own(_) => {
                let Some(e) = self.entry(own) else { return };
                let first = e.name.chars().take(1).collect::<String>().to_uppercase();
                // No picture letters in this font
                let s = if e.sign.chars().any(|c| f.glyph_id(c).0 == 0) || e.wrong.is_some() { &first } else { &e.sign };
                let px = 66.0 * (100.0 / width(f, 66.0, s)).min(1.0);
                let (r, g, b) = e.colour;
                let light = r as u32 * 3 + g as u32 * 6 + b as u32 > 1700;
                centered(sc, f, x, y + px * 0.36, px, s, if light { BG } else { WHITE });
            }
        }
    }
}

/// The place of the icon with this number.
fn icon(i: usize) -> Rect {
    let (x, y) = ((i % COLUMNS) as f32, (i / COLUMNS) as f32);
    (SIDE + x * CELL.0 + (CELL.0 - ICON) / 2.0, TOP + y * CELL.1, ICON, ICON)
}

/// The apps, in the order of the grid.
fn all(own: &[Entry]) -> impl Iterator<Item = App> + '_ {
    APPS.into_iter().chain(own.iter().map(|e| App::Own(e.id)))
}

/// The app under a finger: its icon or its name.
pub fn app_at(own: &[Entry], x: f32, y: f32) -> Option<App> {
    all(own).enumerate().find(|(i, _)| {
        let r = icon(*i);
        inside((r.0, r.1, r.2, r.3 + 44.0), x, y)
    }).map(|a| a.1)
}

/// What the row on top says. What the phone does not have is left out.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Bar {
    time: String,
    wifi: bool,
    battery: Option<(i64, bool)>, // percent; true: at the charger
}

impl Bar {
    pub fn now(wifi: bool) -> Bar {
        Bar { time: clock(), wifi, battery: battery(BAT) }
    }

    fn draw(&self, sc: &mut Screen, f: &Typeface) {
        text(sc, f, 40.0, 38.0, 38.0, &self.time, WHITE);
        let mut x = W - 40.0; // from the right
        if let Some((n, charging)) = self.battery {
            x -= 5.0;
            round(sc, (x, 18.0, 5.0, 13.0), 2.0, GREY);
            x -= 54.0;
            round(sc, (x, 10.0, 52.0, 29.0), 8.0, GREY);
            round(sc, (x + 3.0, 13.0, 46.0, 23.0), 5.5, BG);
            let c = if charging { GREEN } else if n <= 20 { RED } else { WHITE };
            round(sc, (x + 6.0, 16.0, (40.0 * n as f32 / 100.0).max(4.0), 17.0), 2.0, c);
            let s = format!("{n}%");
            x -= 12.0 + width(f, 32.0, &s);
            text(sc, f, x, 36.0, 32.0, &s, WHITE);
            x -= 24.0;
        }
        if self.wifi {
            let (cx, cy) = (x - 22.0, 38.0);
            // A dot and two arcs, a quarter of a ring each
            shape(sc, (cx - 23.0, cy - 33.0, 46.0, 34.0), WHITE, |x, y| {
                let d = (x - cx).hypot(y - cy);
                let rings = (d - 6.0).min((d - 16.0).abs() - 2.75).min((d - 27.0).abs() - 2.75);
                rings.max(((x - cx).abs() + y - cy) * 0.707)
            });
        }
    }
}

/// How full the battery is, and whether it is at the charger; dir is its directory in /sys, with the last slash.
fn battery(dir: &str) -> Option<(i64, bool)> {
    let n = rd(&format!("{dir}capacity"));
    if n.is_empty() {
        return None;
    }
    Some((num(&format!("{dir}capacity")).clamp(0, 100), matches!(rd(&format!("{dir}status")).as_str(), "Charging" | "Full")))
}

/// news: the colour of the dot on Claude's icon.
pub fn draw(sc: &mut Screen, f: &Typeface, bar: &Bar, own: &[Entry], held: Option<App>, news: Option<Rgb>) {
    bar.draw(sc, f);
    for (i, a) in all(own).enumerate() {
        let r = icon(i);
        let (c, mid) = (a.colour(own), r.0 + r.2 / 2.0);
        let dark = |v: u8| (v as u16 * 6 / 10) as u8;
        round(sc, r, 28.0, if held == Some(a) { (dark(c.0), dark(c.1), dark(c.2)) } else { c });
        a.sign(sc, f, own, mid, r.1 + r.3 / 2.0);
        centered(sc, f, mid, r.1 + r.3 + 33.0, 26.0, &fit(f, 26.0, a.name(own), CELL.0 - 8.0), WHITE);
        let wrong = a.entry(own).is_some_and(|e| e.wrong.is_some());
        if let Some(c) = if wrong { Some(RED) } else { news.filter(|_| a == App::Claude) } {
            let (x, y) = (r.0 + r.2 - 8.0, r.1 + 8.0);
            round(sc, (x - 19.0, y - 19.0, 38.0, 38.0), 19.0, BG);
            round(sc, (x - 14.0, y - 14.0, 28.0, 28.0), 14.0, c);
            if wrong {
                centered(sc, f, x, y + 9.0, 25.0, "!", WHITE);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_icon_opens_its_app() {
        let own = [Entry { id: 7, ..Entry::read("/a/b", "{}") }, Entry { id: 2, ..Entry::read("/a/c", "{}") }];
        let app_at = |x, y| app_at(&own, x, y);
        for (i, a) in APPS.into_iter().chain([App::Own(7), App::Own(2)]).enumerate() {
            let r = icon(i);
            assert_eq!(app_at(r.0 + r.2 / 2.0, r.1 + r.3 / 2.0), Some(a));
            assert_eq!(app_at(r.0 + r.2 / 2.0, r.1 + r.3 + 25.0), Some(a)); // its name
            assert_eq!(app_at(r.0 - 5.0, r.1 + 50.0), None); // between two icons
        }
        let free = icon(APPS.len() + own.len());
        assert_eq!(app_at(free.0 + 50.0, free.1 + 50.0), None);
        assert_eq!(app_at(100.0, 50.0), None); // the row on top
        assert_eq!(app_at(-10.0, 1290.0), None); // the margin of a larger panel
    }
    #[test]
    fn the_grid_fits() {
        let last = icon(COLUMNS * ROWS - 1);
        assert!(last.0 + last.2 <= W - SIDE && last.1 + last.3 + 44.0 <= H);
        assert!(icon(1).0 >= icon(0).0 + ICON && icon(COLUMNS).1 >= icon(0).1 + ICON + 44.0);
    }
    #[test]
    fn what_the_phone_lacks_is_left_out() {
        let dir = format!("{}/statusd-home-{}/", std::env::temp_dir().display(), std::process::id());
        assert_eq!(battery(&dir), None);
        std::fs::create_dir_all(&dir).unwrap();
        for (n, s, is) in [("82", "Discharging", (82, false)), ("100", "Full", (100, true)), ("7", "Charging", (7, true)), ("255", "", (100, false))] {
            std::fs::write(format!("{dir}capacity"), n).unwrap();
            std::fs::write(format!("{dir}status"), s).unwrap();
            assert_eq!(battery(&dir), Some(is));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn the_time() {
        let t = clock();
        let (h, m) = t.split_once(':').unwrap();
        assert!(t.len() == 5 && h.parse::<u8>().unwrap() < 24 && m.parse::<u8>().unwrap() < 60, "{t}");
    }
    #[test]
    fn every_state_can_be_drawn() {
        let f = crate::ui::font().unwrap();
        let mut sc = Screen { w: 720, h: 1280, stride: 2880, buf: vec![0; 2880 * 1280] };
        let mut seen = Vec::new();
        let own: Vec<Entry> = [r##"{"run": "x", "name": "Máy tính bỏ túi loại to", "sign": "+−×", "color": "#FFFFFF"}"##, r#"{"run": "x", "sign": "🙂"}"#, "{}"]
            .iter().enumerate().map(|(id, j)| Entry { id, ..Entry::read("/a/b", j) }).collect();
        for (battery, wifi, held, news) in [(None, false, None, None), (Some((0, false)), true, Some(App::Claude), None), (Some((100, true)), true, None, Some(GREEN))] {
            sc.clear();
            draw(&mut sc, &f, &Bar { time: "09:41".into(), wifi, battery }, if seen.is_empty() { &[] } else { &own }, held, news);
            assert!(!seen.contains(&sc.buf));
            seen.push(sc.buf.clone());
        }
    }
}
