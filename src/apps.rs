//! Apps that are not part of statusd: a directory each under DIR with an app.json, which the home screen shows as soon
//! as it is there. Each runs as a process of its own: on the terminal page (cli.rs) or with a picture (window.rs).
//! sdk/HUONG-DAN.md tells how to write one.
use crate::home::MORE;
use crate::Rgb;
use serde_json::Value;
use std::ffi::{c_char, c_void};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::{fs, io};

pub const DIR: &str = "/opt/work/apps"; // where Claude Code works, so it may write here
const LARGEST: u64 = 16 * 1024; // of an app.json

#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    pub id: usize, // of its directory's name, for as long as statusd runs
    pub dir: String,
    pub name: String,
    pub run: String,
    pub terminal: bool,
    pub sign: String,
    pub colour: Rgb,
    pub pin: bool,
    pub root: bool, // it may use doas
    pub wrong: Option<String>, // what is wrong in its app.json
}

impl Entry {
    /// dir is the directory of the app, text its app.json.
    pub fn read(dir: &str, text: &str) -> Entry {
        let id = dir.rsplit('/').next().unwrap_or(dir);
        let mut e = Entry { id: 0, dir: dir.into(), name: id.into(), run: String::new(), terminal: false, sign: String::new(),
            colour: (70, 76, 96), pin: false, root: false, wrong: None };
        e.wrong = e.fill(id, text).err();
        e
    }

    fn fill(&mut self, id: &str, text: &str) -> Result<(), String> {
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
            return Err("Tên thư mục chỉ được có chữ không dấu, số và - _ .".into());
        }
        let v: Value = serde_json::from_str(text).map_err(|e| format!("app.json không đúng JSON: {e}"))?;
        let v = v.as_object().ok_or("app.json phải là một đối tượng { }")?;
        let mut pin = None;
        for (k, v) in v {
            let text = || v.as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && !s.contains(char::is_control))
                .ok_or(format!("\"{k}\" phải là một dòng chữ"));
            let flag = || v.as_bool().ok_or(format!("\"{k}\" phải là true hoặc false"));
            match k.as_str() {
                "name" => self.name = text()?,
                "run" => self.run = text()?,
                "kind" => self.terminal = match text()?.as_str() {
                    "screen" => false,
                    "terminal" => true,
                    _ => return Err("\"kind\" phải là \"screen\" hoặc \"terminal\"".into()),
                },
                "sign" => self.sign = text()?,
                "color" => self.colour = colour(&text()?).ok_or("\"color\" phải có dạng \"#RRGGBB\"")?,
                "pin" => pin = Some(flag()?),
                "root" => self.root = flag()?,
                _ => return Err(format!("app.json có mục lạ: \"{k}\"")),
            }
        }
        if self.run.is_empty() {
            return Err("app.json thiếu \"run\"".into());
        }
        if self.sign.is_empty() {
            self.sign = self.name.chars().take(1).collect::<String>().to_uppercase();
        }
        if self.sign.chars().count() > 3 {
            return Err("\"sign\" có nhiều nhất 3 ký tự".into());
        }
        // Most programs for a terminal can start a shell
        self.pin = self.root || pin.unwrap_or(self.terminal);
        Ok(())
    }

    /// The program, in its directory, as the user the apps belong to.
    pub fn command(&self) -> Result<Command, String> {
        let log = if self.terminal { "" } else { " 2>app.log" }; // by the shell, so as that user
        // The directory has no quotes in its name; DIR has none either
        let mut c = as_user(&format!("cd '{}' && exec {}{log}", self.dir, self.run))?;
        child(&mut c, b"500", !self.root);
        Ok(c)
    }
}

