# Naptop

**Hình nền động cho Windows. Khi bạn không nhìn thấy hình nền thì nó tự nghỉ.**

[English](README.en.md) · [Tải về](#tải-về) · [Cách dùng](#cách-dùng) · [Khi nào hình nền nghỉ](#khi-nào-hình-nền-nghỉ) · [Gặp trục trặc](#gặp-trục-trặc) · [Miễn trừ](#tương-thích-và-miễn-trừ) · [Giấy phép](#giấy-phép)

![Cửa sổ Naptop với sáu ô hình nền, ô đang chạy có viền xanh, nhãn Đang phát và nút Chỉnh](docs/naptop.png)

- **Ba loại nền:** video, nền hiệu ứng và trang web. Đồng hồ chạy theo giờ máy, hình chuyển động theo nhạc và theo chuột.
- **Dùng được nền có sẵn:** nền của Wallpaper Engine trên máy bạn, và file xuất từ Lively.
- **Tự tạo hình nền:** ghép đồng hồ, ngày, chữ, ảnh, video và thanh nhạc ngay trong app, hoặc đặt chúng lên một nền có sẵn. Biết code thì sửa sâu hơn được.
- **Nhẹ:** video 1080p tốn khoảng 40 MB RAM và chưa tới 1% CPU. Trong 16 nền hiệu ứng thật đã thử, nền nặng nhất tốn 2,5% CPU.
- **Tự nghỉ:** cửa sổ che kín, chơi game hoặc khóa máy thì hình nền dừng và trả lại bộ nhớ cho máy.
- **Nhiều màn hình:** mỗi màn hình một nền, hoặc dùng chung một nền.
- **Riêng tư:** không thu thập gì, không cần tài khoản.
- **Mã nguồn mở:** viết bằng Rust, theo giấy phép MIT.

## Tải về

1. Tải `Naptop-Setup-….exe` ở [trang phát hành](../../releases/latest) rồi mở nó. Không cần quyền quản trị.
2. Windows có thể hiện bảng xanh "Windows protected your PC", vì Naptop chưa có chữ ký số. Bấm **More info** rồi **Run anyway**.

Từ đó về sau Naptop tự báo khi có bản mới. Bấm **Cài bản mới** là xong, hình nền và cài đặt của bạn vẫn giữ nguyên.

### Máy cần có

- Windows 11, loại 64-bit cho máy Intel hoặc AMD. Windows 10 bản 22H2 cũng cài được, nhưng chưa ai thử trên máy thật.
- Đang dùng Wallpaper Engine hay Lively thì tắt nó trước. Hai app sẽ tranh nhau cùng một chỗ.
- Windows bản N cần cài thêm Media Feature Pack trong Settings, mục Optional features.

### Kiểm tra file tải về

Muốn chắc file đó được build từ đúng mã nguồn ở đây thì dùng [GitHub CLI](https://cli.github.com):

```
gh attestation verify Naptop-Setup-0.4.1.exe --repo ductruongvu23/naptop
```

## Cách dùng

### 1. Thêm hình nền

<img src="docs/first.png" width="600" alt="Lần đầu mở Naptop: một khung lớn ghi Thả hình nền vào đây và nút Chọn hình nền">

Mở Naptop, kéo file thả vào cửa sổ hoặc bấm **Chọn hình nền**. Hình nền chạy ngay. Những lần sau thì bấm **Thêm hình nền** ở góc trên bên phải.

| Bạn có | Naptop nhận |
|---|---|
| Video | `.mp4` chuẩn H.264 chạy được luôn. `.mov`, `.m4v`, `.wmv`, `.avi`, `.mkv` và `.webm` cũng được, nếu Windows trên máy bạn giải mã được video bên trong. |
| Nền của Wallpaper Engine | Naptop tự tìm trên máy. Bấm **Thêm hình nền**, đánh dấu những nền muốn dùng rồi bấm **Thêm**. |
| File `.pkg` của Wallpaper Engine | Kéo thả như một video. Có `project.json` nằm cạnh thì nền giữ đủ tên và các mục chỉnh. Chỉ có mỗi file `.pkg` thì nền vẫn chạy, nhưng mất các mục chỉnh của tác giả và có thể trông hơi khác. |
| Nền của Lively | File `.zip` xuất từ Lively. |
| Trang web | File `.html` trên máy. |
| Nền làm bằng Naptop | File `.naptop` mà người khác gửi cho bạn. |

<img src="docs/add.png" width="600" alt="Trang Thêm từ Wallpaper Engine: các nền tìm thấy trên máy, ba nền đang được đánh dấu, nút Thêm 3 nền">

Với nền của Wallpaper Engine, Naptop đọc file ngay tại chỗ, không chép và không sửa. Riêng file `.pkg` đứng một mình thì được chép vào thư mục của Naptop. Cả hai đều cần máy đang cài Wallpaper Engine. Nền 3D và nền dạng chương trình thì chưa chạy được.

Naptop không phát tiếng.

### 2. Đổi hình nền

- Có nhiều màn hình thì chọn **Màn hình 1**, **Màn hình 2** hoặc **Cả hai** ở góc trên bên trái.
- Bấm vào một ô để dùng nền đó. Ô **Hình nền Windows** đưa bạn về hình nền cũ.
- Rê chuột vào một ô rồi bấm dấu **✕** để bỏ nền khỏi thư viện. File gốc vẫn còn nguyên. Riêng nền nằm trong thư mục của Naptop thì app hỏi bạn muốn giữ file hay đưa vào Thùng rác. Các lớp bạn thêm lên nền đó cũng vào Thùng rác.
- Dùng bàn phím cũng được: Tab để tới các ô, phím mũi tên để di chuyển, Enter để chọn, Delete để bỏ.

### 3. Chỉnh từng nền

<img src="docs/adjust.png" width="600" alt="Bảng chỉnh của một nền: nút Thêm lớp, nền động phía sau, hiện giây, cỡ chữ, kiểu giờ, màu chữ">

Bấm **Chỉnh** trên ô đang chạy. Bạn đổi được những gì tác giả của nền cho phép, như màu, cỡ chữ hay kiểu giờ. Kéo tới đâu hình nền đổi tới đó.

- **Lớp phía trước:** bấm **Thêm lớp** để đặt đồng hồ, ngày, chữ, ảnh, thanh nhạc hay tuyết lên nền này. File của nền không bị sửa.
- **Nền động phía sau:** đặt video của bạn ở sau đồng hồ hoặc hiệu ứng.
- **Kiểu phủ:** phủ kín, hiện trọn hoặc kéo giãn.
- **Mức đồ họa:** cho riêng nền này nhẹ hơn hoặc đẹp hơn mức chung.
- **Card đồ họa:** máy có từ hai card trở lên thì chọn được card chạy riêng nền này.
- **Về mặc định:** bỏ mọi thay đổi, trừ các lớp bạn đã thêm.

### 4. Tự tạo hình nền

<img src="docs/create.png" width="600" alt="Trang Tự tạo: bên trái là hình xem trước với đồng hồ đang được chọn, bên phải là danh sách lớp và các mục chỉnh">

Bấm **Tự tạo** rồi chọn một mẫu. Kéo một lớp trên hình để dời, kéo góc để đổi cỡ, và chọn nó phản ứng với gì: âm trầm, chuột hay giờ trong ngày. Xong thì bấm **Dùng làm hình nền**, hoặc **Xuất file để chia sẻ** để gửi cho bạn bè.

Muốn sửa sâu hơn thì bấm **Sửa bằng mã**. Lưu file là hình nền đổi theo. Xem [hướng dẫn tự tạo hình nền](docs/tu-tao-hinh-nen.md).

### 5. Cài đặt

<img src="docs/settings.png" width="600" alt="Trang Cài đặt, mục Tài nguyên máy: card đồ họa, CPU tối đa, RAM tối đa và GPU tối đa">

Bấm **Cài đặt** ở góc dưới bên trái để đổi:

- **Đồ họa:** từ **Tiết kiệm** tới **Tối đa**, hoặc tự chọn tốc độ hình, độ nét và khử răng cưa. Mức có sẵn là **Cân bằng**, chạy 30 hình mỗi giây và tự giảm độ nét nếu card yếu. Quầng sáng rực của một số nền chỉ có ở **Đẹp** và **Tối đa**. Video luôn giữ nguyên bản.
- **Tài nguyên máy:** chọn card đồ họa chạy hình nền, và đặt mức CPU, RAM, GPU tối đa. CPU tính chung cho mọi nền. RAM và GPU tính cho từng nền hiệu ứng hoặc nền web: nền cần nhiều RAM hơn sẽ dừng, nền nặng sẽ vẽ ít hình hơn mỗi giây. Các lớp thêm lên một nền được tính như một nền hiệu ứng riêng. Video chỉ theo mức CPU. Trong nền web, mức GPU không làm chậm được video và hiệu ứng CSS của trang.
- **Khi nào dừng:** lúc có app toàn màn hình, lúc dùng pin.
- **Âm thanh:** có chuyển động theo nhạc hay không, và độ nhạy.
- **Chung:** khởi động cùng Windows, ngôn ngữ.
- **Cập nhật:** tự kiểm tra bản mới hoặc kiểm tra ngay.

### 6. Tạm dừng hoặc tắt hẳn

<img src="docs/tray.svg" alt="Bấm chuột phải vào biểu tượng Naptop cạnh đồng hồ thì hiện ba mục: Mở Naptop, Tạm dừng, Thoát">

Đóng cửa sổ thì hình nền vẫn chạy. Naptop nằm ở biểu tượng cạnh đồng hồ: bấm chuột trái để mở lại cửa sổ, bấm chuột phải để **Tạm dừng** hoặc **Thoát**. Không thấy biểu tượng thì bấm dấu **^** trước.

## Khi nào hình nền nghỉ

| <img src="docs/playing.svg" alt="Nhìn thấy màn hình nền: biểu tượng phát"> | <img src="docs/covered.svg" alt="Hai cửa sổ chia đôi che kín màn hình: biểu tượng mặt trăng"> | <img src="docs/game.svg" alt="Game toàn màn hình: biểu tượng mặt trăng"> |
|:---:|:---:|:---:|
| **Nhìn thấy hình nền** | **Cửa sổ che kín màn hình** | **Game, phim toàn màn hình** |
| Hình nền chạy | Màn hình đó nghỉ | Mọi màn hình nghỉ |

Khóa máy, tắt màn hình, đổi tài khoản Windows, bật Tiết kiệm pin hoặc bấm **Tạm dừng** thì mọi màn hình cũng nghỉ.

Lúc nghỉ, khung hình cuối vẫn nằm yên trên màn hình. Nghỉ quá 10 giây thì Naptop trả gần hết bộ nhớ cho máy. Khi bạn nhìn thấy hình nền trở lại, nó chạy tiếp từ chỗ cũ trong khoảng 1 giây.

### Tốn bao nhiêu

| | CPU | RAM | Card đồ họa | Bộ nhớ card đồ họa |
|---|---|---|---|---|
| Video 1080p, 24 tới 60 hình/giây | 0,3–1,0% | 37–53 MB | 6–13% | 68 MB |
| Video 4K, 30 hình/giây | 0,6% | 54 MB | 9% | 202 MB |
| Nền hiệu ứng: 16 nền thật của Wallpaper Engine | 0,3–2,5% | 23–127 MB, một nền 176 MB | 0–20% | 32–348 MB |
| Nền tự tạo | 0,1–0,8% | 20–47 MB | 0–13% | 20–65 MB |
| Nền web | 1% | 88 MB | 1% | 149 MB |
| Các lớp thêm lên một nền, cộng vào số của nền đó | 0–0,4% | 14–22 MB | 0–1% | 20–30 MB |
| Nghỉ quá 10 giây, loại nào cũng vậy | 0% | 7–15 MB | 0% | 0 MB |

Đo ngày 23 và 24/12/2026 trên laptop Core i7-13620H, RTX 5050, một màn hình 1920×1200, mức **Cân bằng**. Nền tốn 176 MB có nhiều video 4K bên trong. Máy khác và nền khác sẽ cho số khác.

## Gặp trục trặc

<img src="docs/error.png" width="600" alt="Naptop báo không dùng được canh-bien.mkv vì Windows chưa phát được video HEVC, và một ô ghi Không tìm thấy file">

| Bạn thấy | Cách xử lý |
|---|---|
| "Chưa phát được HEVC", AV1 hoặc VP9 | Đổi video sang H.264, ví dụ bằng [HandBrake](https://handbrake.fr), rồi thêm lại. |
| "Không tìm thấy file" | File đã bị xóa, đổi tên hoặc dời chỗ. Trả nó về chỗ cũ rồi bấm vào ô đó. |
| "Cần có Wallpaper Engine" | Nền này dùng file của Wallpaper Engine. Cài lại Wallpaper Engine rồi thêm lại. |
| "Thiếu nền gốc" | Nền này sửa từ một nền khác. Đăng ký nền gốc trên Steam, đợi tải xong rồi thêm lại. |
| Nền của Wallpaper Engine thiếu một hiệu ứng | Phần lớn hiệu ứng đã chạy được, nhưng chưa phải tất cả. [Báo cho mình](../../issues) tên nền đó. |
| "Không đủ RAM cho nền này" | Nền cần nhiều RAM hơn mức cho phép. Vào **Cài đặt**, mục **Tài nguyên máy**, tăng **RAM tối đa**. |
| Máy nóng hoặc quạt kêu | Vào **Cài đặt**, mục **Đồ họa**, chọn **Tiết kiệm**. Vẫn nóng thì giảm **CPU tối đa** và **GPU tối đa** ở mục **Tài nguyên máy**. |
| Hình nền đứng yên | Xem bạn có đang **Tạm dừng** không, và có cửa sổ nào đang che kín hay mở toàn màn hình không. |
| Vẫn thấy hình nền của app khác | Tắt Wallpaper Engine hoặc Lively rồi mở lại Naptop. |
| "Thiếu Media Feature Pack" | Bạn đang dùng Windows bản N. Cài Media Feature Pack trong Settings, mục Optional features. |

Vẫn chưa được thì [báo lỗi ở đây](../../issues), kèm bản Windows và chuyện gì đã xảy ra.

## Riêng tư và an toàn

- Naptop không thu thập gì. Mỗi ngày nó hỏi GitHub một lần xem có bản mới không, và bạn tắt được việc này trong **Cài đặt**.
- Nền hiệu ứng và mã đi kèm chạy trong một tiến trình bị khóa: không ra mạng, không đọc file khác, không mở chương trình.
- Nền web không ra mạng được, trừ khi bạn bật **Cho nền này dùng mạng** cho riêng nó.
- Nền web hiện bằng [WebView2](https://learn.microsoft.com/microsoft-edge/webview2/concepts/data-privacy) của Microsoft. Naptop đã tắt SmartScreen và việc gửi báo cáo lỗi của nó. WebView2 vẫn có thể gửi dữ liệu chẩn đoán cho Microsoft. Phần không bắt buộc thì theo mục **Diagnostics & feedback** trong Settings của Windows.
- Khi hình nền chuyển động theo nhạc, Naptop chỉ đo độ to nhỏ của tiếng máy đang phát. Nó không ghi âm và không dùng micro.
- Trước khi cài bản mới, Naptop so file tải về với mã kiểm tra trên GitHub. Không khớp thì xóa.
- Danh sách nền và cài đặt nằm trong `HKCU\Software\Naptop`. Nền tự tạo, nền giải nén và các lớp thêm lên nền khác nằm trong `%LOCALAPPDATA%\Naptop\Wallpapers`.
- Gỡ cài đặt thì Naptop hỏi bạn có muốn giữ các nền tự tạo không. Video và nền ở chỗ khác không bị đụng tới.

## Tự build

Cần [Rust](https://rustup.rs) và Visual Studio Build Tools (phần C++).

```
cargo build --release
```

File chạy nằm ở `target\release\naptop.exe`. Muốn làm file cài đặt thì cài thêm [Inno Setup 6](https://jrsoftware.org/isinfo.php), chạy `tools\licenses.ps1` rồi biên dịch `installer\naptop.iss`.

## Tương thích và miễn trừ

Naptop là dự án mã nguồn mở độc lập, không liên kết với Wallpaper Engine, Lively, Valve hay Microsoft và không được họ bảo trợ. Các tên đó thuộc về chủ của chúng, ở đây chỉ dùng để nói Naptop mở được những file nào.

- Phần chạy nền của Wallpaper Engine và Lively được viết từ đầu. Naptop không chứa mã hay file nào của hai app này, cũng không kèm hình nền của người khác.
- Naptop chỉ đọc nền đã có trên máy bạn. Nó không sửa các app kia, không vượt khóa bảo vệ nào và không tải hộ nền từ Steam.
- Nền của Wallpaper Engine vẫn cần Wallpaper Engine cài trên máy. Thích nền nào thì hãy ủng hộ người làm ra nó.

**Quyền với hình nền.** Hình nền bạn tải về vẫn thuộc về tác giả của nó. Mở và chia sẻ nền nào là do bạn chọn và chịu trách nhiệm. Hãy theo điều khoản của nơi bạn tải nền, và hỏi tác giả trước khi gửi nền của họ cho người khác. Khi xuất file để chia sẻ, chỉ đưa vào ảnh, video và phông mà bạn được phép chia sẻ.

**Không bảo hành.** Naptop miễn phí và được cung cấp nguyên trạng theo [giấy phép MIT](LICENSE). Trong phạm vi luật cho phép, người làm ra Naptop không chịu trách nhiệm về thiệt hại phát sinh từ việc dùng nó.

**Bạn là chủ của thứ được nhắc ở đây?** Nếu thấy có điều chưa ổn, hãy [báo cho mình](../../issues). Mình sẽ xem sớm, và sửa hoặc gỡ khi cần.

## Giấy phép

Naptop theo [giấy phép MIT](LICENSE). Bạn được dùng, sửa, chia sẻ và bán lại miễn phí, kể cả cho công việc. Chỉ cần giữ dòng bản quyền và nội dung giấy phép.

Naptop dùng thêm các thành phần sau, mỗi thứ có giấy phép riêng:

| Thành phần | Dùng để | Giấy phép |
|---|---|---|
| [Slint](https://slint.dev) | Vẽ giao diện | [Slint Royalty-free 2.0](https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md) |
| Thư viện chuẩn của Rust, [windows-rs](https://github.com/microsoft/windows-rs), [serde_json](https://github.com/serde-rs/json), [regex](https://github.com/rust-lang/regex), [flate2](https://github.com/rust-lang/flate2-rs) và phần lớn thư viện còn lại | Nền tảng, gọi các tính năng của Windows, đọc file | MIT hoặc Apache-2.0 |
| [QuickJS-ng](https://github.com/quickjs-ng/quickjs) và [rquickjs](https://github.com/DelSkayn/rquickjs) | Chạy mã của nền hiệu ứng | MIT |
| [lz4_flex](https://github.com/PSeitz/lz4_flex) và [webview2-com](https://github.com/wravery/webview2-rs) | Giải nén ảnh, hiện nền web | MIT |
| [Microsoft WebView2 Loader](https://www.nuget.org/packages/Microsoft.Web.WebView2) | Tìm WebView2 trên máy | BSD-3-Clause |
| [winit](https://github.com/rust-windowing/winit) | Tạo cửa sổ, nhận chuột và phím | Apache-2.0 |
| [ICU4X](https://github.com/unicode-org/icu4x) | Xử lý chữ của các ngôn ngữ | Unicode-3.0 |
| [tiny-skia](https://github.com/linebender/tiny-skia) | Vẽ hình | BSD-3-Clause |
| `arrayref`, `slotmap`, `foldhash`, `clipboard-win`, `error-code` | Việc nhỏ bên trong | BSD-2-Clause, Zlib, BSL-1.0 |
| [Inno Setup](https://jrsoftware.org/isinfo.php), bản dịch tiếng Việt của Memecoder | Bộ cài đặt | [Inno Setup License](https://jrsoftware.org/files/is/license.txt) |

Tên và toàn văn giấy phép của từng thư viện nằm trong `THIRD-PARTY.txt`, có ở trang phát hành và trong thư mục app sau khi cài.

Muốn phát hành lại Naptop thì kèm theo `LICENSE` và `THIRD-PARTY.txt`, và giữ huy hiệu "Made with Slint" trong mục **Giới thiệu** của app.
