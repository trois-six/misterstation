// Batocera's pointwise screen shaders (grayscale.glsl, negative.glsl,
// scanlines.glsl) for the Vulkan backend, with the software renderer's
// results (`renderer::effects`): texels as the integers 0..=255 and the
// fixed-point weights written as k / 65536, so every product and sum is
// exact in 32-bit floats (see `vulkan/effects.rs`).
#version 450

// The region's pixels, copied from the frame (texel (0, 0) at `origin`).
layout(set = 0, binding = 0) uniform sampler2D u_copy;

layout(push_constant) uniform Effect {
    // grayscale: the colorize factors (1, or (c + 1) / 256) in rgb;
    // negative, scanlines: the saturation in 1/256 steps in x
    vec4 param;
    // the screen row counted from the bottom of the screen:
    // dot(window pixel, row.xy) + row.z
    vec4 row;
    // window pixel of the copy's texel (0, 0)
    ivec2 origin;
    // 0: grayscale, 1: negative, 2: scanlines
    int kind;
} pc;

layout(location = 0) out vec4 o_col;

// Batocera's saturation mix(gray, rgb, s) (weights 0.34, 0.55, 0.11) in the
// software renderer's 16-bit and 8-bit fixed point.
vec3 saturate_mix(vec3 c, float s)
{
    float gray = floor(dot(c, vec3(0.339996337890625, 0.5500030517578125, 0.1100006103515625)) + 0.5);
    return clamp(gray + floor((c - gray) * s), 0.0, 255.0);
}

void main()
{
    ivec2 p = ivec2(gl_FragCoord.xy);
    vec3 c = floor(texelFetch(u_copy, p - pc.origin, 0).rgb * 255.0 + 0.5);
    if (pc.kind == 0) {
        // luma (0.299, 0.587, 0.114 in 16-bit fixed point, rounded)
        float g = floor(dot(c, vec3(0.2989959716796875, 0.587005615234375, 0.1139984130859375)) + 0.5);
        c = floor(g * pc.param.rgb);
    } else {
        if (pc.kind == 1) {
            c = 255.0 - c;
        } else if (mod(dot(vec2(p), pc.row.xy) + pc.row.z, 2.0) < 0.5) {
            // every other row from the bottom of the screen
            c = floor(c * 0.5);
        }
        if (pc.param.x != 1.0) {
            c = saturate_mix(c, pc.param.x);
        }
    }
    o_col = vec4(c / 255.0, 1.0);
}
