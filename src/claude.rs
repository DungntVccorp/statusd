//! Claude Code as a child process: `claude -p` with JSON lines both ways, permission requests included.
//! Everything it says becomes an Event; unknown lines are ignored. Also the list of past sessions.
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{mpsc, Arc};
use std::time::SystemTime;
use std::{fs, thread};

pub const HOME: &str = "/home/tablet"; // Claude Code is installed for this user, not for root
pub const DIR: &str = "/opt/work";
pub const PATH: &str = "/home/tablet/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
const SESSIONS: &str = "/home/tablet/.claude/projects/-opt-work"; // the transcripts of DIR
const LIVE: &str = "/home/tablet/.claude/sessions"; // a file for each running Claude Code
const ERRORS: &str = "/run/statusd-claude.err";
const TAIL: u64 = 24 * 1024 * 1024; // how much of a transcript is read for its last messages; pictures make it long

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Running,
    Ok,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    User(String),
    Text(String),
    Tool { id: String, what: String, state: State },
    Note(String, bool), // true: an error
}

#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub text: String,
    pub options: Vec<(String, String)>, // label and description
    pub many: bool,
}

/// Claude waits for an answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub id: String,
    pub title: String,
    pub detail: String, // all of what would be done
    pub input: Value,
    /// What the button for the rest of the session says, and the permissions it gives.
    pub session: Option<(&'static str, Value)>,
    pub questions: Vec<Question>, // for AskUserQuestion, else empty
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Ready,
    Session(String),
    Delta(String),
    Item(Item),
    ToolDone(String, bool),
    Ask(Box<Ask>),
    Cancel(String),
    /// The turn ended; the text of an error, if any.
    Turn(Option<String>),
    Limit(String),
    Exit(String),
    History(Vec<Item>),
    Sessions(Vec<Session>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub when: SystemTime,
    pub live: bool, // open in another Claude Code
}

/// Gets events with the number of the run they belong to; false: nobody listens any more.
pub type Tell = Arc<dyn Fn(u32, Event) -> bool + Send + Sync>;

pub struct Claude {
    to: mpsc::Sender<Value>,
    pid: Arc<AtomicI32>, // 0 when it is not running
}

extern "C" {
    fn prctl(option: i32, arg: u64, ...) -> i32;
    fn kill(pid: i32, sig: i32) -> i32;
}

impl Claude {
    /// resume: the session to go on with; true: as a copy, because it is open elsewhere.
    pub fn start(run: u32, resume: Option<(&str, bool)>, tell: Tell) -> Claude {
        let mut c = Command::new(std::env::var("STATUSD_CLAUDE").unwrap_or("claude".into()));
        c.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose",
            "--include-partial-messages", "--permission-prompt-tool", "stdio", "--permission-mode", "auto"]);
        if let Some((id, copy)) = resume {
            c.args(["--resume", id]);
            if copy {
                c.arg("--fork-session");
            }
        }
        c.env("HOME", HOME).env("PATH", PATH).current_dir(DIR).stdin(Stdio::piped()).stdout(Stdio::piped());
        c.stderr(fs::File::create(ERRORS).map_or(Stdio::null(), Stdio::from));
        // It must not go on alone, able to act as root, when statusd ends (PR_SET_PDEATHSIG, SIGTERM)
        unsafe { c.pre_exec(|| { prctl(1, 15); Ok(()) }) };
        crate::apps::child(&mut c, b"0", false);
        let (to, rx) = mpsc::channel::<Value>();
        let pid = Arc::new(AtomicI32::new(0));
        let p = pid.clone();
        let _ = to.send(json!({"type": "control_request", "request_id": "init", "request": {"subtype": "initialize"}}));
        // This thread lives as long as the child: the signal above also comes when the thread that started it ends
        thread::spawn(move || {
            let mut child = match c.spawn() {
                Ok(c) => c,
                Err(e) => {
                    tell(run, Event::Exit(e.to_string()));
                    return;
                }
            };
            p.store(child.id() as i32, Ordering::SeqCst);
            let (Some(mut stdin), Some(out)) = (child.stdin.take(), child.stdout.take()) else { return };
            thread::spawn(move || {
                for v in rx {
                    if writeln!(stdin, "{v}").is_err() {
                        break;
                    }
                }
            });
            for line in BufReader::new(out).split(b'\n').map_while(Result::ok) {
                for e in parse(&String::from_utf8_lossy(&line)) {
                    tell(run, e);
                }
            }
            p.store(0, Ordering::SeqCst);
            let status = child.wait().map(|s| s.to_string()).unwrap_or_default();
            let err = fs::read_to_string(ERRORS).unwrap_or_default();
            let err = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or(&status);
            tell(run, Event::Exit(short(err, 200)));
        });
        Claude { to, pid }
    }

    pub fn say(&self, text: &str) {
        let _ = self.to.send(json!({"type": "user", "message": {"role": "user", "content": text}}));
    }

    pub fn stop(&self) {
        let _ = self.to.send(json!({"type": "control_request", "request_id": "stop", "request": {"subtype": "interrupt"}}));
    }

    fn answer(&self, id: &str, response: Value) {
        let _ = self.to.send(json!({"type": "control_response",
            "response": {"subtype": "success", "request_id": id, "response": response}}));
    }

    pub fn allow(&self, a: &Ask, session: bool) {
        let mut r = json!({"behavior": "allow", "updatedInput": a.input});
        if let (true, Some((_, p))) = (session, &a.session) {
            r["updatedPermissions"] = p.clone();
        }
        self.answer(&a.id, r);
    }

    pub fn deny(&self, a: &Ask) {
        self.answer(&a.id, json!({"behavior": "deny", "message": "The user said no."}));
    }

    /// The answers to a.questions, in order.
    pub fn choose(&self, a: &Ask, answers: &[String]) {
        let mut input = a.input.clone();
        input["answers"] = a.questions.iter().zip(answers).map(|(q, a)| (q.text.clone(), json!(a))).collect::<Map<_, _>>().into();
        self.answer(&a.id, json!({"behavior": "allow", "updatedInput": input}));
    }
}

