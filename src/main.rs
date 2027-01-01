//! statusd: the home screen of a phone that runs Linux as a small server: a grid of apps. Settings, Claude Code and a
//! terminal are its own.
//!
//! One program for every phone: what a phone has (panel size, battery, charger, Wi-Fi) is looked up while it runs,
//! and what differs in the system around it is in deploy/. The pages are laid out for 720x1280, the VNPT Lotus S3's
//! panel; a larger one, like the iPhone 6's (750x1334), shows them in its middle, the home screen at its top. Text goes straight into /dev/fb0
//! (XRGB8888), without a text console.
//! home.rs has the home screen. It is looked at every EVERY seconds, drawn when something changed, and only while the
//! backlight is on (display on/off, Power key). statusd turns the screen off OFF_AFTER (60) seconds after it came on or
//! was last touched: statusd --off-after N, 0 never.
//! Apps can be added while it runs: apps.rs finds them in /opt/work/apps, window.rs runs those that draw themselves.
//! statusd --try DIRECTORY runs one without the screen (trial.rs). sdk/HUONG-DAN.md tells how to write one.
//! Runs as the statusd service: rc-service statusd stop|start.
//! Build on another computer: cargo build --release (static aarch64 musl binary).
//!
//! Settings: ui.rs has the pages, wifi.rs talks to wpa_supplicant. One of them is the information page (time, IP, Wi-Fi,
//! CPU, RAM, disk, battery), drawn here every EVERY seconds in a built-in 5x7 font, upper case only. Without the Inter
//! font it is the only page; statusd --once draws it once.
//! Claude opens Claude Code behind a PIN: cli.rs has the page, pty.rs runs it, pin.rs the PIN.
//! Claude Code runs as the user who installed it, through /opt/work/start_claude.command (STATUSD_CLAUDE names another program).
//! Terminal opens a shell of that same user, on a page of the same kind and behind the same PIN.
//! hear.rs lets the user talk to them: a program of its own, hear/, turns speech into text. It needs a microphone
//! that Linux knows (a sound card that records): without one the key only says so.
//! The older chat page (chat.rs, claude.rs) opens instead with STATUSD_CHAT=1.
//! ime.rs types Vietnamese, with the core of Ngó Sen (https://github.com/ngosen/ngosen), GPL-3.0-or-later,
//! which makes the whole program GPL-3.0-or-later. statusd --type types stdin as Telex, to see what comes out.
//! statusd --connect SSID does the same from a shell, with the password (or 64 digit key) on stdin.

mod apps;
mod chat;
mod claude;
mod cli;
mod hear;
mod home;
mod ime;
mod map;
mod pin;
mod pty;
mod touch;
mod trial;
mod ui;
mod wifi;
mod window;

use std::fs;
use std::io::Read;
use std::os::unix::fs::FileExt;
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use touch::Touch;

const EVERY: u64 = 5;
const CHAT_OFF_AFTER: Duration = Duration::from_secs(5 * 60); // the same on the Claude page, at least
const REDRAW: Duration = Duration::from_millis(120); // while text streams in, at most this often
const ECHO: Duration = Duration::from_millis(30); // the same while keys are typed
const OFF_AFTER: u64 = 60; // seconds the screen stays on, unless --off-after says otherwise
const WAITING: usize = 64; // messages for the main loop, up to 32 KB each
const FB: &str = "/dev/fb0";
const S: &str = "/sys/class/graphics/fb0/";
const BAT: &str = "/sys/class/power_supply/battery/";

