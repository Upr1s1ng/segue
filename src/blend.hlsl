// Transitions for two pictures that have nothing in common. Comes after pictures.hlsl. In the middle both are lit by the
// same light, which moves from one to the other as a whole, so there is neither a seam nor a plain fade.
cbuffer B : register(b1) {
    float4 now_at, now_is;      // the shape at this moment: place, cosine and sine; size, bend, 0 line 1 thing 2 disc
    float4 at_a, is_a;          // and in the pictures
    float4 at_b, is_b;
    float4 lamps;               // where the light is in A and in B
    float4 many;                // pieces across and down, whether there are layers, shape of the pictures
};
Texture2D back_a : register(t6);    // the pictures without what stands in front, half as big
Texture2D back_b : register(t7);
Texture2D near_a : register(t8);    // red: how much of it covers a pixel. green: where something was taken out
Texture2D near_b : register(t9);
Texture2D moves : register(t10);    // where each piece goes, and which way the picture runs at both ends

float hump(float x) { x = saturate(x); return 16 * sq(x * (1 - x)); }
float ramp(float a, float b, float x) { return smoothstep(a, b, x); }
bool ended(V i, out float4 c) {
    float3 p = 0;
    if (pose <= 0) p = tex.SampleLevel(smp, i.uv, 0).rgb;
    if (pose >= 1) p = desk.SampleLevel(smp, i.uv, 0).rgb;
    c = float4(p * alpha, alpha);
    return pose <= 0 || pose >= 1;
}

/// Very soft light, two rings of reads.
float3 glow(Texture2D pic, float2 uv, float r) {
    float lod = max(0, log2(r * res.y * 0.50));
    float3 s = 0; float n = 0;
    for (int k = 0; k < 9; k++) {
        float far = k == 0 ? 0 : k < 4 ? 0.45 : 1, w = k == 0 ? 1 : k < 4 ? 0.95 : 0.60;
        float2 o; sincos(k * 2.39996, o.y, o.x);
        float3 c = pic.SampleLevel(smp, uv + o * r * far / wide(), lod).rgb;
        s += w * c * c; n += w;
    }
    return s / n;
}

/// The light of any picture without its detail, as a_low is.
float3 low(Texture2D pic, float2 uv, float r) {
    float lod = max(0, log2(r * res.y * 0.55) - 1);
    float3 s = pic.SampleLevel(smp, uv, lod).rgb; s *= s;
    for (int k = 0; k < 6; k++) { float2 o; sincos(k * PI / 3 + 0.3, o.y, o.x); float3 c = pic.SampleLevel(smp, uv + o * r / wide(), lod).rgb; s += c * c; }
    return s / 7;
}
/// How far a spot lies outside the picture.
float out_of(float2 uv) { float2 o = max(0, max(-uv, uv - 1)) * wide(); return max(o.x, o.y); }

// ---- Flight: forward through A. What is near passes us, a haze lit by both takes the rest, and B comes out of it.

/// The main thing on its own. `rim` = 1 at the very ends, where it has to give back every pixel.
float4 thing(Texture2D pic, Texture2D fill, Texture2D near, float2 uv, float lod, float rim) {
    float2 m = near.SampleLevel(smp, uv, max(0, lod - 1)).rg;
    float3 c = pic.SampleLevel(smp, uv, lod).rgb, f = fill.SampleLevel(smp, uv, max(0, lod - 1)).rgb;
    c *= c; f *= f;
    // Its own light: the picture less what shows through from behind at soft edges.
    c -= (1 - m.x) * f;
    return float4(lerp(clamp(c, 0, m.x), c, rim) * m.y, m.x);
}
float3 ground(Texture2D pic, Texture2D fill, Texture2D near, float2 uv, float lod) {
    float3 c = pic.SampleLevel(smp, uv, lod).rgb;
    if (many.z > 0) c = lerp(c, fill.SampleLevel(smp, uv, max(0, lod - 1)).rgb, near.SampleLevel(smp, uv, max(0, lod - 1)).g);
    return c * c;
}

