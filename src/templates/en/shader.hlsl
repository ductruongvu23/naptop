// Naptop calls color() for every pixel of this layer. Save this file and the wallpaper loads it again.
//
// uv is the place in the layer: (0, 0) at the top left corner, (1, 1) at the bottom right one.
// The result is a colour and how solid it is, each number from 0 to 1.
//
// You can use:
//   time        how many seconds the wallpaper has run
//   screen      width and height of the screen in pixels
//   mouse       where the mouse is, counted like uv
//   sound[64]   how loud 64 steps from low to high are, from 0 to 1
//   below(uv)   the colour of the layers under this one

float4 color(float2 uv) {
    // The layers below ripple like water. The louder the bass, the higher the waves.
    float bass = sound[4];
    float wave = sin(uv.x * 25 + time * 2) + sin(uv.x * 11 - time * 1.3);
    float3 c = below(uv + float2(0, wave * (0.004 + 0.012 * bass))).rgb;
    return float4(c + 0.02 * wave, 1);
}