// 5x7 font, one byte per column, bit 0 at the top. Characters 0x20 (space) to 0x5A (Z).
const FONT: [u8; 59 * 5] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x5f, 0x00, 0x00, 0x00, 0x07, 0x00, 0x07, 0x00,
    0x14, 0x7f, 0x14, 0x7f, 0x14, 0x24, 0x2a, 0x7f, 0x2a, 0x12, 0x23, 0x13, 0x08, 0x64, 0x62,
    0x36, 0x49, 0x56, 0x20, 0x50, 0x00, 0x08, 0x07, 0x03, 0x00, 0x00, 0x1c, 0x22, 0x41, 0x00,
    0x00, 0x41, 0x22, 0x1c, 0x00, 0x2a, 0x1c, 0x7f, 0x1c, 0x2a, 0x08, 0x08, 0x3e, 0x08, 0x08,
    0x00, 0x80, 0x70, 0x30, 0x00, 0x08, 0x08, 0x08, 0x08, 0x08, 0x00, 0x00, 0x60, 0x60, 0x00,
    0x20, 0x10, 0x08, 0x04, 0x02, 0x3e, 0x51, 0x49, 0x45, 0x3e, 0x00, 0x42, 0x7f, 0x40, 0x00,
    0x72, 0x49, 0x49, 0x49, 0x46, 0x21, 0x41, 0x49, 0x4d, 0x33, 0x18, 0x14, 0x12, 0x7f, 0x10,
    0x27, 0x45, 0x45, 0x45, 0x39, 0x3c, 0x4a, 0x49, 0x49, 0x31, 0x41, 0x21, 0x11, 0x09, 0x07,
    0x36, 0x49, 0x49, 0x49, 0x36, 0x46, 0x49, 0x49, 0x29, 0x1e, 0x00, 0x00, 0x14, 0x00, 0x00,
    0x00, 0x40, 0x34, 0x00, 0x00, 0x00, 0x08, 0x14, 0x22, 0x41, 0x14, 0x14, 0x14, 0x14, 0x14,
    0x00, 0x41, 0x22, 0x14, 0x08, 0x02, 0x01, 0x59, 0x09, 0x06, 0x3e, 0x41, 0x5d, 0x59, 0x4e,
    0x7c, 0x12, 0x11, 0x12, 0x7c, 0x7f, 0x49, 0x49, 0x49, 0x36, 0x3e, 0x41, 0x41, 0x41, 0x22,
    0x7f, 0x41, 0x41, 0x41, 0x3e, 0x7f, 0x49, 0x49, 0x49, 0x41, 0x7f, 0x09, 0x09, 0x09, 0x01,
    0x3e, 0x41, 0x41, 0x51, 0x73, 0x7f, 0x08, 0x08, 0x08, 0x7f, 0x00, 0x41, 0x7f, 0x41, 0x00,
    0x20, 0x40, 0x41, 0x3f, 0x01, 0x7f, 0x08, 0x14, 0x22, 0x41, 0x7f, 0x40, 0x40, 0x40, 0x40,
    0x7f, 0x02, 0x1c, 0x02, 0x7f, 0x7f, 0x04, 0x08, 0x10, 0x7f, 0x3e, 0x41, 0x41, 0x41, 0x3e,
    0x7f, 0x09, 0x09, 0x09, 0x06, 0x3e, 0x41, 0x51, 0x21, 0x5e, 0x7f, 0x09, 0x19, 0x29, 0x46,
    0x26, 0x49, 0x49, 0x49, 0x32, 0x03, 0x01, 0x7f, 0x01, 0x03, 0x3f, 0x40, 0x40, 0x40, 0x3f,
    0x1f, 0x20, 0x40, 0x20, 0x1f, 0x3f, 0x40, 0x38, 0x40, 0x3f, 0x63, 0x14, 0x08, 0x14, 0x63,
    0x03, 0x04, 0x78, 0x04, 0x03, 0x61, 0x59, 0x49, 0x4d, 0x43,
];

type Rgb = (u8, u8, u8);
const WHITE: Rgb = (235, 235, 235);
const GREY: Rgb = (140, 140, 140);
const GREEN: Rgb = (90, 220, 120);
const YELLOW: Rgb = (240, 200, 80);
const RED: Rgb = (240, 90, 80);
const BLUE: Rgb = (110, 170, 255);
const BG: Rgb = (12, 12, 16);
const TRACK: Rgb = (50, 50, 60);

fn rd(path: &str) -> String {
    fs::read_to_string(path).map(|s| s.trim().to_string()).unwrap_or_default()
}

fn num(path: &str) -> i64 {
    rd(path).parse().unwrap_or(0)
}

fn px(c: Rgb) -> [u8; 4] {
    [c.2, c.1, c.0, 255] // XRGB8888, little endian
}

/// What is drawn: ui::W x ui::H pixels, whatever the panel has.
struct Screen {
    w: usize,
    h: usize,
    stride: usize,
    buf: Vec<u8>, // empty while the screen is off; clear() makes it again
}

/// The panel itself, and where the drawing sits on it: in the middle (the home screen: at the top), the rest in the
/// background colour.
struct Panel {
    w: usize,
    h: usize,
    stride: usize,
    x: usize,
    y: usize,
}

