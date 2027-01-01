# statusd

The screen of a phone that runs Linux as a small always-on server, drawn straight into `/dev/fb0`: a home screen with
apps in a grid. For now these are Settings (Wi-Fi, a keyboard that types Vietnamese, and a page about the phone: network,
CPU, RAM, disk, battery) and, behind a PIN, Claude Code and a terminal. Written in Rust, one static aarch64 program for every phone.

| Phone | `DEVICE` | System | State |
|---|---|---|---|
| iPhone 6 (A8, 750x1334) | `n61` | Orchard's Minimal Alpine, `examples/n61-home-server` | the program ran there before it moved to this repository; `install.sh` has not been run yet |
| VNPT Lotus S3 LTE (MT6753, 720x1280) | `lotuss3` | Nura (postmarketOS), `lotus-s3-nura` | an older status page ran there; this version and its service have not been tried yet |

## Build and install

On a computer with Rust and the `aarch64-unknown-linux-musl` target (`rustup target add aarch64-unknown-linux-musl`):

```sh
sh package.sh                  # out/statusd/: the program, speech to text, typing tables, services (--no-hear: without speech)
```

Or take `statusd-aarch64.tar.gz`, the same directory, from the [releases](https://github.com/DungntVccorp/statusd/releases),
or from a run of the [build](https://github.com/DungntVccorp/statusd/actions/workflows/build.yml) for the newest commit.

Copy `out/statusd/` to the phone, then there, as root:

```sh
sh install.sh n61              # or lotuss3
rc-service statusd restart
```

The screen turns off 60 s after it came on or was last touched (`--off-after N`, 0 never).
`statusd --once` draws the information page once; `--type` types stdin as Telex; `--connect SSID` joins a network, with the
password on stdin.

## The pages

- **The home screen** has the time, Wi-Fi and the battery on top, and the apps below. It looks every 5 s while the
  backlight is on, and draws only when something changed. The screen going off leads back to it.
- **Cài đặt** opens the settings. *Wi-Fi* lists the networks around, joins one with the password typed on the screen
  keyboard, and goes back to the network before when the new one does not work. *Gõ thử tiếng Việt* is a page to try
  the keyboard: Telex, with word suggestions. *Thông tin máy* is the information page: it redraws every 5 s and leaves
  out what a phone does not have.
- **Claude** has a dot while there is something to say: yellow when it waits for an answer, green when it is done, blue
  while it works. It opens the installed `claude` on a terminal with that keyboard, behind a PIN that is
  asked again whenever the screen went off. statusd is root, but `claude` runs as the user who installed it: statusd
  starts `/opt/work/start_claude.command`, which changes to the owner of `/opt/work` and reads
  `CLAUDE_CODE_OAUTH_TOKEN` from `/opt/work/.env` (`STATUSD_CLAUDE` names another program). Install Claude Code as that
  user, then copy `start_claude.command` to `/opt/work`, owned by that user, with the token in `.env` (mode 600).
  If that user has `doas` without a password, the PIN is what protects the phone from whoever holds it.
- **Terminal** opens a shell of that same user, with the same keyboard and the same PIN. Telex is off there until the key
  *EN* turns it on. The shell goes on running when the page is left.
- **The microphone key** there turns Vietnamese speech into text in the input of either, on the phone itself: `hear/` records
  with `arecord` and recognizes with [tinyasr](https://github.com/dkaraush/tinyasr) (12 s of speech took about 2 s on the n61). Without a sound card that records
  (`/proc/asound/pcm`) the key says "Máy này chưa có micro".

## What the system has to bring

statusd looks up the panel size, the battery, the charger and the cores by itself. These it expects from the phone's own
setup, outside this repository:

| What | For |
|---|---|
| `/usr/local/bin/display on\|off` | turning the screen on and off; the Power key should call the same |
| `wpa_supplicant` on `wlan0` with `-C /run/wpa_supplicant`, and `udhcpc` with its pid in `/run/udhcpc.wlan0.pid` | the Wi-Fi page; with NetworkManager or iwd in charge of `wlan0` it does not work |
| `iw` | the network's name and signal on the information page |
| `usb0` with a `/32` address (LAN) and a `/30` address (link to the host) | the network lines of the information page |
| `/opt/work`, owned by the user who runs Claude Code, not root | the Claude Code page and the terminal |

Files of its own: `/usr/local/share/statusd` (typing tables, a font, the speech model), `/var/lib/statusd` (PIN, zoom,
learned words), `/run/statusd` and `/var/log/statusd.log`.

## Another app

Add it to `App` and `APPS` in `src/home.rs`, with its name, colour and sign, and say in `open_app` in `src/ui.rs` which page it
opens. A program for the terminal needs no page of its own: add it to `Program` and `Cli::all` in `src/cli.rs`.

## Another phone

Add `deploy/DEVICE/statusd.initd`; `install.sh DEVICE` takes it from there. In the program, look a difference up while it
runs (as `main.rs` does for the battery) rather than asking which phone it is.

## Tests

```sh
sh test.sh                     # in an Alpine container: needs Docker and an x86_64 computer
```

GitHub Actions (`.github/workflows/build.yml`) runs them and `package.sh` for every push and pull request. A tag `vX.Y.Z`
also makes a release with the packed directory.

## Where it comes from, and its licence

It started as `examples/n61-home-server/statusd` in Orchard, was ported to the Lotus S3, and came back with the pages
added there. The history up to Orchard's commit 3baac89b is kept.

GPL-3.0-or-later (`LICENSE`), because the keyboard uses the core of [Ngó Sen](https://github.com/ngosen/ngosen).
`hear/` is a program of its own, Apache-2.0. The typing tables come from Ngó Sen's `data/`, with licences of their own:
`package.sh` puts them in `licenses/`.
