#version 450
layout(location = 0) out vec4 f_color;

layout(push_constant) uniform PC {
    mat4 invViewProj;
    vec4 camPos;
    vec4 viewport; // xy = размер
} pc;

float gridLine(vec2 p, float scale) {
    vec2 c = p / scale;
    vec2 g = abs(fract(c - 0.5) - 0.5) / fwidth(c);
    return 1.0 - min(min(g.x, g.y), 1.0);
}

void main() {
    vec2 ndc = (gl_FragCoord.xy / pc.viewport.xy) * 2.0 - 1.0;
    vec4 n = pc.invViewProj * vec4(ndc, 0.0, 1.0); n /= n.w;
    vec4 f = pc.invViewProj * vec4(ndc, 1.0, 1.0); f /= f.w;
    vec3 ro = n.xyz;
    vec3 rd = normalize(f.xyz - n.xyz);

    // Фон как в Blender + лёгкий градиент
    vec3 col = vec3(0.216, 0.216, 0.224) * (1.0 - 0.12 * (gl_FragCoord.y / pc.viewport.y));

    if (abs(rd.z) > 1e-6) {
        float t = -ro.z / rd.z; // плоскость Z = 0
        if (t > 0.0) {
            vec3 p = ro + rd * t;
            float dist = length(p - pc.camPos.xyz);
            float fade = exp(-dist * 0.012);

            float minor = gridLine(p.xy, 1.0) * 0.30;
            float major = gridLine(p.xy, 10.0) * 0.55;
            col = mix(col, vec3(0.38), max(minor, major) * fade);

            // Оси: X красная (y=0), Y зелёная (x=0)
            vec2 aw = fwidth(p.xy) * 1.5;
            float axX = 1.0 - min(abs(p.y) / max(aw.y, 1e-6), 1.0);
            float axY = 1.0 - min(abs(p.x) / max(aw.x, 1e-6), 1.0);
            col = mix(col, vec3(0.80, 0.25, 0.30), axX * fade);
            col = mix(col, vec3(0.35, 0.70, 0.30), axY * fade);
        }
    }
    f_color = vec4(col, 1.0);
}