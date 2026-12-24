#version 450
layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 result;
layout(set = 2, binding = 0) uniform sampler2D sharp;
layout(set = 2, binding = 1) uniform sampler2D blurred;
layout(set = 3, binding = 0) uniform Amount { float blur; float dark; };
void main() {
    vec3 c = mix(texture(sharp, uv).rgb, texture(blurred, uv).rgb, smoothstep(0.0, 0.7, blur)) * (1.0 - dark);
    float n = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    result = vec4(c + (n - 0.5) / 255.0, 1.0);
}
