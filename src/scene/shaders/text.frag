uniform sampler2D g_Texture0;
uniform vec4 g_Color4;
uniform vec4 naptop_Background;
varying vec2 v_TexCoord;

void main() {
    float text = texSample2D(g_Texture0, v_TexCoord).r;
    float back = naptop_Background.a * (1.0 - text);
    float all = text + back;
    gl_FragColor = vec4((g_Color4.rgb * text + naptop_Background.rgb * back) / max(all, 0.0001), g_Color4.a * all);
}
