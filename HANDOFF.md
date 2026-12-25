# Spotifast engineering notes

How the client works, why it is built this way, and what to know before changing it.
The [README](README.md) covers installation and use.

## Status

Working. Verified in the running app: every view, playback from any song in a
playlist, liked songs, search results, radio, queue, like and unlike, lyrics, visuals, themes,
settings persistence, engine restart with playback resuming, cold start, single instance, MPRIS.

GitHub Actions builds, tests and starts every version, and keeps screenshots as `screen-*` artifacts.
The phone and TV layouts were also used on Linux against a real Soloist (`SPOTIFAST_REMOTE=1`): sign-in
page, playing, pausing, skipping, seeking, lyrics and visuals. Not checked yet on real devices:

- Windows and macOS with Soloist: playback, media keys, reading the device id from its log
- Android, Android TV and iOS signed in to an account

Not done:

- Creating playlists and adding songs to them
- Saving albums and following artists (both lists are shown, but read-only)
- Fetching new Soloist builds; the app only shows when the current one expires

## Architecture

Two halves joined by channels: `Command` goes from the UI to the engine, `Event` comes back. The UI
never blocks and holds no async code.

| File in `app/src` | Role |
|---|---|
| `lib.rs` | Command line, single instance, runtime, window. `main.rs` only calls it, because Android loads a library |
| `model.rs` | Shared types: settings, tracks, pages, `Command`, `Event` |
| `engine.rs` | Handles commands, owns the player state, loads and caches pages |
| `soloist.rs` | Runs the Soloist daemon and talks to its WebSocket API |
| `remote.rs` | Stands in for `soloist.rs` on phones and TVs: follows and steers other devices over Spotify Connect. Its `Errand` hands a song to the Spotify app on the same phone once that appears |
| `webplayer.rs`, `mobile/web.rs` | Spotify's web player inside the iPhone app |
| `update.rs` | Finds and installs new versions |
| `feed.rs` | What only Spotify's web player API (`gql`) offers: home, genres, people, statistics, credits, artist details, and writing to playlists and the library |
| `analysis.rs` | Drives the visuals from Spotify's analysis of a song where the sound cannot be captured |
| `api.rs` | Library, search, lyrics and Connect commands through librespot's SpClient |
| `auth.rs` | Sign-in through the browser or with a code, and token refresh |
| `spectrum.rs` | Analyses Soloist's output for the visuals; `os::tap` captures it |
| `images.rs` | Artwork: download, disk cache, resize, colour extraction |
| `store.rs` | Atomic writes and the JSON cache |
| `linux/`, `windows/`, `macos/`, `mobile/` | Everything system-specific behind one interface, included as `os`: process control, media keys, single instance, audio capture, emoji |
| `theme.rs` | Colour tokens and presets |
| `ui/` | `mod` (state, input, layout), `shell` (sidebar, bars, menus), `pages` (home, search), `tracks` (lists), `nowplaying`, `phone` (layout for narrow screens, sign-in code), `touch` (fingers: gliding lists, sheets, who gets a drag), `sheets` (menus and dialogs), `island` (the song around the camera), `feeds` (home shelves, genres, friends, statistics, profiles), `tv` (layout for televisions and steering it with a remote), `visuals`, `settings`, and the `text` and `widgets` they share |

`probe/` is a diagnostic that reports which Spotify endpoints work for the signed-in account. Run it
first when library features break: `cargo run --release -p probe`.

## Decisions worth knowing

**Soloist plays, librespot does not.** Spotify refuses audio keys to third-party playback
(`error audio key 0 1`). librespot is used for metadata only.

**The iPhone plays through Spotify's web player.** `webplayer.rs` and `mobile/web.rs` load open.spotify.com,
unchanged, in a web view behind the app. It decodes with FairPlay as in Safari, registers as a Connect device
("Web Player (Safari)") and is steered by `remote.rs` like any other; `REPORTER` only reads its device id and
whether someone is signed in. Things that matter: the page for phones has no player, so the web view
presents itself like Safari after "Request Desktop Website"; a web view outside the window stands still; `UIBackgroundModes: audio` keeps it going when
locked. Spotify's Web Playback SDK would be lighter, but answers 429 to the client id used here; it would need
a client id per user. In the simulator, `SPOTIFAST_PLAYER=open|sheet` starts it; on a computer,
`SPOTIFAST_PLAYER=out|ready|failed` pretends. Android would need Java code for the same.

**Updates** come from GitHub's latest release (`update.rs`). iPhones hand the file to SideStore or AltStore
through their `install?url=` links.

**No public Web API.** With the desktop client id it answers 429. The working internal calls are:

| Data | Call |
|---|---|
| Playlists with names and covers | `/playlist/v2/user/{user}/rootlist`, one request |
| Track, album and artist details | extended-metadata batches of up to 500; all liked songs take about 0.1 s |
| Liked songs and saved items | `/collection/v2/paging` and `/collection/v2/write`, protobuf bodies built in `api::wire` |
| Search | Pathfinder GraphQL `searchDesktop`; its query hash can expire, so the `spotify:search:` context is the fallback |
| Lyrics, recent, radio | `/color-lyrics/v2`, `/recently-played/v3`, `get_radio_for_track` |

