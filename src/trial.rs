//! statusd --try DIRECTORY: runs the app there (apps.rs) as its page would, without the screen, so that who writes it can
//! look at it: also while the phone is in use, and from a shell. Then these, in their order:
//!   --tap X,Y            a finger at this place of the picture --shot makes
//!   --drag X,Y,X,Y       one that moves
//!   --type TEXT          keys; \n is Enter
//!   --wait MS
//!   --shot FILE.png      the page as the user would see it, 720x1280
use crate::touch::Touch;
use crate::ui::{Ui, H, OWN, W};
use crate::{apps, pty, window, Screen};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use std::fs;

const QUIET: Duration = Duration::from_millis(300); // it is done when nothing new came for this long
const LONGEST: Duration = Duration::from_secs(3); // one that moves all the time is not
const START: Duration = Duration::from_secs(10);

enum Said {
    Own(u32, window::Event),
    Cli(u32, pty::Event),
}

struct Trial {
    ui: Ui,
    sc: Screen,
    rx: mpsc::Receiver<Said>,
    frames: usize,
}

pub fn run(dir: &str, args: &[String]) -> Result<(), String> {
    let dir = fs::canonicalize(dir).map_err(|e| format!("{dir}: {e}"))?;
    let e = apps::load(dir.to_str().ok_or("not a name of letters")?);
    if let Some(w) = &e.wrong {
        return Err(w.clone());
    }
    println!("app.json: {} ({}), PIN: {}", e.name, if e.terminal { "terminal" } else { "screen" }, if e.pin { "yes" } else { "no" });
    let mut t = Trial::start(e)?;
    let mut args = args.iter().skip_while(|a| *a != "--try").skip(2);
    while let Some(a) = args.next() {
        let v = args.next().ok_or(format!("{a} needs a value"))?;
        t.step(a, v)?;
    }
    t.report()
}

impl Trial {
    fn start(e: apps::Entry) -> Result<Trial, String> {
        let (tx, rx) = mpsc::channel();
        let mut ui = Ui::new();
        if !ui.on_home() {
            return Err("no font".into());
        }
        let t = tx.clone();
        ui.listen(Arc::new(move |run, e| t.send(Said::Own(run, e)).is_ok()));
        ui.cli[OWN].listen(Arc::new(move |run, e| tx.send(Said::Cli(run, e)).is_ok()), Arc::new(|_, _| true));
        let sc = Screen { w: W as usize, h: H as usize, stride: W as usize * 4, buf: Vec::new() };
        let mut t = Trial { ui, sc, rx, frames: 0 };
        t.ui.launch(e);
        t.ui.draw(&mut t.sc);
        let end = Instant::now() + START;
        while t.frames == 0 && t.hear(end) {}
        if t.frames == 0 {
            println!("nothing on the screen after {} s: does it write \"frame\"?", START.as_secs());
        }
        t.settle();
        Ok(t)
    }

    /// Waits for what it says, until then. False: nothing came.
    fn hear(&mut self, until: Instant) -> bool {
        let Ok(s) = self.rx.recv_timeout(until.saturating_duration_since(Instant::now())) else { return false };
        for s in std::iter::once(s).chain(self.rx.try_iter().collect::<Vec<_>>()) {
            match s {
                Said::Own(run, e) => {
                    self.ui.own_event(run, e);
                }
                Said::Cli(run, e) => self.ui.cli[OWN].event(run, e),
            }
        }
        self.ui.cli[OWN].tick();
        self.ui.draw(&mut self.sc);
        self.frames += 1;
        true
    }

    fn settle(&mut self) {
        let end = Instant::now() + LONGEST;
        while Instant::now() < end && self.hear(Instant::now() + QUIET) {}
    }

    fn touch(&mut self, t: Touch) {
        if !self.ui.give(t) {
            self.ui.touch(t);
        }
    }

    fn step(&mut self, what: &str, v: &str) -> Result<(), String> {
        let numbers = |n: usize| {
            let p: Vec<f32> = v.split(',').filter_map(|p| p.trim().parse().ok()).collect();
            if p.len() == n { Ok(p) } else { Err(format!("{what} {v}: needs {n} numbers, with commas")) }
        };
        match what {
            "--tap" => {
                let p = numbers(2)?;
                self.touch(Touch::Down(p[0], p[1]));
                std::thread::sleep(Duration::from_millis(60));
                self.touch(Touch::Up(p[0], p[1]));
            }
            "--drag" => {
                let p = numbers(4)?;
                self.touch(Touch::Down(p[0], p[1]));
                for i in 1..=10 {
                    let at = |a: f32, b: f32| a + (b - a) * i as f32 / 10.0;
                    std::thread::sleep(Duration::from_millis(20));
                    self.touch(Touch::Move(at(p[0], p[2]), at(p[1], p[3])));
                }
                self.touch(Touch::Up(p[2], p[3]));
            }
            "--type" => {
                let text = v.replace("\\n", "\n");
                if self.ui.on_cli() {
                    text.chars().for_each(|c| self.ui.cli[OWN].key(c, false));
                } else {
                    let w = self.ui.window().filter(|w| w.keyboard).ok_or("--type: the app did not ask for the keyboard (\"keyboard on\")")?;
                    text.chars().for_each(|c| if c == '\n' { w.enter() } else { w.letter(c) });
                }
            }
            "--wait" => {
                let end = Instant::now() + Duration::from_millis(numbers(1)?[0] as u64);
                while self.hear(end) {}
                return Ok(());
            }
            "--shot" => {
                self.ui.draw(&mut self.sc);
                return fs::write(v, png(&self.sc)).map(|_| println!("{v}: the page as it is now")).map_err(|e| format!("{v}: {e}"));
            }
            _ => return Err(format!("{what}? There are --tap, --drag, --type, --wait and --shot")),
        }
        self.settle();
        Ok(())
    }

