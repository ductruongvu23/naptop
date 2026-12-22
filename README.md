# Naptop

[English](README.en.md)

Đưa video làm hình nền cho Windows. Khi bạn không nhìn thấy hình nền thì video tự nghỉ và trả lại bộ nhớ cho máy.

![Cửa sổ Naptop](docs/naptop.png)

## Tải về

1. Tải `Naptop-Setup-….exe` ở [trang phát hành](../../releases/latest) rồi mở nó. Không cần quyền quản trị.
2. Windows có thể hiện bảng xanh "Windows protected your PC", vì Naptop chưa có chữ ký số. Bấm **More info** rồi **Run anyway**.

Muốn chắc file đó được build từ đúng mã nguồn ở đây thì kiểm tra bằng [GitHub CLI](https://cli.github.com), thay `<chủ kho>` bằng tên tài khoản trong địa chỉ trang này:

```
gh attestation verify Naptop-Setup-0.1.0.exe --repo <chủ kho>/naptop
```

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png)](https://slint.dev)

### Máy cần có

- Windows 11, hoặc Windows 10 bản 22H2, loại 64-bit cho máy Intel hoặc AMD.
- Đang dùng Wallpaper Engine hay Lively thì tắt nó trước. Hai app sẽ tranh nhau cùng một chỗ.
- Windows bản N cần cài thêm Media Feature Pack trong Settings, mục Optional features.

## Cách dùng

- Bấm **Thêm video** hoặc kéo video thả vào cửa sổ. Video chạy ngay.
- Có nhiều màn hình thì chọn màn hình ở góc trên bên trái, mỗi màn hình một video hoặc dùng chung.
- Bấm ô **Hình nền Windows** để quay về hình nền cũ.
- Đóng cửa sổ thì hình nền vẫn chạy. Muốn tạm dừng hoặc tắt hẳn thì bấm chuột phải vào biểu tượng Naptop cạnh đồng hồ.

Video H.264 (đa số file `.mp4`) chạy được ngay. Chuẩn nào máy chưa giải mã được, thường là HEVC hoặc AV1, thì Naptop báo tên chuẩn đó. Naptop không phát tiếng.

## Khi nào video nghỉ

| Khi nào | Video |
|---|---|
| Cửa sổ che kín một màn hình, kể cả hai cửa sổ chia đôi | Màn hình đó dừng |
| Game hoặc phim toàn màn hình | Mọi màn hình dừng |
| Khóa máy, tắt màn hình, đổi tài khoản Windows | Mọi màn hình dừng |
| Bạn bấm **Tạm dừng** | Mọi màn hình dừng tới khi bạn bấm chạy tiếp |

Lúc dừng, khung hình cuối vẫn nằm yên trên màn hình. Dừng quá 10 giây thì Naptop đóng luôn bộ giải mã. Hết lý do dừng thì video chạy tiếp từ đúng chỗ cũ trong chưa tới 1 giây.

## Tốn bao nhiêu

| | CPU | RAM | Card đồ họa | Bộ nhớ card đồ họa |
|---|---|---|---|---|
| Hai màn hình cùng phát | 1,1% | 68 MB | 4% | 145 MB |
| Cả hai màn hình nghỉ quá 10 giây | 0% | 23 MB | 0% | 0 MB |

Đo ngày 22/12/2026 trên laptop Core i7-13620H, RTX 5050, màn hình 1920×1080 và 1920×1200, mỗi màn hình một video H.264 1080p 30 hình/giây. Máy khác và video khác sẽ cho số khác.

## Riêng tư

Naptop không có code kết nối mạng và không thu thập gì. Nó chỉ nhớ đường dẫn tới video của bạn trong `HKCU\Software\Naptop`, không chép, sửa hay xóa file video. Gỡ cài đặt thì xóa hết trừ video.

## Tự build

Cần [Rust](https://rustup.rs) và Visual Studio Build Tools (phần C++).

```
cargo build --release
```

File chạy nằm ở `target\release\naptop.exe`. Muốn làm file cài đặt thì cài thêm [Inno Setup 6](https://jrsoftware.org/isinfo.php), chạy `tools\licenses.ps1` rồi biên dịch `installer\naptop.iss`.

## Giấy phép

[MIT](LICENSE). Giấy phép của các thư viện nằm trong `THIRD-PARTY.txt` cạnh app sau khi cài.
