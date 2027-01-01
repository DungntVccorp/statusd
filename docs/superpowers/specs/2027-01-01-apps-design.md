# Apps made on the phone, apart from the launcher

Asked for on 2027-01-01. Design and plan in one.

## Intent

The user tells the Claude Code on the phone what app they need; it writes and builds the app there, and the launcher shows
and opens it. No computer, no new build of statusd, no restart (a restart ends the Claude session inside statusd).

**Above everything else: little RAM.** The launcher used 33 MB before this, 31 MB of it its own (measured on the iPhone 6).

## Measured on the iPhone 6 (2 cores, 952 MB, no swap)

| | |
|---|---|
| Rust 1.96 and cargo from Alpine | about 700 MB of 12.5 GB free |
| `cargo build --release`, hello | 1 s |
| the same with ab_glyph and serde_json, all crates new | 40 s, never less than 452 MB free, 463 KB program |
| statusd: table of Vietnamese word suggestions, read whole | 12 MB |
| statusd: word lists, two copies of the picture, fonts, the rest | 19 MB |

## Approaches

| Approach | Trade-off |
|---|---|
| Plugins (`.so`) inside statusd | least memory, but a fault in an app ends the launcher and Claude, and Rust has no stable ABI |
| A Wayland compositor, apps with a toolkit | every toolkit works; tens of MB for the compositor and each app, and a GPU driver |
| Only terminal programs | nearly free; no buttons, no pictures |
| **A process for each app, a small protocol, one app at a time** (picked) | apps in any language; a fault ends only the app; its memory is free again when it closes |

## Design

### Little RAM

1. The word table is mapped, not read: only what is looked up is in memory, and the kernel can drop it.
2. The word lists are loaded when a page with a keyboard opens for the first time, and dropped when the screen goes off.
3. One copy of the picture: what goes to the panel is written in strips, not through a second full picture.
4. The fonts are mapped. A drawn character keeps a byte for each pixel, not four.
5. **One app at a time.** Leaving it or the screen going off ends it. Claude and the terminal go on as before.

Goal: under 10 MB of its own on the home screen. Reached: 6.1 MB in all, 3.9 MB its own; while the screen is off 2 to 6 MB. Most of
what was unexplained at first were the grids of the two terminal pages, 2.8 MB each though never opened.

6. **What an app says cannot pile up.** The main loop takes messages from a queue of 64, and who says more waits. Without that an app
   that wrote `keyboard on` and `keyboard off` without end brought statusd to 867 MB, and the kernel ended it.

### An app is a directory

`/opt/work/apps/NAME/app.json`. It is under `/opt/work` because that is where Claude Code works: it may write there without
asking, and the directory belongs to its user already.

| Field | |
|---|---|
| `name` | under the icon |
| `run` | the command, started in the directory |
| `kind` | `screen` (draws itself, the default) or `terminal` |
| `sign`, `color` | one to three characters on the icon, and its colour `#RRGGBB` |
| `pin` | asks for the PIN; `terminal` does unless this is false, as most terminal programs can start a shell |
| `root` | it may use `doas`; then it always asks for the PIN |

The launcher looks at the directory while the home screen is open, every 5 s and when it is opened, and reads only what
changed. An app with a mistake in `app.json` stays visible with a `!`; opening it says what is wrong.

### Running it

As the owner of `/opt/work`, never as root, with `no_new_privs` unless `root` is true, so `doas` does not work from it.
When memory runs out the kernel takes apps first and statusd last (`oom_score_adj`: apps 500, Claude and the shell 0, statusd -800).

`no_new_privs` keeps an app from doing harm by mistake. It is no wall: the app can change every file of its user, also
`start_claude.command`, which statusd starts as root.

`terminal`: on the page Claude Code has. `screen`: the file descriptor in `$APP_FD` is the picture, 720 wide, 4 bytes a pixel
(B G R X), sealed so that the app cannot make it shorter under statusd.
Lines of text go both ways:

| To the app (stdin) | |
|---|---|
| `down X Y`, `move X Y`, `up X Y` | a finger |
| `type TEXT`, `erase N`, `enter` | the keyboard |
| `size W H` | the picture's size: at the start, and when the keyboard opens or closes |
| `shown` | the last frame was taken; the picture may be drawn again |

| From the app (stdout) | |
|---|---|
| `frame` | the picture is ready |
| `keyboard on`, `keyboard off` | the launcher's keyboard, with Telex |

stderr goes to `app.log` in the directory. The launcher keeps the header with `‹` and the name, so there is always a way back.

### For the one who writes apps

`sdk/`, installed to `/opt/work/apps/.sdk`: `HUONG-DAN.md` (the guide), a Rust crate that speaks the protocol and draws text
and shapes, a template, and a skill for Claude Code that leads to the guide. `statusd --try DIR --tap X,Y --shot FILE.png`
runs an app without the screen and writes what would be on it, so Claude can look at its own work.

## Plan

1. RAM: 1 to 4 above; measure on the phone.
2. `apps.rs`: `app.json`, looking for changes, the process, the picture, the protocol. Tests with shell scripts as apps.
3. The home screen with these apps, the page of a `screen` app, `terminal` apps on the terminal page; the PIN.
4. `--try`.
5. `sdk/`, `install.sh`, README.
6. On the phone: Claude Code there, given one sentence, makes an app, and it opens from the launcher without a restart.

State on 2027-01-01: 1 to 5 are done. Of 6, an app was made and built on the phone as its user by following the guide, and it opened
without a restart; Claude Code there offers the skill (`/tao-app`). It was not yet given the sentence: that takes from the user's quota.
