// Vertex shader of the Vulkan backend's screen effects: a quad covering
// the viewport (set to the effect region), from the vertex index alone
// (triangle strip of 4 vertices, no vertex buffer).
#version 450

void main()
{
    vec2 p = vec2(float(gl_VertexIndex >> 1), float(gl_VertexIndex & 1));
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
