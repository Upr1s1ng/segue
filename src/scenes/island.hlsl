// ---- Under water at first. The eye rises through the surface to a calm sea with an island.

float swell(float2 q) {
    return 0.030 * sin(q.x * 1.9 + q.y * 0.7 + t * 0.50) + 0.022 * sin(q.x * -1.1 + q.y * 2.3 + t * 0.62) + 0.012 * sin(q.x * 4.3 + q.y * 3.1 - t * 0.9);
}
/// Slope of the water. `one`: what a pixel covers; what is smaller than that is left out.
float2 waves(float2 q, float one) {
    float2 s = 0;
    float size = 0.9, high = 0.085;
    [unroll] for (int k = 0; k < 5; k++) {
        float2 g = q * size + circle(0.13 + 0.05 * k, 1.2 + 0.5 * k, k * 2.1) + 20 + k * 9;
        float h = noise(g);
        s += float2(noise(g + float2(0.35, 0)) - h, noise(g + float2(0, 0.35)) - h) / 0.35 * high * saturate(1.5 - one * size * 1.4);
        size *= 2.3;
        high *= 0.72;
    }
    return s;
}

static const float3 SUN = float3(0.02, 0.15, 0.92);

float3 heaven(float3 rd, bool soft) {
    float w = paper();
    float up = saturate(rd.y);
    float3 low = lerp(col[0].rgb, col[3].rgb, 0.72), high = col[0].rgb * lerp(0.9, 1, w);
    float3 c = lerp(high, low, exp(-up * 5.0));
    float3 s = normalize(SUN);
    float to = saturate(dot(rd, s));
    c += (1 + 0.8 * beat) * col[3].rgb * (0.30 * pow(to, 10) + 0.45 * pow(to, 90)) * lerp(1, 0.6, w);
    if (!soft) {
        float2 q = rd.xz / (up + 0.16);
        float f = fbm(q * float2(0.55, 1.1) + 9, 4);
        c = lerp(c, lerp(col[3].rgb, 1, 0.3) * lerp(0.75, 1.02, w), 0.55 * smoothstep(0.48, 0.78, f) * smoothstep(0.0, 0.10, rd.y));
        c = lerp(c, lerp(col[3].rgb, 1, 0.55) * 1.25, smoothstep(0.99925, 0.99955, to));
        c += stars(rd.xy / max(rd.z, 0.2), 2 / res.y, 0.3) * smoothstep(0.05, 0.3, rd.y) * (1 - smoothstep(0.01, 0.06, luma(col[0].rgb)));
    }
    return c;
}

/// The island on upright sheets: x aside, y up. Gives how far inside one is and how high the ground is.
float hill(float x, float s) {
    float n = noise(float2(x * 2.1 + s, s)), m = 1 - abs(2 * noise(float2(x * 5.3 + s, s + 9)) - 1), f = noise(float2(x * 19 + s, s + 20));
    return saturate((1 - abs(x)) * 1.9) * max(0, 1 - 0.75 * x * x) * (0.24 + 0.55 * n + 0.22 * m + 0.05 * f);
}

