// ---- Night sky: the Milky Way turns around a pole, and in a rush the stars draw trails.

float2 rand2(float2 c) {
    float4 n = cells.Load(int3(int2(c) & 255, 0));
    float4 m = cells.Load(int3(int2(c.yx + 91) & 255, 0));
    return frac(float2(n.x + m.y * 0.37, n.w + m.z * 0.71));
}

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float px = 2 / res.y;
    float2 pole = float2(-0.5, 1.9);
    float2 d = p - pole;
    float a = -lerp(0.15, 0.75, pose) - t * 0.03, sa, ca;
    sincos(a, sa, ca);
    float2 q = float2(d.x * ca - d.y * sa, d.x * sa + d.y * ca);
    float2 dir = normalize(q);
    float2 go = float2(lean.x * ca - lean.y * sa, lean.x * sa + lean.y * ca) * 0.06;
    float2 along = float2(-dir.y, dir.x);
    // Dust in a band.
    float2 dust_at = q + go * 0.5;
    float band = dust_at.x * 0.55 + dust_at.y * 0.83 + 1.55;
    float2 z = dust_at * 1.3 + 40;
    float n1 = fbm(z, 4), n2 = fbm(z * 1.7 + 3 * n1 + 9, 4);
    float core = exp(-sq((band + 0.5 * (n1 - 0.5)) / 0.42));
    float lane = smoothstep(0.42, 0.62, n2) * exp(-sq((band + 0.35 * (n2 - 0.5)) / 0.20));
    float dust = core * (0.35 + 1.1 * smoothstep(0.25, 0.75, n1));
    float3 hue = lerp(col[1].rgb, col[2].rgb, smoothstep(0.35, 0.65, n2));
    hue = lerp(hue, col[3].rgb, 0.7 * core * core * smoothstep(0.35, 0.7, n1));
    float3 c = col[0].rgb * (1.1 + 0.6 * smoothstep(-0.8, 1.2, p.y)) + hue * dust * (0.55 + 0.35 * beat) * (1 - 0.75 * lane);
    // Stars: three sizes of cell, one star in some of them.
    float size = 0.055;
    float3 st = 0;
    for (int k = 0; k < 4; k++) {
        float2 g = (q - go * (k / 3.0 - 0.5)) / size + 60 + k * 17;      // the big ones are near
        float2 cell = floor(g);
        float2 r = rand2(cell + k * 31);
        float2 o = (g - cell - 0.5 - (r - 0.5) * 0.5) * size;
        float bright = frac(r.x * 7.3 + r.y * 3.1);
        float share = 0.35 + 0.45 * core;
        float on = frac(r.x * 13.7 + r.y * 5.9) < share ? 1 : 0;
        float rad = size * lerp(0.012, 0.035, bright * bright * bright);
        float real = max(rad, px * 0.7);
        float len = real + energy * size * 0.18;
        float2 m = float2(dot(o, along) / len, dot(o, dir) / real);
        float v = exp(-dot(m, m)) * sq(rad / real) * lerp(1, real / len, 0.6);
        st += on * v * (0.4 + 1.6 * bright) * (1 + 0.8 * beat) * lerp(1, lerp(col[1].rgb, col[3].rgb, r.y), 0.45);
        size *= 1.75;
    }
    c += st * lerp(1, 0.75, pose);
    return finish(c, ring, i.pos);
}
