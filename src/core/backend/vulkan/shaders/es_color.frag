// `bindTexture(0)` (ES's 1x1 white texture): `white * v_col == v_col`.
#version 450

layout(location = 1) in vec4 v_col;

layout(location = 0) out vec4 o_col;

void main()
{
    o_col = v_col;
}
