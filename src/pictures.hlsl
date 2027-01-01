// The user's own two pictures. Comes after scene.hlsl and shares its constants, noise and vertex shader.
// pose = 0 gives picture A and pose = 1 gives picture B, both to the last bit: nothing here may add to either end.
Texture2D desk : register(t2);      // picture B. Picture A is `tex`
Texture2D arrive : register(t3);    // when the change gets here, 0..1: ink, liquid, silk. Made in pair.rs from both pictures
Texture2D relief : register(t4);    // light of A and B with their shapes kept; nearness of A and B
Texture2D shift : register(t5);     // where each spot of A went in B, and how sure that is

static const float PI = 3.14159265;

/// Light is added up on a gamma of 2, close enough to the real curve and exact on the way back.
float3 a_at(float2 uv, float lod) { float3 c = tex.SampleLevel(smp, uv, lod).rgb; return c * c; }
float3 b_at(float2 uv, float lod) { float3 c = desk.SampleLevel(smp, uv, lod).rgb; return c * c; }
float2 wide() { return float2(res.x / res.y, 1); }
float push() { return sqrt(max(energy, 0)); }           // speed of the unlock, 0 at both ends
float3 shine(float3 c, float3 s) { return c + s * saturate(1 - c); }

float4 give(float3 c, float busy, float4 pos) {
    c = sqrt(saturate(plain() ? c : toned(c)));
    float n = frac(52.9829189 * frac(dot(floor(pos.xy), float2(0.06711056, 0.00583715))));
    return float4((c + (n - 0.5) / 255 * saturate(busy * 20)) * alpha, alpha);
}

/// A soft disc out of a few reads, for wide blurs that a mip level alone would show as squares.
float3 a_soft(float2 uv, float r) {
    if (r < 0.0006) return a_at(uv, 0);
    float lod = max(0, log2(r * res.y * 0.55)); float3 s = a_at(uv, lod);
    for (int k = 0; k < 6; k++) { float2 o; sincos(k * PI / 3 + 0.3, o.y, o.x); s += a_at(uv + o * r / wide(), lod); }
    return s / 7;
}
float3 b_soft(float2 uv, float r) {
    if (r < 0.0006) return b_at(uv, 0);
    float lod = max(0, log2(r * res.y * 0.55)); float3 s = b_at(uv, lod);
    for (int k = 0; k < 6; k++) { float2 o; sincos(k * PI / 3 + 0.3, o.y, o.x); s += b_at(uv + o * r / wide(), lod); }
    return s / 7;
}

/// Wider still and with fewer reads: the light a whole part of a picture lies in.
float3 a_wide(float2 uv) {
    float lod = max(0, log2(res.y * 0.085)); float3 s = a_at(uv, lod);
    for (int k = 0; k < 4; k++) { float2 o; sincos(k * PI / 2 + 0.5, o.y, o.x); s += a_at(uv + o * 0.11 / wide(), lod); }
    return s / 5;
}
float3 b_wide(float2 uv) {
    float lod = max(0, log2(res.y * 0.085)); float3 s = b_at(uv, lod);
    for (int k = 0; k < 4; k++) { float2 o; sincos(k * PI / 2 + 0.5, o.y, o.x); s += b_at(uv + o * 0.11 / wide(), lod); }
    return s / 5;
}

/// The light of a picture without its detail.
float3 a_low(float2 uv) { return a_soft(uv, 0.055); }
float3 b_low(float2 uv) { return b_soft(uv, 0.055); }

/// `c` with its own light `low` exchanged for `both`, `k` of the way. Under one light two pictures meet without a seam:
/// only what is in them changes. First as much as lighting can do, the rest as a haze.
float3 under(float3 c, float3 low, float3 both, float k) {
    float3 g = clamp((both + 0.02) / (low + 0.02), 0.45, 1.9);
    return lerp(c, max(0, c * g + both - low * g), k);
}
/// The one light while A becomes B, and how much of it there is `d` away from where the two meet: none at either end.
float3 between(float3 la, float3 lb) { return lerp(la, lb, smoothstep(0.08, 0.92, pose)); }
float meet(float d, float reach) { return saturate(5 * pose * (1 - pose)) * lerp(0.40, 0.92, exp(-sq(d / reach))); }