impl Panel {
    /// The whole panel with the page from line y on, and nothing above and below it. It goes to put in strips, each
    /// with its offset: another full picture would take 4 MB.
    fn place(&self, sc: &Screen, y: usize, mut put: impl FnMut(u64, &[u8]) -> std::io::Result<()>) -> std::io::Result<()> {
        const LINES: usize = 64;
        let empty = px(BG).repeat(self.stride / 4);
        let mut strip = Vec::with_capacity(LINES * self.stride);
        let (at, n) = (self.x * 4, sc.w * 4);
        for first in (0..self.h).step_by(LINES) {
            strip.clear();
            for row in first..(first + LINES).min(self.h) {
                strip.extend_from_slice(&empty);
                if let Some(from) = row.checked_sub(y).filter(|r| *r < sc.h).map(|r| r * sc.stride) {
                    let to = strip.len() - empty.len() + at;
                    strip[to..to + n].copy_from_slice(&sc.buf[from..from + n]);
                }
            }
            put((first * self.stride) as u64, &strip)?;
        }
        Ok(())
    }
}

static PANEL: std::sync::OnceLock<Panel> = std::sync::OnceLock::new();

impl Screen {
    fn new() -> Screen {
        let size = rd(&format!("{S}virtual_size"));
        let mut it = size.split(',').map(|v| v.parse().unwrap_or(0));
        let pw = it.next().filter(|&v| v > 0).unwrap_or(750);
        let ph = it.next().filter(|&v| v > 0).unwrap_or(1334);
        let stride = rd(&format!("{S}stride")).parse().unwrap_or(pw * 4);
        let (w, h) = (pw.min(ui::W as usize), ph.min(ui::H as usize));
        let _ = PANEL.set(Panel { w: pw, h: ph, stride, x: (pw - w) / 2, y: (ph - h) / 2 });
        Screen { w, h, stride: w * 4, buf: Vec::new() }
    }

    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, c: Rgb) {
        if x >= self.w {
            return;
        }
        let line = px(c).repeat((x + w).min(self.w).saturating_sub(x)); // whole lines: pixel by pixel is slow
        for yy in y..(y + h).min(self.h) {
            let at = yy * self.stride + x * 4;
            self.buf[at..at + line.len()].copy_from_slice(&line);
        }
    }

    fn clear(&mut self) {
        self.buf.resize(self.stride * self.h, 0);
        let (w, h) = (self.stride / 4, self.h);
        self.rect(0, 0, w, h, BG);
    }

    /// Nothing from line y on, up to another.
    fn blank(&mut self, y: usize, to: usize) {
        self.rect(0, y, self.stride / 4, to - y, BG);
    }

    fn text(&mut self, mut x: usize, y: usize, s: &str, c: Rgb, scale: usize) {
        for ch in s.to_uppercase().chars() {
            let o = ch as usize;
            if (0x20..=0x5a).contains(&o) {
                for col in 0..5 {
                    let bits = FONT[(o - 0x20) * 5 + col];
                    for row in 0..7 {
                        if bits >> row & 1 == 1 {
                            self.rect(x + col * scale, y + row * scale, scale, scale, c);
                        }
                    }
                }
            }
            x += 6 * scale;
        }
    }

    fn bar(&mut self, x: usize, y: usize, w: usize, h: usize, frac: f64, c: Rgb) {
        self.rect(x, y, w, h, TRACK);
        self.rect(x, y, (w as f64 * frac.clamp(0.0, 1.0)) as usize, h, c);
    }

    /// top: at the upper edge of the panel, not in the middle.
    fn show(&self, top: bool) -> std::io::Result<()> {
        let Some(p) = PANEL.get() else { return Ok(()) };
        let fb = fs::OpenOptions::new().write(true).open(FB)?;
        p.place(self, if top { 0 } else { p.y }, |at, b| fb.write_all_at(b, at))
    }
}

