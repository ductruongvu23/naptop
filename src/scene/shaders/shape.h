uniform vec4 g_Color4;
// In the units of the wallpaper.
uniform vec2 naptop_Size;
varying vec2 v_TexCoord;

// Seen from the middle of the layer, with y up.
vec2 place() {
    return (v_TexCoord - 0.5) * naptop_Size * vec2(1.0, -1.0);
}

// How far it is from one pixel to the next.
float pixel(vec2 p) {
    return max(length(vec2(dFdx(p.x), dFdy(p.x))), 0.00001);
}

// How much of a pixel is covered by a line from a to b with round ends and the radius r.
float stroke(vec2 p, vec2 a, vec2 b, float r, float px) {
    vec2 way = b - a;
    float t = clamp(dot(p - a, way) / max(dot(way, way), 0.000001), 0.0, 1.0);
    return clamp((r - length(p - a - way * t)) / px + 0.5, 0.0, 1.0);
}

// Less than 1 on the pixels at the edge of a layer that is turned. A straight edge needs nothing.
float edge(float turned) {
    vec2 uv = min(v_TexCoord, 1.0 - v_TexCoord);
    vec2 px = vec2(pixel(v_TexCoord.xy), pixel(v_TexCoord.yx));
    vec2 inside = uv / px;
    return turned > 0.5 ? clamp(min(inside.x, inside.y), 0.0, 1.0) : 1.0;
}
