// ---- A lake between mountains, cut from flat triangles. The eye sinks from high above until the water is a mirror.
// corners: 150768
static const uint ACROSS = 96, ALONG = 84, GROUND = ACROSS * ALONG * 6, PINES = 900;

/// 0 in full daylight, 1 at night. Goes by the colour of the sky.
float dark() { return 1 - smoothstep(0.012, 0.060, luma(col[0].rgb)); }
float3 to_sun() {
    float high = smoothstep(0.05, 0.50, luma(col[0].rgb));
    return normalize(float3(-0.78, lerp(0.24, 0.62, max(high, 0.6 * dark())), lerp(0.42, 0.10, high)));
}

float mid(float z) { return 0.9 * sin(z * 0.23 + 0.3); }
float shore(float2 q) { return max(abs(q.x - mid(q.y)) - 2.3 - 0.9 * sin(q.y * 0.41 + 1.0), max(q.y - 15.5, -2.0 - q.y)); }

float ground(float2 q) {
    float d = shore(q);
    if (d < -0.4) return -0.3;
    float n = noise(q * 0.21 + 50), m = noise(q * 0.47 + 9), ridge = 1 - abs(2 * m - 1);
    float h = -0.12 + 0.34 * smoothstep(-0.3, 1.1, d) + smoothstep(0.8, 8.5, d) * (1.0 + 3.1 * n + 1.5 * ridge) + 0.22 * (noise(q * 1.7) - 0.5) * smoothstep(0.2, 1.5, d);
    // The great one at the end, and its smaller neighbour.
    float2 a = q - float2(3.4, 25), b = q - float2(-8.5, 27);
    h += 8.6 * pow(saturate(1 - length(a * float2(1, 0.9)) / 10.5), 1.35) * (0.72 + 0.50 * ridge);
    h += 4.6 * pow(saturate(1 - length(b) / 8.0), 1.2) * (0.70 + 0.55 * ridge);
    h += 2.2 * smoothstep(8, 22, abs(q.x)) * (0.6 + ridge) + 2.0 * smoothstep(24, 32, q.y) * n;
    return h * smoothstep(-9.5, -4, q.y + 0.35 * abs(q.x));
}

float2 knot(uint2 k) {
    float u = k.x / (float)ACROSS * 2 - 1, v = k.y / (float)ALONG;
    // The rows get wider and further apart with the distance, so that near and far triangles look alike.
    float wide = 6 + 13 * v, out_ = 1 + 0.9 * u * u;
    float2 cell = float2(wide * (1 + 2.7 * u * u) * 2 / ACROSS, (16 + 52 * v) / ALONG);
    return float2(0.10 * wide + u * wide * out_, -9 + 16 * v + 26 * v * v) + (random(float2(k)).xy - 0.5) * cell * 0.8;
}
float3 corner_at(uint2 k) {
    float2 q = knot(k);
    return float3(q.x, max(ground(q), -0.04), q.y);
}

Eye camera() {
    float fall = pose * pose * (3 - 2 * pose);
    float3 at = float3(lerp(2.6, -0.5, pose), lerp(5.2, 0.42, fall), lerp(-8.5, 0.6, pose));
    float3 to = float3(lerp(0.8, 1.0, pose), lerp(3.6, 1.55, fall), lerp(4, 9, pose));
    return eye(at, to, 0.10 * sin(pose * 3.1416), lerp(1.35, 1.25, pose), 0.30);
}

float3 heaven(float3 rd) {
    float3 s = to_sun();
    float up = saturate(rd.y), to = saturate(dot(rd, s)), n = dark();
    float3 low = lerp(col[0].rgb, col[3].rgb, lerp(0.50, 0.13, n));
    float3 c = lerp(low, col[0].rgb * lerp(0.85, 1, paper()), 1 - exp(-4.2 * up));
    c += col[3].rgb * (0.34 * pow(to, 7) + 0.40 * pow(to, 50)) * lerp(1, 0.25, n);
    return c;
}

struct Tri {
    float4 pos : SV_Position;
    float3 at : AT;
    nointerpolation float3 n : N;
    nointerpolation float4 is : IS;     // light that reaches it, height, chance, 1 = tree
    float deep : DEEP;                  // below 0 = its picture in the water
    float dry : SV_ClipDistance0;       // nothing under water is drawn
};

