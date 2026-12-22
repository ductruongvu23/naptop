# Naptop

**Video as your Windows wallpaper. When you cannot see the wallpaper, the video rests.**

[Tiếng Việt](README.md) · [Download](#download) · [How to use it](#how-to-use-it) · [When the video rests](#when-the-video-rests) · [Troubleshooting](#troubleshooting) · [License](#license)

![The Naptop window with six wallpaper tiles, the running one has a blue frame and says Playing](docs/naptop-en.png)

- **Light:** on the test PC, two displays playing take about 1% CPU and 68 MB of RAM.
- **Rests by itself:** the video stops and gives its memory back when windows cover it, when you play a game, and when the PC is locked.
- **Several displays:** a video for each display, or one for all of them.
- **Private:** no networking code, and it collects nothing.
- **Open source:** written in Rust, under the MIT license.

## Download

1. Get `Naptop-Setup-….exe` from the [latest release](../../releases/latest) and open it. It does not need administrator rights.
2. Windows may show a blue "Windows protected your PC" box, because Naptop has no code signature yet. Click **More info**, then **Run anyway**.

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" width="160" alt="Made with Slint"></picture></a>

### What you need

- Windows 11, 64-bit on Intel or AMD. It also installs on Windows 10 version 22H2, but nobody has tried it on a real PC yet.
- If you use Wallpaper Engine or Lively, close it first. Both apps would draw in the same place.
- Windows N editions need the Media Feature Pack. Install it in Settings under Optional features.

### Check the file you downloaded

To make sure it was built from the source code here, use the [GitHub CLI](https://cli.github.com):

```
gh attestation verify Naptop-Setup-0.1.0.exe --repo ductruongvu23/naptop
```

## How to use it

### 1. Add a video

<img src="docs/first-en.png" width="600" alt="Naptop opened for the first time: a large area that says Drop a video here, and a Choose video button">

Open Naptop and drop a video on the window, or click **Choose video**. It becomes the wallpaper right away. Later, use **Add video** at the top right.

Most `.mp4` files (H.264) just work. You can also add `.mov`, `.m4v`, `.wmv`, `.avi`, `.mkv` and `.webm` files, as long as Windows on your PC can decode the video inside. Naptop does not play sound.

### 2. Change the wallpaper

- With more than one display, pick **Display 1**, **Display 2** or **Both** at the top left.
- Click a tile to use that video. **Windows wallpaper** brings your old wallpaper back.
- Point at a tile and click **✕** to take the video off the list. The file itself stays where it is.
- The keyboard works too: Tab goes to the tiles, the arrow keys move between them, Enter chooses and Delete removes.

### 3. Pause or quit

<img src="docs/tray-en.svg" alt="A right-click on the Naptop icon next to the clock shows Open Naptop, Pause and Exit">

Closing the window leaves the wallpaper running. Naptop stays in its icon next to the clock: click it to open the window again, or right-click it to **Pause** or **Exit**. If you do not see the icon, click **^** first.

To stop Naptop from starting with your PC, turn off **Start with Windows** at the bottom of the window.

## When the video rests

| <img src="docs/playing.svg" alt="The wallpaper is visible: a play symbol"> | <img src="docs/covered.svg" alt="Two windows side by side cover the display: a moon symbol"> | <img src="docs/game.svg" alt="A game in full screen: a moon symbol"> |
|:---:|:---:|:---:|
| **You can see the wallpaper** | **Windows cover the display** | **A game or film in full screen** |
| The video plays | That display rests | All displays rest |

All displays also rest when the PC is locked, when the display is off, when you switch Windows accounts, and when you click **Pause**.

At rest, the last frame stays on the screen. After 10 seconds Naptop closes the decoder too and gives its memory back. When you can see the wallpaper again, the video goes on from the same place in less than a second.

### What it costs

| | CPU | RAM | Graphics card | Graphics memory |
|---|---|---|---|---|
| Two displays playing | 1.1% | 68 MB | 4% | 145 MB |
| Both at rest for over 10 seconds | 0% | 23 MB | 0% | 0 MB |

Measured on 22 December 2026 on a laptop with a Core i7-13620H and an RTX 5050, displays of 1920×1080 and 1920×1200, and one H.264 video in 1080p at 30 frames per second on each. Other PCs and videos give other numbers.

## Troubleshooting

<img src="docs/error-en.png" width="600" alt="Naptop says that it couldn't add sea.mkv and 2 more because Windows can't play HEVC video yet, and one tile says File not found">

| What you see | What to do |
|---|---|
| "Can't play HEVC video yet", or AV1, or VP9 | Convert the video to H.264, for example with [HandBrake](https://handbrake.fr), and add it again. |
| "File not found" | The file was deleted, renamed or moved. Put it back and click the tile. |
| The wallpaper stands still | Check that you did not click **Pause**, and that no window covers the display or runs in full screen. |
| You still see the wallpaper of another app | Close Wallpaper Engine or Lively, then open Naptop again. |
| "The Media Feature Pack is missing" | You have a Windows N edition. Install the Media Feature Pack in Settings under Optional features. |

Still stuck? [Report it here](../../issues) with your version of Windows and what happened.

## Privacy and safety

- Naptop has no networking code and collects nothing.
- It only remembers the paths of your videos in `HKCU\Software\Naptop`. It never copies, changes or deletes a video.
- It runs without administrator rights and never loads a foreign DLL that lies next to it.
- Uninstalling removes everything except your videos.

## Build it yourself

You need [Rust](https://rustup.rs) and the Visual Studio Build Tools (the C++ part).

```
cargo build --release
```

The app is `target\release\naptop.exe`. For the installer, get [Inno Setup 6](https://jrsoftware.org/isinfo.php), run `tools\licenses.ps1` and compile `installer\naptop.iss`.

## License

Naptop is under the [MIT license](LICENSE). You may use, change, share and sell it for free, also at work. Just keep the copyright line and the text of the license. It comes without a warranty.

Naptop also uses these components, each under its own license:

| Component | Used for | License |
|---|---|---|
| [Slint](https://slint.dev) | The user interface | [Slint Royalty-free 2.0](https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md) |
| The Rust standard library, [windows-rs](https://github.com/microsoft/windows-rs) and most other libraries | The basics, and calling Windows | MIT or Apache-2.0 |
| [winit](https://github.com/rust-windowing/winit) | The window, the mouse and the keyboard | Apache-2.0 |
| [ICU4X](https://github.com/unicode-org/icu4x) | Text in different languages | Unicode-3.0 |
| [tiny-skia](https://github.com/linebender/tiny-skia) | Drawing shapes | BSD-3-Clause |
| `arrayref`, `slotmap`, `foldhash`, `clipboard-win`, `error-code` | Small jobs inside | BSD-2-Clause, Zlib, BSL-1.0 |
| [Inno Setup](https://jrsoftware.org/isinfo.php) | The installer | [Inno Setup License](https://jrsoftware.org/files/is/license.txt) |

The name and the full license text of every library are in `THIRD-PARTY.txt`, on the release page and in the folder of the installed app.

If you share your own build of Naptop, include `LICENSE` and `THIRD-PARTY.txt`, and show the "Made with Slint" badge on the download page.
