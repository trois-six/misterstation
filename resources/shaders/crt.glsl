// MiSTerStation: scanlines, an aperture mask and a gamma curve (no warp)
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
uniform vec2 outputSize;
void main(void)
{
    vec4 c = COMPAT_TEXTURE(u_tex, v_tex) * v_col;
    float line = 0.75 + 0.25 * cos(gl_FragCoord.y * 3.14159);
    float m = mod(gl_FragCoord.x, 3.0);
    vec3 mask = m < 1.0 ? vec3(1.0, 0.8, 0.8) : (m < 2.0 ? vec3(0.8, 1.0, 0.8) : vec3(0.8, 0.8, 1.0));
    FragColor = vec4(pow(c.rgb * line * mask, vec3(1.0 / 1.1)), c.a);
}
#endif
