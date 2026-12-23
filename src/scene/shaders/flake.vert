uniform mat4 g_ModelViewProjectionMatrix;
uniform vec4 g_RenderVar0;
// Units of the wallpaper for one pixel.
uniform float naptop_Pixel;
uniform float u_Size; // {"material":"size","default":1}
attribute vec3 a_Position;
attribute vec4 a_TexCoordVec4;
attribute vec4 a_Color;
attribute vec4 a_TexCoordVec4C1;
varying vec2 v_TexCoord;
varying vec4 v_Color;

void main() {
    // One that is smaller than a pixel would blink on its way. It gets paler instead.
    float size = a_TexCoordVec4.w * u_Size;
    float seen = max(size, naptop_Pixel * 1.6);
    vec2 along = vec2(0.0, 1.0);
    float more = 0.0;
#if TRAILRENDERER
    float speed = length(a_TexCoordVec4C1.xy);
    along = a_TexCoordVec4C1.xy / max(speed, 0.001);
    more = clamp(speed * g_RenderVar0.x, g_RenderVar0.z, g_RenderVar0.y) * u_Size;
#endif
    vec2 across = vec2(along.y, -along.x);
    v_TexCoord = a_TexCoordVec4.xy * 2.0 - 1.0;
    vec3 at = a_Position;
    at.xy += (across * v_TexCoord.x * seen + along * v_TexCoord.y * (seen + more)) * 0.5;
    gl_Position = mul(vec4(at, 1.0), g_ModelViewProjectionMatrix);
    v_Color = a_Color;
    v_Color.a *= size / seen;
}
