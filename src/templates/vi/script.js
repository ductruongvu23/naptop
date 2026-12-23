// Naptop chạy hàm update() trước mỗi khung hình. Lưu file này là hình nền nạp lại ngay.
//
// Dùng được những thứ sau:
//   layer("tên")  một lớp của hình nền. Đọc và sửa được mọi mục của nó: x, y, size, color, opacity...
//   audio         bass, mid, treble, volume từ 0 đến 1, và bands là 64 dải từ trầm đến cao
//   mouse         x, y từ -1 đến 1 (0 là giữa màn hình), down là đang nhấn chuột trái
//   time          hour, minute, second, day, month, year, weekday (0 là Chủ Nhật),
//                 passed là số giây hình nền đã chạy
//   song          title, artist, album, state là "playing", "paused" hoặc "stopped"
//
// Ví dụ cho một lớp tên "Đồng hồ", viết vào giữa hai dấu ngoặc bên dưới:
//   const gio = layer("Đồng hồ");
//   gio.size = 18 + audio.bass * 4;
//   if (time.hour >= 18) gio.color = "#FFC48A";

export function update() {
}
