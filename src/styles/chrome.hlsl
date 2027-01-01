// ---- Liquid chrome: slow folds of metal that mirror a studio.

/// What the metal sees in a direction: 0 = floor, 1 = straight up.
float3 studio(float v, float side) {
    float3 cool = lerp(col[1].rgb, col[3].rgb, smoothstep(-0.7, 0.7, side));
    float3 c = lerp(cool * 0.8, col[0].rgb * lerp(0.6, 0.88, paper()), smoothstep(0.00, 0.17, v));
    c = lerp(c, cool * 0.45, smoothstep(0.14, 0.30, v));
    c = lerp(c, cool, smoothstep(0.26, 0.44, v));
    c = lerp(c, lerp(col[2].rgb, 1, 0.55), smoothstep(0.42, 0.50, v));      // the lit horizon
    c = lerp(c, col[0].rgb * 0.9, smoothstep(0.50, 0.60, v));               // and the dark wall right above
    c = lerp(c, lerp(cool, col[2].rgb, 0.35) * 0.8, smoothstep(0.60, 0.80, v));
    return lerp(c, 0.96, 0.85 * smoothstep(0.84, 0.95, v));
}

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float ang = lerp(0.70, 0.42, pose);
    float2 q = float2(p.x * cos(ang) - p.y * sin(ang), p.x * sin(ang) + p.y * cos(ang));
    q = q * float2(0.55, 1.05) * lerp(1.0, 0.85, pose) + float2(lerp(0.3, 1.0, pose), lerp(0.2, 0.7, pose));
    float2x2 j = { 0.55, 0, 0, 1.05 };             // how q changes with p
    float amp = 1 + 0.25 * energy + 0.08 * beat;
    float a = 0.50, w = 1.7;
    for (int k = 0; k < 3; k++) {
        float2 s, c;
        sincos(q.yx * w + float2(1.3 + k * 1.7 + t * (0.15 + 0.05 * k), 0.4 + k * 2.3 - t * (0.12 + 0.04 * k)), s, c);
        q += a * amp * s;
        j[0] += a * amp * w * c.x * j[1];
        j[1] += a * amp * w * c.y * j[0];
        a *= 0.50;
        w *= 1.60;
    }
    float2 g = float2(0.55 * cos(q.x * 1.3), 1.05 * cos(q.y * 3.1 + 0.8));
    float2 slope = g.x * j[0] + g.y * j[1];
    float3 n = normalize(float3(-slope * 0.62, 1));
    float v = 0.5 - 0.5 * n.y * 1.05 + 0.10 * n.x;
    float3 c = studio(saturate(v + 0.012 * lean.y - 0.008 * lean.x), n.x + 0.15 * lean.x);      // what it mirrors goes along
    c *= lerp(0.72 + 0.28 * n.z, 1, 0.6 * paper());
    float calm = lerp(1, lerp(0.60, 0.85, paper()) + lerp(0.40, 0.15, paper()) * smoothstep(-1.5, 0.4, p.x), pose);
    return finish(c * calm, ring, i.pos);
}
