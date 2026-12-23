#include "naptop_shape.h"
uniform float u_Count; // {"material":"count","default":48}
uniform float naptop_Levels[128];

void main() {
    vec2 p = v_TexCoord * naptop_Size;
    p.y = naptop_Size.y - p.y;
    float wide = naptop_Size.x / u_Count;
    int i = int(clamp(floor(p.x / wide), 0.0, u_Count - 1.0));
    float r = min(wide * 0.3, naptop_Size.y * 0.5);
    float x = (float(i) + 0.5) * wide;
    float top = r + naptop_Levels[i] * (naptop_Size.y - r * 2.0);
    gl_FragColor = vec4(g_Color4.rgb, g_Color4.a * stroke(p, vec2(x, r), vec2(x, top), r, pixel(p)));
}
