// Naptop gọi hàm color() cho từng điểm ảnh của lớp này. Lưu file là hình nền nạp lại ngay.
//
// uv là vị trí trong lớp: (0, 0) ở góc trên bên trái, (1, 1) ở góc dưới bên phải.
// Kết quả là màu và độ đậm, mỗi số từ 0 đến 1.
//
// Dùng được những thứ sau:
//   time        số giây hình nền đã chạy
//   screen      bề ngang và bề cao màn hình, tính bằng điểm ảnh
//   mouse       vị trí chuột, tính như uv
//   sound[64]   độ to của 64 dải âm thanh từ trầm đến cao, từ 0 đến 1
//   below(uv)   màu của các lớp nằm dưới lớp này

float4 color(float2 uv) {
    // Các lớp bên dưới gợn như mặt nước, tiếng trầm càng to thì sóng càng cao.
    float bass = sound[4];
    float wave = sin(uv.x * 25 + time * 2) + sin(uv.x * 11 - time * 1.3);
    float3 c = below(uv + float2(0, wave * (0.004 + 0.012 * bass))).rgb;
    return float4(c + 0.02 * wave, 1);
}
