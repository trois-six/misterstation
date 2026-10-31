// Renderer_GLES20's fragment shader, for RGBA textures.
#version 450

layout(set = 0, binding = 0) uniform sampler2D u_tex;

layout(location = 0) in vec2 v_tex;
layout(location = 1) in vec4 v_col;

layout(location = 0) out vec4 o_col;

void main()
{
    o_col = texture(u_tex, v_tex) * v_col;
}
