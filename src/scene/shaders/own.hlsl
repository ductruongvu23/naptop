// What a shader of the wallpaper's author can use. Its own lines come after this.
cbuffer Numbers : register(b0) {
    float4x4 g_EffectTextureProjectionMatrix;
    float4 g_Color4;
    // Seconds since the start.
    float time;
    // Width and height of the screen in pixels.
    float2 screen;
    // Where the mouse is, as a uv of this layer.
    float2 mouse;
    // How loud it is from low to high, 0 to 1.
    float sound[64];
};
Texture2D below_picture : register(t0);
SamplerState below_smooth : register(s0);
struct Links { float4 at : SV_POSITION; float2 uv : TEXCOORD0; };

// What the layers under this one show at a place. Nothing of a wallpaper that they lie on top of.
float4 below(float2 uv) {
    uv = saturate(uv) * 2.0 - 1.0;
    float4 p = mul(float4(uv.x, -uv.y, 0.0, 1.0), g_EffectTextureProjectionMatrix);
    float2 at = p.xy / p.w * float2(0.5, -0.5) + 0.5;
    float4 c = below_picture.SampleLevel(below_smooth, at, 0);
    return float4(c.rgb / max(c.a, 0.001), c.a);
}
