# Naptop: app hình nền video cho Windows

Bản đặc tả, ngày 2026-12-22. Trạng thái: đã duyệt.

Tên Naptop ghép "nap" (chợp mắt) với "desktop": hình nền biết ngủ khi không ai nhìn.

## 1. Mục tiêu

Naptop biến một video trong máy thành hình nền động của Windows. App dành cho bạn và cho những người tải về từ GitHub.

App đạt yêu cầu khi:

- người mới đặt được video làm hình nền mà không cần đọc hướng dẫn;
- máy không chậm đi: ít CPU, ít RAM, và nhường máy khi có game;
- video tự dừng khi không ai nhìn thấy và tự chạy lại khi hình nền lộ ra;
- người dùng kiểm tra được là app an toàn: không nối mạng, không cần quyền admin, mã nguồn mở.

## 2. Phạm vi bản đầu

**Có**

- Thư viện video. Mỗi màn hình dùng một video riêng, hoặc nhiều màn hình dùng chung một video.
- Tự dừng và tự chạy lại.
- Khởi động cùng Windows.
- Giao diện tiếng Việt và tiếng Anh.
- File cài đặt trên GitHub.
- Windows 10 22H2 và Windows 11, máy 64-bit Intel hoặc AMD.

**Chưa có:** tiếng, danh sách phát, chọn kiểu co giãn, tự dừng khi dùng pin, tự cập nhật, máy ARM, kho video trên mạng.

## 3. App hoạt động thế nào

### 3.1 Đặt hình nền

- Người dùng thêm video bằng nút "Thêm video" hoặc kéo thả vào cửa sổ, được nhiều file một lúc. File đã có trong thư viện thì không thêm trùng.
- Thêm xong, video phát được đầu tiên trong số vừa thêm được dùng luôn cho màn hình đang chọn.
- Bấm vào một video trong thư viện là màn hình đang chọn đổi sang video đó. Nếu app đang tạm dừng thì nó chạy lại.
- Video phủ kín màn hình và giữ đúng tỉ lệ, phần thừa bị cắt đều hai phía. Video luôn tắt tiếng và lặp lại khi hết.
- Ô "Hình nền Windows" trả màn hình về hình nền thường.
- Bỏ một video khỏi thư viện thì màn hình nào đang dùng nó cũng quay về hình nền Windows.
- App chỉ nhớ đường dẫn. Nó không chép, sửa hay xóa file video.

### 3.2 Tự dừng và chạy lại

| Khi nào | App làm gì |
|---|---|
| Một màn hình bị che kín, kể cả bởi hai cửa sổ chia đôi | Dừng video ở màn hình đó, màn hình khác vẫn chạy |
| Có app toàn màn hình (game, phim) ở bất kỳ màn hình nào | Dừng mọi màn hình |
| Khóa máy, tắt màn hình, chuyển sang tài khoản Windows khác | Dừng mọi màn hình |
| Người dùng bấm "Tạm dừng" | Dừng mọi màn hình tới khi bấm chạy tiếp hoặc đổi video. Khởi động lại app thì hết tạm dừng |
| Đã dừng quá 10 giây, vì bất kỳ lý do nào ở trên | Nghỉ hẳn: đóng bộ giải mã, trả lại RAM và bộ nhớ card đồ họa |
| Hết lý do dừng | Chạy tiếp từ đúng chỗ đã dừng |

App dừng hoặc chạy lại trong vòng 1 giây kể từ lúc tình huống thay đổi.

- **Bị che kín** nghĩa là phần hình nền còn thấy được nhỏ hơn 1% vùng làm việc của màn hình (không tính thanh tác vụ). Chỉ cửa sổ đục mới tính là che. Cửa sổ thu nhỏ, trong suốt, hoặc nằm ở màn hình ảo khác thì không tính.
- **Toàn màn hình** nghĩa là cửa sổ đang dùng phủ cả màn hình, kể cả chỗ thanh tác vụ, và không phải cửa sổ thường được phóng to.

### 3.3 Mở, đóng, thoát

- Mở app thì hiện cửa sổ cài đặt. Mở lần nữa thì cửa sổ đang có được đưa lên trước.
- Đóng cửa sổ cài đặt thì hình nền vẫn chạy.
- Khi khởi động cùng Windows, app chỉ chạy phần nền, không hiện cửa sổ.
- Biểu tượng ở khay hệ thống có ba mục: mở Naptop, tạm dừng hoặc chạy tiếp, thoát. Thoát là tắt hẳn và về lại hình nền Windows.

## 4. Giao diện

![Bốn tình huống của giao diện](2026-12-22-naptop-ui.png)

