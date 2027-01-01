// Travel. Comes after scene.hlsl. Every thing is cut out of both pictures and moves along one path; what lies behind
// it was filled in. Where each of them is in this frame was worked out in travel.rs.
Texture2D cut_a : register(t2);     // how much each thing covers, one channel per thing
Texture2D cut_b : register(t3);
Texture2D back_a : register(t4);    // the pictures without their things, half as big. Alpha = where something was taken out
Texture2D back_b : register(t5);
Texture2D desk : register(t6);      // picture B. Picture A is `tex`
Texture2D arrive : register(t7);    // made in pair.rs: how near A is in the last channel
Texture2D relief : register(t8);    // the same for B

#define ACTORS 6
cbuffer T : register(b1) {
    float4 to_a[ACTORS + 1];        // from the screen to picture A, and to picture B; the last is the background
    float4 to_b[ACTORS + 1];
    float4 what[ACTORS];            // channel in A, in B (-1 = not there), radius on screen, whether it is a disc
    float4 at[ACTORS];              // middle on screen, and its way in the last step
    float4 gain_a[ACTORS];          // light of A and of B, so that both agree at any moment
    float4 gain_b[ACTORS];
    float4 veil;                    // light of a night sky, the dark side of a planet is no darker; how far out of focus
    float4 rest;                    // how many, how far, shape and height of the pictures
};

float2 go(float4 m, float2 p) { return float2(m.x * p.x - m.y * p.y + m.z, m.y * p.x + m.x * p.y + m.w); }
/// 0 outside the picture and on its edge, 1 from `soft` inwards.
float inside(float2 uv, float soft) { float2 d = min(uv, 1 - uv); return saturate(min(d.x, d.y) / max(soft, 1e-4)); }
float3 lin(float3 c) { return c * c; }
float busy_(float2 p) { return 0.55 * noise(p) + 0.30 * noise(p * 2.3 + 17) + 0.15 * noise(p * 5.1 + 41); }

/// The background of one picture: itself, and the filling where something was taken out.
float3 behind(Texture2D pic, Texture2D fill, float2 uv, float lod) {
    float4 f = fill.SampleLevel(smp, uv, max(0, lod - 1));
    return lerp(lin(pic.SampleLevel(smp, uv, lod).rgb), lin(f.rgb), f.a);
}

/// The same out of focus, `r` heights wide.
float3 soft(Texture2D pic, Texture2D fill, float2 uv, float r) {
    float wide = r * rest.w / 2;    // in pixels of the filling
    if (wide < 0.25) return behind(pic, fill, uv, 0);
    float3 s = 0;
    float lod = max(0, log2(wide / 2.2));
    for (int i = 0; i < 16; i++) {
        float2 d = float2(cos(i * 2.39996), sin(i * 2.39996)) * sqrt((i + 0.5) / 16) * r;
        s += lin(fill.SampleLevel(smp, uv + d / float2(rest.z, 1), lod).rgb);
    }
    return lerp(behind(pic, fill, uv, 0), s / 16, smoothstep(0.25, 1.5, wide));
}

/// What one thing adds to the picture: its pixels less what shows through at soft edges. Also its glow, which reaches
/// beyond the edge, but not that of the `others`. Only planets glow: around anything else it is a strip of the old
/// background, which is there at the very ends (`rim` = 1) and then goes.
float3 light_of(Texture2D pic, Texture2D fill, float2 uv, float lod, float4 cut, float own, float others, float rim) {
    float4 f = fill.SampleLevel(smp, uv, max(0, lod - 1));
    float all = dot(cut, 1);
    float3 more = lin(pic.SampleLevel(smp, uv, lod).rgb) - saturate(1 - all) * lin(f.rgb);
    return lerp(clamp(more, 0, all), more, rim) * f.a * (all > 0.004 ? own / all : saturate(1 - 40 * others));
}

/// Along the edge of a disc with something behind it, the picture has both in the same pixels, and the disc would carry
/// a strip of the other along. There its colour comes from a few pixels further in. `p`: in heights of that picture,
/// `m`: its middle and radius there, `on`: 0 at the very end, where the picture is shown as it is.
float3 pure(float3 now, Texture2D pic, float2 p, float3 m, float own, float others, float on) {
    float2 d = p - m.xy;
    float far = length(d), deep = (m.z - far) * rest.w;     // in pixels
    float k = saturate(8 * others) * saturate(4 - deep) * on;
    if (k <= 0 || own <= 0) return now;
    float2 q = m.xy + d / max(far, 1e-4) * (m.z - 4 / rest.w);
    return lerp(now, lin(pic.SampleLevel(smp, q / float2(rest.z, 1), 0).rgb) * own, k);
}

