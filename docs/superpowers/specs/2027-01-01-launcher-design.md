# Launcher: a home screen instead of the status page

Approved in the conversation on 2027-01-01. Design and plan in one, as the change is small.

## Intent

statusd starts on a page of figures. It should start like a phone does: a grid of apps, as on iOS, from which
Settings and Claude open. It stays light: one Rust program, no new dependencies, no work while nothing changes.

Not now: several pages to swipe, moving icons, a wallpaper, apps from elsewhere.

## Approaches

| Approach | Trade-off |
|---|---|
| **One program, a new module `home.rs`** (picked) | smallest; the keyboard, the PIN and the terminal stay as they are; an app is an entry in a list and its page |
| A process for each app | needs a compositor and a protocol between them; too much for two apps |
| A GUI toolkit (Slint, egui) | a larger program; the keyboard and the terminal would have to be written again |

## Design

- **Home** (`Page::Home`, `src/home.rs`): a row on top with the time, Wi-Fi and the battery, each left out when the phone
  does not have it. Below, `APPS` in a grid of four columns: an icon drawn by code, a name under it.
- **Settings** opens the settings as before, with a third row, *Thông tin máy*: the former status page (`Page::Info`), with
  a header and a way back. It still redraws every 5 s.
- **Claude** opens as before: the PIN first, then the terminal (the older chat with `STATUSD_CHAT=1`). Its icon has a dot
  in the colour of its state: yellow waits for an answer, green has news, blue works. That state was a line of text on
  the old button.
- **Back** leads from an app to Home. The screen going off leads to Home and locks the PIN again.
- **Light**: every 5 s Home reads the clock and a few files in /sys and compares; it draws only when something differs.
  It starts no programs (the status page runs `ip`, `iw` and `date`).
- **Without the font** there is no Home: statusd shows the information page only, as it did before.
- `statusd --once` draws the information page once, as before.

## Plan

1. `home.rs`: `App`, `APPS`, `cell(i)`, `app_at(x, y)`, `Bar` (read and compare), `draw`. Tests: each icon opens its own app, the
   gaps open none, 24 apps would fit without overlapping, the bar leaves out what is missing.
2. `ui.rs`: `Page::Home` and `Page::Info` replace `Page::Status`, `Target::App(App)` replaces `Gear` and `Claude`, the third row of the settings.
   Tests: Home → Settings → Info → back → back; a finger that leaves an icon opens nothing; the tests that opened pages
   from the status page go through Home.
3. `main.rs`: the information page moves below the header; the loop redraws Home only when it is stale.
4. README, `test.sh`, the aarch64 build, then the iPhone 6: a picture of each page from /dev/fb0, and taps through evdev.