// ---- Liquid melt: A turns into a thick clear film that runs down and off B.

float film(float2 uv) {
    float2 p = uv * wide();
    float2 w = float2(noise(p * 2.6 + float2(3, 9 - 0.10 * t)), noise(p * 2.6 + float2(31, 5 - 0.10 * t))) - 0.5;
    return arrive.SampleLevel(smp, uv + w * float2(0.07, 0.10), 0).g + 0.05 * (noise(p * float2(7, 2.5) + float2(0, -0.2 * t)) - 0.5);
}

float4 ps_melt(V i) : SV_Target {
    float front = lerp(-0.19, 1.36, pose), k = push(), wet = saturate(k * 1.6);
    float2 e = float2(0.005, 0);
    float a = film(i.uv);
    float2 g = float2(film(i.uv + e.xy / wide()) - a, film(i.uv + e.yx) - a) / e.x;  // points to where it melts later
    float steep = clamp(length(g), 0.45, 6);
    float s = (front - a) / steep;                          // height of the screen = 1. Above 0 the film is gone
    float x = saturate(-s / 0.060);                         // 0 at the rim of the film, 1 where it is flat
    float height = sqrt(saturate(1 - sq(1 - x)));           // round, as a drop is
    float2 n = g / steep * (1 - x);                         // sideways part of the way the surface faces
    float3 nn = float3(n, max(height, 0.05));

    float run = smoothstep(-0.55, 0.05, front - a) * wet;
    float2 ua = i.uv - float2(0, 0.13 * run * run) + n * (1 - height) * 0.10 / wide();
    float3 la = a_wide(ua), lb = b_wide(i.uv), both = between(la, lb);
    float one = meet(s, 0.42);
    float3 soft = under(a_at(ua, 5), la, both, one);
    float3 ca = lerp(under(a_at(ua, 1.5 * run), la, both, one), soft, 0.30 * run);
    float3 through = under(b_at(i.uv - n * 0.07 / wide(), 1), lb, both, one);     // near its rim the film is clear
    ca = lerp(ca, through * (0.55 + 0.9 * soft), 0.75 * (1 - x) * (1 - x) * wet);
    ca *= 1 - 0.55 * pow(1 - height, 2) * wet;
    float key = pow(saturate(dot(nn, normalize(float3(-0.40, -0.62, 0.68)))), 40);
    float fill = pow(saturate(dot(nn, normalize(float3(0.30, 0.86, 0.42)))), 5);
    ca = shine(ca, wet * (1.0 * key + 0.7 * fill * (soft + 0.05)) * step(x, 0.999));

    float late = 1 - smoothstep(0, 0.45, front - a);        // B still wet behind it
    float2 ub = i.uv - float2(0, 0.045 * late * late) * wet;
    float3 cb = under(b_at(ub, 0), lb, both, one);
    cb *= 1 - (0.32 * exp(-max(s, 0) / 0.022) + 0.15 * exp(-max(s, 0) / 0.09)) * wet;     // the film's shadow

    float cover = smoothstep(-1.0, 1.0, s * res.y);
    return give(lerp(ca, cb, cover), k, i.pos);
}

// ---- Ink bleed: B soaks through A like ink through wet paper, colour first, detail after.