// The few libc calls std does not wrap: the interface address and the disk size.
#[repr(C)]
struct Statvfs {
    f_bsize: u64, f_frsize: u64, f_blocks: u64, f_bfree: u64, f_bavail: u64,
    f_files: u64, f_ffree: u64, f_favail: u64, f_fsid: u64, f_flag: u64, f_namemax: u64,
    spare: [i32; 6],
}
extern "C" {
    fn socket(domain: i32, ty: i32, proto: i32) -> i32;
    fn ioctl(fd: i32, req: u64, ...) -> i32;
    fn close(fd: i32) -> i32;
    fn statvfs(path: *const u8, buf: *mut Statvfs) -> i32;
    fn gethostname(name: *mut u8, len: usize) -> i32;
    fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
}
#[repr(C)]
struct Tm {
    sec: i32, min: i32, hour: i32, mday: i32, mon: i32, year: i32, wday: i32, yday: i32, isdst: i32,
    gmtoff: i64,
    zone: *const u8,
}

fn ip_of(ifname: &str) -> String {
    let mut req = [0u8; 40]; // struct ifreq: name[16], then struct sockaddr_in
    req[..ifname.len()].copy_from_slice(ifname.as_bytes());
    unsafe {
        let fd = socket(2, 2, 0); // AF_INET, SOCK_DGRAM
        if fd < 0 {
            return "-".into();
        }
        let r = ioctl(fd, 0x8915, req.as_mut_ptr()); // SIOCGIFADDR
        close(fd);
        if r < 0 {
            return "-".into();
        }
    }
    format!("{}.{}.{}.{}", req[20], req[21], req[22], req[23])
}

/// The LAN address on an interface: the /32 one usbnet adds (192.168.1.x), not the USB link address.
fn lan_ip(ifname: &str) -> String {
    let out = Command::new("/sbin/ip").args(["-4", "addr", "show", ifname]).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    text.lines().filter_map(|l| l.trim().strip_prefix("inet "))
        .filter_map(|l| l.split_whitespace().next())
        .find(|a| a.ends_with("/32")).map(|a| a.trim_end_matches("/32").to_string())
        .unwrap_or_else(|| "-".into())
}

/// The USB link address: the /30 one (172.16.42.1), not the LAN address usbnet adds.
fn usb_ip(ifname: &str) -> String {
    let out = Command::new("/sbin/ip").args(["-4", "addr", "show", ifname]).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    text.lines().filter_map(|l| l.trim().strip_prefix("inet "))
        .filter_map(|l| l.split_whitespace().next())
        .find(|a| a.ends_with("/30")).map(|a| a.trim_end_matches("/30").to_string())
        .unwrap_or_else(|| ip_of(ifname))
}

fn disk_gb() -> (f64, f64) {
    let mut st: Statvfs = unsafe { std::mem::zeroed() };
    if unsafe { statvfs(b"/\0".as_ptr(), &mut st) } != 0 {
        return (0.0, 0.0);
    }
    let gb = |n: u64| (n * st.f_frsize) as f64 / (1u64 << 30) as f64;
    (gb(st.f_blocks), gb(st.f_bavail))
}

fn hostname() -> String {
    let mut b = [0u8; 64];
    unsafe { gethostname(b.as_mut_ptr(), b.len()) };
    String::from_utf8_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(0)]).into_owned()
}

fn wifi_link() -> (String, String) {
    let out = Command::new("/usr/sbin/iw").args(["dev", "wlan0", "link"]).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let (mut ssid, mut sig) = (String::new(), String::new());
    for l in text.lines().map(str::trim) {
        if let Some(v) = l.strip_prefix("SSID:") {
            ssid = v.trim().into();
        } else if let Some(v) = l.strip_prefix("signal:") {
            sig = format!("{} DBM", v.split_whitespace().next().unwrap_or(""));
        }
    }
    (if ssid.is_empty() { "NOT CONNECTED".into() } else { ssid }, sig)
}

fn localtime() -> String {
    // date(1) knows the time zone; a call every few seconds is cheap.
    Command::new("date").arg("+%H:%M:%S  %d/%m/%Y").output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

/// Hours and minutes, without date(1). Another time zone in /etc/localtime counts after a restart.
fn clock() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    unsafe { localtime_r(&now, &mut tm) };
    format!("{:02}:{:02}", tm.hour, tm.min)
}

struct Cpu { idle: u64, total: u64 }

impl Cpu {
    fn busy(&mut self) -> f64 {
        let stat = rd("/proc/stat");
        let v: Vec<u64> = stat.lines().next().unwrap_or("").split_whitespace().skip(1)
            .filter_map(|x| x.parse().ok()).collect();
        if v.len() < 5 {
            return 0.0;
        }
        let (idle, total) = (v[3] + v[4], v.iter().sum::<u64>());
        let busy = if self.total > 0 && total > self.total {
            1.0 - (idle - self.idle) as f64 / (total - self.total) as f64
        } else { 0.0 };
        self.idle = idle;
        self.total = total;
        busy
    }
}

