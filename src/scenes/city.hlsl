// ---- A city of light: straight down into its streets first, then the eye falls back over the bay until the skyline
// stands on its own picture in the water.
// corners: 138240
static const uint SIDE = 48;
static const float QUAY = 5.0;

Eye camera() {
    float s = smoothstep(0, 0.85, pose);
    float a = lerp(1.42, -0.13, smoothstep(0.0, 1.0, pose));         // how far down it looks
    float3 at = float3(lerp(0.5, -2.2, pose), lerp(15.0, 1.15, pose * pose * (3 - 2 * pose)), lerp(21, -4.6, s));
    float turn_ = lerp(0.55, 0.0, pose);
    // It keeps looking at the streets or the towers while the mouse moves it.
    return eye(at, at + 15 * float3(sin(turn_) * cos(a), -sin(a), cos(turn_) * cos(a)), 0, lerp(1.5, 1.45, pose), lerp(0.02, 0.5, pose));
}

float tall(float2 k, out float4 n) {
    n = random(k + 11);
    float4 m = random(k.yx + 101);
    float2 a = (k - float2(29, 9)) / float2(6.5, 6), b = (k - float2(15, 7)) / float2(3.5, 4);
    float core = exp(-dot(a, a)) + 0.55 * exp(-dot(b, b));
    return 0.30 + 0.8 * n.x * n.x + core * (1.6 + 8.5 * n.y * n.y * n.y + 2.8 * m.x);
}

float3 heaven(float3 rd) {
    float w = paper(), low = exp(-abs(rd.y) * 6.0);
    float3 c = col[0].rgb * lerp(0.80, 1, w);
    float side_ = 0.5 + 0.5 * sin(rd.x * 1.7 + 0.6);
    return c + lerp(col[2].rgb, col[3].rgb, side_) * low * lerp(0.13, 0.06, w) + col[0].rgb * low * 0.9 * (1 - w);
}
float3 through_air(float3 c, float d, float3 rd, float y) {
    float thick = 1 - exp(-d * 0.010 - max(0, d - 8) * 0.014 * exp(-max(y, 0) * 0.5));
    return lerp(c, heaven(float3(rd.x, 0.03, rd.z)), thick);
}
float2 ripple(float2 q) {
    float2 g = q * float2(1.1, 3.4) + 60;
    float a = noise(g + circle(0.20, 1.5, 0)), b = noise(g * 2.7 + circle(0.27, 1.3, 2));
    return float2(a + 0.6 * b - 0.8, a - b);
}

struct Wall {
    float4 pos : SV_Position;
    centroid float3 at : AT;            // below 0 = in the water
    centroid float2 uv : UV;
    nointerpolation float4 n : N;       // which way it looks; w = its height
    nointerpolation float4 is : IS;
    float wet : SV_ClipDistance0;       // of the mirror, only what one sees by way of the water
};

Wall vs_solid(uint id : SV_VertexID) {
    bool below = id >= SIDE * SIDE * 30;
    id %= SIDE * SIDE * 30;
    uint box = id / 30, f = id % 30 / 6, v = id % 6;
    if (below) v = (v / 3) * 3 + (2 - v % 3);                           // the other way round in the mirror
    float2 k = float2(box % SIDE, box / SIDE);
    float4 n;
    float h = tall(k, n);
    static const float2 Q[6] = { float2(-1, 0), float2(-1, 1), float2(1, 1), float2(-1, 0), float2(1, 1), float2(1, 0) };
    float2 q = Q[v], wide = float2(0.29 + 0.09 * n.z, 0.29 + 0.09 * n.w);
    Wall o;
    float3 at, face;
    float2 uv;
    if (f == 4) {
        at = float3(q.x * wide.x, h, (q.y * 2 - 1) * wide.y);
        face = float3(0, 1, 0);
        uv = at.xz / wide;
    } else {
        static const float2 D[4] = { float2(0, -1), float2(1, 0), float2(0, 1), float2(-1, 0) };
        float2 d = D[f], along = float2(-d.y, d.x), flat_ = d * wide + along * (q.x * wide);
        at = float3(flat_.x, q.y * h, flat_.y);
        face = float3(d.x, 0, d.y);
        uv = float2(q.x * dot(abs(along), wide), q.y * h);
    }
    at.xz += float2(k.x - 24, k.y + QUAY + 1);
    at.y *= below ? -1 : 1;
    o.at = at;
    Eye e = camera();
    o.pos = lies(e, at);
    o.wet = below ? (QUAY - e.at.z) * (e.at.y - at.y) - (at.z - e.at.z) * e.at.y : 1;
    o.uv = uv;
    o.n = float4(face, h);
    o.is = float4(n.z, n.w, n.y, frac(n.x * 7.7 + n.y * 3.1));
    return o;
}

