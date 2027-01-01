//! The home screen: the time, Wi-Fi and the battery in a row on top, and the apps below in a grid.
//! An app is an entry of APPS with a name and an icon here, and a page of its own that ui.rs opens (Target::App).
//! Its first line is the first of the panel, also where the other pages have a margin above (Screen::show).
//! Looking whether something changed starts no program, and nothing is drawn while nothing did.
use crate::ui::{centered, gear, inside, line, round, shape, text, width, Rect, H, W};
use crate::{clock, num, rd, Rgb, Screen, BAT, BG, GREEN, GREY, RED, WHITE};
use ab_glyph::FontVec;
use std::f32::consts::TAU;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum App {
    Settings,
    Claude,
    Terminal,
}

/// In the order of the grid, row by row.
pub const APPS: [App; 3] = [App::Settings, App::Claude, App::Terminal];

const COLUMNS: usize = 4;
const ROWS: usize = 6;
const SIDE: f32 = 24.0;
const TOP: f32 = 122.0;
const CELL: (f32, f32) = ((W - 2.0 * SIDE) / COLUMNS as f32, 184.0);
const ICON: f32 = 124.0;
const _: () = assert!(APPS.len() <= COLUMNS * ROWS && TOP + CELL.1 * ROWS as f32 <= H); // there is one page

impl App {
    pub fn name(self) -> &'static str {
        match self {
            App::Settings => "Cài đặt",
            App::Claude => "Claude",
            App::Terminal => "Terminal",
        }
    }

    /// It can do everything on this phone, so it opens with the PIN.
    pub fn guarded(self) -> bool {
        self != App::Settings
    }

    fn colour(self) -> Rgb {
        match self {
            App::Settings => (98, 98, 108),
            App::Claude => (217, 119, 87),
            App::Terminal => (46, 50, 62),
        }
    }

    /// What is on the tile, around its middle.
    fn sign(self, sc: &mut Screen, x: f32, y: f32) {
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
        }
    }
}

/// The place of the icon with this number.
fn icon(i: usize) -> Rect {
    let (x, y) = ((i % COLUMNS) as f32, (i / COLUMNS) as f32);
    (SIDE + x * CELL.0 + (CELL.0 - ICON) / 2.0, TOP + y * CELL.1, ICON, ICON)
}

/// The app under a finger: its icon or its name.
pub fn app_at(x: f32, y: f32) -> Option<App> {
    APPS.into_iter().enumerate().find(|(i, _)| {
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

    fn draw(&self, sc: &mut Screen, f: &FontVec) {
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
pub fn draw(sc: &mut Screen, f: &FontVec, bar: &Bar, held: Option<App>, news: Option<Rgb>) {
    bar.draw(sc, f);
    for (i, a) in APPS.into_iter().enumerate() {
        let r = icon(i);
        let (c, mid) = (a.colour(), r.0 + r.2 / 2.0);
        let dark = |v: u8| (v as u16 * 6 / 10) as u8;
        round(sc, r, 28.0, if held == Some(a) { (dark(c.0), dark(c.1), dark(c.2)) } else { c });
        a.sign(sc, mid, r.1 + r.3 / 2.0);
        centered(sc, f, mid, r.1 + r.3 + 33.0, 26.0, a.name(), WHITE);
        if let (App::Claude, Some(c)) = (a, news) {
            let (x, y) = (r.0 + r.2 - 8.0, r.1 + 8.0);
            round(sc, (x - 19.0, y - 19.0, 38.0, 38.0), 19.0, BG);
            round(sc, (x - 14.0, y - 14.0, 28.0, 28.0), 14.0, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_icon_opens_its_app() {
        for (i, a) in APPS.into_iter().enumerate() {
            let r = icon(i);
            assert_eq!(app_at(r.0 + r.2 / 2.0, r.1 + r.3 / 2.0), Some(a));
            assert_eq!(app_at(r.0 + r.2 / 2.0, r.1 + r.3 + 25.0), Some(a)); // its name
            assert_eq!(app_at(r.0 - 5.0, r.1 + 50.0), None); // between two icons
        }
        let free = icon(APPS.len());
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
        for (battery, wifi, held, news) in [(None, false, None, None), (Some((0, false)), true, Some(App::Claude), None), (Some((100, true)), true, None, Some(GREEN))] {
            sc.clear();
            draw(&mut sc, &f, &Bar { time: "09:41".into(), wifi, battery }, held, news);
            assert!(!seen.contains(&sc.buf));
            seen.push(sc.buf.clone());
        }
    }
}
