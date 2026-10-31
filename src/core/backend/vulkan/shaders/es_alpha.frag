// Alpha textures (font atlases) are R8 images: the texel's red channel is
// its alpha. This yields ES's GL_LUMINANCE_ALPHA `(1, 1, 1, a) * v_col`.
#version 450

layout(set = 0, binding = 0) uniform sampler2D u_tex;

layout(location = 0) in vec2 v_tex;
layout(location = 1) in vec4 v_col;

layout(location = 0) out vec4 o_col;

void main()
{
    o_col = vec4(v_col.rgb, v_col.a * texture(u_tex, v_tex).r);
}
