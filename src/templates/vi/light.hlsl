// Naptop gọi hàm color() cho từng điểm ảnh của lớp này. Lưu file là hình nền nạp lại ngay.
//
// uv là vị trí trong lớp: (0, 0) ở góc trên bên trái, (1, 1) ở góc dưới bên phải.
// Kết quả là màu và độ đậm, mỗi số từ 0 đến 1. Chỗ nào độ đậm là 0 thì thấy hình nền phía sau.
//
// Dùng được những thứ sau:
//   time        số giây hình nền đã chạy
//   screen      bề ngang và bề cao màn hình, tính bằng điểm ảnh
//   mouse       vị trí chuột, tính như uv
//   sound[64]   độ to của 64 dải âm thanh từ trầm đến cao, từ 0 đến 1
//   below(uv)   màu của các lớp nằm dưới lớp này, không tính hình nền phía sau

float4 color(float2 uv) {
    // Ánh sáng dâng lên từ cạnh dưới, tiếng trầm càng to thì càng cao.
    float bass = sound[4];
    float wave = sin(uv.x * 9 + time) + sin(uv.x * 17 - time * 1.3);
    float high = 0.3 + 0.3 * bass + 0.04 * wave;
    float light = smoothstep(0, 1, 1 - (1 - uv.y) / high);
    return float4(0.36, 0.78, 1, 0.7 * light);
}