float4 ps_flight(V i) : SV_Target {
    float4 end; if (ended(i, end)) return end;
    float m = pose, k = push();
    float2 mid = float2(0.5, 0.47), v = i.uv - mid;
    float r = length(v * wide());
    float jitter = frac(52.9829189 * frac(dot(floor(i.pos.xy), float2(0.06711056, 0.00583715)))) - 0.5;

    // The haze is one light for both. It streams past us too.
    float2 fly = v * wide() * exp(-1.5 * m) * 2.6;
    float puff = fbm(fly + 7, 3) - 0.44, fine = fbm(fly * 2.7 + 31, 2) - 0.375;
    float3 la = glow(tex, mid + v * lerp(1, 0.55, m), 0.16), lb = glow(desk, mid + v * lerp(1.25, 1, m), 0.16);
    float3 haze = lerp(la, lb, ramp(0.12, 0.80, m)) * (1 + 1.1 * puff + 0.5 * fine);

    // A: far parts grow a little, near parts a lot.
    float grow = m * m * (1.6 + 2.2 * m);
    float2 ua = i.uv;
    float na = 0;
    for (int n = 0; n < 3; n++) { na = arrive.SampleLevel(smp, ua, 0).w; ua = mid + v / (1 + grow * (0.22 + 0.9 * na)); }
    float gone = ramp(-0.08, 0.16, m * 1.75 - 0.34 - 0.36 * na + 0.62 * puff + 0.25 * fine);
    // B: still a little further away, and it settles as we slow down.
    float left = 0.7 * sq(1 - m);
    float2 ub = i.uv;
    float nb = 0;
    for (int j = 0; j < 2; j++) { nb = relief.SampleLevel(smp, ub, 0).w; ub = mid + v * (1 + left * (0.20 + 0.75 * nb)); }
    float come = ramp(-0.05, 0.30, m * 1.45 - 0.66 + 0.16 * nb - 0.55 * puff - 0.2 * fine);
    float beyond = ramp(0, 0.05, out_of(ub));

    // Speed draws both out along the way we fly.
    float3 ca = 0, cb = 0;
    float smear = 0.10 * hump(m * 0.9 + 0.05) * saturate(k * 1.4);
    int reads = smear * r * res.y < 3 ? 1 : 4;
    float lod = reads > 1 ? max(0, log2(smear * r * res.y / 3.5)) : 0;
    [loop] for (int q = 0; q < 4; q++) {
        if (q >= reads) break;
        float s = reads > 1 ? 1 + smear * ((q + 0.5 + jitter) / 4 - 0.5) : 1;
        if (gone < 1) ca += ground(tex, back_a, near_a, mid + (ua - mid) * s, lod);
        if (come > 0) cb += ground(desk, back_b, near_b, mid + (ub - mid) * s, lod);
    }
    ca /= reads; cb /= reads;
    if (beyond > 0) cb = lerp(cb, b_soft(ub, 0.03), beyond);        // no edge where the picture ends
    float thick = hump(m * 0.92 + 0.02);
    ca = lerp(under(ca, a_at(ua, log2(res.y * 0.10)), haze, 0.55 * thick), haze, gone);
    float3 c = lerp(ca, under(cb, b_at(ub, log2(res.y * 0.10)), haze, 0.75 * sq(1 - come)), come);

    if (many.z > 0) {
        // What stands in front in B is there a moment before the rest.
        float2 un = mid + v * (1 + left * 1.5);
        float4 t = thing(desk, back_b, near_b, un, 0, ramp(0.94, 1, m));
        float here = ramp(0.44, 0.74, m + 0.10 * puff);
        t.rgb = lerp(haze * t.a, t.rgb, ramp(0.46, 0.88, m));
        c = c * (1 - t.a * here) + t.rgb * here;
        // And in A it passes close by, out of focus.
        float2 up = mid + v / (1 + 5.2 * m * m * (0.35 + m));
        float soft_ = 0.05 * ramp(0.25, 0.75, m);
        int more = soft_ * res.y < 2 ? 1 : 5;
        float lod2 = more > 1 ? max(0, log2(soft_ * res.y * 0.60)) : 0;
        float stay = 1 - ramp(0.40, 0.62, m);
        if (stay <= 0) more = 0;
        float4 p = 0;
        [loop] for (int w = 0; w < 5; w++) {
            if (w >= more) break;
            float2 o; sincos(w * 2.39996, o.y, o.x);
            p += thing(tex, back_a, near_a, up + o * sqrt(w / 4.0) * soft_ / wide(), lod2, 1 - ramp(0, 0.06, m));
        }
        p /= max(more, 1);
        p.rgb = lerp(p.rgb, haze * p.a, 0.6 * ramp(0.25, 0.70, m));
        c = c * (1 - p.a * stay) + p.rgb * stay;
    }
    return give(c, k, i.pos);
}

