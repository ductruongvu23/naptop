#include "naptop_shape.h"
uniform sampler2D g_Texture0;
// The part of the picture that is shown.
uniform vec4 naptop_Cut;
uniform float u_Turned; // {"material":"turned","default":0}

void main() {
    // Its colours are multiplied by its alpha, so that see-through pixels do not darken its edge.
    vec4 c = texSample2D(g_Texture0, mix(naptop_Cut.xy, naptop_Cut.zw, v_TexCoord));
    gl_FragColor = vec4(c.rgb / max(c.a, 0.002), c.a * g_Color4.a * edge(u_Turned));
}
