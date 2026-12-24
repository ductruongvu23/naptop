// Naptop calls color() for every pixel of this layer. Save this file and the wallpaper loads it again.
//
// uv is the place in the layer: (0, 0) at the top left corner, (1, 1) at the bottom right one.
// The result is a color and how solid it is, each number from 0 to 1. Where that is 0, the wallpaper
// behind it shows.
//
// You can use:
//   time        how many seconds the wallpaper has run
//   screen      width and height of the screen in pixels
//   mouse       where the mouse is, counted like uv
//   sound[64]   how loud 64 steps from low to high are, from 0 to 1
//   below(uv)   the color of the layers under this one, without the wallpaper behind them

float4 color(float2 uv) {
    // A light that rises from the bottom. The louder the bass, the higher it goes.
    float bass = sound[4];
    float wave = sin(uv.x * 9 + time) + sin(uv.x * 17 - time * 1.3);
    float high = 0.3 + 0.3 * bass + 0.04 * wave;
    float light = smoothstep(0, 1, 1 - (1 - uv.y) / high);
    return float4(0.36, 0.78, 1, 0.7 * light);
}