// ---- Shape: the strongest thing or line of A moves and turns into that of B, and carries the change with it.

/// How far a line that is bent has dropped at `s` along it.
float rim(float s, float bend) { float x = clamp(bend * s, -0.96, 0.96); return s * x / (1 + sqrt(1 - x * x)); }
float2 onto(float2 q, float4 at, float4 is) {
    q.y += rim(q.x, is.y);
    q *= is.x;
    return (at.xy + float2(at.z * q.x - at.w * q.y, at.w * q.x + at.z * q.y)) / wide();
}
/// How deep inside the thing, in heights of its own picture. The slots of the maps hold that here.
float deep(Texture2D far, float2 uv, float4 at, float4 is) {
    if (is.z > 1.5) return is.x - length(uv * wide() - at.xy);
    return far.SampleLevel(smp, uv, 0).r - 0.5;
}

float4 ps_shape(V i) : SV_Target {
    float4 end; if (ended(i, end)) return end;
    float m = pose, k = push(), px = 1 / res.y;
    float2 p = i.uv * wide(), d = p - now_at.xy;
    float2 q = float2(now_at.z * d.x + now_at.w * d.y, now_at.z * d.y - now_at.w * d.x) / now_is.x;
    q.y -= rim(q.x, now_is.y);
    float2 ua = onto(q, at_a, is_a), ub = onto(q, at_b, is_b);
    float one = hump(m), mood = ramp(0.10, 0.90, m);
    float grain = fbm(p * 3.1 + 5, 3) - 0.44, fine = fbm(p * 9 + 40, 3) - 0.44;

    if (is_a.z < 0.5) {
        // A line: both pictures move until it lies in the same place, and the change runs out from it.
        float out_a = out_of(ua), out_b = out_of(ub);
        float3 la = a_soft(ua, 0.055 + 0.4 * out_a), lb = b_soft(ub, 0.055 + 0.4 * out_b);
        float3 ca = lerp(a_at(ua, 0), la, saturate(out_a * 12)), cb = lerp(b_at(ub, 0), lb, saturate(out_b * 12));
        float far = abs(q.y);
        float w = ramp(-0.10, 0.10, lerp(-0.25, 1.10, m) - 0.75 * (1 - exp(-far * 2.6)) - 0.42 * grain - 0.16 * fine);
        float3 both = lerp(la, lb, mood);
        float3 c = lerp(under(ca, la, both, one), under(cb, lb, both, one), w);
        c = shine(c, exp(-far / 0.035) * 0.35 * saturate(k * 1.3) * one * (both + 0.02));
        return give(c, k, i.pos);
    }

    // Behind it one picture gives way to the other from the thing outwards, and both drift along with it a little.
    float s_a = deep(arrive, ua, at_a, is_a) / is_a.x, s_b = deep(relief, ub, at_b, is_b) / is_b.x;
    float shape = lerp(s_a, s_b, ramp(0.05, 0.95, m)) * now_is.x;       // the outline, on its way from one to the other
    float2 pull = clamp((at_b.xy - at_a.xy) / wide(), -0.5, 0.5) * 0.12;
    float2 v = i.uv - 0.5;
    float2 ga = 0.5 + v / (1 + 0.10 * m) - pull * m * 0.4, gb = 0.5 + v / (1 + 0.10 * (1 - m)) + pull * (1 - m) * 0.4;
    float3 la = low(back_a, ga, 0.055), lb = low(back_b, gb, 0.055), both = lerp(la, lb, mood);
    float3 ca = ground(tex, back_a, near_a, ga, 0), cb = ground(desk, back_b, near_b, gb, 0);
    float w = ramp(-0.11, 0.11, lerp(-0.30, 1.14, m) - 0.70 * (1 - exp(-max(0, -shape) * 2.0)) - 0.46 * grain - 0.16 * fine);
    float3 c = lerp(under(ca, la, both, one), under(cb, lb, both, one), w);

    // The thing itself. Where one of them has nothing at this spot, its colour from further in stands for it.
    float3 ma = a_soft(lerp(ua, at_a.xy / wide(), 0.55), 0.10 * is_a.x), mb = b_soft(lerp(ub, at_b.xy / wide(), 0.55), 0.10 * is_b.x);
    float3 ta = lerp(ma, a_at(ua, 0), ramp(0.0, 0.10, s_a)), tb = lerp(mb, b_at(ub, 0), ramp(0.0, 0.10, s_b));
    float3 mid = lerp(ma, mb, mood);
    float change = ramp(-0.10, 0.10, lerp(-0.32, 0.34, ramp(0.10, 0.80, m)) - 0.8 * (fbm(q * 2.6 + 13, 3) - 0.44));
    // Where one picture ends the other goes on, without a straight border.
    float2 ea = min(ua, 1 - ua) * wide(), eb = min(ub, 1 - ub) * wide();
    float wave = 0.16 + 0.25 * grain;
    change = lerp(change, 1, ramp(-0.02, 0.10, wave * ramp(0, 0.4, m) - min(ea.x, ea.y)));
    change = lerp(change, 0, ramp(-0.02, 0.10, wave * (1 - ramp(0.6, 0.95, m)) - min(eb.x, eb.y)));
    float3 t_ = lerp(under(ta, ma, mid, one * 0.9), under(tb, mb, mid, one * 0.9), change);
    float edge = saturate(shape / px / 1.6 + 0.5);
    t_ = shine(t_, exp(-max(shape, 0) / 0.012) * 0.45 * saturate(k * 1.3) * one * (both + mid + 0.03));
    float3 moving = lerp(c * (1 - 0.35 * one * exp(-max(0, -shape) / 0.03)), t_, edge);

    // At the very ends it is cut out as finely as the picture itself.
    float3 still = c;
    if (m < 0.14) { float4 t = thing(tex, back_a, near_a, ua, 0, 1 - ramp(0, 0.06, m)); still = c * (1 - t.a) + t.rgb; }
    if (m > 0.86) { float4 t = thing(desk, back_b, near_b, ub, 0, ramp(0.94, 1, m)); still = c * (1 - t.a) + t.rgb; }
    return give(lerp(still, moving, ramp(0.02, 0.14, m) * (1 - ramp(0.86, 0.98, m))), k, i.pos);
}

