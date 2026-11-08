// MiSTerStation: the picture inside a border, with an outer and an inner shadow
// Written for MiSTerStation from the behavior of Batocera's bundled shader
// of the same name (RetroArch-style single-file GLSL: the VERTEX and
// FRAGMENT parts are selected with a define). MiSTerStation does not run
// this file: video pictures get the same bands drawn as rectangles (see
// docs/porting/batocera-theme-rendering.md); the file is here so that the
// themes naming `:/shaders/border.glsl` find it.
#if defined(VERTEX)
#if __VERSION__ >= 130
#define COMPAT_VARYING out
#define COMPAT_ATTRIBUTE in
#else
#define COMPAT_VARYING varying
#define COMPAT_ATTRIBUTE attribute
#endif
uniform mat4 MVPMatrix;
COMPAT_ATTRIBUTE vec2 VertexCoord;
COMPAT_ATTRIBUTE vec2 TexCoord;
COMPAT_ATTRIBUTE vec4 COLOR;
COMPAT_VARYING vec2 v_tex;
COMPAT_VARYING vec2 v_pos;
COMPAT_VARYING vec4 v_col;
void main(void)
{
    gl_Position = MVPMatrix * vec4(VertexCoord.xy, 0.0, 1.0);
    v_tex = TexCoord;
    v_pos = VertexCoord.xy;
    v_col = COLOR;
}
#elif defined(FRAGMENT)
#if __VERSION__ >= 130
#define COMPAT_VARYING in
#define COMPAT_TEXTURE texture
out vec4 FragColor;
#else
#define COMPAT_VARYING varying
#define FragColor gl_FragColor
#define COMPAT_TEXTURE texture2D
#endif
#ifdef GL_ES
precision mediump float;
#endif
COMPAT_VARYING vec2 v_tex;
COMPAT_VARYING vec2 v_pos;
COMPAT_VARYING vec4 v_col;
uniform sampler2D u_tex;
uniform vec2 outputSize;
uniform vec2 outputOffset;
uniform float borderSize;
uniform vec4 borderColor;
uniform float innerShadowSize;
uniform vec4 innerShadowColor;
uniform float outerShadowSize;
uniform vec4 outerShadowColor;
uniform float saturation;
// below 1: a fraction of the quad's height
float pixels(float v)
{
    return v < 1.0 ? abs(outputSize.y) * v : v;
}
void main(void)
{
    vec2 size = abs(outputSize);
    float outer = pixels(outerShadowSize);
    float border = pixels(borderSize);
    float inner = pixels(innerShadowSize);
    // the picture moved inward by half the border and the outer shadow
    vec2 d = vec2(border / 2.0 + outer) / size;
    vec2 uv = vec2(v_tex.x / (1.0 - 2.0 * d.x) - d.x, v_tex.y * (1.0 + 2.0 * d.y) - d.y);
    vec4 c = COMPAT_TEXTURE(u_tex, uv);
    if (saturation != 1.0)
        c.rgb = mix(vec3(dot(c.rgb, vec3(0.34, 0.55, 0.11))), c.rgb, saturation);
    c *= v_col;
    // distance to the nearest edge of the quad (negative inside)
    vec2 q = abs(v_pos - outputOffset - size / 2.0) - size / 2.0;
    float dist = max(q.x, q.y);
    if (dist > 0.0)
        discard;
    if (outer > 0.0 && dist > -outer)
        c = vec4(outerShadowColor.rgb, outerShadowColor.a * (-dist / outer) * v_col.a);
    else if (dist > -(outer + border))
        c = vec4(borderColor.rgb, borderColor.a * v_col.a);
    else if (inner > 0.0 && dist > -(outer + border + inner))
        c = mix(c, innerShadowColor, innerShadowColor.a * (1.0 - (-dist - outer - border) / inner));
    FragColor = c;
}
#endif
