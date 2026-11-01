// MiSTerStation: a drop shadow of the image alpha, offset by `shadowOffset` pixels
// Written for MiSTerStation from the behavior of Batocera's bundled shader
// of the same name (RetroArch-style single-file GLSL: the VERTEX and
// FRAGMENT parts are selected with a define). The software renderer does
// not run this file: it applies the same effect natively (see
// docs/porting/batocera-theme-rendering.md).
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
COMPAT_VARYING vec4 v_col;
void main(void)
{
    gl_Position = MVPMatrix * vec4(VertexCoord.xy, 0.0, 1.0);
    v_tex = TexCoord;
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
COMPAT_VARYING vec4 v_col;
uniform sampler2D u_tex;
uniform vec2 textureSize;
uniform vec2 outputSize;
uniform float shadowOffset;
vec4 at(vec2 t)
{
    if (t.x < 0.0 || t.x > 1.0 || t.y < 0.0 || t.y > 1.0)
        return vec4(0.0);
    return COMPAT_TEXTURE(u_tex, t);
}
void main(void)
{
    float o = shadowOffset != 0.0 ? shadowOffset : 6.0;
    vec2 d = vec2(-o / outputSize.x, o / outputSize.y);
    vec2 t = vec2(v_tex.x / (1.0 + d.x), v_tex.y * (1.0 + d.y) - d.y);
    vec2 px = 1.0 / textureSize;
    float a = 0.0;
    for (float y = -1.0; y <= 1.0; y += 1.0)
        for (float x = -1.0; x <= 1.0; x += 1.0)
            a += at(t + d + vec2(x, y) * px).a;
    vec4 c = at(t);
    FragColor = vec4(c.rgb, min(1.0, c.a + a / 18.0)) * v_col;
}
#endif
