uniform vec4 g_Color4;
varying vec2 v_TexCoord;
varying vec4 v_Color;

void main() {
    float far = length(v_TexCoord);
#if KIND == 0
    float a = smoothstep(1.0, 0.35, far);
#elif KIND == 1
    // A drop is brightest where it falls to.
    float a = (1.0 - abs(v_TexCoord.x)) * smoothstep(-1.0, 0.9, v_TexCoord.y);
#else
    float glow = clamp(1.0 - far, 0.0, 1.0);
    float a = glow * glow * 0.45 + smoothstep(0.32, 0.12, far);
#endif
    gl_FragColor = vec4(g_Color4.rgb * v_Color.rgb, clamp(a, 0.0, 1.0) * v_Color.a * g_Color4.a);
}
