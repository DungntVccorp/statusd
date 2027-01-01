//! Finger events from the first multi-touch evdev device, in panel pixels. From playerd, without the turning.
use std::io::Read;
use std::os::fd::AsRawFd;
use std::time::Duration;
use std::{fs, io, thread};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Down(f32, f32),
    Move(f32, f32),
    Up(f32, f32),
}

impl Touch {
    /// The same on a page that starts there on the panel.
    pub fn less(self, dx: f32, dy: f32) -> Touch {
        match self {
            Touch::Down(x, y) => Touch::Down(x - dx, y - dy),
            Touch::Move(x, y) => Touch::Move(x - dx, y - dy),
            Touch::Up(x, y) => Touch::Up(x - dx, y - dy),
        }
    }
}

const EV_SYN: u16 = 0;
const EV_ABS: u16 = 3;
const MT_SLOT: u16 = 0x2f;
const MT_X: u16 = 0x35;
const MT_Y: u16 = 0x36;
const MT_ID: u16 = 0x39;

#[derive(Clone, Copy, Default)]
struct Finger {
    x: i32,
    y: i32,
    now: bool,
    was: bool,
}

/// One finger at a time out of the type B multi-touch protocol. A new finger takes over: the one before
/// counts as lifted, so typing with two thumbs loses no key.
#[derive(Default)]
pub struct Fingers {
    slot: usize,
    f: [Finger; 5],
    active: Option<usize>,
}

impl Fingers {
    /// max: the largest raw x and y; size: the panel in pixels.
    pub fn event(&mut self, ty: u16, code: u16, v: i32, max: (i32, i32), size: (usize, usize)) -> Vec<Touch> {
        let mut out = Vec::new();
        if ty == EV_ABS && code == MT_SLOT {
            self.slot = v as usize;
        } else if let (EV_ABS, Some(f)) = (ty, self.f.get_mut(self.slot)) {
            match code {
                MT_X => f.x = v,
                MT_Y => f.y = v,
                MT_ID => f.now = v >= 0,
                _ => {}
            }
        } else if ty == EV_SYN && code == 0 {
            let at = |f: Finger| (f.x as f32 * size.0 as f32 / (max.0 + 1) as f32, f.y as f32 * size.1 as f32 / (max.1 + 1) as f32);
            if let Some(i) = self.active {
                let (x, y) = at(self.f[i]);
                if self.f[i].now {
                    out.push(Touch::Move(x, y));
                } else {
                    out.push(Touch::Up(x, y));
                    self.active = None;
                }
            }
            for i in 0..self.f.len() {
                if self.f[i].now && !self.f[i].was {
                    if let Some(old) = self.active.replace(i) {
                        let (x, y) = at(self.f[old]);
                        out.push(Touch::Up(x, y));
                    }
                    let (x, y) = at(self.f[i]);
                    out.push(Touch::Down(x, y));
                }
                self.f[i].was = self.f[i].now;
            }
        }
        out
    }
}

fn abs_max(f: &fs::File, code: u16) -> Option<i32> {
    let mut info = [0i32; 6]; // struct input_absinfo
    let r = unsafe { crate::ioctl(f.as_raw_fd(), 0x8018_4540 + code as u64, info.as_mut_ptr()) }; // EVIOCGABS(code)
    (r >= 0 && info[2] > 0).then_some(info[2])
}

/// What the kernel remembers for each slot: it leaves out a coordinate equal to the last one, even one from
/// before this program started, and the finger would seem to be at 0.
fn remembered(f: &fs::File) -> Fingers {
    let slots = |code: u16| {
        let mut b = [0i32; 6]; // struct input_mt_request_layout: the code, then a value for each slot
        b[0] = code as i32;
        unsafe { crate::ioctl(f.as_raw_fd(), 0x8018_450a, b.as_mut_ptr()) }; // EVIOCGMTSLOTS(24)
        b
    };
    let (x, y) = (slots(MT_X), slots(MT_Y));
    let mut info = [0i32; 6];
    unsafe { crate::ioctl(f.as_raw_fd(), 0x8018_4540 + MT_SLOT as u64, info.as_mut_ptr()) };
    let mut out = Fingers { slot: info[0] as usize, ..Fingers::default() };
    for (i, f) in out.f.iter_mut().enumerate() {
        (f.x, f.y) = (x[i + 1], y[i + 1]);
    }
    out
}

fn find() -> Option<(fs::File, (i32, i32))> {
    fs::read_dir("/dev/input").ok()?.flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("event"))
        .find_map(|e| {
            let f = fs::File::open(e.path()).ok()?;
            let max = (abs_max(&f, MT_X)?, abs_max(&f, MT_Y)?);
            eprintln!("touch: {} {}x{}", e.path().display(), max.0 + 1, max.1 + 1);
            Some((f, max))
        })
}

/// Watch for a touch screen in the background; it may appear later. `send` returns false to stop.
pub fn spawn(size: (usize, usize), send: impl Fn(Touch) -> bool + Send + 'static) {
    thread::spawn(move || loop {
        if let Some((mut f, max)) = find() {
            let mut finger = remembered(&f);
            let mut b = [0u8; 24]; // struct input_event on 64 bit
            let e: io::Error = loop {
                if let Err(e) = f.read_exact(&mut b) {
                    break e;
                }
                let (ty, code) = (u16::from_ne_bytes([b[16], b[17]]), u16::from_ne_bytes([b[18], b[19]]));
                let v = i32::from_ne_bytes([b[20], b[21], b[22], b[23]]);
                if finger.event(ty, code, v, max, size).into_iter().any(|t| !send(t)) {
                    return;
                }
            };
            eprintln!("touch: {e}");
        }
        thread::sleep(Duration::from_secs(3));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_finger() {
        let mut f = Fingers::default();
        let mut e = |ty, code, v| f.event(ty, code, v, (1439, 2559), (720, 1280));
        assert_eq!((e(3, MT_ID, 5), e(3, MT_X, 200), e(3, MT_Y, 400)), (vec![], vec![], vec![]));
        assert_eq!(e(0, 0, 0), [Touch::Down(100.0, 200.0)]);
        e(3, MT_X, 210);
        assert_eq!(e(0, 0, 0), [Touch::Move(105.0, 200.0)]);
        e(3, MT_ID, -1);
        assert_eq!(e(0, 0, 0), [Touch::Up(105.0, 200.0)]);
        assert_eq!(e(0, 0, 0), []);
    }
    #[test]
    fn two_thumbs() {
        let mut f = Fingers::default();
        let mut e = |ty, code, v| f.event(ty, code, v, (719, 1279), (720, 1280));
        e(3, MT_ID, 5);
        e(3, MT_X, 100);
        assert_eq!(e(0, 0, 0), [Touch::Down(100.0, 0.0)]);
        e(3, MT_SLOT, 1); // the second key goes down before the first is up
        e(3, MT_ID, 6);
        e(3, MT_X, 600);
        assert_eq!(e(0, 0, 0), [Touch::Move(100.0, 0.0), Touch::Up(100.0, 0.0), Touch::Down(600.0, 0.0)]);
        e(3, MT_SLOT, 0);
        e(3, MT_ID, -1);
        assert_eq!(e(0, 0, 0), [Touch::Move(600.0, 0.0)]);
        e(3, MT_SLOT, 1);
        e(3, MT_ID, -1);
        assert_eq!(e(0, 0, 0), [Touch::Up(600.0, 0.0)]);
    }
}