// ---- Glow: the light of A sinks until only its glow is left. It drifts to where the light of B is, and lights it.

float4 ps_glow(V i) : SV_Target {
    float4 end; if (ended(i, end)) return end;
    float m = pose, k = push();
    float2 at = lerp(lamps.xy, lamps.zw, ramp(0.10, 0.80, m));
    float far = length((i.uv - at) * wide());
    float3 a = a_at(i.uv, 0), b = b_at(i.uv, 0);
    float3 la = a_wide(i.uv), lb = b_wide(i.uv);
    // The glow of each picture, moved so that both have their brightest place at the same spot.
    float next = ramp(0.22, 0.72, m);
    float3 g = 0;
    if (next < 1) g = glow(tex, i.uv - at + lamps.xy, 0.24);
    if (next > 0) g = lerp(g, glow(desk, i.uv - at + lamps.zw, 0.24), next);
    // Whatever the pictures, enough of it to see by.
    float most = max(g.r, max(g.g, g.b));
    g *= (0.16 + 0.55 * most) / (0.10 + most) * (0.30 + 1.75 * exp(-sq(far / 0.55)));
    g = max(0, lerp(luma(g), g, 1 + 0.5 * hump(m)));

    // Shadows go first, bright places hold on.
    float sink = ramp(0.0, 0.50, m), lum = sqrt(luma(a * 0.6 + la * 0.4));
    float keep = 1 - ramp(-0.80, 0.0, sink * 1.85 - 0.80 - 0.75 * lum - 0.25 * exp(-far * 2));
    float3 dim = a / (la + 0.05) * g * 0.55;             // what is left is lit by the glow
    float3 ca = lerp(dim * (1 - ramp(0.22, 0.48, m)), a, keep);

    // B under the glow, then under its own light, from where the light is outwards.
    float seen = ramp(0.42, 0.70, m);
    float reach = ramp(-0.28, 0.30, lerp(-0.42, 1.95, ramp(0.36, 1.0, m)) - far - 0.35 * (1 - sqrt(luma(lb))));
    float3 lit = lerp(g, lb, reach);
    float3 cb = b * (lit + 0.015) / (lb + 0.015);
    cb = lerp(min(cb, b + lit), b, reach) * seen;
    float veil = hump(m * 0.98) * (1 - 0.35 * reach);
    float3 c = max(ca, cb * (1 - keep)) + g * 0.55 * veil;
    return give(c, k, i.pos);
}

