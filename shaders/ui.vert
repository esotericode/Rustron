#version 450
// One instance is one shape. Everything on screen is drawn by this pair of shaders.
layout(location = 0) in vec4 rect;   // x, y, width, height in pixels
layout(location = 1) in vec4 a;      // meaning depends on the kind
layout(location = 2) in vec4 b;
layout(location = 3) in vec4 color;
layout(location = 4) in vec4 color2;
layout(location = 5) in vec4 clip;   // left, top, right, bottom in pixels
layout(location = 6) in uvec4 id;    // kind, glyph data, clip feather (float bits), unused
layout(set = 1, binding = 0) uniform Screen { vec2 size; };
layout(location = 0) out vec2 at;
layout(location = 1) flat out vec4 v_rect;
layout(location = 2) flat out vec4 v_a;
layout(location = 3) flat out vec4 v_b;
layout(location = 4) flat out vec4 v_color;
layout(location = 5) flat out vec4 v_color2;
layout(location = 6) flat out vec4 v_clip;
layout(location = 7) flat out uvec4 v_id;
void main() {
    vec2 corner = vec2(gl_VertexIndex & 1, (gl_VertexIndex >> 1) & 1);
    float pad = 1.0 + (id.x == 0u ? a.z : 0.0);
    at = mix(rect.xy - pad, rect.xy + rect.zw + pad, corner);
    at = clamp(at, clip.xy, max(clip.xy, clip.zw));
    vec2 ndc = at / size * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    v_rect = rect; v_a = a; v_b = b; v_color = color; v_color2 = color2; v_clip = clip; v_id = id;
}