- Cửa sổ mở ở cỡ 900×600, nhỏ nhất 640×480. Lưới video tự xếp lại theo bề rộng.
- Kiểu Fluent của Slint, thanh tiêu đề của Windows. Sáng, tối và màu nhấn theo Windows. Chỉ video có màu rực.
- **Hàng chọn màn hình:** màn hình chính là số 1, các màn hình khác đánh số tiếp từ trái sang phải. Nút cuối ghi "Cả hai" khi có hai màn hình và "Tất cả" khi có nhiều hơn. Máy có một màn hình thì hàng này ẩn.
- **Mỗi video:** ảnh thu nhỏ do Windows tạo, đứng yên, kèm tên file không có đuôi. Video đang dùng có viền màu nhấn và nhãn "Đang phát", "Đang nghỉ" hoặc "Đã tạm dừng". Video của màn hình khác có nhãn kèm số màn hình. Khi chọn "Cả hai" hoặc "Tất cả", mọi video đang dùng đều có viền.
- **Ô "Hình nền Windows":** hiện ảnh nền hiện tại của Windows, không dùng logo Microsoft.
- **Bỏ khỏi thư viện:** nút × khi rê chuột, hoặc phím Delete.
- **Tạm dừng tất cả:** nút này đổi thành "Chạy tiếp" khi app đang tạm dừng.
- **Bàn phím và trình đọc màn hình:** đi được mọi chỗ bằng Tab, phím mũi tên và Enter. Mọi nút đều có tên cho trình đọc màn hình.
- **Ngôn ngữ:** tiếng Việt nếu Windows đặt vùng Việt Nam hoặc hiển thị tiếng Việt, còn lại là tiếng Anh. Người dùng bấm nút đổi thì app nhớ lựa chọn đó.

## 5. Thiết kế kỹ thuật

### 5.1 Hai tiến trình từ một file exe

| Tiến trình | Lệnh | Việc |
|---|---|---|
| Phần nền | `naptop.exe --background` | Phát video, theo dõi cửa sổ, biểu tượng khay |
| Cửa sổ cài đặt | `naptop.exe` | Giao diện Slint, đóng là thoát hẳn |

Mỗi loại chỉ chạy một bản. Cửa sổ cài đặt mở lên mà chưa thấy phần nền thì tự khởi động phần nền.

Tách như vậy để giao diện không chiếm RAM khi không dùng tới.

### 5.2 Các khối mã

| Khối | Việc | Cần tới |
|---|---|---|
| `main` | Chọn vai trò, siết chỗ nạp DLL, giữ một bản chạy | |
| `coverage` | Từ hình chữ nhật của màn hình và các cửa sổ, tính còn thấy bao nhiêu phần | Không gì cả, hàm thuần |
| `state` | Quyết định một màn hình đang phát, dừng, nghỉ hẳn hay lỗi | Không gì cả, hàm thuần |
| `settings` | Thư viện, video của từng màn hình, ngôn ngữ, khởi động cùng Windows | Registry |
| `desktop` | Tìm chỗ sau icon, liệt kê màn hình và cửa sổ | Win32 |
| `player` | Phát một video trên một màn hình | Media Foundation, Direct3D 11, DirectComposition |
| `probe` | Thử xem file có phát được không, lấy ảnh thu nhỏ | Media Foundation, Windows Shell |
| `background` | Vòng lặp của phần nền: nhận sự kiện, hỏi `state`, điều khiển `player`, biểu tượng khay | Các khối trên |
| `ui` | Cửa sổ cài đặt | Slint, `settings`, `probe` |
| `text` | Chuỗi tiếng Việt và tiếng Anh | |

Thư viện ngoài chỉ gồm `windows`, `windows-registry` và `slint`, cộng công cụ lúc build để nhúng giao diện, biểu tượng và manifest.

### 5.3 Phát video

- Đọc video bằng `IMFSourceReader`, mỗi màn hình một luồng riêng và chỉ mở phần hình, nên không đụng tới âm thanh. Card đồ họa giải mã, cắt và co giãn từng khung vào swap chain của app, gắn vào một visual của DirectComposition. Cách đầu tiên là `IMFMediaEngineEx`, nhưng đo thật thì nó khựng 0,3–0,4 giây mỗi lần lặp, giữ kênh âm thanh mở và mất 1,4 giây để chạy lại.
- Mỗi màn hình có bộ phát riêng, chạy trên card đồ họa đang nối với màn hình đó để không phải chép hình giữa hai card.
- **Nghỉ hẳn:** nhớ vị trí đang phát, đóng bộ phát và thiết bị Direct3D, giữ lại khung hình cuối.
- **Chạy lại:** dựng bộ phát mới, tua tới gần vị trí đã nhớ (tua nhiều nhất 0,4 giây), và chỉ thay khung hình cũ khi khung mới đã sẵn sàng, để không chớp về hình nền tĩnh.