impl Drop for Claude {
    fn drop(&mut self) {
        let pid = self.pid.load(Ordering::SeqCst);
        if pid > 0 {
            unsafe { kill(pid, 15) };
        }
    }
}

pub fn short(s: &str, max: usize) -> String {
    let l = s.trim().lines().next().unwrap_or("");
    if l.chars().count() <= max { l.into() } else { l.chars().take(max - 1).chain(['…']).collect() }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

fn file(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// One line about a tool use.
fn what(tool: &str, i: &Value) -> String {
    let about = match tool {
        "Bash" if !s(i, "description").is_empty() => s(i, "description"),
        "Read" | "Write" | "Edit" | "NotebookEdit" => file(s(i, "file_path")),
        _ => ["command", "description", "pattern", "query", "url", "skill", "prompt"].iter().map(|k| s(i, k)).find(|v| !v.is_empty()).unwrap_or(""),
    };
    let tool = tool.rsplit("__").next().unwrap_or(tool);
    if about.is_empty() { tool.into() } else { format!("{tool} · {}", short(about, 120)) }
}

/// Everything a tool would do, for the permission card.
fn detail(tool: &str, i: &Value) -> String {
    match tool {
        "Bash" => format!("{}\n\n{}", s(i, "command"), s(i, "description")).trim().into(),
        "Write" => format!("{}\n\n{}", s(i, "file_path"), s(i, "content")),
        "Edit" => format!("{}\n\nBỏ:\n{}\n\nThay bằng:\n{}", s(i, "file_path"), s(i, "old_string"), s(i, "new_string")),
        "ExitPlanMode" if !s(i, "plan").is_empty() => s(i, "plan").into(),
        _ => serde_json::to_string_pretty(i).unwrap_or_default(),
    }
}

fn ask(id: &str, r: &Value) -> Ask {
    let (tool, input) = (s(r, "tool_name"), r["input"].clone());
    let title = match tool {
        "Bash" => "Claude muốn chạy lệnh".into(),
        "Write" => format!("Claude muốn ghi file {}", file(s(&input, "file_path"))),
        "Edit" => format!("Claude muốn sửa file {}", file(s(&input, "file_path"))),
        "ExitPlanMode" => "Claude xin duyệt kế hoạch".into(),
        "AskUserQuestion" => "Claude hỏi bạn".into(),
        t => format!("Claude muốn dùng {}", t.rsplit("__").next().unwrap_or(t)),
    };
    // Claude Code suggests rules to keep for good; from the phone they last for the session only
    let of = |t: &str| r["permission_suggestions"].as_array().into_iter().flatten().find(|p| p["type"] == t).cloned();
    // With a blocked path a rule does not help, only a wider mode, which is not offered
    let session = of("addRules").filter(|p| p["behavior"] == "allow" && !r["blocked_path"].is_string()).map(|mut p| {
        p["destination"] = json!("session");
        (if tool == "Bash" { "Cho phép lệnh này cả phiên" } else { "Cho phép cả phiên này" }, json!([p]))
    });
    let questions = if tool != "AskUserQuestion" { Vec::new() } else {
        input["questions"].as_array().into_iter().flatten().map(|q| Question {
            text: s(q, "question").into(),
            options: q["options"].as_array().into_iter().flatten().map(|o| (s(o, "label").into(), s(o, "description").into())).collect(),
            many: q["multiSelect"] == true,
        }).collect()
    };
    Ask { id: id.into(), title, detail: detail(tool, &input), input, session, questions }
}

/// The text and tool uses of an assistant message, or the results in a user message.
fn content(m: &Value) -> Vec<Event> {
    m["content"].as_array().into_iter().flatten().filter_map(|b| match s(b, "type") {
        "text" if m["role"] == "assistant" && !s(b, "text").trim().is_empty() => Some(Event::Item(Item::Text(s(b, "text").trim().into()))),
        "tool_use" => Some(Event::Item(Item::Tool { id: s(b, "id").into(), what: what(s(b, "name"), &b["input"]), state: State::Running })),
        "tool_result" => Some(Event::ToolDone(s(b, "tool_use_id").into(), b["is_error"] != true)),
        _ => None,
    }).collect()
}

/// One line from Claude Code.
fn parse(line: &str) -> Vec<Event> {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return Vec::new() };
    if v["parent_tool_use_id"].is_string() && matches!(s(&v, "type"), "assistant" | "user" | "stream_event") {
        return Vec::new(); // a subagent's own work, but not its requests
    }
    match s(&v, "type") {
        "control_response" if v["response"]["request_id"] == "init" => vec![Event::Ready],
        "system" if v["subtype"] == "init" => vec![Event::Session(s(&v, "session_id").into())],
        "stream_event" if v["event"]["delta"]["type"] == "text_delta" => vec![Event::Delta(s(&v["event"]["delta"], "text").into())],
        "assistant" | "user" => content(&v["message"]),
        "control_request" if v["request"]["subtype"] == "can_use_tool" => vec![Event::Ask(Box::new(ask(s(&v, "request_id"), &v["request"])))],
        "control_cancel_request" => vec![Event::Cancel(s(&v, "request_id").into())],
        "rate_limit_event" => limit(&v["rate_limit_info"]).into_iter().collect(),
        "result" => {
            let e = v["errors"].as_array().and_then(|e| e.first()).and_then(Value::as_str).unwrap_or(s(&v, "result"));
            vec![Event::Turn((v["is_error"] == true).then(|| if e.is_empty() { "Có lỗi".into() } else { short(e, 300) }))]
        }
        _ => Vec::new(),
    }
}

fn limit(i: &Value) -> Option<Event> {
    let which = if s(i, "rateLimitType").starts_with("seven_day") { "tuần" } else { "5 giờ" };
    match s(i, "status") {
        "" | "allowed" => None,
        "rejected" => Some(Event::Limit(format!("Đã hết hạn mức {which}"))),
        _ => Some(Event::Limit(format!("Đã dùng {:.0}% hạn mức {which}", i["utilization"].as_f64()? * 100.0))),
    }
}

/// The messages in part of a transcript. The first line may be cut off.
fn history(text: &str) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for v in text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        if v["isSidechain"] == true || v["isMeta"] == true || !matches!(s(&v, "type"), "user" | "assistant") {
            continue;
        }
        if let Some(t) = prompt(&v) {
            out.push(Item::User(t));
            continue;
        }
        for e in content(&v["message"]) {
            match e {
                Event::Item(i) => out.push(i),
                Event::ToolDone(id, ok) => done(&mut out, &id, ok),
                _ => {}
            }
        }
    }
    for i in &mut out {
        if let Item::Tool { state, .. } = i {
            if *state == State::Running {
                *state = State::Failed; // it was cut short
            }
        }
    }
    out
}