float4 ps_bleed(V i) : SV_Target {
    float front = lerp(-0.30, 1.75, pose), k = push();
    float2 p = i.uv * wide();
    float2 w = float2(fbm(p * 5 + 11, 4), fbm(p * 5 + 47, 4)) - 0.47;
    float a = arrive.SampleLevel(smp, i.uv + w * 0.10, 0).r;
    float fine = fbm(p * 16 + w * 4, 3) - 0.44;
    float d = front - a - 0.16 * fine;

    float halo = smoothstep(-0.28, 0.02, d);
    float3 stain = b_at(i.uv + w * 0.05, 6);
    float3 la = a_wide(i.uv), lb = b_wide(i.uv), both = between(la, lb);
    float one = meet(d, 0.36);
    float cover = smoothstep(-0.07, 0.12, d);
    float3 ca = 0, cb = 0;
    if (cover < 1) ca = under(a_soft(i.uv, 0.004 * halo * saturate(k * 2)), la, both, one);
    ca *= lerp(1, saturate(stain / max(max(stain.r, max(stain.g, stain.b)), 0.02)) * 0.80 + 0.15, 0.50 * halo * halo * step(0.0001, pose));

    float young = 1 - smoothstep(0.0, 0.62, d);             // how fresh the ink is here
    if (cover > 0) cb = b_soft(i.uv + w * 0.10 * young * saturate(k * 1.5), 0.030 * young * young);
    cb = under(cb, lb, both, one);
    cb = lerp(cb, cb * cb * 1.5, 0.35 * young);
    float rim = exp(-sq((d - 0.035) / 0.035)) + 0.35 * exp(-sq((d - 0.15) / 0.05));
    cb *= 1 - 0.30 * rim * saturate(k * 2);
    return give(lerp(ca, cb, cover), k, i.pos);
}

// ---- Silk wipe: a sheet with B on it is drawn across A, in folds.

/// How high the cloth stands at `d` behind the hem.
float cloth(float d, float across, float amp) {
    float sway = 1.3 * sin(across * 2.3 + 0.35 * t) + 0.5 * sin(across * 5.3 - 0.4 * t + 2);
    float a = sin(d * 17 + sway), b = sin(d * 39 - 1.7 * sway + 3 * noise(float2(across * 2.5 + 7, d * 3)));
    float c = 1 - sqrt(a * a + 0.012 + 0.30 * sq(1 - amp));   // folds are sharp in the rush and round off as it calms down
    return amp * (0.72 * c * abs(c) + 0.62 * a + 0.22 * b) * smoothstep(0, 0.07, d) * exp(-max(d, 0) * 2.2);
}

float4 ps_silk(V i) : SV_Target {
    float k = push(), amp = saturate(k * 1.5);
    float2 p = i.uv * wide(), dir = normalize(float2(0.86, -0.50));
    float across = dot(p, float2(-dir.y, dir.x));
    float bow = 0.06 * sin(across * 2.6 + 0.30 * t) + 0.025 * sin(across * 7.1 - 0.22 * t + 1.7);
    float d = lerp(-0.20, 1.46, pose) - arrive.SampleLevel(smp, i.uv, 0).b - bow;     // behind the hem
    float slope = (cloth(d + 0.004, across, amp) - cloth(d, across, amp)) / 0.004;
    float gather = smoothstep(0, 0.05, d) * exp(-max(d, 0) * 2.2) * amp;
    float3 n = normalize(float3(-slope * 0.11 * dir, 1));

    float2 ub = i.uv - dir / wide() * (0.0030 * slope + 0.10 * gather);
    float3 la = a_wide(i.uv), lb = b_wide(ub), both = between(la, lb);
    float one = meet(d, 0.40);
    float3 cb = under(b_at(ub, 0), lb, both, one);
    float3 tint = under(b_at(i.uv - dir / wide() * 0.05 * gather, 5), lb, both, one);
    float dif = dot(n, normalize(float3(-0.55, -0.35, 0.76))) / 0.76;
    cb = lerp(cb, cb * dif * dif + 0.16 * tint * saturate(1 - dif), saturate(gather * 1.6));
    float gloss = pow(saturate(dot(n, normalize(float3(-0.42, 0.22, 0.86)))), 22) * gather;
    cb = shine(cb, gloss * (0.85 * tint + 0.035));

    float3 ca = under(a_at(i.uv, 0), la, both, one);
    float behind = max(-d, 0);
    ca *= 1 - (0.30 * exp(-behind / 0.018) + 0.22 * exp(-behind / 0.075)) * amp;    // the sheet floats just above
    cb = lerp(cb, ca * 0.5 + cb * 0.6, 0.45 * exp(-max(d, 0) / 0.03) * amp);           // thin at the hem
    float cover = smoothstep(-1.2 / res.y, 1.2 / res.y, d);
    float seam = exp(-sq((d - 0.004) / 0.0025)) * amp;
    return give(shine(lerp(ca, cb, cover), seam * (0.6 * tint + 0.10)), k, i.pos);
}

