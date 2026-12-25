# Naptop

**Live wallpapers for Windows. When you cannot see the wallpaper, it rests.**

[Tiếng Việt](README.md) · [Download](#download) · [How to use it](#how-to-use-it) · [When the wallpaper rests](#when-the-wallpaper-rests) · [Troubleshooting](#troubleshooting) · [Disclaimer](#compatibility-and-disclaimer) · [License](#license)

![The Naptop window with six wallpaper tiles, the running one has a blue frame, says Playing and has an Adjust button](docs/naptop-en.png)

- **Three kinds of wallpapers:** videos, effect wallpapers and web pages. Clocks show your PC's time, and pictures move with your music and your mouse.
- **Uses what you have:** wallpapers of Wallpaper Engine on your PC, and files exported from Lively.
- **Make your own:** put clocks, dates, text, pictures, videos and sound bars together in the app, or on top of a wallpaper that you have. If you can code, you can go further.
- **Light:** a 1080p video takes about 40 MB of memory and less than 1% of the processor. The heaviest of 16 real effect wallpapers takes 2.5%.
- **Rests by itself:** the wallpaper stops and gives its memory back when windows cover it, when you play a game, and when the PC is locked.
- **Several displays:** a wallpaper for each display, or one for all of them.
- **Private:** it collects nothing and needs no account.
- **Open source:** written in Rust, under the MIT license.

## Download

1. Get `Naptop-Setup-….exe` from the [latest release](../../releases/latest) and open it. It does not need administrator rights.
2. Windows may show a blue "Windows protected your PC" box, because Naptop has no code signature yet. Click **More info**, then **Run anyway**.

From then on Naptop tells you when there is a new version. Click **Install update** and you are done: your wallpapers and settings stay as they are.

### What you need

- Windows 11, 64-bit on Intel or AMD. It also installs on Windows 10 version 22H2, but nobody has tried it on a real PC yet.
- If you use Wallpaper Engine or Lively, close it first. Both apps would draw in the same place.
- Windows N editions need the Media Feature Pack. Install it in Settings under Optional features.

### Check the file you downloaded

To make sure it was built from the source code here, use the [GitHub CLI](https://cli.github.com):

```
gh attestation verify Naptop-Setup-0.4.1.exe --repo ductruongvu23/naptop
```

## How to use it

### 1. Add a wallpaper

<img src="docs/first-en.png" width="600" alt="Naptop opened for the first time: a large area that says Drop a wallpaper here, and a Choose wallpaper button">

Open Naptop and drop a file on the window, or click **Choose wallpaper**. It becomes the wallpaper right away. Later, use **Add wallpaper** at the top right.

| You have | Naptop takes |
|---|---|
| A video | `.mp4` files with H.264 just work. `.mov`, `.m4v`, `.wmv`, `.avi`, `.mkv` and `.webm` work too, as long as Windows on your PC can decode the video inside. |
| Wallpapers of Wallpaper Engine | Naptop finds them on your PC. Click **Add wallpaper**, tick the ones you want and click **Add**. |
| A `.pkg` file of Wallpaper Engine | Drop it like a video. With its `project.json` next to it, the wallpaper keeps its name and everything you can adjust. A `.pkg` on its own plays too, but you lose what its author lets you adjust, and it may look a little different. |
| Wallpapers of Lively | A `.zip` file exported from Lively. |
| A web page | An `.html` file on your PC. |
| A wallpaper made in Naptop | A `.naptop` file that someone sent you. |

<img src="docs/add-en.png" width="600" alt="The page Add from Wallpaper Engine: the wallpapers found on this PC, three of them ticked, and the button Add 3 wallpapers">

Naptop reads the files of Wallpaper Engine where they are. It never changes them, and only copies a `.pkg` that comes on its own into its own folder. Either way, Wallpaper Engine has to stay installed. 3D wallpapers and wallpapers that are programs do not play yet.

Naptop does not play sound.

### 2. Change the wallpaper

- With more than one display, pick **Display 1**, **Display 2** or **Both** at the top left.
- Click a tile to use that wallpaper. **Windows wallpaper** brings your old wallpaper back.
- Point at a tile and click **✕** to take it out of the library. The file itself stays where it is. For a wallpaper in Naptop's own folder, the app asks whether to keep the files or move them to the Recycle Bin. Layers that you added on top go to the Recycle Bin too.
- The keyboard works too: Tab goes to the tiles, the arrow keys move between them, Enter chooses and Delete removes.

### 3. Adjust a wallpaper

<img src="docs/adjust-en.png" width="600" alt="The panel of one wallpaper: the button Add layer, a video behind it, show seconds, text size, clock style and text color">

Click **Adjust** on the running tile. You can change what the author of the wallpaper left open, such as colors, text size or the clock style. The wallpaper follows while you move a slider.

- **Layers on top:** click **Add layer** to put a clock, the date, text, pictures, sound bars or snow on top of this wallpaper. Its own files do not change.
- **Video behind it:** puts a video of yours behind a clock or an effect.
- **Fit:** fill the display, show all of it, or stretch.
- **Graphics level:** makes this one wallpaper lighter or nicer than the rest.
- **Graphics card:** with two or more cards in the PC, picks the one that runs this wallpaper.
- **Back to defaults:** takes back all changes, but keeps the layers that you added.

### 4. Make your own

<img src="docs/create-en.png" width="600" alt="The page Create: on the left the preview with the clock selected, on the right the list of layers and their options">

Click **Create** and pick a template. Drag a layer to move it, drag a corner to resize it, and choose what it reacts to: bass, the mouse or the time of day. Then click **Use as wallpaper**, or **Save as a file to share** to send it to friends.

To go further, click **Edit code**. The wallpaper follows as soon as you save a file. See [how to make a wallpaper](docs/make-a-wallpaper.md).

### 5. Settings

<img src="docs/settings-en.png" width="600" alt="The Settings page, PC resources: graphics card, CPU at most, RAM at most and GPU at most">

Click **Settings** at the bottom left to change:

- **Graphics:** from **Saving** to **Max**, or your own choice of frame rate, resolution and anti-aliasing. The default is **Balanced**: 30 frames per second, and a lower resolution by itself when the graphics card is weak. The bright glow of some wallpapers only runs at **Nice** and **Max**. Videos always play as they are.
- **PC resources:** the graphics card that runs wallpapers, and the most CPU, RAM and GPU they may take. The CPU limit is for all wallpapers together. Those for RAM and GPU are for each effect or web wallpaper: one that needs more RAM stops, and a heavy one draws fewer pictures per second. Layers on top of a wallpaper count as an effect wallpaper of their own. Videos only follow the CPU limit. In a web wallpaper, the GPU limit cannot slow down the videos and CSS effects of the page.
- **When to pause:** for full-screen apps and on battery.
- **Sound:** whether wallpapers move with your music, and how much.
- **General:** start with Windows, and the language.
- **Updates:** check by itself, or check now.

### 6. Pause or quit

<img src="docs/tray-en.svg" alt="A right-click on the Naptop icon next to the clock shows Open Naptop, Pause and Exit">

Closing the window leaves the wallpaper running. Naptop stays in its icon next to the clock: click it to open the window again, or right-click it to **Pause** or **Exit**. If you do not see the icon, click **^** first.

## When the wallpaper rests

| <img src="docs/playing.svg" alt="The wallpaper is visible: a play symbol"> | <img src="docs/covered.svg" alt="Two windows side by side cover the display: a moon symbol"> | <img src="docs/game.svg" alt="A game in full screen: a moon symbol"> |
|:---:|:---:|:---:|
| **You can see the wallpaper** | **Windows cover the display** | **A game or film in full screen** |
| It plays | That display rests | All displays rest |

All displays also rest when the PC is locked, when the display is off, when you switch Windows accounts, when Battery Saver is on, and when you click **Pause**.

At rest, the last frame stays on the screen. After 10 seconds Naptop gives almost all of its memory back. When you can see the wallpaper again, it goes on from the same place in about a second.

### What it costs

| | CPU | RAM | Graphics card | Graphics memory |
|---|---|---|---|---|
| 1080p video, 24 to 60 frames per second | 0.3–1.0% | 37–53 MB | 6–13% | 68 MB |
| 4K video, 30 frames per second | 0.6% | 54 MB | 9% | 202 MB |
| Effect wallpapers: 16 real ones of Wallpaper Engine | 0.3–2.5% | 23–127 MB, one 176 MB | 0–20% | 32–348 MB |
| Wallpapers made in Naptop | 0.1–0.8% | 20–47 MB | 0–13% | 20–65 MB |
| Web wallpapers | 1% | 88 MB | 1% | 149 MB |
| Layers on top of a wallpaper, added to what that one takes | 0–0.4% | 14–22 MB | 0–1% | 20–30 MB |
| At rest for over 10 seconds, any kind | 0% | 7–15 MB | 0% | 0 MB |

Measured on 23 and 24 December 2026 on a laptop with a Core i7-13620H and an RTX 5050, one 1920×1200 display, at the **Balanced** level. The one that takes 176 MB has several 4K videos inside. Other PCs and wallpapers give other numbers.

## Troubleshooting

<img src="docs/error-en.png" width="600" alt="Naptop says that it couldn't use sea.mkv and 2 more because Windows can't play HEVC video yet, and one tile says File not found">

| What you see | What to do |
|---|---|
| "Can't play HEVC", AV1 or VP9 | Convert the video to H.264, for example with [HandBrake](https://handbrake.fr), and add it again. |
| "File not found" | The file was deleted, renamed or moved. Put it back and click the tile. |
| "Needs Wallpaper Engine" | This wallpaper uses files of Wallpaper Engine. Install Wallpaper Engine again, then add the wallpaper again. |
| "The original is missing" | This wallpaper is a version of another one. Subscribe to the original on Steam, wait for the download and add it again. |
| An effect of a Wallpaper Engine wallpaper is missing | Most effects work, but not all of them. [Tell me](../../issues) the name of the wallpaper. |
| "Not enough memory for it" | The wallpaper needs more RAM than it may take. In **Settings**, under **PC resources**, raise **RAM at most**. |
| The PC gets hot or loud | In **Settings**, set **Graphics** to **Saving**. If that is not enough, lower **CPU at most** and **GPU at most** under **PC resources**. |
| The wallpaper stands still | Check that you did not click **Pause**, and that no window covers the display or runs in full screen. |
| You still see the wallpaper of another app | Close Wallpaper Engine or Lively, then open Naptop again. |
| "The Media Feature Pack is missing" | You have a Windows N edition. Install the Media Feature Pack in Settings under Optional features. |

Still stuck? [Report it here](../../issues) with your version of Windows and what happened.

## Privacy and safety

- Naptop collects nothing. Once a day it asks GitHub for a new version, and you can turn that off in **Settings**.
- Effect wallpapers and their code run in a locked process: no network, no other files, no other programs.
- Web wallpapers have no network either, unless you turn on **Let this wallpaper use the internet** for one of them.
- Web wallpapers are shown by Microsoft's [WebView2](https://learn.microsoft.com/microsoft-edge/webview2/concepts/data-privacy). Naptop turns off its SmartScreen and its crash reports. WebView2 may still send diagnostic data to Microsoft. The optional part follows **Diagnostics & feedback** in the Windows settings.
- When a wallpaper moves with your music, Naptop only measures how loud the sound of the PC is. It records nothing and does not use the microphone.
- Before it installs an update, Naptop compares the file with the checksum on GitHub. If they differ, it deletes the file.
- Your library and settings are in `HKCU\Software\Naptop`. Wallpapers that you made or unpacked, and layers on top of others, are in `%LOCALAPPDATA%\Naptop\Wallpapers`.
- When you uninstall, Naptop asks whether to keep the wallpapers you made. Videos and wallpapers in other places are never touched.

## Build it yourself

You need [Rust](https://rustup.rs) and the Visual Studio Build Tools (the C++ part).

```
cargo build --release
```

The app is `target\release\naptop.exe`. For the installer, get [Inno Setup 6](https://jrsoftware.org/isinfo.php), run `tools\licenses.ps1` and compile `installer\naptop.iss`.

## Compatibility and disclaimer

Naptop is an independent open source project. It is not affiliated with or endorsed by Wallpaper Engine, Lively, Valve or Microsoft. Those names belong to their owners and are only used here to say which files Naptop can open.

- The part that plays wallpapers of Wallpaper Engine and Lively is written from scratch. Naptop contains no code and no files of these two apps, and no wallpapers made by others.
- Naptop only reads wallpapers that are already on your PC. It does not change the other apps, does not get around any copy protection and does not download wallpapers from Steam for you.
- Wallpapers of Wallpaper Engine still need Wallpaper Engine installed on your PC. If you like a wallpaper, support the person who made it.

**Rights to wallpapers.** Wallpapers that you download still belong to their authors. What you open and share is your choice and your responsibility. Follow the terms of the place you got a wallpaper from, and ask its author before you pass it on. When you export a file to share it, only put in pictures, videos and fonts that you are allowed to share.

**No warranty.** Naptop is free and comes as is, under the [MIT license](LICENSE). As far as the law allows, its author is not liable for damage that comes from using it.

**Do you own something that is mentioned here?** If anything does not look right, [tell me](../../issues). I will look at it soon, and fix or remove it where needed.

## License

Naptop is under the [MIT license](LICENSE). You may use, change, share and sell it for free, also at work. Just keep the copyright line and the text of the license.

Naptop also uses these components, each under its own license:

| Component | Used for | License |
|---|---|---|
| [Slint](https://slint.dev) | The user interface | [Slint Royalty-free 2.0](https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md) |
| The Rust standard library, [windows-rs](https://github.com/microsoft/windows-rs), [serde_json](https://github.com/serde-rs/json), [regex](https://github.com/rust-lang/regex), [flate2](https://github.com/rust-lang/flate2-rs) and most other libraries | The basics, calling Windows, reading files | MIT or Apache-2.0 |
| [QuickJS-ng](https://github.com/quickjs-ng/quickjs) and [rquickjs](https://github.com/DelSkayn/rquickjs) | The code of effect wallpapers | MIT |
| [lz4_flex](https://github.com/PSeitz/lz4_flex) and [webview2-com](https://github.com/wravery/webview2-rs) | Unpacking pictures, showing web wallpapers | MIT |
| [Microsoft WebView2 Loader](https://www.nuget.org/packages/Microsoft.Web.WebView2) | Finding WebView2 on the PC | BSD-3-Clause |
| [winit](https://github.com/rust-windowing/winit) | The window, the mouse and the keyboard | Apache-2.0 |
| [ICU4X](https://github.com/unicode-org/icu4x) | Text in different languages | Unicode-3.0 |
| [tiny-skia](https://github.com/linebender/tiny-skia) | Drawing shapes | BSD-3-Clause |
| `arrayref`, `slotmap`, `foldhash`, `clipboard-win`, `error-code` | Small jobs inside | BSD-2-Clause, Zlib, BSL-1.0 |
| [Inno Setup](https://jrsoftware.org/isinfo.php), Vietnamese translation by Memecoder | The installer | [Inno Setup License](https://jrsoftware.org/files/is/license.txt) |

The name and the full license text of every library are in `THIRD-PARTY.txt`, on the release page and in the folder of the installed app.

If you share your own build of Naptop, include `LICENSE` and `THIRD-PARTY.txt`, and keep the "Made with Slint" badge in the **About** section of the app.
