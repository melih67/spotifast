**The iPhone plays by itself now.** No Spotify app, and no question where to play.

- **Sound on the iPhone:** Spotifast runs Spotify's own web player out of sight and steers it. The first song asks you to sign in to Spotify once more, on Spotify's page. Music should go on when you lock the phone or leave the app, with controls on the lock screen
- Songs start on the iPhone unless you have picked another device
- **Updates:** Spotifast looks for new versions by itself, and **Settings → Update** gets them. On an iPhone this needs [SideStore](https://github.com/melih67/spotifast#updating-on-an-iphone), set up once with a computer. On Android the new file is downloaded, on computers the download page opens

This way of playing is new and could not be tried on a real iPhone before the release. **Settings → Music on this phone** says how the player is doing; please report what it says if there is no sound.

| System | File | How to install |
|---|---|---|
| Windows 10/11, 64-bit | `spotifast-windows-x64.zip` | Unpack it, start `spotifast.exe`. If Windows warns: **More info → Run anyway** |
| Ubuntu 22.04+, Debian 12+ | `spotifast-linux-x86_64.deb` or `-arm64.deb` | `sudo apt install ./spotifast-linux-x86_64.deb` |
| Other Linux | `spotifast-linux-x86_64.tar.gz` or `-arm64.tar.gz` | Unpack it, run `./install.sh` |
| Android 7+ and Android TV | `spotifast-android.apk` | Open the file on the device and allow the installation |
| iPhone and iPad, iOS 14+ | `spotifast-ios-unsigned.ipa` | Install it with [SideStore](https://sidestore.io), [iloader](https://github.com/nab138/iloader), [AltStore](https://altstore.io) or [Sideloadly](https://sideloadly.io), which sign it with your Apple account |

There is no new Mac version for now; [0.4.0](https://github.com/melih67/spotifast/releases/tag/v0.4.0) still works.

**You need Spotify Premium.** On computers Spotifast plays through Soloist, Spotify's own player; the app guides you through adding it. On Android phones the sound comes from the Spotify app, and TVs steer another device.

None of the files are signed by Microsoft or Apple, hence the warnings.

Not affiliated with or endorsed by Spotify.
