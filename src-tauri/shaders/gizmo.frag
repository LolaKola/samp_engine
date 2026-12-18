#version 450

// Однотонный шейдер Gizmo: цвет приходит из push constants.
// Здесь намеренно нет sampler2D, поэтому текстуры сцены не влияют на оси и кольца.
layout(location = 1) in vec4 fragColor;
layout(location = 0) out vec4 outColor;

void main() {
    outColor = fragColor;
}