/// Share of a pixel `see` wide that lies within `half_` of the middle of its cell, in cells.
float pane(float x, float half_, float see) {
    float s = max(see, 1e-3), o = abs(frac(x) - 0.5);
    return lerp(saturate((half_ - o) / s + 0.5), 2 * half_, smoothstep(0.4, 1.0, s));
}

/// Haze over the upper part of the map, where the clock is.
float3 calm(float3 c, float y) {
    float k = (1 - smoothstep(0.1, 0.7, pose)) * smoothstep(0.45, -0.60, y);
    return lerp(c, col[0].rgb * lerp(1.0, 0.96, paper()), 0.88 * k);
}

float4 ps_solid(Wall i) : SV_Target {
    float ring;
    plane(i.pos.xy / res, ring);
    Eye e = camera();
    float3 rd = i.at - e.at;
    float d = length(rd), w = paper(), h = i.n.w, seed = i.is.w, mirror = i.at.y < 0 ? 1 : 0;
    rd /= d;
    float2 uv = i.uv, see = fwidth(i.uv);
    if (mirror > 0) {
        float2 q = e.at.xz + rd.xz * (e.at.y / max(-rd.y, 1e-3));
        float2 r = ripple(q);
        uv += float2(0.035 * r.x, 0.5 * r.y) * (1 + beat);
        see.y += 0.10;                                                   // lights draw out into streaks
    }
    float3 lamp = lerp(lerp(col[2].rgb, col[3].rgb, step(0.66, seed)), 1, 0.12);
    float3 wall = lerp(col[1].rgb, col[0].rgb, 0.25 * (1 - w)) * lerp(0.7, 1.2, i.is.x), c;
    if (i.n.y > 0.5) {
        c = wall * lerp(0.50, 1.10, w);
        float2 o = abs(i.uv);
        float rim = max(o.x, o.y), s = max(fwidth(rim), 1e-3);
        c += lamp * 0.9 * step(0.62, i.is.y) * saturate(0.5 - (abs(rim - 0.84) - 0.03) / s) * min(1, 0.09 / s);
    } else {
        float side = i.n.x < 0 ? lerp(1.0, 1.25, w) : i.n.x > 0 ? lerp(0.62, 0.50, w) : lerp(0.80, 0.78, w), up = abs(i.at.y);
        c = wall * lerp(0.50, 0.92, w) * side * (0.65 + 0.35 * saturate(up / h));
        float2 size = float2(0.062, 0.088) * lerp(0.85, 1.45, i.is.y), g = uv / size + 100;
        see /= size;
        float share = lerp(0.22, 0.60, i.is.z);
        float2 cell = floor(g);
        float4 r = random(cell + floor(seed * 97) + float2(i.n.x, i.n.z) * 13), row = random(float2(cell.y, seed * 250)), line_ = random(float2(cell.x + 77, seed * 250));
        float on = r.x < share ? 0.35 + 0.95 * r.y : 0.02;
        // Where a window is smaller than a pixel in one direction, only the other one still tells them apart.
        on = lerp(on, share * (0.35 + 0.95 * line_.y), smoothstep(0.5, 1.2, see.y));
        on = lerp(on, share * 0.8, smoothstep(0.5, 1.2, see.x));
        on *= lerp(1, 0.80, smoothstep(0.3, 1.2, max(see.x, see.y)));     // an even glow looks brighter than dots of light
        float glow = on * pane(g.x, 0.33, see.x) * pane(g.y, 0.30, see.y);
        // Seen from above the walls are dark, so that the streets draw the map.
        c += lamp * glow * lerp(1.45, 0.85, w) * (1 + 0.6 * beat + 0.4 * night()) * lerp(1, 0.30, smoothstep(-0.55, -0.95, rd.y) * (1 - w));
        // A few have a line of light up one edge, and a crown.
        float2 wide = float2(0.29 + 0.09 * i.is.x, 0.29 + 0.09 * i.is.y);
        float half_ = i.n.x != 0 ? wide.y : wide.x, px = fwidth(i.uv.x);
        c += lerp(lamp, col[3].rgb, 0.5) * step(0.80, i.is.z) * 1.1 * saturate(0.5 - (abs(abs(i.uv.x) - half_ + 0.012) - 0.006) / max(px, 1e-3)) * min(1, 0.012 / max(px, 1e-4)) * lerp(1, 0.3, w);
        c += col[2].rgb * 0.34 * exp(-up * 6) * (1 - 0.7 * w);
    }
    c *= 1 + 0.9 * (1 - w) * smoothstep(0.5, 6, abs(i.at.y));             // the towers are the brightest
    c = through_air(c, d, rd, abs(i.at.y));
    if (mirror > 0) c = lerp(col[0].rgb * 0.5, c, 0.78 * exp(rd.y * 2.2)) * (1 + lerp(0.5, 0.15, w) * ripple(e.at.xz + rd.xz * (e.at.y / max(-rd.y, 1e-3))).x);
    return finish(calm(c, i.pos.y / res.y * 2 - 1), ring, i.pos);
}

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    Eye e = camera();
    float3 rd = ray(e, p);
    float w = paper();
    float3 c = heaven(rd);
    c += stars(rd.xy / max(rd.z, 0.2), 2 / res.y, 0.22) * 0.6 * smoothstep(0.10, 0.5, rd.y) * (1 - w);
    if (rd.y < -0.002) {
        float d = e.at.y / -rd.y;
        float3 at = e.at + rd * d;
        if (at.z < QUAY) {
            float2 r = ripple(at.xz);
            float away = 0.15 + 0.85 * pow(1 - saturate(-rd.y), 4);
            c = lerp(col[0].rgb * lerp(0.35, 0.80, w), heaven(float3(rd.x, -rd.y + 0.10 * r.x, rd.z)) * 0.85, away) * (1 + lerp(0.4, 0.10, w) * r.x * exp(-d * 0.04));
        } else {
            float2 k = float2(at.x + 24, at.z - QUAY - 1);
            float px = 2 / res.y * d / e.zoom;
            float2 way = abs(frac(k) - 0.5);                            // 0 in the middle of a street
            float2 on_ = lerp(smoothstep(0.17, 0.0, way), 0.17, smoothstep(0.10, 0.40, px / float2(1, max(-rd.y, 0.02))));
            float road = max(on_.x, on_.y);
            c = lerp(col[1].rgb * 0.30, col[1].rgb * 0.45 + col[2].rgb * lerp(0.42, 0.12, w), road);
            // Cars: rows of lights that run along the streets.
            float2 lane = floor(k);
            float4 r1 = random(float2(lane.x, 3)), r2 = random(float2(5, lane.y));
            float go = t * 4 / 6.2831853;
            float s1 = frac(k.y * 1.3 + (r1.x > 0.5 ? go : -go) + r1.y), s2 = frac(k.x * 1.3 + (r2.x > 0.5 ? go : -go) + r2.y);
            float l1 = exp(-sq(way.x - 0.045) / 0.0005) * exp(-sq(s1 - 0.5) / 0.016), l2 = exp(-sq(way.y - 0.045) / 0.0005) * exp(-sq(s2 - 0.5) / 0.016);
            c += (l1 * lerp(col[3].rgb, 1, 0.4) + l2 * lerp(col[2].rgb, 1, 0.2)) * 1.8 * saturate(1.6 - px * 20) * lerp(1, 0.4, w) * (1 + beat);
            c = through_air(c, d, rd, 0);
        }
    }
    return finish(calm(c, i.pos.y / res.y * 2 - 1), ring, i.pos);
}