pub fn done(items: &mut [Item], id: &str, ok: bool) {
    if let Some(Item::Tool { state, .. }) = items.iter_mut().rev().find(|i| matches!(i, Item::Tool { id: d, .. } if d == id)) {
        *state = if ok { State::Ok } else { State::Failed };
    }
}

/// What the user typed, if this transcript line is that.
fn prompt(v: &Value) -> Option<String> {
    if v["type"] != "user" || !v["promptSource"].is_string() || v["isMeta"] == true {
        return None;
    }
    let c = &v["message"]["content"];
    let t = c.as_str().map(String::from).unwrap_or_else(|| {
        c.as_array().into_iter().flatten().map(|b| s(b, "text")).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n")
    });
    (!t.trim().is_empty()).then(|| t.trim().into())
}

fn path(id: &str) -> String {
    format!("{SESSIONS}/{id}.jsonl")
}

/// The last messages of a session.
pub fn load(id: &str) -> Vec<Item> {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut f = fs::File::open(path(id))?;
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(TAIL)))?;
        let mut b = Vec::new();
        f.read_to_end(&mut b)?;
        Ok(b)
    };
    let mut h = history(&String::from_utf8_lossy(&read().unwrap_or_default()));
    h.split_off(h.len().saturating_sub(120))
}

