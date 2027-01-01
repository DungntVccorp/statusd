//! A text field typed in Vietnamese: Telex by the typing core of Ngó Sen (https://github.com/ngosen/ngosen).
use crate::map::Map;
use ngosen_bamboo::typing::{Guessing, Key, Lists, Settings, Store, Typing};
use std::fs;
use std::sync::Arc;

const DATA: &str = "/usr/local/share/statusd"; // from Ngó Sen's data directory
const LEARNED: &str = "/var/lib/statusd/words";

/// The word lists, loaded once.
pub struct Words {
    lists: Lists,
    store: Option<Store>,
}

impl Words {
    pub fn load() -> Words {
        let text = |n: &str| fs::read_to_string(format!("{DATA}/{n}")).unwrap_or_default();
        // The table is 12 MB, and a word needs little of it: it stays in its file
        let table = Map::open(&format!("{DATA}/diacritics.timsen")).map_err(|e| e.to_string());
        let names = fs::read(format!("{DATA}/diacritics.names")).unwrap_or_default();
        // Learning stays off: what is typed here can hold passwords and other secrets.
        let store = table.and_then(|t| Store::open_shared(Arc::new(t), &names, LEARNED))
            .map_err(|e| eprintln!("statusd: no word suggestions: {e}")).ok();
        Words { lists: Lists::new(&text("english-common.txt"), &text("keep-words.txt")), store }
    }
}

pub struct Ime {
    t: Typing,
    done: String, // the text before the word being typed
    pub vi: bool,
}

impl Ime {
    pub fn new(w: &Words) -> Ime {
        // A word that starts with / is a command or a path
        let mut t = Typing::new(&Settings { raw_after_slash: true, ..Settings::default() }, &w.lists);
        t.set_guessing(Guessing { next_words_always: true, ..Guessing::default() });
        t.set_store(w.store.as_ref());
        t.set_suggesting(true);
        t.set_phrase_words(3);
        t.set_at_word_start(true);
        Ime { t, done: String::new(), vi: true }
    }

    pub fn text(&self) -> String {
        format!("{}{}", self.done, self.t.preedit())
    }

    /// Take over what the last key finished and what it changed before the cursor.
    fn settle(&mut self) {
        self.done += &self.t.take_commit();
        if let Some((old, new)) = self.t.take_change() {
            if self.done.ends_with(&old) {
                self.done.truncate(self.done.len() - old.len());
                self.done += &new;
            } else {
                self.t.edit_dropped();
            }
        }
    }

    /// A path, a command or an address before the cursor: typed as it is.
    fn plain(&self) -> bool {
        let word = self.done.rsplit(char::is_whitespace).next().unwrap_or("");
        self.t.preedit().is_empty()
            && (["/", "./", "../", "~/", "@"].iter().any(|p| word.starts_with(p)) || word.contains("://"))
    }

    /// Nothing is being typed: the next key starts a word, or goes on after the text there is.
    fn restart(&mut self) {
        self.t.reset();
        self.t.set_at_word_start(self.done.is_empty() || self.done.ends_with(char::is_whitespace));
    }

    pub fn key(&mut self, c: char) {
        if !self.vi || self.plain() {
            self.done.push(c);
            self.restart();
            return;
        }
        let took = self.t.key(if c == '\n' { Key::Enter } else { Key::Char(c) });
        self.settle();
        if !took {
            self.done.push(c);
        }
        if c == '\n' {
            self.restart();
        }
    }

    pub fn backspace(&mut self) {
        if !self.vi || self.plain() {
            self.done.pop();
            self.restart();
            return;
        }
        // First undo what the last key did by itself: a picked suggestion, a corrected word
        let back = self.t.take_back_pick().or_else(|| self.t.undo_fix()).or_else(|| self.t.take_back_word());
        if let Some(shown) = back {
            if self.done.ends_with(&shown) {
                self.done.truncate(self.done.len() - shown.len());
            } else {
                self.t.reset();
            }
            return;
        }
        let mut before = self.text();
        let took = self.t.key(Key::Backspace);
        self.settle();
        if !took {
            self.done.pop();
            self.reopen();
        } else if self.text().chars().count() >= before.chars().count() {
            // Only a key without a letter of its own went (aa as typed): the finger wants a letter gone
            before.pop();
            self.done = before;
            self.reopen();
        }
    }

