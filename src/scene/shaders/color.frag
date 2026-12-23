#include "naptop_shape.h"
uniform vec3 u_Second; // {"material":"color2","default":"0 0 0"}
// Where the second colour lies, seen from the middle.
uniform vec2 u_Way; // {"material":"way","default":"0 1"}
uniform float u_Turned; // {"material":"turned","default":0}

void main() {
    float t = clamp(dot(v_TexCoord - 0.5, u_Way) + 0.5, 0.0, 1.0);
    // Dark colours have few steps between them. A little noise hides where one ends.
    float noise = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    vec3 c = mix(g_Color4.rgb, u_Second, t) + (noise - 0.5) / 255.0;
    gl_FragColor = vec4(c, g_Color4.a * edge(u_Turned));
}
