# Naptop

[Tiếng Việt](README.md)

Video as your Windows wallpaper. When you cannot see the wallpaper, the video rests and gives its memory back.

![The Naptop window](docs/naptop-en.png)

## Download

1. Get `Naptop-Setup-….exe` from the [latest release](../../releases/latest) and open it. It does not need administrator rights.
2. Windows may show a blue "Windows protected your PC" box, because Naptop has no code signature yet. Click **More info**, then **Run anyway**.

To make sure the file was built from the source code here, check it with the [GitHub CLI](https://cli.github.com). Replace `<owner>` with the account name in the address of this page:

```
gh attestation verify Naptop-Setup-0.1.0.exe --repo <owner>/naptop
```

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)

### What you need

- Windows 11, or Windows 10 version 22H2, 64-bit on Intel or AMD.
- If you use Wallpaper Engine or Lively, close it first. Both apps would draw in the same place.
- Windows N editions need the Media Feature Pack. Install it in Settings under Optional features.

## How to use it

- Click **Add video** or drop a video on the window. It starts right away.
- With more than one display, pick the display at the top left. Each one can have its own video, or they share one.
- Click **Windows wallpaper** to go back to your old wallpaper.
- Closing the window leaves the wallpaper running. To pause or quit, right-click the Naptop icon next to the clock.

H.264 videos (most `.mp4` files) work right away. If your PC cannot decode a video, often HEVC or AV1, Naptop tells you which format it is. Naptop does not play sound.

## When the video rests

| When | Video |
|---|---|
| Windows cover a display completely, also two side by side | That display stops |
| A game or film is in full screen | All displays stop |
| The PC is locked, the display is off, or you switch Windows accounts | All displays stop |
| You click **Pause** | All displays stop until you resume |

The last frame stays on the screen. After 10 seconds Naptop closes the decoder as well. When the reason is gone, the video goes on from the same place in less than a second.

## What it costs

| | CPU | RAM | Graphics card | Graphics memory |
|---|---|---|---|---|
| Two displays playing | 1.1% | 68 MB | 4% | 145 MB |
| Both at rest for over 10 seconds | 0% | 23 MB | 0% | 0 MB |

Measured on 22 December 2026 on a laptop with a Core i7-13620H and an RTX 5050, displays of 1920×1080 and 1920×1200, and one H.264 video in 1080p at 30 frames per second on each. Other PCs and videos give other numbers.

## Privacy

Naptop has no networking code and collects nothing. It only remembers the paths of your videos in `HKCU\Software\Naptop`, and never copies, changes or deletes a video. Uninstalling removes everything except your videos.

## Build it yourself

You need [Rust](https://rustup.rs) and the Visual Studio Build Tools (the C++ part).

```
cargo build --release
```

The app is `target\release\naptop.exe`. For the installer, get [Inno Setup 6](https://jrsoftware.org/isinfo.php), run `tools\licenses.ps1` and compile `installer\naptop.iss`.

## License

[MIT](LICENSE). The licences of the libraries are in `THIRD-PARTY.txt` next to the installed app.