fn meminfo() -> (i64, i64) {
    let (mut total, mut avail) = (0, 0);
    for l in rd("/proc/meminfo").lines() {
        let v = || l.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or(0) / 1024;
        if l.starts_with("MemTotal:") { total = v() }
        if l.starts_with("MemAvailable:") { avail = v() }
    }
    (total, avail)
}

/// The MaxPower chargectl asks the USB host for, from the last line of its log.
fn usb_ask() -> Option<String> {
    let log = fs::read_to_string("/var/log/chargectl.log").ok()?;
    let l = log.lines().last()?;
    Some(l.rsplit_once("usb=")?.1.split_whitespace().next()?.to_string())
}

fn charger_temp() -> Option<f64> {
    for e in fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        let p = e.path().to_string_lossy().into_owned();
        if rd(&format!("{p}/name")) == "sn2400" {
            return Some(num(&format!("{p}/temp1_input")) as f64 / 1000.0);
        }
    }
    None
}

fn backlight() -> String {
    fs::read_dir("/sys/class/backlight").ok()
        .and_then(|mut d| d.next()).and_then(|e| e.ok())
        .map(|e| e.path().to_string_lossy().into_owned()).unwrap_or_default()
}

fn screen_on(bl: &str) -> bool {
    rd(&format!("{bl}/bl_power")) == "0" && rd(&format!("{bl}/brightness")) != "0"
}

const X: usize = 30;
const VX: usize = X + 6 * 4 * 9; // value column
const L: usize = 46; // line height