float reached(float3 from) {
    float lit = 1;
    float3 s = to_sun();
    [loop] for (int i = 1; i <= 9; i++) {
        float w = 0.12 * i + 0.12 * i * i;
        float3 q = from + s * w;
        lit = min(lit, 0.55 + (q.y - ground(q.xz)) / (0.09 * w + 0.06));
    }
    return saturate(lit);
}

Tri vs_solid(uint id : SV_VertexID) {
    bool tree = id >= 2 * GROUND;
    uint n = tree ? (id - 2 * GROUND) % (PINES * 30) : id % GROUND;
    float below = tree ? (id - 2 * GROUND >= PINES * 30 ? -1 : 1) : (id >= GROUND ? -1 : 1);
    uint k = n % 3;
    float3 a, b, c, mid_;
    Tri o;
    if (tree) {
        uint who = n / 30, part = n % 30;
        float4 r = random(float2(who % 251, 7 + who / 251)), r2 = random(float2(who % 251, 90 + who / 251));
        float z = lerp(-3.5, 17.5, frac(r.x + r2.y * 0.31)), side_ = r.y > 0.5 ? 1 : -1, out_ = 0.15 + 4.2 * r.z * r.z;
        float2 q = float2(mid(z) + side_ * (2.3 + 0.9 * sin(z * 0.41 + 1.0) + out_), z);
        float h = ground(q), tall = lerp(0.22, 0.46, r.w) * (h > 2.4 ? 0 : 1);
        uint f = part / 3, tier = f / 5;
        float a0 = (f % 5) * 1.2566 + r.w * 6, a1 = a0 + 1.2566;
        float low = tier ? 0.42 : 0.08, top = tier ? 1.0 : 0.70, wide = tier ? 0.19 : 0.27;
        float3 foot = float3(q.x, h - 0.02, q.y);
        a = foot + float3(0, top, 0) * tall;
        b = foot + float3(cos(a1) * wide, low, sin(a1) * wide) * tall;
        c = foot + float3(cos(a0) * wide, low, sin(a0) * wide) * tall;
        mid_ = foot + float3(0, tall * 0.5, 0);
        o.is = float4(1, h, r2.z, 1);
    } else {
        uint cell = n / 6, f = n % 6 / 3;
        uint2 g = uint2(cell % ACROSS, cell / ACROSS);
        static const uint2 A[6] = { uint2(0, 0), uint2(0, 1), uint2(1, 1), uint2(0, 0), uint2(1, 1), uint2(1, 0) };
        static const uint2 B[6] = { uint2(0, 0), uint2(0, 1), uint2(1, 0), uint2(0, 1), uint2(1, 1), uint2(1, 0) };
        bool flip = (g.x + g.y) & 1;
        a = corner_at(g + (flip ? B[f * 3] : A[f * 3]));
        b = corner_at(g + (flip ? B[f * 3 + 1] : A[f * 3 + 1]));
        c = corner_at(g + (flip ? B[f * 3 + 2] : A[f * 3 + 2]));
        mid_ = (a + b + c) / 3;
        o.is = float4(1, mid_.y, random(float2(g) + f * 29).z, 0);
    }
    o.n = normalize(cross(b - a, c - a) + float3(0, 1e-6, 0));
    if (k == 0) o.is.x = reached(mid_);
    // In the mirror left and right change places, so the corners go round the other way.
    if (below < 0) k = k == 1 ? 2 : k == 2 ? 1 : 0;
    o.at = k == 0 ? a : k == 1 ? b : c;
    o.deep = o.at.y * below;
    o.dry = o.at.y;
    o.pos = lies(camera(), float3(o.at.x, o.deep, o.at.z));
    return o;
}

float2 ripple(float2 q) {
    float2 g = q * float2(2.2, 5.0);
    float a = noise(g + circle(0.16, 1.3, 0)), b = noise(g * 2.3 + circle(0.21, 1.2, 2));
    return float2(a + 0.5 * b - 0.75, a - b);
}

float3 mist(float3 c, float d, float3 rd, float y) {
    float n = dark();
    float thick = 1 - exp(-d * lerp(0.016, 0.022, n) - max(0, d - 3) * 0.060 * exp(-max(y, 0) * 1.5));
    return lerp(c, heaven(normalize(float3(rd.x, 0.05, rd.z))), thick);
}