    /// The word before the cursor becomes the word being typed again, so it can still take marks.
    fn reopen(&mut self) {
        self.restart();
        let at = self.done.trim_end_matches(char::is_alphabetic).len();
        let word = self.done[at..].to_string();
        if !word.is_empty() && !self.plain() {
            self.t.rebuild(&word);
            if self.t.preedit() == word {
                self.done.truncate(at);
            } else {
                self.t.reset();
            }
        }
    }

    pub fn set_vi(&mut self, on: bool) {
        self.finish();
        self.vi = on;
        if on {
            self.reopen();
        }
    }

    /// The word being typed is done.
    pub fn finish(&mut self) {
        self.t.commit_word();
        self.settle();
        self.t.reset();
    }

    pub fn suggestions(&mut self) -> Vec<String> {
        if self.vi { self.t.suggestions() } else { Vec::new() }
    }

    pub fn pick(&mut self, i: usize) {
        if self.t.pick(i) {
            self.settle();
        }
    }

    pub fn clear(&mut self) {
        self.t.reset();
        let _ = self.t.take_commit();
        self.t.set_at_word_start(true);
        self.done.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::LazyLock;
    fn typed(keys: &str) -> Ime {
        static W: LazyLock<Words> = LazyLock::new(Words::load);
        let mut i = Ime::new(&W);
        for c in keys.chars() {
            if c == '<' { i.backspace() } else { i.key(c) }
            // The screen draws one glyph for each character, so there can be no combining marks
            assert!(!i.text().contains(|c| ('\u{300}'..='\u{36f}').contains(&c)));
        }
        i
    }
    #[test]
    fn vietnamese() {
        for (keys, text) in [
            ("tieengs Vieetj", "tiếng Việt"),
            ("kieerm tra laij giups tooi", "kiểm tra lại giúp tôi"),
            ("ddieenj thoaij nafy ddang chayj claude", "điện thoại này đang chạy claude"),
            ("nguwowif dungf khoong ddawng nhaapj dduowcj. ", "người dùng không đăng nhập được. "),
            ("DDaf Nawngx", "Đà Nẵng"),
            ("moowr file README.md", "mở file README.md"),
            ("chayj git push vaf npm install ", "chạy git push và npm install "),
            ("/model opus", "/model opus"),
            ("xem /opt/work/logs nhes", "xem /opt/work/logs nhé"),
            ("xem ~/was https://a.vn/oo nhes", "xem ~/was https://a.vn/oo nhé"),
            ("dongf 1\ndongf 2", "dòng 1\ndòng 2"),
        ] {
            assert_eq!(typed(keys).text(), text, "{keys}");
        }
    }
    #[test]
    fn deleting() {
        assert_eq!(typed("vieetj<").text(), "việ");
        assert_eq!(typed("vieetj <").text(), "việt");
        assert_eq!(typed("tieeng <s").text(), "tiếng"); // the word takes marks again
        assert_eq!(typed("ab<<<<").text(), "");
        assert_eq!(typed("a\n<b").text(), "ab");
        assert_eq!(typed("/sys/clsa<<as").text(), "/sys/clas");
        assert_eq!(typed("/usr/a<ee nhes").text(), "/usr/ee nhé");
        for keys in ["aaaaaaaaaa", "thiss", "ddd", "tieengss ooo", "tooi muoons", "kieerm tra ", "hello world", "dduowcj roofi. "] {
            let mut i = typed(keys);
            while !i.text().is_empty() {
                let before = i.text().chars().count();
                i.backspace();
                assert_eq!(i.text().chars().count(), before - 1, "{keys}: {}", i.text());
            }
        }
    }
    #[test]
    fn english() {
        let mut i = typed("");
        i.set_vi(false);
        "tieengs".chars().for_each(|c| i.key(c));
        assert_eq!((i.text().as_str(), i.suggestions().len()), ("tieengs", 0));
    }
    #[test]
    fn suggestions() {
        println!("next: {:?}", typed("tooi muoons ").suggestions());
        println!("kiểm: {:?}", typed("tooi muoons kieerm").suggestions());
        let mut i = typed("tooi muoons ki");
        let s = i.suggestions();
        println!("ki: {s:?}");
        i.pick(0);
        assert_eq!(i.text(), format!("tôi muốn {} ", s[0]));
        i.backspace();
        assert_eq!(i.text(), "tôi muốn ki");
        i.clear();
        assert_eq!(i.text(), "");
    }
}