/// The information page.
fn draw(sc: &mut Screen, cpu: &mut Cpu, ui: &mut ui::Ui) -> std::io::Result<()> {
    ui.draw(sc); // the header
    let mut y = 150;
    let line = |sc: &mut Screen, y: &mut usize, label: &str, value: &str, c: Rgb| {
        sc.text(X, *y, label, GREY, 4);
        sc.text(VX, *y, value, c, 4);
        *y += L;
    };

    let host: String = hostname().chars().take(14).collect();
    sc.text(X, y, &host, BLUE, 6);
    y += 64;
    sc.text(X, y, &localtime(), WHITE, 4);
    y += L;
    let up = rd("/proc/uptime").split('.').next().unwrap_or("0").parse::<u64>().unwrap_or(0);
    line(sc, &mut y, "UP", &format!("{}D {:02}H {:02}M", up / 86400, up % 86400 / 3600, up % 3600 / 60), WHITE);
    y += 14;

    sc.text(X, y, "NETWORK", BLUE, 4);
    y += L;
    let usb_up = rd("/sys/class/net/usb0/carrier") == "1";
    line(sc, &mut y, "LINK", if usb_up { "USB VIA HOST" } else { "USB DOWN" },
        if usb_up { GREEN } else { RED });
    line(sc, &mut y, "LAN IP", &lan_ip("usb0"), WHITE);
    line(sc, &mut y, "USB IP", &usb_ip("usb0"), GREY);
    if fs::metadata("/sys/class/net/wlan0").is_ok() {
        let (ssid, sig) = wifi_link();
        let ssid: String = ssid.chars().take(17).collect();
        line(sc, &mut y, "WIFI", &ssid, if sig.is_empty() { GREY } else { GREEN });
        if !sig.is_empty() {
            line(sc, &mut y, "SIGNAL", &sig, WHITE);
            line(sc, &mut y, "WIFI IP", &ip_of("wlan0"), WHITE);
        }
    }
    y += 14;

    sc.text(X, y, "SYSTEM", BLUE, 4);
    y += L;
    let busy = cpu.busy();
    let mhz = num("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq") / 1000;
    let hot = if busy > 0.7 { YELLOW } else { GREEN };
    // /sys/devices/system/cpu/online is a list like "0" or "0-3,5": count the cores in it
    let cores: usize = rd("/sys/devices/system/cpu/online").split(',').filter(|r| !r.is_empty())
        .map(|r| match r.split_once('-') {
            Some((x, y)) => y.parse::<usize>().unwrap_or(0) + 1 - x.parse::<usize>().unwrap_or(0),
            None => 1,
        }).sum();
    let freq = if mhz > 0 { format!(" {mhz} MHZ") } else { String::new() };
    line(sc, &mut y, "CPU", &format!("{:3.0}% {cores}C{freq}", busy * 100.0), WHITE); // 19 letters fit
    sc.bar(X, y - 6, 690, 10, busy, hot);
    y += 18;
    let load: Vec<String> = rd("/proc/loadavg").split_whitespace().take(3).map(String::from).collect();
    line(sc, &mut y, "LOAD", &load.join(" "), WHITE);
    let (total, avail) = meminfo();
    line(sc, &mut y, "RAM", &format!("{} / {} MB", total - avail, total), WHITE);
    sc.bar(X, y - 6, 690, 10, (total - avail) as f64 / total.max(1) as f64, GREEN);
    y += 18;
    let (dt, df) = disk_gb();
    line(sc, &mut y, "DISK", &format!("{:.1} / {:.1} GB", dt - df, dt), WHITE);
    y += 14;

    sc.text(X, y, "BATTERY", BLUE, 4);
    y += L;
    if fs::metadata(BAT).is_err() {
        line(sc, &mut y, "STATE", "NO DRIVER YET", YELLOW);
        return sc.show(false);
    }
    let cap = num(&format!("{BAT}capacity"));
    let c = if cap <= 20 { RED } else if cap <= 40 { YELLOW } else { GREEN };
    line(sc, &mut y, "LEVEL", &format!("{}%  {}", cap, rd(&format!("{BAT}status"))), c);
    sc.bar(X, y - 6, 690, 14, cap as f64 / 100.0, c);
    y += 22;
    let temp = num(&format!("{BAT}temp")) as f64 / 10.0;
    let tc = if temp >= 45.0 { RED } else if temp >= 40.0 { YELLOW } else { WHITE };
    let chg = charger_temp().map(|t| format!("  CHG {t:.0} C")).unwrap_or_default(); // the SN2400 charger
    line(sc, &mut y, "TEMP", &format!("{temp:.1} C{chg}"), tc);
    // Six lines fit here.
    let volt = format!("{:.2} V", num(&format!("{BAT}voltage_now")) as f64 / 1e6);
    if fs::metadata(format!("{BAT}current_now")).is_ok() {
        line(sc, &mut y, "POWER", &format!("{volt}  {} MA", num(&format!("{BAT}current_now")) / 1000), WHITE);
    } else {
        line(sc, &mut y, "VOLT", &volt, WHITE);
    }
    let cycles = rd(&format!("{BAT}cycle_count"));
    let cycles = if cycles.is_empty() { cycles } else { format!("  {cycles} CYCLES") };
    line(sc, &mut y, "HEALTH", &format!("{}{cycles}", rd(&format!("{BAT}health"))), WHITE);
    let (lo, hi) = (rd(&format!("{BAT}charge_control_start_threshold")),
        rd(&format!("{BAT}charge_control_end_threshold")));
    if !lo.is_empty() {
        line(sc, &mut y, "KEEP", &format!("{lo}% - {hi}%"), WHITE); // the charger driver's band
    } else if let Some(ask) = usb_ask() {
        line(sc, &mut y, "USB ASK", &ask, WHITE); // without that band: what chargectl asks the host for
    }
    sc.show(false)
}

enum Msg {
    Touch(Touch),
    Wifi(wifi::Event),
    Words(ime::Words),
    Claude(u32, claude::Event),
    Cli(usize, u32, pty::Event), // first the place in Ui::cli
    Hear(usize, u32, hear::Event),
    Own(u32, window::Event),
}

