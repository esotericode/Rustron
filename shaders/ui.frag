#version 450
layout(location = 0) in vec2 at;
layout(location = 1) flat in vec4 rect;
layout(location = 2) flat in vec4 a;
layout(location = 3) flat in vec4 b;
layout(location = 4) flat in vec4 color;
layout(location = 5) flat in vec4 color2;
layout(location = 6) flat in vec4 clip;
layout(location = 7) flat in uvec4 id;
layout(location = 0) out vec4 result;
// Three vec4 per curve: the three points at the light weight, then at the bold one.
layout(std430, set = 2, binding = 0) readonly buffer Curves { vec4 curves[]; };
// Per glyph: band counts, (start, count) per band, then curve numbers.
layout(std430, set = 2, binding = 1) readonly buffer Bands { uint bands[]; };

// Which of the two crossings of a curve with the axis count, from the signs of
// its points. This never divides by zero and never leaves gaps between curves.
uint roots(float y1, float y2, float y3) {
    uint shift = (y1 < 0.0 ? 1u : 0u) | (y2 < 0.0 ? 2u : 0u) | (y3 < 0.0 ? 4u : 0u);
    return (0x2E74u >> shift) & 0x0101u;
}
// Where the curve crosses y = 0, as x.
vec2 cross_at(vec2 p1, vec2 p2, vec2 p3) {
    vec2 q = p1 - p2 * 2.0 + p3;
    vec2 r = p1 - p2;
    float d = sqrt(max(r.y * r.y - q.y * p1.y, 0.0));
    vec2 t = abs(q.y) < 1.0 / 65536.0 ? vec2(p1.y * 0.5 / r.y) : vec2(r.y - d, r.y + d) / q.y;
    return (q.x * t - r.x * 2.0) * t + p1.x;
}
void curve(uint n, vec2 p, float bold, out vec2 p1, out vec2 p2, out vec2 p3) {
    vec4 c0 = curves[n * 3u], c1 = curves[n * 3u + 1u], c2 = curves[n * 3u + 2u];
    p1 = mix(c0.xy, c1.zw, bold) - p;
    p2 = mix(c0.zw, c2.xy, bold) - p;
    p3 = mix(c1.xy, c2.zw, bold) - p;
}
float glyph() {
    vec2 f = (at - rect.xy) / rect.zw;
    vec2 p = vec2(mix(a.x, a.z, f.x), mix(a.w, a.y, f.y));
    float bold = b.x, ppem = b.y;
    uint base = id.y;
    uint nh = bands[base] & 0xffffu, nv = bands[base] >> 16;
    vec2 g = (p - a.xy) / max(a.zw - a.xy, vec2(1e-6));
    uint h = uint(clamp(g.y * float(nh), 0.0, float(nh) - 1.0));
    uint v = uint(clamp(g.x * float(nv), 0.0, float(nv) - 1.0));
    float xcov = 0.0, xw = 0.0, ycov = 0.0, yw = 0.0;
    vec2 p1, p2, p3;
    uint start = bands[base + 1u + h * 2u], count = bands[base + 2u + h * 2u];
    for (uint i = 0u; i < count; i++) {
        curve(bands[start + i], p, bold, p1, p2, p3);
        uint code = roots(p1.y, p2.y, p3.y);
        if (code == 0u) continue;
        vec2 r = cross_at(p1, p2, p3) * ppem;
        if ((code & 1u) != 0u) { xcov += clamp(r.x + 0.5, 0.0, 1.0); xw = max(xw, clamp(1.0 - abs(r.x) * 2.0, 0.0, 1.0)); }
        if (code > 1u) { xcov -= clamp(r.y + 0.5, 0.0, 1.0); xw = max(xw, clamp(1.0 - abs(r.y) * 2.0, 0.0, 1.0)); }
    }
    uint at_v = base + 1u + (nh + v) * 2u;
    start = bands[at_v]; count = bands[at_v + 1u];
    for (uint i = 0u; i < count; i++) {
        curve(bands[start + i], p, bold, p1, p2, p3);
        uint code = roots(p1.x, p2.x, p3.x);
        if (code == 0u) continue;
        vec2 r = cross_at(p1.yx, p2.yx, p3.yx) * ppem;
        if ((code & 1u) != 0u) { ycov -= clamp(r.x + 0.5, 0.0, 1.0); yw = max(yw, clamp(1.0 - abs(r.x) * 2.0, 0.0, 1.0)); }
        if (code > 1u) { ycov += clamp(r.y + 0.5, 0.0, 1.0); yw = max(yw, clamp(1.0 - abs(r.y) * 2.0, 0.0, 1.0)); }
    }
    float both = abs(xcov * xw + ycov * yw) / max(xw + yw, 1.0 / 65536.0);
    return clamp(max(both, min(abs(xcov), abs(ycov))), 0.0, 1.0);
}
float box(vec2 p, vec2 half_size, float r) {
    vec2 q = abs(p) - half_size + r;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}
void main() {
    vec2 middle = rect.xy + rect.zw * 0.5;
    vec4 ink = color;
    float cover = 0.0;
    if (id.x == 1u) {
        cover = glyph();
    } else if (id.x == 0u) {
        // Box: radius, border, softness.
        float d = box(at - middle, rect.zw * 0.5, min(a.x, min(rect.z, rect.w) * 0.5));
        if (a.y > 0.0) d = abs(d + a.y * 0.5) - a.y * 0.5;
        if (a.z > 0.0) {
            float s = clamp(0.5 - d / (2.0 * a.z), 0.0, 1.0);
            cover = s * s * (3.0 - 2.0 * s);
        } else {
            cover = clamp(0.5 - d, 0.0, 1.0);
        }
        ink = mix(color, color2, clamp((at.y - rect.y) / max(rect.w, 1.0), 0.0, 1.0));
    } else if (id.x == 2u) {
        // Line with round ends.
        vec2 p = at - a.xy, l = a.zw - a.xy;
        float t = clamp(dot(p, l) / max(dot(l, l), 1e-6), 0.0, 1.0);
        cover = clamp(0.5 - (length(p - l * t) - b.x), 0.0, 1.0);
    } else if (id.x == 3u) {
        // Arc: center, radius, half width; direction of its middle; sin and cos of half its angle.
        vec2 p = at - a.xy;
        p = vec2(abs(p.x * b.y - p.y * b.x), dot(p, b.xy));
        float d = b.w * p.x > b.z * p.y ? length(p - a.z * b.zw) : abs(length(p) - a.z);
        cover = clamp(0.5 - (d - a.w), 0.0, 1.0);
    } else {
        // Glow: a soft ellipse.
        vec2 p = (at - middle) / (rect.zw * 0.5);
        float s = clamp(1.0 - dot(p, p), 0.0, 1.0);
        cover = s * s * s;
    }
    float feather = uintBitsToFloat(id.z);
    if (feather > 0.0) {
        cover *= clamp((at.y - clip.y) / feather, 0.0, 1.0) * clamp((clip.w - at.y) / feather, 0.0, 1.0);
    }
    ink.a *= cover;
    result = vec4(ink.rgb * ink.a, ink.a);
    if (id.x == 4u || a.z > 0.0 && id.x == 0u) {
        // A little noise hides the steps between the 256 shades of a TV.
        float n = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
        result.rgb += (n - 0.5) / 255.0 * step(0.0005, ink.a);
    }
}
