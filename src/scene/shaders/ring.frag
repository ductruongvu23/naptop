#include "naptop_shape.h"
uniform float u_Count; // {"material":"count","default":72}
// The longest bar in per cent of the way from the middle to the edge.
uniform float u_Height; // {"material":"height","default":40}
uniform float naptop_Levels[128];

void main() {
    vec2 p = place();
    float outer = naptop_Size.y * 0.5;
    float most = outer * u_Height / 100.0;
    float r = min(1.88 * (outer - most * 0.5) / u_Count, most * 0.5);
    // Bar 0 is at the top. Low sounds are there, high ones at the bottom, the same on both sides.
    float i = floor(fract(atan(p.x, p.y) / 6.2831853 + 1.0 + 0.5 / u_Count) * u_Count);
    float angle = i / u_Count * 6.2831853;
    vec2 way = vec2(sin(angle), cos(angle));
    float level = naptop_Levels[int(min(i, u_Count - i))];
    vec2 from = way * (outer - most + r);
    vec2 to = from + way * level * (most - r * 2.0);
    gl_FragColor = vec4(g_Color4.rgb, g_Color4.a * stroke(p, from, to, r, pixel(p)));
}