fn display(s: &str) {
    let _ = Command::new("/usr/local/bin/display").arg(s).output();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let opt = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1));
    // First: its steps have names of their own, --type among them
    if let Some(dir) = opt("--try") {
        if let Err(e) = trial::run(dir, &args) {
            eprintln!("statusd --try: {e}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(ssid) = opt("--connect") {
        let mut s = String::new();
        let _ = std::io::stdin().read_to_string(&mut s);
        let s = s.trim_end_matches(['\r', '\n']);
        let (sec, secret) = if s.is_empty() { (wifi::Sec::Open, None) } else { (wifi::Sec::Psk, Some(s)) };
        match wifi::connect(ssid.as_bytes(), sec, secret) {
            Ok(()) => println!("connected, {}", ip_of("wlan0")),
            Err(e) => {
                println!("{}", e.text());
                std::process::exit(1);
            }
        }
        return;
    }
    if args.iter().any(|a| a == "--type") {
        let mut s = String::new();
        let _ = std::io::stdin().read_to_string(&mut s);
        let t = Instant::now();
        let mut i = ime::Ime::new(&ime::Words::load());
        let (load, t) = (t.elapsed(), Instant::now());
        let mut offers = Vec::new();
        let n = s.trim_end().chars().map(|c| {
            i.key(c);
            offers = i.suggestions();
        }).count();
        println!("{}\nsuggestions: {offers:?}\nloaded in {load:.0?}, {:.1?} a key", i.text(), t.elapsed() / n.max(1) as u32);
        return;
    }
    let mut sc = Screen::new();
    let mut cpu = Cpu { idle: 0, total: 0 };
    let mut ui = ui::Ui::new();
    let bl = backlight();
    if args.iter().any(|a| a == "--once") {
        ui.open_info();
        if let Err(e) = draw(&mut sc, &mut cpu, &mut ui) {
            eprintln!("statusd: {e}");
        }
        return;
    }
    // --off-after N: turn the screen off N seconds after it came on (Power key, touch, boot) or was last touched; 0 never.
    let off_after = Duration::from_secs(opt("--off-after").and_then(|v| v.parse().ok()).unwrap_or(OFF_AFTER));
    // Who says more than is heard here waits, so that an app that never stops talking takes no memory. Nothing on this
    // thread may send to it.
    let (tx, rx) = mpsc::sync_channel(WAITING);
    let t = tx.clone();
    // Fingers come in panel pixels; the pages start at the margin.
    let (panel, margin) = PANEL.get().map_or(((sc.w, sc.h), (0.0, 0.0)), |p| ((p.w, p.h), (p.x as f32, p.y as f32)));
    touch::spawn(panel, move |e| t.send(Msg::Touch(e)).is_ok());
    let words = tx.clone();
    let t = tx.clone();
    ui.chat.listen(chat::tell(move |run, e| t.send(Msg::Claude(run, e)).is_ok()));
    for (i, c) in ui.cli.iter_mut().enumerate() {
        let (t, h) = (tx.clone(), tx.clone());
        c.listen(std::sync::Arc::new(move |run, e| t.send(Msg::Cli(i, run, e)).is_ok()),
            std::sync::Arc::new(move |run, e| h.send(Msg::Hear(i, run, e)).is_ok()));
    }
    let t = tx.clone();
    ui.listen(std::sync::Arc::new(move |run, e| t.send(Msg::Own(run, e)).is_ok()));
    // When memory runs out the kernel ends something else first: everything here would go with statusd
    if let Err(e) = fs::write("/proc/self/oom_score_adj", "-800") {
        eprintln!("statusd: oom_score_adj: {e}");
    }
    let jobs = wifi::spawn(move |e| tx.send(Msg::Wifi(e)).is_ok());

    let every = Duration::from_secs(EVERY);
    let mut used = Instant::now(); // when the screen came on or was last touched
    let mut drawn = Instant::now(); // the last information page, or the last look at the home screen and the CPU
    let (mut was_on, mut waking) = (false, false);
    let (mut streamed, mut shown) = (false, Instant::now()); // Claude said something not drawn yet; the last drawing
    loop {
        let mut dirty = ui.tick();
        ui.chat.tick();
        if ui.cli.iter_mut().fold(false, |asks, c| c.tick() || asks) {
            dirty = true;
            used = Instant::now();
            if !screen_on(&bl) {
                display("on"); // Claude Code waits for an answer; the PIN still comes first
            }
        }
        dirty |= ui.counting();
        let first = rx.recv_timeout(Duration::from_millis(if ui.repeating() || streamed { 30 } else { 1000 })).ok();
        // Not all there are: with one that talks all the time that would never end
        for m in first.into_iter().chain(rx.try_iter().take(WAITING)) {
            match m {
                Msg::Touch(t) => {
                    let t = t.less(margin.0, if ui.on_home() { 0.0 } else { margin.1 });
                    used = Instant::now();
                    if matches!(t, Touch::Down(..)) && !screen_on(&bl) {
                        display("on");
                        waking = true; // this touch only wakes the screen
                    }
                    if !waking && !ui.give(t) {
                        let look = ui.look();
                        if let Some(j) = ui.touch(t) {
                            let _ = jobs.send(j);
                        }
                        dirty |= !matches!(t, Touch::Move(..)) || ui.look() != look;
                    }
                    if matches!(t, Touch::Up(..)) {
                        waking = false;
                    }
                }
                Msg::Claude(run, e) => {
                    let was = ui.news();
                    let waits = ui.chat.event(run, e);
                    streamed |= ui.on_claude() || (ui.on_home() && ui.news() != was);
                    if waits {
                        used = Instant::now();
                        if !screen_on(&bl) {
                            display("on"); // Claude waits for an answer; the PIN still comes first
                        }
                    }
                }
                Msg::Cli(i, run, e) => {
                    let was = ui.news();
                    ui.cli[i].event(run, e);
                    streamed |= (ui.on_cli() && ui.at() == i) || (ui.on_home() && ui.news() != was);
                }
                Msg::Hear(i, run, e) => {
                    ui.hear_event(i, run, e);
                    streamed |= ui.on_cli();
                }
                Msg::Own(run, e) => streamed |= ui.own_event(run, e),
                Msg::Words(w) => {
                    ui.set_words(Some(&w));
                    dirty = true;
                }
                Msg::Wifi(wifi::Event::View(v)) => {
                    ui.set_view(v);
                    dirty |= ui.stale() || !(ui.on_home() || ui.on_info());
                }
                Msg::Wifi(wifi::Event::Done(ssid, r)) => {
                    ui.done(ssid, r);
                    used = Instant::now(); // time to read the result
                    dirty |= !(ui.on_home() || ui.on_info());
                }
            }
        }
        let on = screen_on(&bl);
        if on && !was_on {
            used = Instant::now();
            dirty = true;
        } else if !on && was_on {
            ui.reset(); // also drops a half typed password
            sc.buf = Vec::new();
        }
        was_on = on;
        if ui.wants_words() {
            let t = words.clone();
            std::thread::spawn(move || t.send(Msg::Words(ime::Words::load())));
        }
        let due = drawn.elapsed() >= every;
        let gap = if ui.on_own() || ui.on_cli() && used.elapsed() < Duration::from_secs(1) { ECHO } else { REDRAW };
        if streamed && (!on || shown.elapsed() >= gap) {
            streamed = false;
            dirty = true;
        }
        if !on {
            if due {
                cpu.busy();
                drawn = Instant::now();
            }
            continue;
        }
        if ui.on_info() {
            if dirty || due {
                drawn = Instant::now();
                shown = drawn;
                if let Err(e) = draw(&mut sc, &mut cpu, &mut ui) {
                    eprintln!("statusd: {e}");
                }
            }
        } else {
            if due {
                cpu.busy();
                drawn = Instant::now();
                dirty |= ui.stale();
            }
            if dirty {
                shown = Instant::now();
                ui.draw(&mut sc);
                if let Err(e) = sc.show(ui.on_home()) {
                    eprintln!("statusd: {e}");
                }
            }
        }
        let off = if ui.lasting() { off_after.max(CHAT_OFF_AFTER) } else { off_after };
        if !off_after.is_zero() && used.elapsed() >= off && ui.view.connecting.is_none() {
            display("off");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_page_moves_on_a_larger_panel() {
        let p = Panel { w: 4, h: 6, stride: 20, x: 1, y: 2 }; // a stride wider than the panel
        let sc = Screen { w: 2, h: 2, stride: 8, buf: px(WHITE).repeat(4) };
        let mut out = vec![7; 20 * 6];
        let place = |out: &mut [u8], y| p.place(&sc, y, |at, b| Ok(out[at as usize..][..b.len()].copy_from_slice(b))).unwrap();
        let white = |out: &[u8]| out.chunks(4).enumerate().filter(|c| c.1 == px(WHITE)).map(|c| (c.0 % 5, c.0 / 5)).collect::<Vec<_>>();
        place(&mut out, p.y);
        assert_eq!(white(&out), [(1, 2), (2, 2), (1, 3), (2, 3)]);
        place(&mut out, 0); // nothing of the page before is left
        assert_eq!(white(&out), [(1, 0), (2, 0), (1, 1), (2, 1)]);
        assert_eq!(out.chunks(4).filter(|c| *c == px(BG)).count(), 5 * 6 - 4); // every other pixel was written
        place(&mut out, p.y);
        assert_eq!(white(&out), [(1, 2), (2, 2), (1, 3), (2, 3)]);
    }
}
