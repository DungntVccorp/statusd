//! Mẫu: một nút đếm và một ô ghi chú, cả hai được nhớ lại ở lần mở sau. Sửa thành app của bạn.
use app::{edit, inside, App, Event, Rect, BG, BLUE, GREY, PANEL, WHITE, WIDTH};
use std::fs;

const COUNT: Rect = (40.0, 220.0, 640.0, 120.0);
const NOTE: Rect = (40.0, 400.0, 640.0, 260.0);
const FILE: &str = "data.txt"; // trong thư mục của app: dòng đầu là số đếm, còn lại là ghi chú

fn main() {
    let saved = fs::read_to_string(FILE).unwrap_or_default();
    let (n, note) = saved.split_once('\n').unwrap_or(("0", ""));
    let (mut count, mut note) = (n.parse::<u32>().unwrap_or(0), note.to_string());
    let (mut held, mut typing) = (false, false);
    let mut a = App::new();
    loop {
        a.clear(BG);
        a.centered(WIDTH / 2.0, 160.0, 90.0, &count.to_string(), WHITE);
        a.button(COUNT, "Đếm thêm", held);
        a.round(NOTE, 20.0, PANEL);
        if note.is_empty() && !typing {
            a.text(70.0, 465.0, 34.0, "Chạm để ghi chú", GREY);
        }
        let lines = a.wrap(34.0, &note, 580.0);
        for (i, l) in lines.iter().rev().take(5).rev().enumerate() {
            a.text(70.0, 455.0 + i as f32 * 46.0, 34.0, l, WHITE);
        }
        if typing {
            a.rect((40.0, 668.0, 640.0, 4.0), BLUE);
        }
        a.show();

        // Chờ việc tiếp theo; None: trang đã đóng
        let Some(e) = a.next() else { break };
        match e {
            Event::Down(x, y) => held = inside(COUNT, x, y),
            Event::Up(x, y) => {
                if held && inside(COUNT, x, y) {
                    count += 1;
                    save(count, &note);
                }
                held = false;
                if inside(NOTE, x, y) != typing {
                    typing = !typing;
                    a.keyboard(typing);
                }
            }
            e => {
                if edit(&mut note, &e) {
                    save(count, &note);
                }
            }
        }
    }
}

/// Lưu ngay khi có thay đổi: app có thể bị tắt bất cứ lúc nào.
fn save(count: u32, note: &str) {
    let new = format!("{FILE}.new");
    if let Err(e) = fs::write(&new, format!("{count}\n{note}")).and_then(|_| fs::rename(&new, FILE)) {
        eprintln!("{FILE}: {e}"); // vào app.log
    }
}
