# Tự tạo hình nền

[English](make-a-wallpaper.md) · [Về Naptop](../README.md)

Trong Naptop, bấm **Tự tạo** rồi chọn một mẫu. Kéo một lớp trên hình để dời, kéo góc để đổi cỡ, chỉnh số ở cột bên phải. Mọi thay đổi được lưu ngay.

Muốn đặt lớp lên một nền có sẵn, như nền của Wallpaper Engine, video hay trang web, thì dùng nền đó, bấm **Chỉnh** rồi **Thêm lớp**.

![Trang Tự tạo: bên trái là hình xem trước, bên phải là danh sách lớp và các mục chỉnh](create.png)

Từ đây trở xuống dành cho ai muốn sửa sâu hơn bằng mã. Không cần cài thêm gì, Notepad cũng dùng được.

- [Các file của một hình nền](#các-file-của-một-hình-nền)
- [naptop.json: danh sách lớp](#naptopjson-danh-sách-lớp)
- [Tương tác](#tương-tác)
- [script.js: mã chạy cùng hình nền](#scriptjs-mã-chạy-cùng-hình-nền)
- [Mã hình (.hlsl)](#mã-hình-hlsl)
- [Trang HTML](#trang-html)
- [Chia sẻ](#chia-sẻ)

## Các file của một hình nền

Bấm **Sửa bằng mã**. Naptop mở thư mục của hình nền, cùng `script.js` hoặc file của lớp mã hình đang chọn.

| File | Để làm gì |
|---|---|
| `naptop.json` | Danh sách các lớp. Trang Tự tạo cũng đọc và ghi file này |
| `script.js` | Mã chạy trước mỗi khung hình. Có cũng được, không có cũng được |
| `….hlsl` | Mã tô màu cho một lớp **Mã hình** |
| `preview.jpg` | Ảnh trong thư viện, Naptop tự chụp lại khi bạn rời trang |

Lưu file là hình nền đổi theo trong vòng 1 giây. Viết sai thì hình nền đang chạy vẫn giữ nguyên, và Naptop ghi tên file, số dòng cùng lỗi ở dưới hình xem trước.

Các ví dụ bên dưới dùng chung một hình nền. Muốn thử thì chọn mẫu **Nền trống**, bấm **Sửa bằng mã**, mở `naptop.json` trong thư mục vừa hiện ra rồi thay hết bằng đoạn này:

```json
{
  "naptop": 1,
  "title": "Thử mã",
  "layers": [
    { "name": "Nền", "type": "color", "color": "#12122B", "color2": "#4A2A66", "angle": 160 },
    { "name": "Thanh nhạc", "type": "bars", "x": 50, "y": 88, "width": 70, "size": 16 },
    { "name": "Đồng hồ", "type": "clock", "x": 50, "y": 42, "size": 18 },
    { "name": "Chữ", "type": "text", "text": "Chào bạn", "x": 50, "y": 60, "size": 5 }
  ],
  "script": "script.js"
}
```

## naptop.json: danh sách lớp

Lớp viết trước nằm phía sau, lớp viết sau nằm phía trước. Nhiều nhất là 32 lớp. Vị trí và cỡ tính bằng phần trăm màn hình, nên hình nền trông giống nhau trên mọi màn hình.

Lớp nào cũng có các mục này:

| Mục | Nghĩa | Khi không ghi |
|---|---|---|
| `name` | Tên lớp, không được trùng nhau | Bắt buộc có |
| `type` | Loại lớp, theo bảng dưới | Bắt buộc có |
| `x`, `y` | Chỗ đặt tâm của lớp. `0` là mép trái hoặc mép trên, `100` là mép phải hoặc mép dưới | `50` |
| `size` | Chiều cao, tính theo chiều cao màn hình. Với chữ thì đây là cỡ chữ | Tùy loại |
| `rotation` | Góc xoay theo chiều kim đồng hồ, tính bằng độ | `0` |
| `opacity` | Độ đậm, từ `0` (trong suốt) đến `100` | `100` |
| `visible` | `false` là ẩn | `true` |
| `react` | Xem phần [Tương tác](#tương-tác) | Không có |

Mỗi loại lớp có thêm mục riêng. Trong ngoặc là giá trị khi không ghi.

| `type` | Là gì | Mục riêng |
|---|---|---|
| `video`, `picture` | Video hoặc ảnh, cắt cho vừa khung | `file`, `width` (100) |
| `color` | Một màu, hoặc chuyển giữa hai màu | `color`, `color2` (không có), `angle` (0), `width` (100) |
| `clock` | Đồng hồ số | `format`: `"24"` hoặc `"12"`, `seconds` (false), `font`, `color` |
| `dial` | Đồng hồ kim | `marks`: `"none"`, `"quarters"`, `"hours"` hoặc `"minutes"`, `seconds` (true), `color` |
| `date` | Ngày | `format` (`"dddd, d MMMM"`), `font`, `color` |
| `text` | Chữ | `text`, `font`, `color` |
| `song` | Tên bài hát đang phát, dài quá thì được cắt bớt | `font`, `color` |
| `bars` | Thanh nhạc xếp hàng | `count` (48), `width` (60), `color` |
| `ring` | Thanh nhạc xếp vòng | `count` (72), `height` (40), `color` |
| `particles` | Hạt | `kind`: `"snow"`, `"rain"`, `"stars"` hoặc `"fireflies"`, `amount` (50), `speed` (50), `color` |
| `shader` | Mã hình | `file`, `width` (100) |

- **Màu** viết theo dạng `"#FFC48A"`.
- **`file`** là tên file trong thư mục của hình nền, hoặc đường dẫn đầy đủ như `"D:/Video/bien.mp4"`. Dùng dấu `/`, hoặc viết hai dấu `\\`.
- **`width`** tính theo chiều ngang màn hình.
- **`font`** là tên phông trong máy. Muốn dùng phông riêng thì chép file vào thư mục của hình nền rồi ghi tên file, ví dụ `"font": "PhongCuaToi.ttf"`.
- **`format` của ngày** ghép từ `d`, `dd` (ngày), `ddd`, `dddd` (thứ), `M`, `MM`, `MMM`, `MMMM` (tháng), `yy`, `yyyy` (năm). Chữ đặt giữa hai dấu `'` được giữ nguyên: `"'Hôm nay là' dddd"`.

## Tương tác

`react` là danh sách những thứ làm lớp thay đổi. Trang Tự tạo có đủ các mục này, không cần viết mã.

```json
{
  "name": "Đồng hồ kim", "type": "dial", "x": 82, "y": 24, "size": 26,
  "react": [
    { "to": "bass", "change": "size", "by": 15 },
    { "to": "mouse x", "change": "x", "by": -3 }
  ]
}
```

| Mục | Ghi gì |
|---|---|
| `to` | Âm thanh: `"bass"` (trầm), `"mid"`, `"treble"` (cao), `"volume"`. Chuột: `"mouse x"`, `"mouse y"`. Thời gian: `"time of day"`, `"second"` |
| `change` | `"size"`, `"opacity"`, `"x"`, `"y"` hoặc `"rotation"` |
| `by` | Thêm bao nhiêu phần trăm khi `to` ở mức cao nhất. Số âm là bớt đi. Với `"rotation"`, `100` là đúng một vòng |

Chuột ở giữa màn hình thì không thêm gì, ở mép bên kia thì thêm theo chiều ngược lại.

## script.js: mã chạy cùng hình nền

Naptop gọi hàm `update()` trước mỗi khung hình. Bấm **Sửa bằng mã** khi hình nền chưa có script thì Naptop tạo sẵn một file kèm hướng dẫn ngắn.

| Tên | Có gì |
|---|---|
| `layer("tên")` | Một lớp. Đọc và sửa được mọi mục của nó, trừ `name`, `type`, `file` và `react` |
| `audio` | `bass`, `mid`, `treble`, `volume` từ 0 đến 1. `bands` là 64 dải từ trầm đến cao |
| `mouse` | `x`, `y` từ -1 đến 1, 0 là giữa màn hình. `down` là đang nhấn chuột trái |
| `time` | `hour`, `minute`, `second`, `day`, `month`, `year`, `weekday` (0 là Chủ Nhật). `passed` là số giây hình nền đã chạy |
| `song` | `title`, `artist`, `album`. `state` là `"playing"`, `"paused"` hoặc `"stopped"` |

Đồng hồ to lên theo tiếng trầm, buổi tối đổi sang màu ấm:

```js
const clock = layer("Đồng hồ");

export function update() {
  clock.size = 18 + audio.bass * 4;
  clock.color = time.hour >= 18 || time.hour < 6 ? "#FFC48A" : "#FFFFFF";
}
```

Chào theo buổi, có nhạc thì hiện tên bài:

```js
const text = layer("Chữ");

export function update() {
  if (song.state === "playing") text.text = "♪ " + song.title;
  else if (time.hour < 11) text.text = "Chào buổi sáng";
  else if (time.hour < 18) text.text = "Chào buổi chiều";
  else text.text = "Chào buổi tối";
}
```

Các lớp trôi nhẹ ngược hướng chuột, lớp gần trôi nhiều hơn:

```js
let x = 0, y = 0;

export function update() {
  // Mỗi khung hình chỉ đi một phần quãng đường, nên chuyển động êm.
  x += (mouse.x - x) * 0.08;
  y += (mouse.y - y) * 0.08;
  layer("Đồng hồ").x = 50 - x * 2;
  layer("Đồng hồ").y = 42 - y * 2;
  layer("Chữ").x = 50 - x * 4;
  layer("Chữ").y = 60 - y * 4;
}
```

Script không có cửa sổ để in ra. Muốn xem một con số thì cho nó hiện trong một lớp chữ:

```js
export function update() {
  layer("Chữ").text = "trầm " + audio.bass.toFixed(2) + ", chuột " + mouse.x.toFixed(2);
}
```

Script chỉ sửa được các lớp. Nó không đọc file, không vào mạng và không mở chương trình khác. Một lần gọi `update()` lâu hơn 1 giây thì Naptop dừng script đó.

## Mã hình (.hlsl)

Lớp **Mã hình** là một hàm tô màu từng điểm ảnh, chạy trên card đồ họa. Bấm **Thêm lớp**, chọn **Mã hình**, rồi bấm **Sửa bằng mã** để mở file của nó.

`uv` là vị trí trong lớp: `(0, 0)` ở góc trên bên trái, `(1, 1)` ở góc dưới bên phải. Hàm trả về màu và độ đậm, mỗi số từ 0 đến 1.

| Tên | Có gì |
|---|---|
| `time` | Số giây hình nền đã chạy |
| `screen` | Bề ngang và bề cao màn hình, tính bằng điểm ảnh |
| `mouse` | Vị trí chuột, tính như `uv` |
| `sound[64]` | Độ to của 64 dải âm thanh từ trầm đến cao |
| `below(uv)` | Màu của các lớp nằm dưới lớp này |

Dải sáng như cực quang:

```hlsl
float4 color(float2 uv) {
    float wave = sin(uv.x * 6 + time * 0.4) * 0.06 + sin(uv.x * 13 - time * 0.7) * 0.03;
    float light = exp(-abs(uv.y - 0.3 - wave) * 14) * (0.7 + 0.3 * sin(uv.x * 40 + time));
    float3 tone = lerp(float3(0.1, 0.9, 0.6), float3(0.5, 0.3, 1), saturate(uv.y * 1.6));
    return float4(tone, light);
}
```

Quầng sáng đi theo chuột, sáng hơn khi có tiếng trầm:

```hlsl
float4 color(float2 uv) {
    float2 way = (uv - mouse) * float2(screen.x / screen.y, 1);
    float light = exp(-dot(way, way) * 30) * (0.5 + 0.5 * sound[4]);
    return float4(1, 0.85, 0.6, light);
}
```

Biến mọi lớp bên dưới thành ô vuông. Khi các lớp nằm trên một nền có sẵn, `below(uv)` chỉ thấy các lớp chứ không thấy nền đó.

```hlsl
float4 color(float2 uv) {
    float2 count = float2(96, 54);
    return below((floor(uv * count) + 0.5) / count);
}
```

## Trang HTML

Mẫu **Trang HTML** tạo một thư mục có ba file: `index.html` là trang, `LivelyProperties.json` là các mục hiện ở phần **Chỉnh** của Naptop, `LivelyInfo.json` là tên và tác giả. Đây là định dạng của Lively Wallpaper, nên hình nền cũng mở được bằng Lively.

Naptop gọi các hàm sau nếu trang có khai báo:

| Hàm | Được gọi khi |
|---|---|
| `livelyPropertyListener(name, value)` | Trang vừa mở, và mỗi khi người dùng đổi một mục |
| `livelyAudioListener(levels)` | Máy đang phát âm thanh. `levels` là 128 số từ 0 đến 1, từ trầm đến cao |
| `livelyCurrentTrack(data)` | Đổi bài hát. `data` là chuỗi JSON có `Title`, `Artist`, `AlbumTitle`, hoặc `null` |
| `livelyWallpaperPlaybackChanged(data)` | Hình nền nghỉ hoặc chạy lại. `data` là chuỗi JSON có `IsPaused` |

Ví dụ: tên bài hát phập phồng theo nhạc, đổi được màu nền.

```html
<!doctype html>
<meta charset="utf-8">
<style>
  body { margin: 0; height: 100vh; display: grid; place-items: center; background: #12122b; color: #fff; font: 6vh "Segoe UI"; }
</style>
<div id="song">Chưa có nhạc</div>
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
    box.textContent = track ? track.Title + " – " + track.Artist : "Chưa có nhạc";
  }
</script>
```

`LivelyProperties.json` của trang đó:

```json
{
  "back": { "type": "color", "text": "Màu nền", "value": "#12122B" }
}
```

Các loại mục dùng được: `slider`, `checkbox`, `dropdown`, `color`, `textbox`, `folderDropdown` và `label`.

- Trang không có mạng, nên hãy chép thư viện, phông và ảnh vào cùng thư mục. Hình nền thật sự cần mạng thì người dùng phải tự bật **Cho nền này dùng mạng**.
- Chỗ nào của trang trong suốt thì **Nền động phía sau** lộ ra ở đó.
- Vẽ bằng `requestAnimationFrame`. Naptop tự giữ tốc độ theo mức đồ họa.

## Chia sẻ

**Xuất file để chia sẻ** gói hình nền cùng ảnh, video và phông nó dùng thành một file `.naptop`. Người nhận kéo file đó vào Naptop là xong. Chỉ chia sẻ ảnh, video và phông mà bạn có quyền chia sẻ.