// ---- Grains: A breaks into strokes that flow along its shapes, and each settles where B needs its colour.

/// When a place in A is left, and when one in B is reached.
float leave(float2 uv) { return 0.02 + 0.26 * saturate(0.55 * (1 - uv.x) + 0.35 * uv.y + 0.55 * (noise(uv * wide() * 2.6 + 3) - 0.35)); }
float land(float2 uv) { return 0.50 + 0.34 * saturate(0.50 * (1 - uv.x) + 0.35 * uv.y + 0.60 * (noise(uv * wide() * 2.4 + 51) - 0.35)); }

float4 ps_grains(V i) : SV_Target {
    float4 end; if (ended(i, end)) return end;
    float m = pose;
    float from = leave(i.uv), to = land(i.uv);
    float up = ramp(from, from + 0.12, m), down = ramp(to - 0.24, to - 0.10, m);
    float3 c = 0;
    if (up < 1) c = a_at(i.uv, 0);
    if (up > 0 && down < 1) c = lerp(c, lerp(a_wide(i.uv), b_wide(i.uv), ramp(0.05, 0.55, m)) * lerp(1, 0.80, up * (1 - down)), up);
    if (down > 0) c = lerp(c, b_at(i.uv, 4 * (1 - down)), down);
    return give(c, push(), i.pos);
}

struct Stroke {
    float4 pos : SV_Position;
    float2 on : TEXCOORD0;                      // -1..1 along and across
    float2 ua : TEXCOORD1;
    float2 ub : TEXCOORD2;
    nointerpolation float4 how : TEXCOORD3;     // how far, how much of a stroke rather than a bit of picture, a number of its own, light
};