/// Over `c`, what the island hides along a ray. `wob` shakes it, for its picture in the water.
float3 island(float3 c, float3 at, float3 rd, float wob, float fade) {
    float w = paper();
    float3 air = lerp(col[0].rgb, col[3].rgb, 0.60);
    [unroll] for (int k = 0; k < 3; k++) {
        float z = 17 - 2.2 * k, d = (z - at.z) / max(rd.z, 0.05);
        if (d <= 0) continue;
        float2 q = at.xy + rd.xy * d - float2(8.2 - 1.4 * k, 0);
        q.x += wob;
        float wide = 6.4 - 1.35 * k, tall = 8.4 - 2.3 * k;
        float one = 2 / res.y * d / 1.5;
        [branch] if (abs(q.x) < wide && q.y < tall && q.y > -one) {
            float h = hill(q.x / wide, 3.0 + 5 * k) * tall;
            float in_ = saturate((h - q.y) / (one * 1.4) + 0.5) * step(abs(q.x), wide) * saturate(q.y / one + 0.5);
            const float e = 0.06;
            float run = (hill((q.x + e) / wide, 3.0 + 5 * k) * tall - h) / e;
            float crag = noise(float2(q.x * 2.6 + q.y * 1.1, q.y * 1.7) + k * 7), fine_ = noise(float2(q.x * 9 - q.y * 3, q.y * 5) + k * 3);
            float lit = saturate(0.42 + 0.45 * run + 1.3 * (crag - 0.5) + 0.5 * (fine_ - 0.5)) * (0.55 + 0.45 * saturate(q.y / max(h, 0.1)));
            float3 rock = lerp(col[2].rgb * 0.55, lerp(col[2].rgb, col[3].rgb, 0.55), lit * 0.9);
            rock = lerp(rock, col[2].rgb * 0.5, 0.5 * smoothstep(0.25, 0.0, q.y));
            float fog = lerp(0.52, 0.10, k / 2.0);
            c = lerp(c, lerp(rock, air, fog), in_ * fade);
        }
        if (k == 2) {
            // A lighthouse on the near end.
            const float big = 1.9;
            float2 l = (q - float2(-3.30, hill(-3.30 / wide, 13) * tall - 0.05)) / big;
            one /= big;
            float tower = saturate((0.11 - 0.05 * saturate(l.y) - abs(l.x)) / one + 0.5) * step(-0.2, l.y) * saturate((1.0 - l.y) / one + 0.5);
            float band = step(0.5, frac(l.y * 2.0 + 0.1));
            float3 wall = lerp(lerp(col[3].rgb, 1, 0.5) * 0.85, col[2].rgb * 0.8, band) * lerp(0.55, 1.05, saturate(0.5 - l.x * 6));
            float cap = saturate((0.085 - abs(l.x)) / one + 0.5) * saturate((0.13 - abs(l.y - 1.12)) / one + 0.5);
            c = lerp(c, lerp(wall, air, 0.10), tower * fade);
            float on = max(night(), 1 - smoothstep(0.02, 0.10, luma(col[0].rgb)));
            c = lerp(c, lerp(col[2].rgb * 0.4, lerp(col[3].rgb, 1, 0.5) * 1.6, on), cap * fade);
            float2 o = l - float2(0, 1.12);
            c += lerp(col[3].rgb, 1, 0.3) * on * (0.55 * exp(-dot(o, o) * 9) + 0.30 * exp(-length(o) * 1.5)) * (1 + beat) * fade;
        }
    }
    return c;
}

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float w = paper();
    float high = lerp(-0.85, 0.85, pose) + 0.02 * sin(t * 0.4);
    float look = lerp(0.30, 0.10, pose);
    float3 at = float3(lerp(-1.0, 0.0, pose), high, lerp(-2.5, 0, pose));
    Eye e = eye(at, at + 14 * float3(lerp(-0.42, 0.02, pose), look, 1), 0, 1.5, 0.35);
    float3 rd = ray(e, p), s = normalize(SUN);
    float3 deep = col[1].rgb * lerp(0.10, 0.45, w), clear_ = col[1].rgb;

    // The water line right in front of the eye.
    float3 lens = e.at + rd / dot(rd, e.ahead) * 0.45;
    float above = lens.y - swell(lens.xz * 2.2) * 1.6;
    float3 over = 0, under = 0;
    [branch] if (above > -0.02) {
        if (rd.y > -0.0005) {
            over = island(heaven(rd, false), e.at, rd, 0, 1);
        } else {
            float d = max(e.at.y, 0.03) / -rd.y;
            float2 q = e.at.xz + rd.xz * d;
            float one = 2 / res.y * d / e.zoom / sqrt(max(-rd.y, 0.02));
            float2 g = waves(q, one) * (1 + 1.3 * beat);
            float3 n = normalize(float3(-g.x, 1, -g.y)), r = reflect(rd, n);
            r.y = abs(r.y);
            float fres = 0.03 + 0.97 * pow(1 - saturate(-dot(rd, n)), 5);
            // The island in the mirror: the same eye below the water, looking up. Waves bend less the closer they are to it.
            float3 flat_ = float3(rd.x, -rd.y, rd.z);
            float3 seen = island(heaven(r, true), float3(e.at.x, -e.at.y, e.at.z), normalize(lerp(flat_, r, 0.55 * saturate(1 - q.y / 15))), g.x * 0.8, 0.80);
            over = lerp(lerp(deep, clear_, 0.45), seen, saturate(fres * 1.1));
            float3 half_ = normalize(s - rd);
            float glit = pow(saturate(dot(n, half_)), 350);
            over += lerp(col[3].rgb, 1, 0.3) * glit * 2.2 * (1 + beat);
            over = lerp(over, lerp(col[0].rgb, col[3].rgb, 0.65), 1 - exp(-d * 0.010));
            if (rd.y > -0.09) over = island(over, e.at, rd, 0, 1);           // the foot of it stands in front of the far water
        }
    }
    [branch] if (above < 0.02) {
        // Towards the light it is bright, down and far away it is dark.
        float up = rd.y * 0.5 + 0.5;
        float3 to_sun = normalize(float3(s.x, 0.75, s.z));
        float to = saturate(dot(rd, to_sun));
        under = lerp(deep, clear_ * 0.80, smoothstep(0.30, 0.95, up)) + lerp(clear_, col[3].rgb, 0.35) * 0.40 * pow(to, 5);
        if (rd.y > 0.02) {
            float d = max(-e.at.y, 0.02) / rd.y;
            float2 q = e.at.xz + rd.xz * d;
            float2 g = waves(q * 1.1, 2 / res.y * d) * 1.7;
            float3 n = normalize(float3(g.x, -1, g.y));
            // Steep enough, one looks out into the sky. Flatter, the surface is a mirror of the deep.
            float out_ = smoothstep(0.60, 0.86, -dot(rd, n));
            float3 o = normalize(float3(rd.x * 1.33 - g.x * 0.3, lerp(0.05, rd.y, out_), rd.z * 1.33 - g.y * 0.3));
            float3 sky = heaven(o, true);
            sky *= 0.35 + 1.1 * clear_ / max(max(clear_.r, clear_.g), max(clear_.b, 1e-3));       // through that much water
            float3 back_ = lerp(deep, clear_, 0.55 + 1.6 * g.y);
            float3 top = lerp(back_, lerp(sky, clear_, 0.25), out_);
            top += lerp(col[3].rgb, 1, 0.4) * 0.55 * pow(saturate(dot(rd, normalize(to_sun + float3(g.x, 0, g.y) * 0.9))), 24);
            under = lerp(under, top, exp(-d * 0.24));
        }
        // Shafts of light from the sun's place in the surface.
        float3 side_ = normalize(cross(to_sun, float3(0, 0, 1))), other = cross(side_, to_sun);
        float turn_ = atan2(dot(rd, side_), dot(rd, other));
        float beam = noise(float2(turn_ * 7 + 20, 3) + circle(0.17, 0.8, 0)) * noise(float2(turn_ * 17 + 50, 9) + circle(0.23, 0.9, 2));
        under += lerp(clear_, col[3].rgb, 0.4) * smoothstep(0.10, 0.70, beam) * 0.34 * pow(to, 2.2) * smoothstep(1.0, 0.93, to) * (1 + 0.8 * beat);
    }
    float3 c = lerp(under, over, smoothstep(-0.004, 0.004, above));
    c *= 1 - 0.35 * exp(-sq(above / 0.012)) * step(0.0001, pose) * step(-0.5, above);
    return finish(c * lerp(1.0, lerp(0.90, 0.96, w), pose), ring, i.pos);
}