### 5.4 Đặt cửa sổ sau icon

- Gửi thông điệp `0x052C` cho cửa sổ `Progman`, rồi nhìn cây cửa sổ thật để biết Windows đang xếp kiểu nào. App không dựa vào số phiên bản Windows.
- **Windows 11 24H2 trở lên:** `WorkerW` là con của `Progman`, nằm dưới lớp icon. Cửa sổ của app là con của `WorkerW` này.
- **Bản cũ hơn:** `WorkerW` là cửa sổ riêng nằm sau lớp icon. Cửa sổ của app là con của nó.
- Không khớp kiểu nào thì app không tạo cửa sổ, để không bao giờ che mất icon.

### 5.5 Theo dõi cửa sổ

- App đăng ký nhận sự kiện của Windows: đổi cửa sổ đang dùng, thu nhỏ, kéo xong, hiện, ẩn, đóng, chuyển màn hình ảo. Riêng sự kiện đổi vị trí chỉ nghe từ cửa sổ đang dùng, vì nghe tất cả sẽ tốn CPU mỗi lần chuột di chuyển.
- Sự kiện dồn dập được gộp lại, tính nhiều nhất 4 lần mỗi giây. Không có sự kiện thì không tính.
- Khóa máy, tắt màn hình, đổi cấu hình màn hình và Explorer khởi động lại đều có thông báo riêng của Windows.

### 5.6 Hai tiến trình nói chuyện với nhau

- Cửa sổ cài đặt ghi vào registry rồi gửi thông điệp "đọc lại". Phần nền so với hiện tại và chỉ đổi chỗ khác.
- Khi đang mở, cửa sổ cài đặt hỏi trạng thái từng màn hình mỗi giây để cập nhật nhãn.
- Thông điệp không mang đường dẫn hay lệnh. Phần nền chỉ đọc cài đặt từ registry của chính người dùng.

### 5.7 Nơi lưu

```text
HKCU\Software\Naptop
    Library     REG_MULTI_SZ   đường dẫn các video, theo thứ tự thêm vào
    Language    REG_SZ         vi hoặc en, chỉ có khi người dùng đã bấm đổi
HKCU\Software\Naptop\Monitors
    <mã màn hình của Windows>   REG_SZ   đường dẫn video
HKCU\Software\Microsoft\Windows\CurrentVersion\Run
    Naptop      REG_SZ         "<đường dẫn>\naptop.exe" --background
```

Mã màn hình là đường dẫn thiết bị mà Windows cấp, nên rút ra cắm lại vẫn nhận đúng. App không lưu gì ở nơi khác.

## 6. Khi có lỗi

| Tình huống | App làm gì |
|---|---|
| Windows trên máy không giải mã được video | Không thêm vào thư viện. Báo tên file, chuẩn video và gợi ý dùng H.264 |
| File hỏng hoặc không phải video | Không thêm vào thư viện. Báo là không đọc được file |
| File trong thư viện bị xóa hoặc dời chỗ | Màn hình về hình nền Windows, ô ghi "Không tìm thấy file". File có lại thì bấm vào là dùng tiếp |
| Đang phát thì hỏng, ví dụ driver card đồ họa cập nhật | Dựng lại bộ phát, tối đa 3 lần trong 1 phút. Vẫn hỏng thì về hình nền Windows, ô ghi "Không phát được" kèm mã lỗi |
| Không tìm được chỗ sau icon | Cửa sổ cài đặt báo bản Windows này chưa được hỗ trợ, kèm số bản dựng để báo lỗi trên GitHub |
| Explorer khởi động lại | Gắn lại hình nền và biểu tượng khay |
| Cắm, rút, xoay hoặc đổi độ phân giải màn hình | Dựng lại hình nền theo màn hình mới, video đã chọn cho từng màn hình vẫn giữ |

## 7. Bảo mật

- Không có code kết nối mạng, không thu thập dữ liệu.
- Chạy với quyền người dùng thường, không bao giờ xin quyền admin.
- Chỉ nạp DLL theo tên từ thư mục hệ thống của Windows, nên DLL lạ nằm cạnh `naptop.exe` không được nạp.
- Code `unsafe` chỉ nằm ở các khối gọi thẳng Windows: `desktop`, `player`, `video`, `probe`, `background` và phần khởi động trong `main`.
- Bật cảnh báo lỗ hổng thư viện (Dependabot) của GitHub cho kho mã nguồn.

## 8. Phát hành

