uniform sampler2D g_Texture0;
uniform vec4 g_Color4;
uniform vec4 naptop_Background;
varying vec2 v_TexCoord;
#if BEHIND
uniform sampler2D g_Texture1;
uniform vec4 g_Texture0Resolution;
varying vec3 v_Place;
#endif

void main() {
    float text = min(texSample2D(g_Texture0, v_TexCoord).r * g_Color4.a, 1.0);
    float back = naptop_Background.a * min(g_Color4.a, 1.0);
#if BEHIND
    // For effects Wallpaper Engine draws a text on a copy of the screen that has no alpha, one pixel
    // for each unit of the scene. The edges of the letters, one such pixel wide, get thinner from that.
    vec3 under = texSample2D(g_Texture1, v_Place.xy / v_Place.z * 0.5 + 0.5).rgb;
    under = mix(under, naptop_Background.rgb, naptop_Background.a);
    float edge = 1.0 / max(fwidth(v_TexCoord.x * g_Texture0Resolution.x), 1.0);
    float all = mix(text, text * text, edge);
    float part = mix(text, text * text * text, edge) / max(all, 0.0001);
    gl_FragColor = vec4(mix(under, g_Color4.rgb, part), all + back * (1.0 - text));
#else
    back *= 1.0 - text;
    float all = text + back;
    gl_FragColor = vec4((g_Color4.rgb * text + naptop_Background.rgb * back) / max(all, 0.0001), all);
#endif
}