fn colour(s: &str) -> Option<Rgb> {
    let n = s.strip_prefix('#').filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok())?;
    Some(((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

/// The apps there are, by the names of their directories.
pub struct Apps {
    dir: String,
    pub list: Vec<Entry>,
    seen: Vec<(String, u64, i64, i64)>, // each directory, and which app.json was read there
    names: Vec<String>, // every directory there ever was; Entry::id is the place here
}

impl Apps {
    pub fn new(dir: &str) -> Apps {
        Apps { dir: dir.into(), list: Vec::new(), seen: Vec::new(), names: Vec::new() }
    }

    /// Looks whether apps came, changed or went, and reads them only then. True: they did.
    pub fn look(&mut self) -> bool {
        let mut now: Vec<_> = fs::read_dir(&self.dir).into_iter().flatten().flatten().filter_map(|d| {
            let id = d.file_name().into_string().ok().filter(|n| !n.starts_with('.'))?;
            let m = fs::metadata(d.path().join("app.json")).ok().filter(|m| m.is_file())?;
            Some((id, m.ino(), m.mtime() * 1_000_000_000 + m.mtime_nsec(), m.len() as i64))
        }).collect();
        now.sort();
        if now == self.seen {
            return false;
        }
        if now.len() > MORE {
            eprintln!("statusd: {} apps, the home screen has room for {MORE}", now.len());
        }
        self.list = now.iter().take(MORE).map(|(name, ..)| {
            let id = self.names.iter().position(|n| n == name).unwrap_or_else(|| {
                self.names.push(name.clone());
                self.names.len() - 1
            });
            Entry { id, ..load(&format!("{}/{name}", self.dir)) }
        }).collect();
        self.seen = now;
        true
    }
}

/// The app in this directory.
pub fn load(dir: &str) -> Entry {
    let path = format!("{dir}/app.json");
    let text = fs::metadata(&path).and_then(|m| match m.len() {
        0..=LARGEST if m.is_file() => fs::read_to_string(&path),
        _ => Err(io::Error::other("quá lớn hoặc không phải là file")),
    });
    match text {
        Ok(t) => Entry::read(dir, &t),
        Err(e) => Entry { wrong: Some(format!("app.json: {e}")), ..Entry::read(dir, "{}") },
    }
}

/// The name of the user with this number, but not root.
fn user(passwd: &str, uid: u32) -> Option<String> {
    let of = |l: &str| Some((l.split(':').next()?.to_string(), l.split(':').nth(2)?.parse::<u32>().ok()?));
    passwd.lines().filter_map(of).find(|u| u.1 == uid && uid != 0).map(|u| u.0)
}

/// A line for the shell of the user /opt/work belongs to. statusd --try runs as that user already, and the tests have
/// no such user.
pub fn as_user(line: &str) -> Result<Command, String> {
    if cfg!(test) || unsafe { geteuid() } != 0 {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", line]);
        return Ok(c);
    }
    let dir = crate::claude::DIR;
    let uid = fs::metadata(dir).map_err(|e| format!("{dir}: {e}"))?.uid();
    let passwd = fs::read_to_string("/etc/passwd").unwrap_or_default();
    Ok(su(&user(&passwd, uid).ok_or(format!("{dir} phải thuộc một user thường"))?, line))
}

pub fn su(user: &str, line: &str) -> Command {
    let mut c = Command::new("su");
    c.args(["-c", line, user]).current_dir("/"); // BusyBox takes options after the name for its own
    c
}

extern "C" {
    fn geteuid() -> u32;
    fn prctl(option: i32, arg: u64, ...) -> i32;
    fn open(path: *const c_char, flags: i32, ...) -> i32;
    fn write(fd: i32, b: *const c_void, n: usize) -> isize;
}

/// What a program that statusd starts must not inherit. score: how soon the kernel ends it when memory runs out, from
/// -1000 to 1000; statusd itself goes last (main.rs). no_root: doas and the like do not work in it, which keeps an app
/// from doing harm by mistake. It is no wall: what belongs to its user is open to it.
pub fn child(c: &mut Command, score: &'static [u8], no_root: bool) {
    let set = move || unsafe {
        // After fork: nothing that allocates
        let fd = open(c"/proc/self/oom_score_adj".as_ptr(), 1 | 0o2000000); // O_WRONLY | O_CLOEXEC
        if fd >= 0 {
            write(fd, score.as_ptr().cast(), score.len());
            crate::close(fd);
        }
        if no_root && prctl(38, 1, 0u64, 0u64, 0u64) < 0 { // PR_SET_NO_NEW_PRIVS
            return Err(io::Error::last_os_error());
        }
        Ok(())
    };
    unsafe { c.pre_exec(set) };
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A directory for apps that goes away again.
    pub struct Place(pub String);
    impl Place {
        pub fn new(name: &str) -> Place {
            let d = format!("{}/statusd-apps-{name}-{}", std::env::temp_dir().display(), std::process::id());
            fs::create_dir_all(&d).unwrap();
            Place(d)
        }
        pub fn app(&self, id: &str, json: &str) {
            fs::create_dir_all(format!("{}/{id}", self.0)).unwrap();
            fs::write(format!("{}/{id}/app.json", self.0), json).unwrap();
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_app_json_says() {
        let e = Entry::read("/a/may-tinh", r##"{"name": " Máy tính ", "run": "./may-tinh -x", "sign": "+−", "color": "#3b82F6"}"##);
        assert_eq!((e.name.as_str(), e.run.as_str(), e.sign.as_str(), e.colour), ("Máy tính", "./may-tinh -x", "+−", (0x3b, 0x82, 0xf6)));
        assert!(e.wrong.is_none() && !e.terminal && !e.pin && !e.root);
        let e = Entry::read("/a/đồng hồ", r#"{"run": "x"}"#);
        assert!(e.wrong.unwrap().starts_with("Tên thư mục"));
        let e = Entry::read("/a/htop", r#"{"run": "htop", "kind": "terminal"}"#);
        assert!(e.terminal && e.pin && e.sign == "H" && e.name == "htop");
        let pin = |j: &str| { let e = Entry::read("/a/b", j); assert_eq!(e.wrong, None); e.pin };
        assert!(!pin(r#"{"run": "x", "kind": "terminal", "pin": false}"#) && pin(r#"{"run": "x", "pin": true}"#));
        assert!(pin(r#"{"run": "x", "root": true, "pin": false}"#)); // what may become root always asks
        for (json, why) in [("", "JSON"), ("[]", "đối tượng"), ("{}", "thiếu \"run\""), (r#"{"run": 1}"#, "\"run\" phải"), (r#"{"run": ""}"#, "\"run\" phải"),
            (r#"{"run": "a\nb"}"#, "\"run\" phải"), (r#"{"run": "x", "kind": "web"}"#, "\"kind\""), (r#"{"run": "x", "color": "red"}"#, "#RRGGBB"),
            (r##"{"run": "x", "colour": "#000000"}"##, "mục lạ: \"colour\""), (r#"{"run": "x", "pin": "no"}"#, "true hoặc false"), (r#"{"run": "x", "sign": "abcd"}"#, "3 ký tự")] {
            let e = Entry::read("/a/b", json);
            assert!(e.wrong.as_ref().is_some_and(|w| w.contains(why)) && e.name == "b", "{json}: {:?}", e.wrong);
        }
    }
    #[test]
    fn apps_come_and_go() {
        let p = Place::new("come");
        let mut a = Apps::new(&p.0);
        assert!(!a.look() && a.list.is_empty());
        p.app("b", r#"{"name": "Hai", "run": "x"}"#);
        p.app("a", r#"{"name": "Một", "run": "x"}"#);
        fs::create_dir_all(format!("{}/unfinished", p.0)).unwrap();
        p.app(".sdk", r#"{"run": "x"}"#);
        fs::write(format!("{}/HUONG-DAN.md", p.0), "").unwrap();
        fs::create_dir_all(format!("{}/odd/app.json", p.0)).unwrap(); // a directory of that name
        let names = |a: &Apps| a.list.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        assert!(a.look() && !a.look());
        assert_eq!(names(&a), ["Một", "Hai"]);
        let id = a.list[1].id;
        assert!(a.list[0].id != id);
        p.app("a", r#"{"name": "Mới", "run": "x"}"#);
        assert!(a.look());
        assert_eq!(names(&a), ["Mới", "Hai"]);
        p.app("a", &" ".repeat(20_000));
        assert!(a.look() && a.list[0].wrong.as_ref().unwrap().contains("quá lớn"));
        fs::remove_dir_all(format!("{}/a", p.0)).unwrap();
        assert!(a.look());
        assert_eq!(names(&a), ["Hai"]);
        assert_eq!(a.list[0].id, id); // a finger on it still means the same
        for i in 0..30 {
            p.app(&format!("c{i}"), r#"{"run": "x"}"#);
        }
        assert!(a.look() && !a.look() && a.list.len() == MORE);
        assert!(!Apps::new("/nonexistent").look());
    }
    #[test]
    fn who_runs_them() {
        let passwd = "root:x:0:0:root:/root:/bin/sh\nbad\ntablet:x:1000:1000::/home/tablet:/bin/bash\n";
        assert_eq!((user(passwd, 1000).as_deref(), user(passwd, 0), user(passwd, 7)), (Some("tablet"), None, None));
        let run = |no_root| {
            let mut c = Command::new("sh");
            c.args(["-c", "cat /proc/self/oom_score_adj; grep NoNewPrivs /proc/self/status"]);
            child(&mut c, b"500", no_root);
            String::from_utf8(c.output().unwrap().stdout).unwrap()
        };
        assert_eq!((run(true).as_str(), run(false).as_str()), ("500\nNoNewPrivs:\t1\n", "500\nNoNewPrivs:\t0\n"));
    }
}