/// What the water adds to whatever it mirrors.
float3 water(float3 seen, float3 rd, float3 eye_at) {
    float d = eye_at.y / max(-rd.y, 1e-3);
    float2 r = ripple(eye_at.xz + rd.xz * d);
    float calm = exp(-d * 0.05), away = 0.10 + 0.90 * pow(1 - saturate(-rd.y), 5);
    float3 body = lerp(col[1].rgb, col[0].rgb, 0.5) * lerp(0.22, 0.10, dark());
    seen *= 1 + 0.35 * r.x * calm * (1 + 1.2 * beat);
    return lerp(body, seen, saturate(away + 0.25)) * 0.93;
}

float4 ps_solid(Tri i) : SV_Target {
    float ring;
    plane(i.pos.xy / res, ring);
    Eye e = camera();
    float3 s = to_sun(), n = i.n, seen = float3(i.at.x, i.deep, i.at.z) - e.at;
    float d = length(seen), dim = dark();
    float3 rd = seen / d, skin;
    if (i.is.w > 0.5) {
        skin = lerp(col[1].rgb * 0.34, col[1].rgb * 0.62, i.is.z);
    } else {
        float h = i.is.y + (i.is.z - 0.5) * 0.8;
        float3 grass = lerp(col[1].rgb * 0.78, lerp(col[1].rgb, col[3].rgb, 0.22), i.is.z);
        float3 rock = col[2].rgb * lerp(0.72, 1.12, i.is.z);
        skin = lerp(grass, rock, max(smoothstep(0.72, 0.52, n.y), smoothstep(2.0, 3.2, h)));
        skin = lerp(skin, lerp(col[3].rgb, 1, 0.80) * 0.95, smoothstep(3.6, 4.6, h + 2.0 * (n.y - 0.62)));
        skin = lerp(skin, lerp(col[2].rgb, col[3].rgb, 0.45), smoothstep(0.10, 0.03, i.is.y));
    }
    float sun = saturate(dot(n, s)) * i.is.x;
    float3 c = skin * (sun * lerp(col[3].rgb, 1, 0.25) * lerp(1.60, 1.15, dim) * (1 + 0.30 * beat)
                     + lerp(col[0].rgb, 0.5 * luma(col[0].rgb) + 0.1, 0.25) * lerp(0.50, 0.85, dim) * (0.62 + 0.38 * n.y)
                     + 0.10 * col[3].rgb * saturate(dot(n, -s)) * (1 - dim));
    c = mist(c, d, rd, i.at.y);
    if (i.deep < 0) c = water(c, rd, e.at);
    return finish(c * lerp(1.0, lerp(0.90, 0.96, paper()), pose), ring, i.pos);
}

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    Eye e = camera();
    float3 rd = ray(e, p), s = to_sun(), up = float3(rd.x, abs(rd.y), rd.z);
    float dim = dark(), to = dot(up, s);
    float3 c = heaven(up);
    c += stars(up.xy / max(up.z, 0.2), 2 / res.y, 0.35) * max(dim, 0.7 * night()) * smoothstep(0.05, 0.35, up.y) * (1 + 1.5 * beat);
    float2 q = up.xz / (up.y + 0.14);
    float f = fbm(q * float2(0.32, 0.9) + 31 + circle(0.05, 0.5, 0), 4);
    c = lerp(c, lerp(lerp(col[0].rgb, col[3].rgb, 0.75), 1, 0.25 * (1 - dim)) * lerp(1.05, 0.30, dim), 0.60 * smoothstep(0.50, 0.76, f) * smoothstep(0.02, 0.16, up.y));
    c = lerp(c, lerp(col[3].rgb, 1, 0.5) * 1.15, smoothstep(0.9987, 0.9992, to));
    if (rd.y < 0) {
        float d = e.at.y / max(-rd.y, 1e-3);
        c = lerp(water(c, rd, e.at), heaven(float3(rd.x, 0.05, rd.z)), smoothstep(12, 34, d));
    }
    return finish(c * lerp(1.0, lerp(0.90, 0.96, paper()), pose), ring, i.pos);
}
