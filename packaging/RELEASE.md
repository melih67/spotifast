Phones and TVs can sign in now.

- **iPhone:** signing in no longer fails with "Permission denied", and the app now asks for the full 120 Hz of the screen
- **Android and Android TV:** the library loads after signing in

If you have 0.4.0 on a phone or TV, install this version over it.

| System | File | How to install |
|---|---|---|
| Windows 10/11, 64-bit | `spotifast-windows-x64.zip` | Unpack it, start `spotifast.exe`. If Windows warns: **More info → Run anyway** |
| Ubuntu 22.04+, Debian 12+ | `spotifast-linux-x86_64.deb` or `-arm64.deb` | `sudo apt install ./spotifast-linux-x86_64.deb` |
| Other Linux | `spotifast-linux-x86_64.tar.gz` or `-arm64.tar.gz` | Unpack it, run `./install.sh` |
| Android 7+ and Android TV | `spotifast-android.apk` | Open the file on the device and allow the installation |
| iPhone and iPad, iOS 14+ | `spotifast-ios-unsigned.ipa` | Install it with [iloader](https://github.com/nab138/iloader), [AltStore](https://altstore.io) or [Sideloadly](https://sideloadly.io), which sign it with your Apple account |

There is no new Mac version for now; [0.4.0](https://github.com/melih67/spotifast/releases/tag/v0.4.0) still works.

**You need Spotify Premium.**

- **On computers** Spotifast plays the music itself, through Soloist, Spotify's own player. The app guides you through adding it.
- **On phones and TVs** Spotifast is a remote control: your library, search, lyrics and visuals, with the sound coming from Spotifast on a computer or from any Spotify app or speaker of your account. Spotify offers no player that other apps could use there, so open Spotify on the device that should play first. TVs have an interface of their own, made for the arrows and OK on the remote.

None of the files are signed by Microsoft or Apple, hence the warnings. The phone and TV versions are new and have hardly been used on real devices yet. Please report what does not work.

Not affiliated with or endorsed by Spotify.
