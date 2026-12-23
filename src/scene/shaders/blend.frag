// [COMBO] {"combo":"BLENDMODE","default":0}
#include "common_blending.h"
uniform sampler2D g_Texture0;
uniform sampler2D g_Texture1; // {"default":"_rt_FullFrameBuffer"}
varying vec2 v_TexCoord;
varying vec3 v_Screen;

void main() {
    vec4 c = texSample2D(g_Texture0, v_TexCoord);
    vec3 behind = texSample2D(g_Texture1, v_Screen.xy / v_Screen.z * 0.5 + 0.5).rgb;
    gl_FragColor = vec4(ApplyBlending(BLENDMODE, behind, c.rgb, c.a), 1.0);
}
