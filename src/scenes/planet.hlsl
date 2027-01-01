// ---- A planet rises behind its moon while the eye flies over the moon's ground.

/// Craters of one size as a slope. `q` lies flat on the ground.
float2 craters(float2 q, float size, float seed, float share) {
    float2 g = q / size + 40 + seed, slope = 0;
    float2 base = floor(g - 0.5);
    float round_ = 0.88 + 0.24 * noise(q / size * 4);               // no crater is a perfect circle
    [unroll] for (int k = 0; k < 4; k++) {
        float2 cell = base + float2(k & 1, k >> 1);
        float4 n = random(cell + seed * 7);
        float4 m = random(cell.yx + 53 + seed);
        if (frac(n.x * 5.3 + m.w * 3.1) > share) continue;
        float2 o = g - cell - 0.5 - (float2(n.y, m.z) - 0.5) * 0.7;
        float rad = lerp(0.18, 0.46, m.x * m.x), d = length(o) / rad * round_;
        // A bowl with a raised rim that runs out.
        float fall = d < 1 ? 1.7 * d * d * d * d : -1.5 * exp(-(d - 1) * 5.5) * saturate((1.9 - d) * 3);
        slope += o / (d * rad + 1e-4) * fall * smoothstep(0, 0.15, d);
    }
    return slope;
}

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float px = 2 / res.y, white = paper();

    // Around the moon, whose radius is 1, ahead and up. The eye keeps looking at the planet, and the ground rolls away.
    const float3 home = float3(0.10, 0.60, 6.2);
    const float big = 1.95;
    float a = lerp(-0.315, -0.10, pose), high = lerp(1.075, 1.27, pose), sa, ca;
    sincos(a, sa, ca);
    Eye e = eye(float3(lerp(0.16, -0.10, pose), high * ca, high * sa), home, lerp(0.0, 0.62, pose), lerp(1.45, 1.80, pose), lerp(0.018, 0.05, pose));
    p -= lerp(float2(0.10, 0.38), float2(0.80, 0.02), pose);
    float3 rd = ray(e, p);
    float3 sun = normalize(float3(-0.86, 0.30, -0.26));
    float warm = 1 + 0.9 * beat;

    // Sky.
    float2 far = rd.xy / max(rd.z, 0.2);
    float haze = fbm(far * 1.1 + 30, 4);
    float3 c = col[0].rgb * (1.0 + 0.5 * p.y * (1 - white)) + lerp(col[1].rgb, col[3].rgb, haze) * lerp(0.016, 0.10, white) * smoothstep(0.35, 0.75, haze);
    c += stars(far, px, 0.30) * lerp(col[3].rgb, 1, 0.6) * (1 - white) * (1 + 1.5 * beat);

    // The planet.
    float3 to_it = home - e.at;
    float b = dot(to_it, rd), off = sqrt(max(dot(to_it, to_it) - b * b, 0));
    float edge = px * b / e.zoom;
    float3 air = lerp(col[1].rgb, col[3].rgb, 0.45);
    float3 out_at = normalize(rd * b - to_it + 1e-5);
    float day_out = smoothstep(-0.35, 0.6, dot(out_at, sun));
    float glow = exp(-max(off - big, 0) * 5.0) * 0.30 + exp(-max(off - big, 0) * 26.0) * 1.2;
    c += air * glow * day_out * warm * lerp(1, 0.35, white);
    float cover = saturate((big - off) / edge + 0.5);
    [branch] if (cover > 0) {
        float3 n = (rd * (b - sqrt(max(big * big - off * off, 0))) - to_it) / big;
        float turn_ = 0.9 + 0.03 * t, st, ct;
        sincos(turn_, st, ct);
        float3 q = float3(n.x * ct + n.z * st, n.y * 0.93 - n.z * 0.36, n.z * ct - n.x * st);
        float land = fbm3(q * 2.3 + 11, 6);
        float3 bend = q * 2.7 + 31 + float3(1.5 * land, 0.9 * noise3(q * 3.7 + 5), 0);
        float cloud = fbm3(bend * float3(1, 2.1, 1), 6), thin = smoothstep(0.44, 0.66, cloud);
        float face = dot(n, sun), lit = smoothstep(-0.08, 0.75, face);
        float shore = smoothstep(0.505, 0.520, land), dry = noise3(q * 5.3 + 3);
        float3 sea = col[1].rgb * lerp(0.20, 0.62, smoothstep(0.34, 0.50, land));
        float3 ground = lerp(col[2].rgb * 0.55, lerp(col[2].rgb, col[3].rgb, 0.30) * 0.80, smoothstep(0.35, 0.70, dry + 0.9 * (land - 0.55)));
        ground = lerp(sea, ground, shore);
        float3 h = normalize(sun - rd);
        ground += (1 - shore) * (1 - thin) * lerp(col[3].rgb, 1, 0.3) * 0.55 * pow(saturate(dot(n, h)), 34);
        float caps = smoothstep(0.86, 0.95, abs(q.y) + 0.30 * (land - 0.5));
        float white_ = max(thin * thin * (0.5 + 0.5 * thin), 0.9 * caps);
        ground = lerp(ground * (1 - 0.35 * thin), lerp(col[3].rgb, 1, 0.6), white_ * 0.95);
        float3 body = ground * lit * lerp(1.25, 1.0, white);
        // The rim is air, and the last of the day is warm.
        float rim = 1 - saturate(-dot(n, rd));
        body += air * (0.07 + 1.10 * pow(rim, 3.0)) * smoothstep(-0.12, 0.45, face) * warm;
        body *= lerp(1, lerp(col[3].rgb, float3(1.25, 0.85, 0.6), 0.6), (1 - white) * exp(-sq((face - 0.04) / 0.12)) * 0.6);
        // Lamps where it is night.
        float lamps = shore * (1 - white_) * smoothstep(0.02, -0.14, face) * smoothstep(0.62, 0.84, noise3(q * 62)) * smoothstep(0.46, 0.70, noise3(q * 9 + 3));
        body += (1 + 0.8 * night()) * lamps * lerp(col[3].rgb, float3(1, 0.72, 0.38), 0.6) * 0.45 * warm * (1 - white);
        body += lerp(0.012 * col[1].rgb, col[0].rgb * 0.94, white) * (1 - lit);
        c = lerp(c, body, cover);
    }

    // The moon below.
    float bm = -dot(e.at, rd), dm = sqrt(max(dot(e.at, e.at) - bm * bm, 0));
    float cm = bm > 0 ? saturate((1 - dm) / (px * bm / e.zoom) + 0.5) : 0;
    [branch] if (cm > 0) {
        float s = bm - sqrt(max(1 - dm * dm, 0));
        float3 n = normalize(e.at + rd * s);
        float2 q = n.xz;
        float one = px * s / e.zoom / max(-dot(n, rd), 0.06);        // what a pixel covers on the ground
        float2 slope = 0;
        slope += craters(q, 0.34, 3, 0.26) * 0.26;
        slope += craters(q, 0.13, 5, 0.50) * 0.36 * saturate(1.6 - one * 24);
        slope += craters(q, 0.05, 9, 0.60) * 0.40 * saturate(1.6 - one * 60);
        slope += craters(q, 0.019, 13, 0.65) * 0.40 * saturate(1.6 - one * 160);
        float mare = fbm(q * 5 + 9, 4);
        float2 rough = float2(noise(q * 90) - noise(q * 90 + float2(0.6, 0)), noise(q * 90 + 31) - noise(q * 90 + float2(31, 31.6)));
        slope += rough * 0.35 * saturate(1.5 - one * 90);
        slope += float2(noise(q * 14) - noise(q * 14 + float2(0.5, 0)), noise(q * 14) - noise(q * 14 + float2(0, 0.5))) * 1.1;
        float3 m = normalize(n - float3(slope.x, 0, slope.y) * 0.42);
        float lit = saturate(dot(m, sun) * 2.1) * smoothstep(-0.06, 0.10, dot(n, sun));
        float grain = fbm(q * 38 + 5, 4);
        float3 stone = lerp(luma(col[3].rgb).xxx, col[3].rgb, 0.35) * lerp(0.13, 0.42, smoothstep(0.30, 0.66, mare)) * (0.55 + 0.9 * grain);
        stone = lerp(stone, lerp(luma(col[0].rgb).xxx, col[0].rgb, 0.6), white * 0.35);
        // Light that comes back from the planet.
        float3 shine = air * 0.10 * saturate(dot(m, normalize(to_it)) + 0.25);
        float3 body = stone * (lit * 1.05 + lerp(0.012, 0.42, white)) + shine * warm;
        c = lerp(c, body, cm);
    }
    return finish(c * lerp(1.0, lerp(0.88, 0.96, white), pose), ring, i.pos);
}