// ---- Ripple from the bottom: rings spread, and B comes up behind the first of them.

float4 ps_rings(V i) : SV_Target {
    float k = push(), amp = saturate(k * 1.5);
    float2 p = i.uv * wide(), q = p - float2(0.5 * wide().x, 1.16);
    // Light places are higher, so the ring gets there sooner. Their soft shape is what bends the silk, too.
    float light_ = arrive.SampleLevel(smp, i.uv, 0).b * (0.86 * wide().x + 0.72) - 0.86 * p.x - 0.50 * (1 - p.y);
    float r = length(q) - 0.55 * (light_ - 0.11) + 0.045 * (noise(p * 2.2 + 5) - 0.5);
    float d = lerp(-0.12, 2.30, pose) - r;
    float env = (d > 0 ? exp(-d * 2.1) : exp(-sq(d / 0.045))) * amp;
    float ph = d * 27;
    float2 sc; sincos(ph, sc.x, sc.y);
    float slope = sc.y * env;
    float lens = exp(-sq((d - 0.045) / 0.060)) * amp;
    // Any stronger and the picture would fold over itself.
    float2 o = normalize(q) / wide() * (slope * 0.022 + 0.022 * lens * clamp((0.045 - d) / 0.045, -1.5, 1.5));
    float cover = smoothstep(0.015, 0.110, d);              // under the first crest, where the picture bends most
    float3 ca = 0, cb = 0;
    if (cover < 1) ca = float3(a_at(i.uv + o * 0.86, 0).r, a_at(i.uv + o, 0).g, a_at(i.uv + o * 1.14, 0).b);
    if (cover > 0) cb = float3(b_at(i.uv + o * 0.86, 0).r, b_at(i.uv + o, 0).g, b_at(i.uv + o * 1.14, 0).b);
    float3 la = a_wide(i.uv + o), lb = b_wide(i.uv + o), both = between(la, lb);
    float one = meet(d, 0.45);
    float3 c = lerp(under(ca, la, both, one), under(cb, lb, both, one), cover);
    float3 near = lerp(lerp(la, lb, cover), both, one);
    c *= 1 + 0.50 * slope * smoothstep(0.02, 0.12, d) - 0.18 * env * sc.x - 0.25 * lens * saturate(d / 0.1);
    float glint = pow(saturate(0.5 + 0.5 * cos(ph - 0.55)), 24) * env * env;
    float crest = exp(-sq((d - 0.052) / 0.012)) * amp;      // a thin line of light on the first ring
    c = shine(c, glint * (0.8 * near + 0.5 * c) + crest * (0.45 * near + 0.03));
    return give(c, k, i.pos);
}

// ---- Depth drift: we move through A. Its far parts open and show B, its near parts grow, blur and pass us by.