fn title(b: &[u8]) -> Option<String> {
    let t = String::from_utf8_lossy(b);
    let field = |l: &str, k: &str| serde_json::from_str::<Value>(l).ok().and_then(|v| v[k].as_str().map(String::from));
    t.lines().rev().find(|l| l.contains("\"type\":\"ai-title\"")).and_then(|l| field(l, "aiTitle"))
        .or_else(|| t.lines().filter(|l| l.contains("\"promptSource\"")).find_map(|l| prompt(&serde_json::from_str(l).ok()?)))
        .map(|t| short(&t, 120)).filter(|t| !t.is_empty())
}

/// The sessions other Claude Codes have open now.
fn live() -> Vec<String> {
    fs::read_dir(LIVE).into_iter().flatten().flatten().filter_map(|e| {
        let v: Value = serde_json::from_str(&fs::read_to_string(e.path()).ok()?).ok()?;
        let stat = fs::read_to_string(format!("/proc/{}/stat", v["pid"].as_i64()?)).ok()?;
        let parent = stat.rsplit(')').next()?.split_whitespace().nth(1)?;
        (parent != std::process::id().to_string()).then_some(())?; // not the one of this page
        Some(s(&v, "sessionId").to_string())
    }).collect()
}

pub fn is_live(id: &str) -> bool {
    live().iter().any(|l| l == id)
}

