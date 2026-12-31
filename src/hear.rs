//! Speech to text: runs the program `hear` (its source is in hear/), which records and recognizes. A line of it is
//! an event.
use std::io::{BufRead, BufReader};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::{io, thread};

#[derive(Debug, PartialEq)]
pub enum Event {
    Level(u8), // 0 to 9: how loud it is
    End,       // the recording is over; words may still come
    Text(String),
    Over(Option<String>), // the last one; with what went wrong
}

/// Dropping it ends the recording and the recognizing at once.
pub struct Hear {
    child: Child,
    stdin: Option<ChildStdin>, // it records until this closes
}

fn event(line: &str) -> Option<Event> {
    let (what, rest) = line.split_once(' ').unwrap_or((line, ""));
    Some(match what {
        "level" => Event::Level(rest.parse().ok()?),
        "end" => Event::End,
        "text" => Event::Text(rest.into()),
        "over" => Event::Over(None),
        "error" => Event::Over(Some(rest.into())),
        _ => return None,
    })
}

impl Hear {
    /// `tell` returns false to stop.
    pub fn start(mut c: Command, tell: impl Fn(Event) -> bool + Send + 'static) -> io::Result<Hear> {
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
        let (stdin, out) = (child.stdin.take(), child.stdout.take());
        thread::spawn(move || {
            for e in out.into_iter().flat_map(|o| BufReader::new(o).lines().map_while(Result::ok)).filter_map(|l| event(&l)) {
                let over = matches!(e, Event::Over(_));
                if !tell(e) || over {
                    return;
                }
            }
            tell(Event::Over(Some("hear ended early".into())));
        });
        Ok(Hear { child, stdin })
    }

    /// No more recording; what was said is still recognized.
    pub fn stop(&mut self) {
        self.stdin = None;
    }
}

impl Drop for Hear {
    fn drop(&mut self) {
        let _ = self.child.kill(); // its recorder ends when it can no longer write
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    fn run(script: &str) -> (Hear, mpsc::Receiver<Event>) {
        let (tx, rx) = mpsc::channel();
        let mut c = Command::new("/bin/sh");
        c.args(["-c", script]);
        (Hear::start(c, move |e| tx.send(e).is_ok()).unwrap(), rx)
    }
    fn next(rx: &mpsc::Receiver<Event>) -> Event {
        rx.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    #[test]
    fn it_records_until_told_to_stop() {
        let (mut h, rx) = run("echo level 3; echo what; cat; echo end; echo text Xin chào.; echo over; echo text no");
        assert_eq!(next(&rx), Event::Level(3));
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        h.stop();
        assert_eq!((next(&rx), next(&rx), next(&rx)), (Event::End, Event::Text("Xin chào.".into()), Event::Over(None)));
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn it_never_ends_in_silence() {
        assert_eq!(next(&run("echo error no model").1), Event::Over(Some("no model".into())));
        assert!(matches!(next(&run("exit 1").1), Event::Over(Some(_))));
        let (h, rx) = run("exec sleep 100");
        drop(h);
        assert!(matches!(next(&rx), Event::Over(Some(_))));
    }
}
