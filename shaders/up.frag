#version 450
layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 result;
layout(set = 2, binding = 0) uniform sampler2D image;
void main() {
    vec2 h = 0.5 / vec2(textureSize(image, 0));
    vec3 s = texture(image, uv + vec2(-h.x * 2.0, 0.0)).rgb + texture(image, uv + vec2(h.x * 2.0, 0.0)).rgb;
    s += texture(image, uv + vec2(0.0, -h.y * 2.0)).rgb + texture(image, uv + vec2(0.0, h.y * 2.0)).rgb;
    s += (texture(image, uv + h).rgb + texture(image, uv - h).rgb) * 2.0;
    s += (texture(image, uv + vec2(h.x, -h.y)).rgb + texture(image, uv + vec2(-h.x, h.y)).rgb) * 2.0;
    result = vec4(s / 12.0, 1.0);
}
