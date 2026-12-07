#version 450
layout(location = 0) in vec2 fragUV;
layout(location = 1) in vec4 fragColor;

// Текстура из descriptor set (binding 0)
layout(set = 0, binding = 0) uniform sampler2D tex;

layout(location = 0) out vec4 outColor;

void main() {
    // fragColor — тон-множитель (белый = чистая текстура)
    outColor = texture(tex, fragUV) * fragColor;
}