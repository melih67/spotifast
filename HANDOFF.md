# Spotifast engineering notes

How the client works, why it is built this way, and what to know before changing it.
The [README](README.md) covers installation and use.

## Status

Working. Verified in the running app: every view, playback from any song in a
playlist, liked songs, search results, radio, queue, like and unlike, lyrics, visuals, themes,
settings persistence, engine restart with playback resuming, cold start, single instance, MPRIS.

The Windows version is built and unit-tested on Windows by GitHub Actions, and its window was checked
under Wine. Playback, media keys and the visuals still need a check on a real Windows PC.

Not done:

- Creating playlists and adding songs to them
- Saving albums and following artists (both lists are shown, but read-only)
- Fetching new Soloist builds; the app only shows when the current one expires

## Architecture

Two halves joined by channels: `Command` goes from the UI to the engine, `Event` comes back. The UI
never blocks and holds no async code.

| File in `app/src` | Role |
|---|---|
| `main.rs` | Command line, single instance, runtime, window |
| `model.rs` | Shared types: settings, tracks, pages, `Command`, `Event` |
| `engine.rs` | Handles commands, owns the player state, loads and caches pages |
| `soloist.rs` | Runs the Soloist daemon and talks to its WebSocket API |
| `api.rs` | Library, search, lyrics and Connect commands through librespot's SpClient |
| `auth.rs` | OAuth sign-in and token refresh |
| `spectrum.rs` | Analyses Soloist's output for the visuals; `os::tap` captures it |
| `images.rs` | Artwork: download, disk cache, resize, colour extraction |
| `store.rs` | Atomic writes and the JSON cache |
| `linux/`, `windows/` | Everything system-specific behind one interface, included as `os`: process control, media keys, single instance, audio capture, emoji |
| `theme.rs` | Colour tokens and presets |
| `ui/` | `mod` (state, input, layout), `shell` (sidebar, bars, menus), `pages` (home, search), `tracks` (lists), `nowplaying`, `visuals`, `settings`, and the `text` and `widgets` they share |

`probe/` is a diagnostic that reports which Spotify endpoints work for the signed-in account. Run it
first when library features break: `cargo run --release -p probe`.

## Decisions worth knowing

**Soloist plays, librespot does not.** Spotify refuses audio keys to third-party playback
(`error audio key 0 1`). librespot is used for metadata only.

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

**The app runs under XWayland.** `main.rs` clears `WAYLAND_DISPLAY`, because the native Wayland
window did not show on the development machine.

**Stopping Soloist on Windows** means pressing Ctrl+C in its hidden console (`windows::interrupt`),
since Windows has no SIGTERM. Emoji are drawn with Direct2D because Segoe UI Emoji is a vector font.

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

Raise the version in `Cargo.toml`, describe the release in `packaging/windows/RELEASE.md`, then push
a matching tag such as `v0.3.0`. `.github/workflows/release.yml` tests, builds and publishes it.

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

There is no window manager there, so give the window focus with `xdotool windowfocus` before sending
keys. `spotifast open settings` (or `liked`, `queue`, `lyrics`, `nowplaying`, any Spotify link)
jumps to a view.