float4 ps_depth(V i) : SV_Target {
    float k = push(), m = pose, back = 1 - m;
    float2 mid = float2(0.5, 0.46), v = i.uv - mid;

    float nb = relief.SampleLevel(smp, i.uv, 0).w;
    float2 ub = mid + v * (1 - back * (0.08 + 0.18 * nb));
    float2 ua = mid + v / (1 + 0.16 * m);
    // Behind the near layer it opens with the rest, or that would show twice.
    float d = lerp(-0.18, 1.75, pose) - min(relief.SampleLevel(smp, ua, 0).z, 0.50);
    float cover = smoothstep(-0.04, 0.17, d);
    float3 ca = 0, cb = 0;
    if (cover < 1) ca = a_at(ua, 0);
    if (cover > 0) cb = b_soft(ub, 0.028 * sq(saturate(back * 1.25 - 0.12)) * (0.5 + nb));
    float3 la = a_wide(ua), lb = b_wide(ub), both = between(la, lb);
    float one = meet(d, 0.60);
    ca = under(ca, la, both, one); cb = under(cb, lb, both, one);
    cb *= 1 - 0.22 * exp(-max(d, 0) / 0.10) * saturate(k * 1.5);
    float3 c = lerp(ca, cb, cover);

    // The near layer as a sheet of its own, out of focus with soft edges, as a lens would show it.
    // We go through the middle of it, so it opens there first.
    float gone = smoothstep(0, 0.55, lerp(-0.10, 1.65, saturate((m - 0.40) / 0.46)) - length(v * wide()) * min(1.0, 1.1 / length(0.54 * wide())));     // also on very wide screens
    if (gone < 1 && m > 0) {
        float2 un = mid + v / (1 + 0.16 * m + 2.3 * m * m * m);
        float blurry = 0.075 * smoothstep(0.30, 0.85, m), lod = blurry > 0.0006 ? max(0, log2(blurry * res.y * 0.42)) : 0;
        float4 near = 0;
        int reads = blurry * res.y < 14 ? 7 : 11;
        [loop] for (int n = 0; n < 11; n++) {
            if (n >= reads) break;
            float2 o; sincos(n * 2.39996, o.y, o.x);
            float2 at = un + o * sqrt(n / (reads - 1.0)) * blurry / wide();
            float here = smoothstep(0.52, 0.66, relief.SampleLevel(smp, at, 0).z);
            near += float4(a_at(at, lod) * here, here);
            if (blurry < 0.0006) { near *= reads; break; }
        }
        near *= (1 - gone) / reads;
        near.rgb = lerp(near.rgb, near.a * under(near.rgb / max(near.a, 0.001), la, both, 1), 0.8 * one);
        c = c * (1 - near.a) + near.rgb;
    }
    return give(c, k, i.pos);
}

// ---- Match: the same scene twice. Shapes move to where they belong while the light changes over them.

float4 ps_match(V i) : SV_Target {
    float k = push(), m = smoothstep(0, 1, pose);
    m = lerp(m, 1 - sq(1 - pose), 0.5);
    float2 x = i.uv;
    for (int n = 0; n < 3; n++) x = i.uv - m * 0.5 * shift.SampleLevel(smp, x, 0).xy;
    float2 f = 0.5 * shift.SampleLevel(smp, x, 0).xy;
    float2 ua = i.uv - m * f, ub = i.uv + (1 - m) * f;
    float2 h = relief.SampleLevel(smp, ua, 0).xy;
    float a = saturate(0.5 + 0.9 * (h.x - 0.5));            // the brightest places hold on to their light longest
    float w = smoothstep(0, 0.55, lerp(0, 1.55, pose) - a) * step(0.0001, pose);
    // Another crop of the scene: beyond the edge of B there is only its last bit of colour, softly.
    float2 beyond = max(0, max(-ub, ub - 1)) * res;
    float lod_ = log2(1 + max(beyond.x, beyond.y));
    float3 la = a_wide(ua), lb = b_wide(saturate(ub)), both = between(la, lb);
    float one = meet(0, 1) * 0.8;
    return give(lerp(under(a_at(ua, 0), la, both, one), under(b_at(saturate(ub), lod_), lb, both, one), w), k, i.pos);
}