float4 ps_travel(V i) : SV_Target {
    float2 wide_ = float2(rest.z, 1), p = i.uv * wide_;
    float m = rest.y;
    if (m <= 0 && plain()) return float4(tex.SampleLevel(smp, i.uv, 0).rgb * alpha, alpha);
    if (m >= 1) return float4((plain() ? desk.SampleLevel(smp, i.uv, 0).rgb : sqrt(saturate(toned(lin(desk.SampleLevel(smp, i.uv, 0).rgb))))) * alpha, alpha);
    float px = 1 / res.y;

    float3 c = 0;
    float left = 1;                 // how much of what lies further back still shows
    [loop] for (int n = 0; n < (int)rest.x; n++) {
        float2 off = p - at[n].xy;
        if (what[n].w > 0 && dot(off, off) > sq(what[n].z * 1.25 + 0.02)) continue;
        float2 pa = go(to_a[n], p), pb = go(to_b[n], p), ua = pa / wide_, ub = pb / wide_;
        float la = max(0, log2(length(to_a[n].xy) * rest.w * px)), lb = max(0, log2(length(to_b[n].xy) * rest.w * px));
        int ca = (int)what[n].x, cb = (int)what[n].y;
        float4 ma = cut_a.SampleLevel(smp, ua, la), mb = cut_b.SampleLevel(smp, ub, lb);
        float4 wa4 = cut_a.SampleLevel(smp, ua, 4), wb4 = cut_b.SampleLevel(smp, ub, 4);
        // Beyond the edge of its picture a disc is still known to be a disc.
        float disc = what[n].w * saturate((what[n].z - length(off)) / px / 1.6 + 0.5);
        float own_a = ca < 0 ? 0 : inside(ua, 0) > 0 ? ma[max(ca, 0)] : disc, own_b = cb < 0 ? 0 : inside(ub, 0) > 0 ? mb[max(cb, 0)] : disc;
        // Where a picture can tell: inside its frame and not behind something nearer.
        float hid_a = 0, hid_b = 0;
        for (int k = 0; k < 4; k++) { hid_a += k < ca ? wa4[k] : 0; hid_b += k < cb ? wb4[k] : 0; }
        float ka = ca < 0 ? 0 : inside(ua, 0.25 * m) * saturate(1 - 2.5 * hid_a), kb = cb < 0 ? 0 : inside(ub, 0.25 * (1 - m)) * saturate(1 - 2.5 * hid_b);
        // The surface changes in patches that belong to the thing and move with it.
        float2 q = (p - at[n].xy) / what[n].z;
        float patch_ = busy_(pb * 9 + 3);
        float w = smoothstep(-0.10, 0.10, lerp(-0.15, 1.15, smoothstep(0.12, 0.62, m)) - patch_);
        // Where only one of the pictures knows, it is that one.
        w *= 1 - ka * (1 - kb);
        w = 1 - (1 - w) * (1 - kb * (1 - ka));
        // Close to the edges of both, one that knows a little still counts more than one that knows nothing.
        float2 say = float2(1 - w, w) * saturate(float2(ka, kb) * 8);
        if (say.x + say.y > 1e-3) w = say.y / (say.x + say.y);
        float cover = lerp(own_a, own_b, w);
        // Its own light: the picture less what shows through from behind at soft edges.
        float oa = dot(wa4, 1) - (ca < 0 ? 0 : wa4[max(ca, 0)]), ob = dot(wb4, 1) - (cb < 0 ? 0 : wb4[max(cb, 0)]);
        float3 pa_ = light_of(tex, back_a, ua, la, ma, own_a, oa, max(what[n].w, 1 - smoothstep(0, 0.12, m)));
        float3 pb_ = light_of(desk, back_b, ub, lb, mb, own_b, ob, max(what[n].w, smoothstep(0.88, 1, m)));
        if (what[n].w > 0) {
            pa_ = pure(pa_, tex, pa, float3(go(to_a[n], at[n].xy), what[n].z * length(to_a[n].xy)), own_a, oa, smoothstep(0, 0.05, m));
            pb_ = pure(pb_, desk, pb, float3(go(to_b[n], at[n].xy), what[n].z * length(to_b[n].xy)), own_b, ob, smoothstep(0, 0.05, 1 - m));
        }
        pa_ *= gain_a[n].rgb;
        pb_ *= gain_b[n].rgb;
        c += left * max(lerp(pa_, pb_, w), cover * veil.rgb);
        left *= 1 - cover;
        if (left < 0.003) break;
    }
    if (left >= 0.003) {
        float2 ua = go(to_a[ACTORS], p) / wide_, ub = go(to_b[ACTORS], p) / wide_;
        if (dot(veil.rgb, 1) == 0) {
            // Near ground goes by faster than what is far away. Where a thing was taken out it is not the thing that counts.
            float na = arrive.SampleLevel(smp, ua, 0).w * (1 - back_a.SampleLevel(smp, ua, 5).a), nb = relief.SampleLevel(smp, ub, 0).w * (1 - back_b.SampleLevel(smp, ub, 5).a);
            ua += (ua - i.uv) * 0.9 * na;
            ub += (ub - i.uv) * 0.9 * nb;
        }
        float w = lerp(smoothstep(0.15, 0.75, m), smoothstep(0.22, 0.62, m), saturate(veil.w * 60));
        c += left * lerp(soft(tex, back_a, ua, veil.w), soft(desk, back_b, ub, veil.w), w);
    }
    c = sqrt(saturate(plain() ? c : toned(c)));
    float g = frac(52.9829189 * frac(dot(floor(i.pos.xy), float2(0.06711056, 0.00583715))));
    return float4((c + (g - 0.5) / 255 * saturate(sqrt(max(energy, 0)) * 20)) * alpha, alpha);
}