**Starting a playlist at a given song** is not possible through Soloist's WebSocket API. Spotifast
sends the same Connect command Spotify's remotes use (`/connect-state/v1/player/command`), addressed
to Soloist's device id, which is read from its log. A freshly started player is unreachable for a
few seconds, hence the retries.

**Lossless** has no switch in Soloist. `ensure_lossless_prefs` writes the setting into `prefs`
before Soloist first migrates it.

**Soloist's lifetime.** A daemon started by Spotifast (recognised by `--integrator-name spotifast`)
stops with the window. Any other running Soloist is used but left running.

**The app runs under XWayland.** `linux::prepare` clears `WAYLAND_DISPLAY`, because the native Wayland
window did not show on the development machine.

**Stopping Soloist on Windows** means pressing Ctrl+C in its hidden console (`windows::interrupt`),
since Windows has no SIGTERM. Emoji are drawn with Direct2D because Segoe UI Emoji is a vector font.

**Remote control.** `remote.rs` registers as a hidden Connect device to receive `cluster` updates, which
name the active device, its song and queue, but no titles; those are fetched separately. Commands to
an inactive device are refused with 403 except `play`, so resuming starts the last song again.

**Signing in on phones and TVs** uses Spotify's device code flow. A browser redirect would need the app
to stay alive in the background.

**Smoothness:** iOS keeps apps at 60 Hz unless a display link asks for more, so `os::moving` runs one
while something moves. After each movement the app logs the frame rate it reached. On an iPhone, read
it with `idevicesyslog | grep "frames per second"`; on a computer, start with `RUST_LOG=spotifast=debug`.

**Patched crates** in `patches/`: `egui-winit` passes on Android's back button and TV media keys,
`sysinfo` compiles for iOS, `librespot-core` presents phones and TVs as a desktop (see `OS` in its
`config.rs`; without it their sign-in is refused). Drop them when upstream does the same.

**Android** enters through `spotifast_on_create`, named in the manifest. It makes the process end with
the activity, because winit cannot start a second event loop in one process.

**Colours**: egui's `Hsva` works in linear light, so its values look much brighter than the same
numbers in a design tool.

**Repainting** happens only when something changed. `App::schedule` picks the next wake-up; anything
animated must ask for its own frames, or idle CPU stops being zero.

**Fonts** are subsets of Inter made by `tools/build_fonts.py`. Emoji come from the system's Noto
Color Emoji, other scripts from system Noto fonts loaded on first use.

**Do not update `vergen`** past the version in `Cargo.lock` (9.0.6); librespot 0.8.0 stops compiling.

## Files at run time

| Path | Content |
|---|---|
| `~/.config/spotifast/tokens.json` | **Secret**: sign-in tokens |
| `~/.config/spotifast/settings.json` | Settings |
| `~/.cache/spotifast` | Library, pages, artwork and the Soloist log; safe to delete |
| `~/.local/share/spotifast/bin` | The app and `soloist` |
| `~/.local/share/soloist` | Soloist's data. `credentials/` is **secret** |

Never print, commit or log the secret files. Do not redistribute the Soloist program.

On Windows: `%APPDATA%\spotifast`, `%LOCALAPPDATA%\spotifast` (with `spotifast.log`) and
`%LOCALAPPDATA%\soloist`.

## Releasing

Raise the version in `Cargo.toml` and run `cargo check`, describe the release in `packaging/RELEASE.md`,
then push a matching tag such as `v0.4.0`. `.github/workflows/release.yml` tests, builds and publishes it.

Android releases are signed with a key kept in the repository secrets `ANDROID_KEYSTORE` (base64) and
`ANDROID_KEYSTORE_PASSWORD`. Without the same key, installed apps cannot be updated.

To build the Windows program on Linux (needs `gcc-mingw-w64-x86-64`):

```bash
rustup target add x86_64-pc-windows-gnu
cargo build --release -p spotifast --target x86_64-pc-windows-gnu
```

## Developing

```bash
cargo test -p spotifast
packaging/install.sh
```

To test the interface without disturbing the desktop, run it on a private X display:

```bash
Xvfb :99 -screen 0 1360x860x24 &
DISPLAY=:99 LIBGL_ALWAYS_SOFTWARE=1 target/release/spotifast
```

Add `SPOTIFAST_REMOTE=1` for the phone version (make the window narrower than 700 points) and
`SPOTIFAST_TV=1` as well for the TV version. `SPOTIFAST_SCREEN` set to `notch`, `island`, `none` or
`computer` pretends to be such a screen. With `SPOTIFAST_REMOTE=look` nothing you press reaches the
player or changes the account, which matters when someone is listening on it.

There is no window manager there, so give the window focus with `xdotool windowfocus` before sending
keys. `spotifast open settings` (or `liked`, `queue`, `lyrics`, `nowplaying`, any Spotify link)
jumps to a view.
