// Vertex shader of the Vulkan backend: Renderer_GLES20's vertex shader with
// the MVP in a push constant. The matrix already flips Y for Vulkan's clip
// space (see `vulkan::projection`).
#version 450

layout(push_constant) uniform PushConstants {
    mat4 u_mvp;
} pc;

layout(location = 0) in vec2 a_pos;
layout(location = 1) in vec2 a_tex;
layout(location = 2) in vec4 a_col;

layout(location = 0) out vec2 v_tex;
layout(location = 1) out vec4 v_col;

void main()
{
    gl_Position = pc.u_mvp * vec4(a_pos.xy, 0.0, 1.0);
    v_tex       = a_tex;
    v_col       = a_col;
}
