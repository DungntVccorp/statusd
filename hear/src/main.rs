//! hear: Vietnamese speech to text on the phone itself, with tinyasr (https://github.com/dkaraush/tinyasr).
//! It records from the first microphone ALSA has, or HEAR_MIC (arecord of alsa-utils), until its stdin closes, or LONGEST, and says on stdout, a line each:
//!   level N      0 to 9, how loud it is, ten times a second
//!   text WORDS   what was said up to a pause; it comes while the user goes on speaking
//!   end          the recording is over, the rest is being recognized
//!   over         all is said
//!   error WHY    nothing more comes
//! hear FILE takes a recording instead (S16_LE, 16 kHz, mono, no header).
//! A program of its own: a fault in it cannot take statusd and the Claude Code in it down, and its memory (some 75 MB)
//! is free again after each use.
use std::io::Read;
use std::process::{ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::{fs, thread};
use tinyasr::{Models, Transcription, Vad, VadState, DEFAULT_BEAM, SAMPLE_RATE};

const DIR: &str = "/usr/local/share/statusd/asr"; // HEAR_MODELS says otherwise
const LONGEST: usize = 120; // seconds
const THREADS: usize = 6; // at most: of 8 cores as fast as 8, and faster when something else runs
const SECOND: usize = SAMPLE_RATE as usize;
const STEP: usize = SECOND / 10;
const CHUNK: usize = 512; // what the speech detector takes at a time
/// Once a piece is this long, a pause this long ends it (samples). Recognizing costs a third of the time or more, and
/// for a long piece more for each second: 19 s without a cut took another 19 s.
const CUTS: [(usize, usize); 4] = [(0, SECOND * 12 / 10), (4 * SECOND, SECOND * 6 / 10), (8 * SECOND, SECOND * 4 / 10), (12 * SECOND, SECOND / 5)];
const SENTENCE: usize = SECOND * 6 / 10; // a pause this long most often ends a sentence
const BEFORE: usize = SECOND / 2; // of the silence before speech; the detector may be late

static STOPPED: AtomicBool = AtomicBool::new(false); // by the user

/// Cuts the sound into pieces at pauses.
#[derive(Default)]
struct Cutter {
    piece: Vec<f32>,
    heard: usize, // of the piece, by the detector
    quiet: usize, // at the end of that
    speech: bool, // now
    spoken: bool, // anything in this piece
}

impl Cutter {
    /// The pieces that end within `x`, and whether with a sentence. `p` says how likely a chunk is speech.
    fn push(&mut self, x: &[f32], mut p: impl FnMut(&[f32]) -> f32) -> Vec<(Vec<f32>, bool)> {
        self.piece.extend(x);
        let mut out = Vec::new();
        while let Some(c) = self.piece.get(self.heard..self.heard + CHUNK) {
            let p = p(c);
            self.speech = p > if self.speech { 0.35 } else { 0.5 };
            self.heard += CHUNK;
            self.spoken |= self.speech;
            self.quiet = if self.speech { 0 } else { self.quiet + CHUNK };
            if !self.spoken {
                let old = self.heard.saturating_sub(BEFORE);
                self.piece.drain(..old);
                self.heard -= old;
                self.quiet = self.quiet.min(self.heard);
            } else if CUTS.iter().any(|(long, pause)| self.heard >= *long && self.quiet >= *pause) {
                let rest = self.piece.split_off(self.heard - self.quiet / 2); // in the middle of the pause
                out.push((std::mem::replace(&mut self.piece, rest), self.quiet >= SENTENCE));
                (self.heard, self.spoken) = (self.quiet / 2, false);
                self.quiet = self.heard;
            }
        }
        out
    }

    fn rest(self) -> Option<Vec<f32>> {
        self.spoken.then_some(self.piece)
    }
}

/// S16_LE to samples.
fn samples(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect()
}

/// 0 (as quiet as the room) to 9 (loud): 5 dB a step, from -60 dBFS.
fn level(x: &[f32]) -> u32 {
    let power = x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32;
    ((10.0 * power.max(1e-10).log10() + 60.0) / 5.0).clamp(0.0, 9.0) as u32
}

fn listen(mut from: ChildStdout, to: mpsc::Sender<Vec<f32>>) {
    let mut b = vec![0; STEP * 2];
    for _ in 0..LONGEST * 10 {
        if from.read_exact(&mut b).is_err() {
            break;
        }
        let x = samples(&b);
        println!("level {}", level(&x));
        if to.send(x).is_err() {
            break;
        }
    }
    println!("end");
}

/// The words of a piece as a part of the whole. Each starts with a capital, as tinyasr knows nothing of the one before.
/// goes_on: that one stopped inside a sentence. ends: this one ends with a sentence.
fn fit(words: &str, goes_on: bool, ends: bool) -> String {
    let mut c = words.chars();
    let mut s = match (c.next(), c.clone().next()) {
        (Some(a), b) if goes_on && !b.is_some_and(char::is_uppercase) => a.to_lowercase().chain(c).collect(), // but AI
        _ => words.to_string(),
    };
    if ends && s.ends_with(char::is_alphanumeric) {
        s.push('.');
    }
    s
}

fn recognize(m: &Models, piece: &[f32]) -> Result<String, String> {
    let mut t = Transcription::new(m, "vi", DEFAULT_BEAM)?;
    t.push(piece);
    t.finish();
    let mut s = String::new();
    for w in t.flatten() {
        if !w.join {
            s.push(' ');
        }
        s.extend(w.text.chars().filter(|c| !c.is_control()));
    }
    Ok(s.trim().into())
}

/// The device of `/proc/asound/pcm` that records, as "plughw:CARD,DEVICE": the microphone may be a card of its own
/// (the iPhone 6: card 1, 48 kHz stereo) while "default" is the loudspeaker. plug turns its sound into 16 kHz mono.
fn capture(pcm: &str) -> Option<String> {
    let id = pcm.lines().find(|l| l.contains("capture"))?.split(':').next()?;
    let (card, device) = id.split_once('-')?;
    Some(format!("plughw:{},{}", card.trim().parse::<u32>().ok()?, device.trim().parse::<u32>().ok()?))
}

/// HEAR_MIC names it; else the first device that records; else ALSA's default.
fn microphone() -> String {
    std::env::var("HEAR_MIC").ok().or_else(|| capture(&fs::read_to_string("/proc/asound/pcm").ok()?)).unwrap_or("default".into())
}

fn run() -> Result<(), String> {
    let (to, heard) = mpsc::channel();
    if let Some(file) = std::env::args().nth(1) {
        let _ = to.send(samples(&fs::read(&file).map_err(|e| format!("{file}: {e}"))?));
        drop(to); // nothing more comes
    } else {
        let mut mic = Command::new("arecord").args(["-q", "-D", &microphone(), "-c1", "-r16000", "-fS16_LE", "-traw"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("arecord: {e}"))?;
        let from = mic.stdout.take().ok_or("arecord")?;
        thread::spawn(move || listen(from, to));
        thread::spawn(move || {
            let _ = std::io::stdin().read_to_end(&mut Vec::new());
            STOPPED.store(true, Ordering::SeqCst);
            let _ = mic.kill(); // which ends listen()
            let _ = mic.wait();
        });
    }
    let dir = std::env::var("HEAR_MODELS").unwrap_or(DIR.into());
    let detector = format!("{dir}/silero_vad.onnx");
    let vad = Vad::from_onnx(&fs::read(&detector).map_err(|e| format!("{detector}: {e}"))?)?;
    let mut m = Models::load_file(format!("{dir}/vi.tzf"), detector)?;
    m.set_threads(thread::available_parallelism().map_or(1, |n| n.get()).min(THREADS));
    let (mut cutter, mut state, mut any, mut goes_on) = (Cutter::default(), VadState::new(), false, false);
    let mut say = |piece: &[f32], ends| {
        let s = fit(&recognize(&m, piece)?, goes_on, ends);
        if !s.is_empty() {
            println!("text {s}");
            goes_on = s.ends_with(char::is_alphanumeric);
        }
        Ok(())
    };
    while let Ok(x) = heard.recv() {
        any = true;
        for (piece, ends) in cutter.push(&x, |c| vad.chunk(&mut state, c)) {
            say(&piece, ends)?;
        }
    }
    if !any && !STOPPED.load(Ordering::SeqCst) {
        return Err("no sound from the microphone".into());
    }
    cutter.rest().map_or(Ok(()), |piece| say(&piece, false))
}

fn main() {
    match run() {
        Ok(()) => println!("over"),
        Err(e) => {
            println!("error {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Speech (1) and silence (0) of so many tenths of a second; the lengths of the pieces, in tenths, and of the rest.
    fn cut(sound: &[(f32, usize)]) -> (Vec<usize>, Option<usize>) {
        let (mut c, mut out) = (Cutter::default(), Vec::new());
        for (v, n) in sound {
            for _ in 0..*n {
                out.extend(c.push(&vec![*v; STEP], |c| c[0]));
            }
        }
        let tenths = |p: Vec<f32>| (p.len() + STEP / 2) / STEP;
        (out.into_iter().map(|p| tenths(p.0)).collect(), c.rest().map(tenths))
    }

    #[test]
    fn silence_is_nothing() {
        assert_eq!(cut(&[(0.0, 300)]), (vec![], None));
        assert_eq!(cut(&[(0.0, 100), (1.0, 20), (0.0, 3)]), (vec![], Some(5 + 20 + 3))); // little of the silence before
    }

    #[test]
    fn the_longer_a_piece_the_shorter_the_pause() {
        assert_eq!(cut(&[(1.0, 20), (0.0, 10), (1.0, 10)]), (vec![], Some(40)));
        assert_eq!(cut(&[(1.0, 20), (0.0, 13), (1.0, 10)]), (vec![26], Some(5 + 10)));
        assert_eq!(cut(&[(1.0, 50), (0.0, 7), (1.0, 10)]), (vec![53], Some(14)));
        assert_eq!(cut(&[(1.0, 100), (0.0, 3), (1.0, 15), (0.0, 3), (1.0, 10)]), (vec![119], Some(12)));
        assert_eq!(cut(&[(1.0, 50), (0.0, 30)]), (vec![53], None)); // the rest is silence
    }

    #[test]
    fn nothing_said_is_lost() {
        let mut c = Cutter::default();
        let x: Vec<f32> = (0..SECOND * 60).map(|i| if i / 9000 % 4 == 3 { 0.0 } else { 1.0 + i as f32 }).collect();
        let mut out: Vec<f32> = x.chunks(777).flat_map(|b| c.push(b, |c| c[0])).flat_map(|p| p.0).collect();
        out.extend(c.piece);
        assert!(out == x);
    }

    #[test]
    fn pieces_fit_together() {
        assert_eq!(fit("Bạn sửa", false, false), "Bạn sửa");
        assert_eq!(fit("Bạn sửa", false, true), "Bạn sửa.");
        assert_eq!(fit("Đường này?", true, true), "đường này?");
        assert_eq!(fit("AI", true, false), "AI");
        assert_eq!((fit("", true, true), fit("À", true, false)), ("".into(), "à".into()));
    }

    #[test]
    fn the_card_that_records() {
        let pcm = "00-00: CS35L19 cs35l19-hifi-0 :  : playback 1\n01-00: CS42L67 cs42l67-hifi-0 :  : capture 1\n";
        assert_eq!(capture(pcm), Some("plughw:1,0".into()));
        assert_eq!(capture("00-03: a : b : playback 1 : capture 1\n"), Some("plughw:0,3".into()));
        assert_eq!(capture("00-00: a : b : playback 1\n"), None);
    }

    #[test]
    fn levels() {
        assert_eq!([0.0, 0.001, 0.02, 0.1, 1.0].map(|v| level(&[v; 9])), [0, 0, 5, 8, 9]);
    }
}
