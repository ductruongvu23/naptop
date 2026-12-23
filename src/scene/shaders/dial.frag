#include "naptop_shape.h"
uniform float u_Marks; // {"material":"marks","default":12}
// Hour, minute and second as parts of a turn, less than 0 for a hand that is not there.
uniform vec3 u_Hands; // {"material":"hands","default":"0 0 0"}

float hand(vec2 p, float turn, float size, float r, float px) {
    vec2 way = vec2(sin(turn * 6.2831853), cos(turn * 6.2831853));
    return turn < 0.0 ? 0.0 : stroke(p, vec2(0.0, 0.0), way * size, r, px);
}

void main() {
    vec2 p = place();
    float px = pixel(p);
    float outer = naptop_Size.y * 0.5 - px;
    float all = 0.0;
    if (u_Marks > 0.5) {
        float i = floor(atan(p.x, p.y) / 6.2831853 * u_Marks + 0.5);
        float every = u_Marks > 12.5 ? 5.0 : (u_Marks > 4.5 ? 3.0 : 1.0);
        bool large = abs(mod(i + 0.5, every) - 0.5) < 0.1;
        float angle = i / u_Marks * 6.2831853;
        vec2 way = vec2(sin(angle), cos(angle));
        float r = outer * (large ? 0.011 : 0.006);
        all = stroke(p, way * (outer - r), way * outer * (large ? 0.88 : 0.93), r, px);
    }
    all = max(all, hand(p, u_Hands.x, outer * 0.5, outer * 0.022, px));
    all = max(all, hand(p, u_Hands.y, outer * 0.76, outer * 0.015, px));
    all = max(all, hand(p, u_Hands.z, outer * 0.84, outer * 0.006, px));
    all = max(all, hand(p, 0.0, 0.0, outer * 0.035, px));
    gl_FragColor = vec4(g_Color4.rgb, g_Color4.a * all);
}
