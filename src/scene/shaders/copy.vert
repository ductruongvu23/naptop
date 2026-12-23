uniform mat4 g_ModelViewProjectionMatrix;
attribute vec3 a_Position;
attribute vec2 a_TexCoord;
varying vec2 v_TexCoord;
varying vec3 v_Screen;
#if BEHIND
uniform mat4 g_EffectModelViewProjectionMatrix;
varying vec3 v_Place;
#endif

void main() {
    gl_Position = mul(vec4(a_Position, 1.0), g_ModelViewProjectionMatrix);
    v_Screen = gl_Position.xyw;
    v_Screen.y = -v_Screen.y;
    v_TexCoord = a_TexCoord;
#if BEHIND
    v_Place = mul(vec4(a_Position, 1.0), g_EffectModelViewProjectionMatrix).xyw;
    v_Place.y = -v_Place.y;
#endif
}