Stroke vs_strokes(uint id : SV_VertexID, uint n : SV_InstanceID) {
    Stroke o;
    uint2 cell = uint2(n % (uint)many.x, n / (uint)many.x);
    float2 from = (cell + 0.5) / many.xy;
    float4 way = moves.Load(int3(cell, 0));
    float2 to = way.xy, wide_ = float2(many.w, 1);
    float own = frac(sin(dot(cell, float2(12.9898, 78.233))) * 43758.5453);
    float t0 = leave(from), t1 = land(to);
    float u = saturate((pose - t0) / (t1 - t0));
    float e = u * u * (3 - 2 * u);
    float2 a = from * wide_, b = to * wide_, d = b - a;
    float2 ta, tb;
    sincos((way.z - 0.5) * PI + PI / 2, ta.y, ta.x);
    sincos((way.w - 0.5) * PI + PI / 2, tb.y, tb.x);
    // It leaves along the shapes of A and arrives along those of B.
    float turn = 0.10 + 0.35 * length(d);
    float2 ca = a + ta * (dot(ta, d) < 0 ? -1 : 1) * turn, cb = b - tb * (dot(tb, d) < 0 ? -1 : 1) * turn;
    float f = 1 - e;
    float2 at = f * f * f * a + 3 * f * f * e * ca + 3 * f * e * e * cb + e * e * e * b;
    float2 v = f * f * (ca - a) + 2 * f * e * (cb - ca) + e * e * (b - cb);
    at += 0.022 * hump(u) * sin(at.yx * float2(9, 7) + float2(own * 2, 4));
    float2 dir = normalize(lerp(lerp(ta * (dot(ta, d) < 0 ? -1 : 1), normalize(v + 1e-5), ramp(0, 0.3, u)), tb * (dot(tb, d) < 0 ? -1 : 1), ramp(0.7, 1, u)) + 1e-5);
    float2 corner_ = float2((id == 1 || id == 2 || id == 4) ? 1 : -1, (id == 2 || id == 4 || id == 5) ? 1 : -1);
    float free = hump(u);
    float size = wide_.y / many.y;
    float2 half_ = size * float2(lerp(1.0, 2.0 + 1.7 * own * own, free), lerp(0.80, 0.48 + 0.20 * own, free));
    // Before and after, the picture underneath shows the same.
    if (u <= 0 || u >= 1) half_ = 0;
    float2 off = dir * corner_.x * half_.x + float2(-dir.y, dir.x) * corner_.y * half_.y;
    float2 uv = (at + off) / wide_;
    o.pos = float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
    o.on = corner_;
    o.ua = from + off / wide_;
    o.ub = to + off / wide_;
    o.how = float4(u, free, own, 0);
    return o;
}

float4 ps_strokes(Stroke i) : SV_Target {
    float u = i.how.x, free = i.how.y;
    if (lerp(sq(i.on.x), sq(sq(max(0, abs(i.on.x) - 0.18 * free))), free) + sq(i.on.y) * lerp(1, 0.9, free) > 1) discard;     // the corners
    float lod = free * max(0, log2(res.y / many.y * 0.9));
    float late = ramp(0.25, 0.75, u);
    float3 c = 0;
    if (late < 1) c = a_at(i.ua, lod);
    if (late > 0) c = lerp(c, b_at(i.ub, lod), late);
    // Bristles, and a little thicker at one side.
    float hair = 0.5 + 0.5 * sin(i.on.y * 8 + i.how.z * 90 + 1.6 * sin(i.on.x * 2.2 + i.how.z * 40));
    c *= 1 + free * (0.34 * (hair - 0.5) - 0.12 * i.on.y);
    // Round while it is a bit of picture, a dragged brush with a ragged end once it flies.
    float x4 = sq(sq(i.on.x + 0.35 * free * (hair - 0.5)));
    float edge = 1 - ramp(0.50, 1.0, lerp(sq(i.on.x), x4, free) + sq(i.on.y) * lerp(1, 0.9 + 0.5 * hair, free));
    float shown = edge * ramp(0, 0.05, u) * (1 - ramp(0.95, 1, u));
    c = sqrt(saturate(c));
    return float4(c * shown, shown) * alpha;
}
