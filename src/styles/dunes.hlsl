// ---- Sand dunes from the air: long windward slopes, sharp crests, slip faces in shade, and ripples.

float rise(float2 q) {
    return q.y * 1.25 + 0.34 * sin(q.x * 1.0 + 0.5 * sin(q.y * 0.8)) + 0.13 * sin(q.x * 2.7 + q.y * 1.1) + 0.55 * noise(q * float2(0.55, 0.8) + 7) + 0.10 * noise(q * 2.0 + 31);
}

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float px = 2 / res.y;
    // Seen at a slant: further up is further away.
    p -= side(saturate(0.64 + 0.36 * p.y) - 0.5);
    float far = 1 / (1.42 + 0.80 * p.y);
    float2 q = float2(p.x * far * 0.95, -far * 2.5) + float2(lerp(0, 0.7, pose) + 0.18 * sin(t * 0.17), 20 + 0.12 * sin(t * 0.17));
    float a = lerp(-0.16, 0.14, pose);
    q = float2(q.x * cos(a) - q.y * sin(a), q.x * sin(a) + q.y * cos(a));
    const float e = 0.01;
    float h = rise(q);
    float2 g = float2(rise(q + float2(e, 0)) - h, rise(q + float2(0, e)) - h) / e;
    float s = frac(h);
    const float crest = 0.72;
    float w = length(g) * px * 1.6;               // of one pixel, in s
    float slip = smoothstep(crest - w, crest + w, s);
    float up = 1 - pow(saturate(1 - s / crest), 1.6);
    float2 dir = g / max(length(g), 1e-3);
    float sun = dot(dir, normalize(float2(0.75, 0.65)));
    float lit = 0.55 + 0.45 * sun;
    // Ripples only where the wind blows, finer than anything else and gone in the shade.
    float rip = sin(h * 95 + 5 * noise(q * 5 + 3) + t * 0.6);
    lit += (0.10 + 0.34 * beat) * rip * smoothstep(0.02, 0.35, s) * (1 - slip) * saturate(1.3 - w * 22);
    float3 lightc = lerp(col[2].rgb, col[3].rgb, saturate(lit * up * (1.15 + 0.25 * beat)));
    float3 wind = lerp(col[1].rgb, lightc, smoothstep(0.0, 0.75, up * 0.8 + 0.4 * lit - 0.1) * smoothstep(0, 0.12, s));
    float deep = saturate((s - crest) / (1 - crest));
    float3 shade = lerp(lerp(col[0].rgb, col[1].rgb, 0.18), col[1].rgb, deep * deep);
    float3 c = mix(wind, shade, slip);
    float rim = 0.014 + w;                        // as wide as a pixel at least, and then fainter
    c += col[3].rgb * 0.22 * (0.014 / rim) * exp(-sq((s - crest + 0.012) / rim)) * (1 - slip);
    c = lerp(c, lerp(col[3].rgb, col[2].rgb, 0.4), 0.80 * smoothstep(-0.1, -1.05, p.y));
    return finish(c * lerp(1.0, 0.90, pose), ring, i.pos);
}
