<p align="center"><img src="app/assets/icon.svg" width="112" alt=""></p>
<h1 align="center">Spotifast</h1>
<p align="center">A fast, native Spotify client for Linux and Windows, written in Rust.</p>

No Electron and no web view. Spotifast draws its own interface with
[egui](https://github.com/emilk/egui), plays lossless audio through Spotify's official headless
player, [Soloist](https://developer.spotify.com/documentation/soloist), and idles at 0% CPU.

**Needs Spotify Premium.** Not affiliated with or endorsed by Spotify.

## Features

- **Your whole library**: playlists, saved albums, followed artists and every liked song, cached on
  disk so pages open at once and refresh in the background
- **Lossless playback** with a quality indicator, output device choice, exclusive output and
  volume normalization
- **Play from anywhere**: start a playlist, album or search result at any song and the rest follows
- **Search** for songs, artists, albums and playlists as you type
- **Queue**, song radio, shuffle, repeat, and saving songs to Liked Songs
- **Now Playing** with time-synced lyrics (click a line to jump to it) and three visuals that react
  to the music: Halo, Spectrum and Aurora, coloured from the album art
- **Eight themes**, any accent colour, or an accent that follows the album art
- **Desktop integration**: media keys and system media controls, a single instance, and command-line control

## Install on Windows

You need 64-bit Windows 10 or 11.

1. Download `spotifast-windows-x64.zip` from the [latest release](../../releases/latest) and unpack it
   anywhere.
2. Start `spotifast.exe`. The program is not signed, so Windows may warn about it: choose
   **More info → Run anyway**.
3. Follow the steps in the window. They cover [Soloist](#about-soloist), your account and your
   library.

## Install on Linux

You need PipeWire or PulseAudio, a recent stable [Rust](https://rustup.rs) toolchain and a few
packages. On Ubuntu or Debian:

```bash
sudo apt install build-essential pkg-config libssl-dev pulseaudio-utils
```

Then, in a clone of this repository:

```bash
packaging/install.sh
```

This builds the app and installs it for your user, including a launcher entry and icon. Start it and
follow the steps in the window. `packaging/install.sh --uninstall` removes it again.

## About Soloist

Spotify distributes Soloist itself, so it is not included here. The first start guides you through:

1. Downloading it from
   [Spotify's site](https://developer.spotify.com/documentation/soloist/reference/downloads-and-updates)
   into the folder the app opens (`%LOCALAPPDATA%\spotifast\bin` or `~/.local/share/spotifast/bin`).
2. Creating your own free Soloist API key. Everyone needs their own; do not share it.
3. Linking the player to your account from the Spotify app on your phone.
4. Signing in to load your library, on Spotify's own page in your browser.

Soloist builds stop working 90 days after they are made. **Settings → Audio engine** shows how many
days are left. To update, close Spotifast and replace the Soloist program from step 1.

## Keyboard

| Key | Action | Key | Action |
|---|---|---|---|
| `Space` | Play or pause | `Ctrl K` | Search |
| `Ctrl →` / `Ctrl ←` | Next / previous | `→` / `←` | Seek 5 seconds |
| `Ctrl ↑` / `Ctrl ↓` | Volume | `M` | Mute |
| `S` | Shuffle | `R` | Repeat |
| `L` | Save to Liked Songs | `Q` / `T` | Queue / lyrics |
| `F11` | Now Playing | `V` | Next visual |
| `↑` `↓` `Enter` | Choose and play a song | `Alt ←` / `Alt →` | Back / forward |

## Command line

```bash
spotifast play-pause
spotifast next
spotifast open https://open.spotify.com/album/...
```

`spotifast --help` lists everything.

## Privacy

Your Spotify sign-in token is stored in your user profile (`~/.config/spotifast`, or
`%APPDATA%\spotifast`) and is sent only to Spotify. The visuals analyse Spotifast's own audio stream, never the microphone or other
apps, only while one is on screen, and store nothing.

## Good to know

- On Windows the visuals need version 2004 or newer.
- Library data comes from the internal services Spotify's own apps use, through
  [librespot](https://github.com/librespot-org/librespot). Spotify can change them at any time.
- Creating and editing playlists is not supported yet.

[HANDOFF.md](HANDOFF.md) describes how the code works. The bundled Inter font is under the
[SIL Open Font License](app/assets/fonts/OFL.txt).