    fn report(&mut self) -> Result<(), String> {
        println!("drawn {} times", self.frames);
        if self.ui.on_home() {
            println!("it ended by itself, without an error");
        }
        let Some(w) = self.ui.window() else { return Ok(()) };
        if let Some(why) = &w.ended {
            return Err(format!("it stopped: {why}\n{}", w.log()));
        }
        if let Some((all, own)) = w.memory() {
            println!("memory: {own:.1} MB of its own, {all:.1} MB with the picture and what it shares");
        }
        let log = w.log();
        if !log.is_empty() {
            println!("app.log:\n{log}");
        }
        Ok(())
    }
}

/// The picture as a PNG file.
fn png(sc: &Screen) -> Vec<u8> {
    let mut rows = Vec::with_capacity((sc.w * 3 + 1) * sc.h);
    for l in sc.buf.chunks(sc.stride) {
        rows.push(0);
        l[..sc.w * 4].chunks(4).for_each(|p| rows.extend([p[2], p[1], p[0]]));
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut part = |name: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let from = out.len();
        out.extend(name);
        out.extend(data);
        let crc = !out[from..].iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| (c >> 1) ^ (0xedb8_8320 & (c & 1).wrapping_neg())));
        out.extend(crc.to_be_bytes());
    };
    let size = [(sc.w as u32).to_be_bytes(), (sc.h as u32).to_be_bytes()].concat();
    part(b"IHDR", &[&size[..], &[8, 2, 0, 0, 0]].concat()); // 8 bits each of red, green and blue
    part(b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&rows, 6));
    part(b"IEND", b"");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::tests::Place;

    #[test]
    fn a_picture_file() {
        let sc = Screen { w: 2, h: 1, stride: 8, buf: vec![1, 2, 3, 0, 4, 5, 6, 0] };
        let p = png(&sc);
        assert_eq!(&p[..33], b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x01\x08\x02\0\0\0\x7b\x40\xe8\xdd");
        let n = u32::from_be_bytes(p[33..37].try_into().unwrap()) as usize;
        assert_eq!(miniz_oxide::inflate::decompress_to_vec_zlib(&p[41..41 + n]).unwrap(), [0, 3, 2, 1, 6, 5, 4]);
        assert!(p.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82"));
    }
    #[test]
    fn an_app_is_tried() -> std::io::Result<()> {
        let p = Place::new("try");
        p.app("x", r#"{"run": "sh ./run"}"#);
        let dir = format!("{}/x", p.0);
        fs::write(format!("{dir}/run"), "echo frame; while read -r l; do echo \"$l\" >> told; case $l in up*) echo keyboard on; echo frame;; enter) echo bad >&2; exit 4;; esac; done")?;
        let go = |steps: &[&str]| run(&dir, &["statusd", "--try", &dir].iter().chain(steps).map(|s| s.to_string()).collect::<Vec<_>>());
        let shot = format!("{dir}/a.png");
        assert!(go(&["--type", "a"]).unwrap_err().contains("keyboard"));
        assert!(go(&["--tap", "1"]).unwrap_err().contains("2 numbers") && go(&["--shot"]).is_err() && go(&["--go", "1"]).is_err());
        fs::remove_file(format!("{dir}/told"))?;
        go(&["--tap", "300,192", "--type", "ab", "--shot", &shot]).unwrap();
        let told = fs::read_to_string(format!("{dir}/told"))?;
        assert!(told.contains("down 300 100\nup 300 100\n") && told.contains("type a\ntype b\n"), "{told}");
        assert!(fs::metadata(&shot)?.len() > 1000);
        let e = go(&["--tap", "300,192", "--type", "\\n"]).unwrap_err();
        assert!(e.contains('4') && e.contains("bad"), "{e}");
        p.app("x", r#"{"run": "echo one two", "kind": "terminal"}"#);
        go(&["--shot", &shot]).unwrap();
        p.app("x", "{}");
        assert!(go(&[]).unwrap_err().contains("run"));
        Ok(())
    }
}
