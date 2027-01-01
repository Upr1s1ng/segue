// ---- Fluted glass: every rib is a lens, and big soft lamps drift behind it.

/// `wide` is how much of the scene one pixel sees sideways: a lot near the edge of a rib.
float3 behind(float2 p, float wide) {
    float3 c = col[0].rgb * corner(1.1 - 0.3 * length(p - float2(0.3, -0.5)));
    [unroll] for (int k = 0; k < 3; k++) {
        float f = k;
        float2 lock = float2(0.62 * (f - 1), 0.30 - 0.42 * (k == 1));
        float2 desk = float2(0.35 + 0.60 * f, 0.75 - 0.52 * f);
        float2 at = lerp(lock, desk, pose) + (1 + 0.35 * energy) * 0.20 * float2(sin(t * 0.23 + f * 2.1), cos(t * 0.19 + f * 1.3)) + side(f / 2 - 1);
        float big = (0.92 - 0.10 * f) * lerp(1.0, 0.92, pose) * (1 + 0.16 * beat);
        float2 d = (p - at) / big;
        // Sharp on the upper side, melting away below, like a sun in haze.
        float r = length(d);
        float soft = lerp(0.10, 0.75, smoothstep(-0.6, 0.9, d.y + 0.4 * d.x));
        float see = wide * abs(d.x) / max(r, 1e-3) / big;
        float m = smoothstep(1.0 + 0.5 * see, 1.0 - soft - 0.5 * see, r);
        float3 hue = lerp(col[1 + (k + 1) % 3].rgb, col[1 + k].rgb, smoothstep(-0.9, 0.3, d.y));
        c = mix(c, hue * (1.05 + 0.25 * r * r), m * 0.93);
    }
    return c;
}

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float wide = lerp(0.118, 0.142, pose);
    float s = frac(p.x / wide + t * 0.14 / 6.2831853) * 2 - 1;       // -1..1 across a rib
    float px = 2 / res.y, lens = lerp(0.30, 0.24, pose);
    float bend = s * (0.55 + 0.45 * s * s);
    float see = px * (1 + (0.55 + 1.35 * s * s) * lens * 2 / wide);
    float y = p.y + 0.03 * s * s;
    float3 c = behind(float2(p.x + bend * lens, y), see);
    float seam = 0.5 - 0.5 * (1 - abs(s)) * wide / px;     // share of the next rib in this pixel
    [branch] if (seam > 0) c = mix(c, behind(float2(p.x - sign(s) * lens, y), see), seam);
    float round_ = sqrt(saturate(1 - 0.92 * s * s));
    c *= lerp(lerp(0.62, 0.84, paper()), 1.06, round_) * (1 - 0.10 * s);        // each rib is lit from the left
    c += c * lerp(0.45, 0.12, paper()) * exp(-sq((s + 0.55) / 0.16));
    return finish(c * lerp(1.0, lerp(0.86, 0.97, paper()), pose), ring, i.pos);
}
