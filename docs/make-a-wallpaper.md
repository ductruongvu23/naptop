# Make a wallpaper

[Tiếng Việt](tu-tao-hinh-nen.md) · [About Naptop](../README.en.md)

In Naptop, press **Create** and choose a template. Drag a layer in the picture to move it, drag a corner to change its size, and set numbers in the column on the right. Every change is saved at once.

To put layers on top of a wallpaper that you have, such as one of Wallpaper Engine, a video or a web page, use that wallpaper, press **Adjust**, then **Add layer**.

![The Create page: a preview on the left, the list of layers and their options on the right](create-en.png)

The rest of this page is for those who want to go further with code. You need no other program, Notepad will do.

- [The files of a wallpaper](#the-files-of-a-wallpaper)
- [naptop.json: the layers](#naptopjson-the-layers)
- [Interaction](#interaction)
- [script.js: code that runs with the wallpaper](#scriptjs-code-that-runs-with-the-wallpaper)
- [Shader layers (.hlsl)](#shader-layers-hlsl)
- [Web pages](#web-pages)
- [Sharing](#sharing)

## The files of a wallpaper

Press **Edit code**. Naptop opens the folder of the wallpaper, and `script.js` or the file of the shader layer that is chosen.

| File | What it is for |
|---|---|
| `naptop.json` | The list of layers. The Create page reads and writes it too |
| `script.js` | Code that runs before every picture. You can do without it |
| `….hlsl` | Code that colors a **Shader** layer |
| `preview.jpg` | The picture in the library. Naptop takes a new one when you leave the page |

Save a file and the wallpaper follows within a second. If there is a mistake, what is running stays as it is, and Naptop shows the file, the line and the mistake below the preview.

The examples on this page share one wallpaper. To try them, choose the template **Empty**, press **Edit code**, open `naptop.json` in the folder that appears and replace everything in it with this:

```json
{
  "naptop": 1,
  "title": "Trying code",
  "layers": [
    { "name": "Back", "type": "color", "color": "#12122B", "color2": "#4A2A66", "angle": 160 },
    { "name": "Bars", "type": "bars", "x": 50, "y": 88, "width": 70, "size": 16 },
    { "name": "Clock", "type": "clock", "x": 50, "y": 42, "size": 18 },
    { "name": "Text", "type": "text", "text": "Hello", "x": 50, "y": 60, "size": 5 }
  ],
  "script": "script.js"
}
```

## naptop.json: the layers

The first layer lies at the back, the last one in front. There can be up to 32. Places and sizes are in per cent of the screen, so a wallpaper looks the same on every display.

Every layer has these:

| Name | Meaning | When it is missing |
|---|---|---|
| `name` | The name of the layer. No two may be the same | Required |
| `type` | The type of layer, from the table below | Required |
| `x`, `y` | Where its middle is. `0` is the left or upper edge, `100` the right or lower one | `50` |
| `size` | Its height, in per cent of the height of the screen. For text this is the size of the letters | Depends on the type |
| `rotation` | How far it is turned clockwise, in degrees | `0` |
| `opacity` | From `0` (see-through) to `100` | `100` |
| `visible` | `false` hides it | `true` |
| `react` | See [Interaction](#interaction) | Nothing |

Each type has more. In brackets is what counts when it is missing.

| `type` | What it is | Its own |
|---|---|---|
| `video`, `picture` | A video or picture, cropped to fill its box | `file`, `width` (100) |
| `color` | One color, or a change from one to another | `color`, `color2` (none), `angle` (0), `width` (100) |
| `clock` | A digital clock | `format`: `"24"` or `"12"`, `seconds` (false), `font`, `color` |
| `dial` | A clock with hands | `marks`: `"none"`, `"quarters"`, `"hours"` or `"minutes"`, `seconds` (true), `color` |
| `date` | The date | `format` (`"dddd, d MMMM"`), `font`, `color` |
| `text` | Text | `text`, `font`, `color` |
| `song` | The song that is playing, cut where it gets too long | `font`, `color` |
| `bars` | Sound bars in a row | `count` (48), `width` (60), `color` |
| `ring` | Sound bars in a circle | `count` (72), `height` (40), `color` |
| `particles` | Particles | `kind`: `"snow"`, `"rain"`, `"stars"` or `"fireflies"`, `amount` (50), `speed` (50), `color` |
| `shader` | A shader | `file`, `width` (100) |

- **Colors** look like `"#FFC48A"`.
- **`file`** is a file in the folder of the wallpaper, or a full path such as `"D:/Videos/sea.mp4"`. Use `/`, or write `\\` twice for each backslash.
- **`width`** is in per cent of the width of the screen.
- **`font`** is a font that is installed. To use one of your own, copy it into the folder of the wallpaper and give the name of the file, such as `"font": "MyFont.ttf"`.
- **The `format` of a date** is made of `d`, `dd` (day), `ddd`, `dddd` (day of the week), `M`, `MM`, `MMM`, `MMMM` (month), `yy` and `yyyy` (year). Text between two `'` stays as it is: `"'Today is' dddd"`.

## Interaction

`react` lists what changes a layer. The Create page offers all of this without code.

```json
{
  "name": "Dial", "type": "dial", "x": 82, "y": 24, "size": 26,
  "react": [
    { "to": "bass", "change": "size", "by": 15 },
    { "to": "mouse x", "change": "x", "by": -3 }
  ]
}
```

| Name | What to write |
|---|---|
| `to` | Sound: `"bass"`, `"mid"`, `"treble"`, `"volume"`. Mouse: `"mouse x"`, `"mouse y"`. Time: `"time of day"`, `"second"` |
| `change` | `"size"`, `"opacity"`, `"x"`, `"y"` or `"rotation"` |
| `by` | How many per cent to add when `to` is at its highest. Less than zero takes away. For `"rotation"`, `100` is one full turn |

With the mouse in the middle of the screen nothing is added, and at the opposite edge the layer goes the other way.

## script.js: code that runs with the wallpaper

Naptop calls the function `update()` before every picture. If the wallpaper has no script yet, **Edit code** makes one with short instructions in it.

| Name | What it has |
|---|---|
| `layer("name")` | A layer. You can read and change everything about it except for `name`, `type`, `file` and `react` |
| `audio` | `bass`, `mid`, `treble` and `volume` from 0 to 1. `bands` are 64 steps from low to high |
| `mouse` | `x`, `y` from -1 to 1, where 0 is the middle of the screen. `down` tells whether the left button is pressed |
| `time` | `hour`, `minute`, `second`, `day`, `month`, `year`, `weekday` (0 is Sunday). `passed` is how many seconds the wallpaper has been running |
| `song` | `title`, `artist`, `album`. `state` is `"playing"`, `"paused"` or `"stopped"` |

A clock that grows with the bass and has a warm color in the evening:

```js
const clock = layer("Clock");

export function update() {
  clock.size = 18 + audio.bass * 4;
  clock.color = time.hour >= 18 || time.hour < 6 ? "#FFC48A" : "#FFFFFF";
}
```

A greeting, or the title of the song while music plays:

```js
const text = layer("Text");

export function update() {
  if (song.state === "playing") text.text = "♪ " + song.title;
  else if (time.hour < 12) text.text = "Good morning";
  else if (time.hour < 18) text.text = "Good afternoon";
  else text.text = "Good evening";
}
```

Layers that drift away from the mouse, the near one more than the far one:

```js
let x = 0, y = 0;

export function update() {
  // Each picture goes only a part of the way, which makes it smooth.
  x += (mouse.x - x) * 0.08;
  y += (mouse.y - y) * 0.08;
  layer("Clock").x = 50 - x * 2;
  layer("Clock").y = 42 - y * 2;
  layer("Text").x = 50 - x * 4;
  layer("Text").y = 60 - y * 4;
}
```

A script has no console. To see a number, show it in a text layer:

```js
export function update() {
  layer("Text").text = "bass " + audio.bass.toFixed(2) + ", mouse " + mouse.x.toFixed(2);
}
```

A script can only change layers. It cannot read files, use the network or start programs. Naptop stops a script when one call of `update()` takes longer than a second.

## Shader layers (.hlsl)

A **Shader** layer is a function that colors every pixel. It runs on the graphics card. Press **Add layer**, choose **Shader**, then press **Edit code** to open its file.

`uv` is the place in the layer: `(0, 0)` is the upper left corner, `(1, 1)` the lower right one. The function returns a color and how solid it is, each number from 0 to 1.

| Name | What it has |
|---|---|
| `time` | How many seconds the wallpaper has been running |
| `screen` | Width and height of the screen in pixels |
| `mouse` | Where the mouse is, counted like `uv` |
| `sound[64]` | How loud it is, in 64 steps from low to high |
| `below(uv)` | The color of the layers under this one |

A band of light like an aurora:

```hlsl
float4 color(float2 uv) {
    float wave = sin(uv.x * 6 + time * 0.4) * 0.06 + sin(uv.x * 13 - time * 0.7) * 0.03;
    float light = exp(-abs(uv.y - 0.3 - wave) * 14) * (0.7 + 0.3 * sin(uv.x * 40 + time));
    float3 tone = lerp(float3(0.1, 0.9, 0.6), float3(0.5, 0.3, 1), saturate(uv.y * 1.6));
    return float4(tone, light);
}
```

A glow that follows the mouse and is brighter with the bass:

```hlsl
float4 color(float2 uv) {
    float2 way = (uv - mouse) * float2(screen.x / screen.y, 1);
    float light = exp(-dot(way, way) * 30) * (0.5 + 0.5 * sound[4]);
    return float4(1, 0.85, 0.6, light);
}
```

Squares out of everything below. When the layers lie on top of another wallpaper, `below(uv)` sees only the layers and not that wallpaper.

```hlsl
float4 color(float2 uv) {
    float2 count = float2(96, 54);
    return below((floor(uv * count) + 0.5) / count);
}
```

## Web pages

The template **Web page** makes a folder with three files: `index.html` is the page, `LivelyProperties.json` holds what appears under **Adjust** in Naptop, and `LivelyInfo.json` has the title and the author. This is the format of Lively Wallpaper, so the wallpaper opens in Lively as well.

Naptop calls these functions if the page has them:

| Function | When it is called |
|---|---|
| `livelyPropertyListener(name, value)` | When the page has opened, and whenever someone changes an option |
| `livelyAudioListener(levels)` | While the PC plays sound. `levels` are 128 numbers from 0 to 1, from low to high |
| `livelyCurrentTrack(data)` | When the song changes. `data` is JSON text with `Title`, `Artist` and `AlbumTitle`, or `null` |
| `livelyWallpaperPlaybackChanged(data)` | When the wallpaper rests or goes on. `data` is JSON text with `IsPaused` |

An example: the title of the song moves with the music, and the color behind it can be changed.

```html
<!doctype html>
<meta charset="utf-8">
<style>
  body { margin: 0; height: 100vh; display: grid; place-items: center; background: #12122b; color: #fff; font: 6vh "Segoe UI"; }
</style>
<div id="song">No music yet</div>
<script>
  const box = document.getElementById("song");

  function livelyPropertyListener(name, value) {
    if (name === "back") document.body.style.background = value;
  }

  function livelyAudioListener(levels) {
    box.style.transform = "scale(" + (1 + levels[4] * 0.2) + ")";
  }

  function livelyCurrentTrack(data) {
    const track = JSON.parse(data);
    box.textContent = track ? track.Title + " – " + track.Artist : "No music yet";
  }
</script>
```

Its `LivelyProperties.json`:

```json
{
  "back": { "type": "color", "text": "Background", "value": "#12122B" }
}
```

These types of options work: `slider`, `checkbox`, `dropdown`, `color`, `textbox`, `folderDropdown` and `label`.

- A page has no network, so copy libraries, fonts and pictures into its folder. If a wallpaper really needs the network, its user has to turn on **Let this wallpaper use the internet**.
- Where the page is transparent, the **Video behind it** shows through.
- Draw with `requestAnimationFrame`. Naptop keeps the speed that belongs to the graphics level.

## Sharing

**Save as a file to share** puts the wallpaper and the pictures, videos and fonts it uses into one `.naptop` file. Whoever gets it drags it into Naptop, and that is all. Only share pictures, videos and fonts that you are allowed to share.
