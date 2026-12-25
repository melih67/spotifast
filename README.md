<p align="center"><img src="app/assets/icon.svg" width="112" alt=""></p>
<h1 align="center">Spotifast</h1>
<p align="center">A fast, native Spotify client for Windows, macOS, Linux, Android, Android TV and iPhone, written in Rust.</p>

No Electron. Spotifast draws its own interface with
[egui](https://github.com/emilk/egui) and idles at 0% CPU. On computers it plays lossless audio
through Spotify's official headless player,
[Soloist](https://developer.spotify.com/documentation/soloist). On iPhones it plays
through Spotify's web player, kept out of sight. On Android and TVs it steers your other devices.

**Needs Spotify Premium.** Not affiliated with or endorsed by Spotify.

## Features

- **Your whole library**: playlists, saved albums, followed artists and every liked song, cached on
  disk so pages open at once and refresh in the background
- **Lossless playback** with a quality indicator, output device choice, exclusive output and
  volume normalization
- **Play from anywhere**: start a playlist, album or search result at any song and the rest follows
- **Search** for songs, artists, albums, playlists and people as you type, and genres to browse
- **Your Spotify home**, new releases, and your top artists and songs
- **Friends**: what the people you follow are listening to, if they share it
- **Artist pages** with play counts, concerts, similar artists and a biography
- **Playlists**: create them, add and remove songs, save albums, follow artists
- **Queue**, song radio, shuffle, repeat, and saving songs to Liked Songs
- **Now Playing** with time-synced lyrics (click a line to jump to it) and three visuals that react
  to the music: Halo, Spectrum and Aurora, coloured from the album art
- **Eight themes**, any accent colour, or an accent that follows the album art
- **Phones** get their own layout with gestures, a player in the notch or Dynamic Island, and sign-in
  with a code
- **TVs** have an interface made for the sofa: rows of big covers, a full-screen player with lyrics and
  visuals, all steered with the arrows and OK on the remote
- **Desktop integration**: media keys and system media controls, a single instance, and command-line control

## Install

Everything is on the [latest release](../../releases/latest).

| System | File |
|---|---|
| Windows 10 or 11, 64-bit | `spotifast-windows-x64.zip` |
| macOS 11 or newer, Apple silicon | [Version 0.4.0](../../releases/tag/v0.4.0), no updates for now |
| Ubuntu 22.04, Debian 12 or newer | `spotifast-linux-x86_64.deb`, `spotifast-linux-arm64.deb` |
| Other Linux distributions | `spotifast-linux-x86_64.tar.gz`, `spotifast-linux-arm64.tar.gz` |
| Android 7 or newer, Android TV | `spotifast-android.apk` |
| iPhone and iPad, iOS 14 or newer | `spotifast-ios-unsigned.ipa` |

### On a computer

- **Windows:** unpack the archive and start `spotifast.exe`. The program is not signed, so Windows may
  warn about it: choose **More info → Run anyway**.
- **macOS:** drag Spotifast to Applications and open it. macOS refuses the first time, because the app
  is not registered with Apple: allow it under **System Settings → Privacy & Security → Open Anyway**.
- **Linux:** `sudo apt install ./spotifast-linux-x86_64.deb`, or unpack the archive and run
  `./install.sh`. The visuals and the choice of output device need `pactl` and `parec`, usually in a
  package called `pulseaudio-utils`.

Then follow the steps in the window. They cover [Soloist](#about-soloist), your account and your
library.

### On a phone or TV

- **Android:** open the APK on the device and allow the installation. On a TV, send the file over with
  an app such as *Send files to TV* and open it there.
- **iPhone:** Apple only runs signed apps. [iloader](https://github.com/nab138/iloader) (Windows, macOS
  and Linux), [AltStore](https://altstore.io) and [Sideloadly](https://sideloadly.io) (Windows and
  macOS) sign the file with your own Apple account and install it. Then trust your account under
  **Settings → General → VPN & Device Management** and turn on **Privacy & Security → Developer Mode**.
  With a free account this has to be repeated every 7 days.

Sign in, then pick a song. Where the sound comes from:

- **iPhone and iPad:** from Spotifast itself. It runs Spotify's own web player out of sight, so the Spotify
  app is not needed. The first song asks you to sign in to Spotify once more, on Spotify's page.
- **Android phones:** from the Spotify app. Choose **This phone**: Spotify opens for a moment, takes over the
  song and goes on in the background.
- **TVs:** from another device, such as Spotifast on a computer or any Spotify app or speaker.

### Updating on an iPhone

iOS lets no app replace itself. [SideStore](https://sidestore.io), a free app store for apps like this one,
can: it signs each version with your own Apple account, on the iPhone. Set it up once:

1. On the iPhone, get **LocalDevVPN** from the App Store and connect it. It only talks to the iPhone itself.
2. Connect the iPhone to a computer, open [iloader](https://iloader.app), sign in and choose
   **Install SideStore (Stable)**.
3. Under **Settings → General → VPN & Device Management** trust your account. Turn on **Privacy & Security →
   Developer Mode** if it is off.
4. Open SideStore and sign in with the same Apple account. Under **My Apps**, tap **7 DAYS** next to SideStore.

From then on, **Settings → Update** in Spotifast opens SideStore, which installs the new version. LocalDevVPN
has to be connected and the iPhone on Wi-Fi. SideStore also renews both apps before their 7 days are over. A
version installed another way may stay as a second icon; delete the old one.

### From source

With a recent stable [Rust](https://rustup.rs) and, on Ubuntu or Debian,
`sudo apt install build-essential pkg-config libssl-dev`:

```bash
packaging/install.sh
```

This builds the app and installs it for your Linux user; `--uninstall` removes it again. The other
systems have a `build.sh` each under `packaging/`.

## About Soloist

Computers only. Spotify distributes Soloist itself, so it is not included here. There is no version
for Macs with an Intel processor. The first start guides you through:

1. Downloading it from
   [Spotify's site](https://developer.spotify.com/documentation/soloist/reference/downloads-and-updates)
   into the folder the app opens (`%LOCALAPPDATA%\spotifast\bin`, `~/.local/share/spotifast/bin`, or
   `~/Library/Application Support/spotifast/bin`).
2. Creating your own free Soloist API key. Everyone needs their own; do not share it.
3. Linking the player to your account from the Spotify app on your phone.
4. Signing in to load your library, on Spotify's own page in your browser.

Soloist builds stop working 90 days after they are made. **Settings → Audio engine** shows how many
days are left. To update, close Spotifast and replace the Soloist program from step 1.

## Keyboard

On a Mac, use `Cmd` instead of `Ctrl`.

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

Your Spotify sign-in token is stored in your user profile (`~/.config/spotifast`,
`%APPDATA%\spotifast`, `~/Library/Application Support/spotifast`, or the app's private folder on phones)
and is sent only to Spotify. On Linux and Windows the visuals analyse Spotifast's own audio stream,
never the microphone or other apps, only while one is on screen, and store nothing. Elsewhere they
follow Spotify's own analysis of the song.

## Good to know

- On Windows the visuals need version 2004 or newer.
- Library data comes from the internal services Spotify's own apps use, through
  [librespot](https://github.com/librespot-org/librespot). Spotify can change them at any time.
- Creating and editing playlists is not supported yet.

[HANDOFF.md](HANDOFF.md) describes how the code works. The bundled Inter font is under the
[SIL Open Font License](app/assets/fonts/OFL.txt).
