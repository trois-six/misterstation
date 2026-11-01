// MiSTerStation: a box blur of radius `blur` texels (default 3)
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
uniform float blur;
void main(void)
{
    float r = blur > 0.0 ? blur : 3.0;
    vec2 px = 1.0 / textureSize;
    vec4 acc = vec4(0.0);
    float n = 0.0;
    for (float y = -3.0; y <= 3.0; y += 1.0)
        for (float x = -3.0; x <= 3.0; x += 1.0)
        {
            acc += COMPAT_TEXTURE(u_tex, v_tex + vec2(x, y) * px * r / 3.0);
            n += 1.0;
        }
    FragColor = acc / n * v_col;
}
#endif