/// The latest sessions, newest first.
pub fn sessions() -> Vec<Session> {
    let live = live();
    let mut all: Vec<_> = fs::read_dir(SESSIONS).into_iter().flatten().flatten().filter_map(|e| {
        let id = e.file_name().to_str()?.strip_suffix(".jsonl")?.to_string();
        Some((e.metadata().ok()?.modified().ok()?, id))
    }).collect();
    all.sort_by(|a, b| b.cmp(a));
    all.truncate(20);
    all.into_iter().filter_map(|(when, id)| {
        let title = title(&fs::read(path(&id)).ok()?)?; // no title: nothing was ever asked
        Some(Session { live: live.contains(&id), id, title, when })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn one(v: Value) -> Event {
        let mut e = parse(&v.to_string());
        assert_eq!(e.len(), 1, "{v}");
        e.remove(0)
    }
    #[test]
    fn lines() {
        assert_eq!(one(json!({"type": "control_response", "response": {"subtype": "success", "request_id": "init"}})), Event::Ready);
        assert_eq!(one(json!({"type": "system", "subtype": "init", "session_id": "abc"})), Event::Session("abc".into()));
        assert_eq!(one(json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": "xin "}}, "parent_tool_use_id": null})), Event::Delta("xin ".into()));
        assert_eq!(one(json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": "chào"}]}})), Event::Item(Item::Text("chào".into())));
        assert_eq!(one(json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "ls", "description": "List files"}}]}})),
            Event::Item(Item::Tool { id: "t1".into(), what: "Bash · List files".into(), state: State::Running }));
        assert_eq!(one(json!({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "is_error": true, "content": "x"}]}})), Event::ToolDone("t1".into(), false));
        assert_eq!(one(json!({"type": "result", "subtype": "success", "is_error": false, "result": "ok"})), Event::Turn(None));
        assert_eq!(one(json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "errors": ["bad"]})), Event::Turn(Some("bad".into())));
        assert_eq!(one(json!({"type": "control_cancel_request", "request_id": "r"})), Event::Cancel("r".into()));
        assert_eq!(one(json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed_warning", "rateLimitType": "seven_day", "utilization": 0.85}})), Event::Limit("Đã dùng 85% hạn mức tuần".into()));
        for l in ["", "junk", "[]", "3", r#"{"type":"new thing"}"#, r#"{"type":"assistant"}"#, r#"{"type":"assistant","parent_tool_use_id":"t","message":{"role":"assistant","content":[{"type":"text","text":"x"}]}}"#,
            r#"{"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"x"}]}}"#, r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]}}"#] {
            assert_eq!(parse(l), [], "{l}");
        }
    }
    fn request(extra: Value) -> Ask {
        let mut r = json!({"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "sync; reboot", "description": "Restart"},
            "permission_suggestions": [{"type": "addRules", "behavior": "allow", "destination": "localSettings", "rules": [{"toolName": "Bash", "ruleContent": "sync"}]},
                {"type": "setMode", "mode": "acceptEdits", "destination": "session"}]});
        r.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let Event::Ask(a) = one(json!({"type": "control_request", "request_id": "r1", "request": r})) else { panic!() };
        *a
    }
    #[test]
    fn permissions_never_outlast_the_session() {
        let a = request(json!({}));
        assert_eq!((a.id.as_str(), a.detail.as_str()), ("r1", "sync; reboot\n\nRestart"));
        let (label, p) = a.session.unwrap();
        assert_eq!((label, &p[0]["type"], &p[0]["destination"], p.as_array().unwrap().len()), ("Cho phép lệnh này cả phiên", &json!("addRules"), &json!("session"), 1));
        assert!(request(json!({"blocked_path": "/x"})).session.is_none()); // never a wider mode
        assert!(request(json!({"permission_suggestions": null})).session.is_none());
    }
    #[test]
    fn questions() {
        let a = request(json!({"tool_name": "AskUserQuestion", "permission_suggestions": null, "input": {"questions": [{"question": "Trà?", "header": "x", "multiSelect": false, "options": [{"label": "Có", "description": "Nóng"}]}]}}));
        assert_eq!(a.questions, [Question { text: "Trà?".into(), options: vec![("Có".into(), "Nóng".into())], many: false }]);
    }
    #[test]
    fn transcript() {
        let t = [r#"cut off"}"#.to_string(),
            json!({"type": "user", "promptSource": "typed", "message": {"role": "user", "content": "chào"}}).to_string(),
            json!({"type": "user", "isMeta": true, "message": {"role": "user", "content": "hidden"}}).to_string(),
            json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "tool_use", "id": "a", "name": "Read", "input": {"file_path": "/x/y.rs"}}]}}).to_string(),
            json!({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "a", "content": "z"}]}}).to_string(),
            json!({"type": "assistant", "isSidechain": true, "message": {"role": "assistant", "content": [{"type": "text", "text": "sub"}]}}).to_string(),
            json!({"type": "ai-title", "aiTitle": "Tên"}).to_string()].join("\n");
        assert_eq!(history(&t), [Item::User("chào".into()), Item::Tool { id: "a".into(), what: "Read · y.rs".into(), state: State::Ok }]);
        assert_eq!(title(t.as_bytes()).as_deref(), Some("Tên"));
        assert_eq!(title(t.lines().take(3).collect::<Vec<_>>().join("\n").as_bytes()).as_deref(), Some("chào"));
        assert_eq!(title(b""), None);
    }
}
