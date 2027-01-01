// ---- Threads: strings wound into turning tubes. Front and back cross and weave.

/// How much of a pixel a string covers that is `d` away, also when it is thinner than a pixel.
float strand(float d, float wide, float px) {
    float w = max(wide, 0.5 * px);
    return saturate((w - d) / px + 0.5) * wide / w;
}

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float px = 2 / res.y;
    float light_ = paper();
    float3 c = col[0].rgb * corner(1.25 - 0.40 * length(p - float2(0.4, -0.4)));
    c = root(c);                                  // as in `mix`
    float ang = lerp(-0.42, 0.20, pose);
    float2 q = float2(p.x * cos(ang) - p.y * sin(ang), p.x * sin(ang) + p.y * cos(ang));
    q.y -= lerp(0.0, 0.30, pose);
    const float N = 38;
    float2 go = float2(lean.x * cos(ang) - lean.y * sin(ang), lean.x * sin(ang) + lean.y * cos(ang)) * 0.06;
    for (int k = 0; k < 3; k++) {
        float f = k;
        float2 at = q - go * 0.5 * (f - 1);
        float x = at.x + f * 1.9;
        float2 s, co;
        sincos(float2(x * 1.15 + t * 0.17 + f, x * 1.9 - t * 0.23 + f * 2), s, co);
        float swing = 1 + 0.3 * energy + 0.30 * beat;
        float mid = (f - 1) * lerp(0.22, 0.34, pose) + swing * 0.24 * s.x;
        float half_h = 0.045 + 0.30 * sq(s.y) * lerp(1, 0.85, pose);
        float v = (at.y - mid) / half_h;
        float slope = swing * 0.276 * co.x + v * 0.60 * s.y * 1.9 * co.y;
        float flat_ = 1 / sqrt(1 + slope * slope);
        float edge = (1 - abs(v)) * half_h * flat_ / px + 0.5;
        if (edge <= 0) continue;
        float rim = clamp(v, -0.9995, 0.9995);
        float cs = sqrt(1 - rim * rim);
        float th = asin(rim);
        float turn = x * (1.5 + 0.3 * f) + t * 0.16 + 0.9 * s.x;
        float step_y = half_h * cs * 6.2831853 / N;      // from one string to the next
        for (int side = 0; side < 2; side++) {           // the back first
            float on = side ? th : 3.14159265 - th;
            float n = (on + turn) * N / 6.2831853;
            float d = abs(frac(n) - 0.5) * step_y * flat_;
            // Too close together to be told apart, they are an even tone.
            float half_w = (side ? 0.0027 : 0.0019) * (1 + 0.35 * light_);
            float gap = step_y * flat_;
            float a = strand(d, half_w, px);
            a = lerp(a, saturate(2 * half_w / max(gap, 1e-5)), smoothstep(3.0 * px, 1.5 * px, gap));
            a *= saturate(edge);
            float hue = 0.5 + 0.5 * sin(on + turn * 0.5 + f);
            float3 thread = lerp(col[1 + k].rgb, col[1 + (k + 1) % 3].rgb, hue);
            float lit = side ? 0.78 + 0.75 * pow(saturate(cos(on + 0.7)), 4) : 0.38;
            thread = lerp(thread * lit, lerp(col[0].rgb, thread * thread * 0.35 + thread * 0.55, side ? 1.0 : 0.55), light_);
            c = lerp(c, root(thread), a * (side ? 0.95 : 0.8));
        }
    }
    return finish(unroot(c) * lerp(1.0, lerp(0.9, 0.97, light_), pose), ring, i.pos);
}
