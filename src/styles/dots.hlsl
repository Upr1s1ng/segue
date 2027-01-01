// ---- Dots: a grid whose dots swell and shrink. A lit ball on the lock screen, rolling waves on the desktop.

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float px = 2 / res.y;
    const float cell = 0.062;
    float a = 0.35, sa, ca;
    sincos(a, sa, ca);
    float2 q = float2(p.x * ca - p.y * sa, p.x * sa + p.y * ca) / cell;
    float2 id = floor(q);
    float2 m = (id + 0.5) * cell;
    m = float2(m.x * ca + m.y * sa, -m.x * sa + m.y * ca);   // the dot's middle on the screen
    m -= side(0.9);                                          // the shape floats in front of the grid
    float2 b = m / 0.80;
    float z = sqrt(saturate(1 - dot(b, b)));
    float ball = saturate(0.10 + 0.95 * dot(float3(b, z), normalize(float3(-0.5 + 0.4 * sin(t * 0.2), -0.6, 0.6)))) * step(dot(b, b), 1);
    float wave_ = 0.5 + 0.5 * sin(m.x * 1.5 + 1.6 * sin(m.y * 1.2 + t * 0.17) + t * 0.29);
    wave_ *= 0.5 + 0.5 * sin(m.y * 2.1 - m.x * 0.7 + t * 0.23 + 1);
    wave_ *= smoothstep(-1.7, 1.2, m.x + 0.6 * m.y);
    float v = lerp(ball, wave_, pose) * (1 + 0.2 * energy + 0.40 * beat);
    float rad = cell * (0.06 + 0.46 * sqrt(saturate(v)));
    float seen = max(rad, 0.7 * px);                         // a dot smaller than a pixel is a fainter one
    float e = seen - length(q - id - 0.5) * cell;
    float3 hue = lerp(lerp(col[3].rgb, col[1].rgb, smoothstep(0.05, 0.5, v)), col[2].rgb, smoothstep(0.45, 0.95, v));
    float3 c = mix(col[0].rgb, hue, saturate(e / px + 0.5) * sq(rad / seen) * lerp(0.35, 1, smoothstep(0, 0.2, v)));
    return finish(c, ring, i.pos);
}
