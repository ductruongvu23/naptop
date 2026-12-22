# Naptop

**Đưa video làm hình nền cho Windows. Khi bạn không nhìn thấy hình nền thì video tự nghỉ.**

[English](README.en.md) · [Tải về](#tải-về) · [Cách dùng](#cách-dùng) · [Khi nào video nghỉ](#khi-nào-video-nghỉ) · [Gặp trục trặc](#gặp-trục-trặc) · [Giấy phép](#giấy-phép)

![Cửa sổ Naptop với sáu ô hình nền, ô đang chạy có viền xanh và nhãn Đang phát](docs/naptop.png)

- **Nhẹ:** trên máy thử, hai màn hình cùng phát tốn khoảng 1% CPU và 68 MB RAM.
- **Tự nghỉ:** cửa sổ che kín, chơi game hoặc khóa máy thì video dừng và trả lại bộ nhớ cho máy.
- **Nhiều màn hình:** mỗi màn hình một video, hoặc dùng chung một video.
- **Riêng tư:** không có code kết nối mạng, không thu thập gì.
- **Mã nguồn mở:** viết bằng Rust, theo giấy phép MIT.

## Tải về

1. Tải `Naptop-Setup-….exe` ở [trang phát hành](../../releases/latest) rồi mở nó. Không cần quyền quản trị.
2. Windows có thể hiện bảng xanh "Windows protected your PC", vì Naptop chưa có chữ ký số. Bấm **More info** rồi **Run anyway**.

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" width="160" alt="Made with Slint"></picture></a>

### Máy cần có

- Windows 11, loại 64-bit cho máy Intel hoặc AMD. Windows 10 bản 22H2 cũng cài được, nhưng chưa ai thử trên máy thật.
- Đang dùng Wallpaper Engine hay Lively thì tắt nó trước. Hai app sẽ tranh nhau cùng một chỗ.
- Windows bản N cần cài thêm Media Feature Pack trong Settings, mục Optional features.

### Kiểm tra file tải về

Muốn chắc file đó được build từ đúng mã nguồn ở đây thì dùng [GitHub CLI](https://cli.github.com):

```
gh attestation verify Naptop-Setup-0.1.0.exe --repo ductruongvu23/naptop
```

## Cách dùng

### 1. Thêm video

<img src="docs/first.png" width="600" alt="Lần đầu mở Naptop: một khung lớn ghi Thả video vào đây và nút Chọn video">

Mở Naptop, kéo video thả vào cửa sổ hoặc bấm **Chọn video**. Video thành hình nền ngay. Những lần sau thì bấm **Thêm video** ở góc trên bên phải.

Đa số file `.mp4` (chuẩn H.264) chạy được luôn. File `.mov`, `.m4v`, `.wmv`, `.avi`, `.mkv` và `.webm` cũng thêm được, nếu Windows trên máy bạn giải mã được video bên trong. Naptop không phát tiếng.

### 2. Đổi hình nền

- Có nhiều màn hình thì chọn **Màn hình 1**, **Màn hình 2** hoặc **Cả hai** ở góc trên bên trái.
- Bấm vào một ô để dùng video đó. Ô **Hình nền Windows** đưa bạn về hình nền cũ.
- Rê chuột vào một ô rồi bấm dấu **✕** để bỏ video khỏi danh sách. File gốc vẫn còn nguyên.
- Dùng bàn phím cũng được: Tab để tới các ô, phím mũi tên để di chuyển, Enter để chọn, Delete để bỏ.

### 3. Tạm dừng hoặc tắt hẳn

<img src="docs/tray.svg" alt="Bấm chuột phải vào biểu tượng Naptop cạnh đồng hồ thì hiện ba mục: Mở Naptop, Tạm dừng, Thoát">

Đóng cửa sổ thì hình nền vẫn chạy. Naptop nằm ở biểu tượng cạnh đồng hồ: bấm chuột trái để mở lại cửa sổ, bấm chuột phải để **Tạm dừng** hoặc **Thoát**. Không thấy biểu tượng thì bấm dấu **^** trước.

Không muốn Naptop tự chạy khi mở máy thì tắt **Khởi động cùng Windows** ở góc dưới cửa sổ.

## Khi nào video nghỉ

| <img src="docs/playing.svg" alt="Nhìn thấy màn hình nền: biểu tượng phát"> | <img src="docs/covered.svg" alt="Hai cửa sổ chia đôi che kín màn hình: biểu tượng mặt trăng"> | <img src="docs/game.svg" alt="Game toàn màn hình: biểu tượng mặt trăng"> |
|:---:|:---:|:---:|
| **Nhìn thấy hình nền** | **Cửa sổ che kín màn hình** | **Game, phim toàn màn hình** |
| Video chạy | Màn hình đó nghỉ | Mọi màn hình nghỉ |

Khóa máy, tắt màn hình, đổi tài khoản Windows hoặc bấm **Tạm dừng** thì mọi màn hình cũng nghỉ.

Lúc nghỉ, khung hình cuối vẫn nằm yên trên màn hình. Nghỉ quá 10 giây thì Naptop đóng luôn bộ giải mã để trả bộ nhớ. Khi bạn nhìn thấy hình nền trở lại, video chạy tiếp từ đúng chỗ cũ trong chưa tới 1 giây.

### Tốn bao nhiêu

| | CPU | RAM | Card đồ họa | Bộ nhớ card đồ họa |
|---|---|---|---|---|
| Hai màn hình cùng phát | 1,1% | 68 MB | 4% | 145 MB |
| Cả hai màn hình nghỉ quá 10 giây | 0% | 23 MB | 0% | 0 MB |

Đo ngày 22/12/2026 trên laptop Core i7-13620H, RTX 5050, màn hình 1920×1080 và 1920×1200, mỗi màn hình một video H.264 1080p 30 hình/giây. Máy khác và video khác sẽ cho số khác.

## Gặp trục trặc

<img src="docs/error.png" width="600" alt="Naptop báo không thêm được canh-bien.mkv vì Windows chưa phát được video HEVC, và một ô ghi Không tìm thấy file">

| Bạn thấy | Cách xử lý |
|---|---|
| "Chưa phát được video HEVC", hoặc AV1, VP9 | Đổi video sang H.264, ví dụ bằng [HandBrake](https://handbrake.fr), rồi thêm lại. |
| "Không tìm thấy file" | File đã bị xóa, đổi tên hoặc dời chỗ. Trả nó về chỗ cũ rồi bấm vào ô đó. |
| Hình nền đứng yên | Xem bạn có đang **Tạm dừng** không, và có cửa sổ nào đang che kín hay mở toàn màn hình không. |
| Vẫn thấy hình nền của app khác | Tắt Wallpaper Engine hoặc Lively rồi mở lại Naptop. |
| "Thiếu Media Feature Pack" | Bạn đang dùng Windows bản N. Cài Media Feature Pack trong Settings, mục Optional features. |

Vẫn chưa được thì [báo lỗi ở đây](../../issues), kèm bản Windows và chuyện gì đã xảy ra.

## Riêng tư và an toàn

- Naptop không có code kết nối mạng và không thu thập gì.
- Nó chỉ nhớ đường dẫn tới video của bạn trong `HKCU\Software\Naptop`. Nó không chép, sửa hay xóa file video.
- Nó chạy bằng quyền của tài khoản thường và không nạp file DLL lạ nằm cạnh nó.
- Gỡ cài đặt thì xóa hết trừ video.

## Tự build

Cần [Rust](https://rustup.rs) và Visual Studio Build Tools (phần C++).

```
cargo build --release
```

File chạy nằm ở `target\release\naptop.exe`. Muốn làm file cài đặt thì cài thêm [Inno Setup 6](https://jrsoftware.org/isinfo.php), chạy `tools\licenses.ps1` rồi biên dịch `installer\naptop.iss`.

## Giấy phép

Naptop theo [giấy phép MIT](LICENSE). Bạn được dùng, sửa, chia sẻ và bán lại miễn phí, kể cả cho công việc. Chỉ cần giữ dòng bản quyền và nội dung giấy phép. Phần mềm không kèm bảo hành.

Naptop dùng thêm các thành phần sau, mỗi thứ có giấy phép riêng:

| Thành phần | Dùng để | Giấy phép |
|---|---|---|
| [Slint](https://slint.dev) | Vẽ giao diện | [Slint Royalty-free 2.0](https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md) |
| Thư viện chuẩn của Rust, [windows-rs](https://github.com/microsoft/windows-rs) và phần lớn thư viện còn lại | Nền tảng, gọi các tính năng của Windows | MIT hoặc Apache-2.0 |
| [winit](https://github.com/rust-windowing/winit) | Tạo cửa sổ, nhận chuột và phím | Apache-2.0 |
| [ICU4X](https://github.com/unicode-org/icu4x) | Xử lý chữ của các ngôn ngữ | Unicode-3.0 |
| [tiny-skia](https://github.com/linebender/tiny-skia) | Vẽ hình | BSD-3-Clause |
| `arrayref`, `slotmap`, `foldhash`, `clipboard-win`, `error-code` | Việc nhỏ bên trong | BSD-2-Clause, Zlib, BSL-1.0 |
| [Inno Setup](https://jrsoftware.org/isinfo.php) | Bộ cài đặt | [Inno Setup License](https://jrsoftware.org/files/is/license.txt) |

Tên và toàn văn giấy phép của từng thư viện nằm trong `THIRD-PARTY.txt`, có ở trang phát hành và trong thư mục app sau khi cài.

Muốn phát hành lại Naptop thì kèm theo `LICENSE` và `THIRD-PARTY.txt`, và để huy hiệu "Made with Slint" ở trang tải về.