- **File cài đặt:** làm bằng Inno Setup, cài cho riêng người dùng vào `%LOCALAPPDATA%\Programs\Naptop`. Lần cài đầu có ô chọn "Khởi động cùng Windows", đánh dấu sẵn. Nâng cấp thì giữ nguyên lựa chọn đang có.
- **Gỡ cài đặt:** xóa app, mục khởi động cùng Windows và `HKCU\Software\Naptop`. File video còn nguyên.
- **Build:** đẩy tag `v*` lên thì GitHub Actions chạy test, build, đóng gói, tạo chứng nhận nguồn gốc và soạn sẵn bản phát hành ở dạng nháp. Chủ kho tự bấm công bố.
- **README** tiếng Việt và tiếng Anh, gồm: cách cài khi Windows cảnh báo app chưa ký số, cách kiểm tra chứng nhận nguồn gốc, nhắc tắt Wallpaper Engine hoặc Lively trước khi dùng, nhắc bản Windows N cần Media Feature Pack, và huy hiệu Slint mà giấy phép của Slint yêu cầu.
- **Giấy phép:** MIT.
- **Trước lần đẩy đầu tiên lên GitHub:** kiểm tra email trong lịch sử commit, vì kho công khai sẽ lộ email đó.
- **Ký số:** khi app đã phát hành và có người dùng thì nộp đơn xin SignPath Foundation ký miễn phí. Họ có thể từ chối.

## 9. Nghiệm thu

Đo trên máy của bạn (Core i7-13620H, RTX 5050 Laptop, màn hình 1920×1080 và 1920×1200, Windows 11 24H2), video H.264 1080p 30 hình/giây.

| Điều cần đạt | Mức | Đo được ngày 2026-12-22 |
|---|---|---|
| Đang phát | CPU dưới 2%, RAM dưới 150 MB mỗi video | Hai video cùng phát: CPU 1,12%, RAM 68 MB |
| Cả hai màn hình nghỉ hẳn | CPU 0%, GPU 0%, RAM dưới 50 MB, bộ nhớ card đồ họa dưới 100 MB | CPU 0%, GPU 0%, RAM 23 MB, bộ nhớ card đồ họa 0 MB |
| Dừng sau khi bị che, chạy lại sau khi lộ ra | Trong 1 giây, không chớp về hình nền tĩnh | Dừng sau 0,25 giây, hình chạy lại sau 0,3 đến 0,5 giây |
| Đóng cửa sổ cài đặt | Chỉ còn một tiến trình `naptop.exe` | Đạt |
| Kết nối mạng | Không có kết nối nào trong suốt lúc chạy | 0 kết nối ở mỗi lần đo |

RAM là cột Memory trong Task Manager. Để so sánh: Wallpaper Engine trên máy này giữ 867 MB bộ nhớ card đồ họa khi không dùng CPU (đo một lần, ngày 2026-12-22).

**Test tự động:** `coverage` (một cửa sổ, hai cửa sổ chia đôi, cửa sổ chồng nhau, nhiều màn hình), `state` (mọi dòng trong bảng 3.2 và giới hạn dựng lại 3 lần), phần cắt hình cho vừa màn hình, phần thư viện trong `settings`, cách chọn ngôn ngữ.

**Thử tay trên máy này:** thêm, đổi, bỏ video; bấm icon khi video đang chạy; phóng to, chia đôi, toàn màn hình; khóa máy, tắt màn hình; khởi động lại Explorer; rút và cắm màn hình; khởi động lại máy; cài, nâng cấp, gỡ.

**Windows 10:** thử trên máy ảo hoặc máy thật trước khi công bố bản đầu tiên.

## 10. Rủi ro và điều phải thử trước

Ba dòng đầu được thử bằng một bản nhỏ ngay ở bước đầu tiên, trước khi viết phần còn lại.

| Điều đang giả định | Nếu sai thì |
|---|---|
| Chế độ phát thẳng của Windows hiện được sau icon trên 24H2 | App tự đưa từng khung hình lên màn hình, như các app tương tự đang làm. CPU cao hơn một chút |
| Giữ được khung hình cuối sau khi đóng bộ phát, và RAM khi nghỉ dưới 50 MB | Báo lại bạn kèm số đo để chọn: chấp nhận tốn hơn, hay tách phần phát thành tiến trình riêng |
| Video lặp lại không khựng thấy rõ | Báo lại bạn kèm bản ghi để quyết định có đáng làm thêm không |
| Cách đặt cửa sổ sau icon không đổi | Đây là phần Microsoft không công bố. Bản cập nhật Windows lớn có thể buộc app phải ra bản sửa |
| Microsoft chưa đưa hình nền video vào bản Windows 11 chính thức | App vẫn dùng được, nhưng bớt lý do để người dùng Windows 11 cài |
