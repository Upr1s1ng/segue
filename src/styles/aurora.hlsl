// ---- Aurora: curtains of light in folds. Where the cloth crowds together it shines.

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float3 back = col[0].rgb * (1.0 + 0.55 * smoothstep(-0.6, 1.3, p.y));
    float3 glow = 0;
    float veil = 0;
    for (int k = 0; k < 4; k++) {
        float f = k;
        float2 at = p - side(0.5 - f / 3);      // the low ones hang in front
        // Rays fan out from a point far above.
        float x = at.x * (0.80 + 0.10 * f) / (1 + 0.20 * (at.y + 1)) + f * 2.3 + lerp(0, 0.5, pose);
        float2 s, c;
        sincos(float2(x * 1.7 + t * 0.16 + f * 1.9, x * 3.9 - t * 0.27 + f * 0.7), s, c);
        float amp = 1 + 0.5 * energy + 0.60 * beat;
        float u = x + amp * (0.34 * s.x + 0.10 * s.y);
        float crowd = max(0.12, 1 + amp * (0.578 * c.x + 0.39 * c.y));
        float hem = lerp(0.62, 0.12, pose) - 0.27 * f + 0.20 * sin(x * 0.9 + t * 0.11 + f * 2.2) + 0.10 * s.x - 0.05 * s.y;
        float h = hem - at.y;
        float rays = noise(float2(u * 7, f * 9 + 0.5)) * 0.6 + noise(float2(u * 23, f * 5 + 0.5)) * 0.4;
        float tall = lerp(0.62, 0.48, pose) * (0.55 + 0.9 * noise(float2(u * 2.1, f * 3 + 0.5)));
        float a = smoothstep(-0.05, 0.07, h) * exp(-max(h, 0) / tall) * pow(crowd, 1.3) * (0.30 + 0.95 * rays);
        a *= 0.85 - 0.10 * f;
        a *= lerp(1, 0.30 + 0.70 * smoothstep(-1.5, 0.4, p.x), pose);
        float up = saturate(h / 1.1);
        float3 hue = lerp(lerp(col[1].rgb, col[2].rgb, smoothstep(0.05, 0.50, up + 0.06 * f)), col[3].rgb, smoothstep(0.30, 0.85, up + 0.08 * f));
        hue += 0.35 * hue * exp(-sq((h - 0.05) / 0.05));
        glow += hue * a;
        veil += a;
    }
    glow *= 1 + 0.35 * sound.x;
    float3 mixed = glow / max(veil, 1e-3);
    float3 dark = back * exp(-veil * 0.4) + glow * 0.95;
    float3 pale = lerp(back, mixed, 1 - exp(-veil * 1.25));
    return finish(lerp(dark, pale, paper()) * lerp(1.0, 0.92, pose), ring, i.pos);
}
