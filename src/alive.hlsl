// The desktop picture while it reacts. Comes after scene.hlsl. Everything here is made of the picture: its things move
// in front of what lies behind them, its bright places glow, and light runs along the edges of its things.
// With nothing going on it is the picture to the last bit.
Texture2D cut : register(t2);       // how much each thing covers, one channel per thing. Half as big
Texture2D fill : register(t3);      // the picture without its things. Alpha = where something was taken out
Texture2D near : register(t4);      // how near everything is, 0 = far
Texture2D behind : register(t5);    // the picture with what lies behind its near things around their edges. Alpha = how near that is
Texture2D pic : register(t6);       // the picture itself, for ps_lean

cbuffer A : register(b1) {
    float4 at[4];       // middle on the screen, 1 / size, radius now
    float4 way[4];      // how far it has moved, whether it is a disc, how much its edge glows
    float4 back;        // shift and 1 / size of the background, how far bright places swell
    float4 lamp;        // colour of the picture's light, room for more of it
    float4 size;        // width, height in pixels, how many things, how bright
};

static const float TAU = 6.2831853;

float3 lin(float3 c) { return c * c; }

/// Catmull-Rom out of five reads: a picture that moves by parts of a pixel stays as sharp as one that stands still.
float3 crisp(float2 uv) {
    float2 n = float2(size.x * size.y, size.y), p = uv * n, m = floor(p - 0.5) + 0.5, f = p - m;
    float2 w0 = f * (-0.5 + f * (1 - 0.5 * f)), w1 = 1 + f * f * (-2.5 + 1.5 * f), w2 = f * (0.5 + f * (2 - 1.5 * f)), w3 = f * f * (-0.5 + 0.5 * f);
    float2 w = w1 + w2, a = (m - 1) / n, b = (m + w2 / w) / n, c = (m + 2) / n;
    float3 s = tex.SampleLevel(smp, b, 0).rgb * w.x * w.y;
    s += tex.SampleLevel(smp, float2(b.x, a.y), 0).rgb * w.x * w0.y + tex.SampleLevel(smp, float2(b.x, c.y), 0).rgb * w.x * w3.y;
    s += tex.SampleLevel(smp, float2(a.x, b.y), 0).rgb * w0.x * w.y + tex.SampleLevel(smp, float2(c.x, b.y), 0).rgb * w3.x * w.y;
    return saturate(s / (w.x * w.y + w.x * (w0.y + w3.y) + w.y * (w0.x + w3.x)));
}

/// A small copy, smoothed with a cubic curve: by itself it would show squares. `n` = size of the texture.
float4 smooth_(Texture2D from, float2 uv, float2 n, float lod) {
    lod = max(0, round(lod));
    n = max(1, n * exp2(-lod));
    float2 p = uv * n - 0.5, m = floor(p), f = p - m, o = 1 - f;
    float2 w0 = o * o * o / 6, w1 = (4 - 6 * f * f + 3 * f * f * f) / 6, w3 = f * f * f / 6, w2 = 1 - w0 - w1 - w3;
    float2 a = w0 + w1, b = w2 + w3, pa = (m - 0.5 + w1 / a) / n, pb = (m + 1.5 + w3 / b) / n;
    return a.y * (a.x * from.SampleLevel(smp, pa, lod) + b.x * from.SampleLevel(smp, float2(pb.x, pa.y), lod))
         + b.y * (a.x * from.SampleLevel(smp, float2(pa.x, pb.y), lod) + b.x * from.SampleLevel(smp, pb, lod));
}

/// Small copies fit the height of the picture: of the cut-outs, 3 is about 16 pixels of a 1080 high one.
static const float FIT = log2(size.y / 1080), LOD = 3 + FIT;
float2 whole() { return float2(size.x * size.y, size.y); }
/// The picture out of focus, about `r` heights wide.
float3 soft(float2 uv, float r) { return lin(smooth_(tex, uv, whole(), log2(r * size.y * 0.55)).rgb); }
/// The cut-outs out of focus.
float4 smooth_cut(float2 uv, float lod) { return smooth_(cut, uv, whole() * 0.5, lod + FIT); }

/// A wave at `d` behind (> 0) or ahead (< 0) of its front: a soft front, and a longer `tail`.
float crest(float d, float tail) { return d < 0 ? exp(-sq(d / 0.20)) : exp(-d / tail); }

float4 ps_alive(V i) : SV_Target {
    float stir = sound.w, in_ = max(wave_amp, 0), out_ = max(-wave_amp, 0);
    if (stir == 0 && beat == 0 && sound.x == 0 && wave_amp == 0 && turn.x == 0 && turn.y == 0 && turn.w == 0) {
        float3 c = tex.SampleLevel(smp, i.uv, 0).rgb;
        if (carry > 0) return float4(c, near.SampleLevel(smp, i.uv, 0).r);
        return float4((plain() ? c : sqrt(saturate(toned(lin(c))))) * alpha, alpha);
    }
    float2 wide = float2(size.x, 1), p = i.uv * wide, mid = wide * 0.5;
    int n = (int)size.z;

    // ---- What lies behind, a little larger and drifting, near ground more than the sky. Bright places in it swell.
    float far = 0.6 + 0.8 * smooth_(near, i.uv, whole() * 0.5, 5 + FIT).r;
    float2 q = mid + (p - mid - back.xy * far) * back.z;
    if (back.w > 0) {
        float e = 0.02;
        float2 up = float2(luma(tex.SampleLevel(smp, (q + float2(e, 0)) / wide, 5).rgb) - luma(tex.SampleLevel(smp, (q - float2(e, 0)) / wide, 5).rgb),
                           luma(tex.SampleLevel(smp, (q + float2(0, e)) / wide, 5).rgb) - luma(tex.SampleLevel(smp, (q - float2(0, e)) / wide, 5).rgb));
        q += back.w * up / (1 + 2 * length(up));
    }
    // The charger's wave starts below the screen. Bright places let it through sooner, and things hold it up, so it
    // closes around them. Power coming in rises and leaves light behind, power going out sinks back and takes some along.
    float2 from = p - float2(mid.x, 1.10);
    float wash = 0, ahead = 0, way_ = wave_amp < 0 ? -1 : 1, front = wave * 0.62, held = 0;
    if (wave_amp != 0) {
        held = n > 0 ? saturate(dot(smooth_cut(i.uv, 5), 1)) : 0;
        float r = length(from) + 0.16 * held - 0.30 * (luma(soft(i.uv, 0.12)) - size.w);
        wash = crest((front - r) * way_, in_ > 0 ? 0.30 : 0.55) * abs(wave_amp);
        ahead = exp(-sq((r - front - 0.30) / 0.20)) * in_;
        q -= from / max(length(from), 1e-3) * 0.014 * far * wash * way_ * (1 - held);
    }

    float2 uq = q / wide;
    float4 f = n > 0 ? fill.SampleLevel(smp, uq, 0) : 0;
    float3 c = lerp(lin(crisp(uq)), lin(f.rgb), f.a);
    float deep = carry == 0 ? 0 : f.a > 0.5 ? behind.SampleLevel(smp, uq, 0).a : near.SampleLevel(smp, uq, 0).r;

    // ---- The things, the nearest first in the list, so from behind to the front here.
    float all_edge = 0, cover_all = 0;
    float3 rim = 0;
    [loop] for (int k = n - 1; k >= 0; k--) {
        float2 off = p - at[k].xy;
        float reach = at[k].w;
        float2 home = at[k].xy - way[k].xy, pk = home + off * at[k].z, uk = pk / wide;
        float4 m4 = way[k].z > 0 ? cut.SampleLevel(smp, uk, 0) : smooth_cut(uk, 1);
        float own = m4[k], all = dot(m4, 1);
        float around = way[k].z > 0 ? saturate((reach - length(off)) / 0.09 + 1) : cut.SampleLevel(smp, uk, LOD + 1)[k];
        if (own > 0.003 || around > 0.003) {
            // Its own pixels less what shows through from behind at soft edges, as in travel.hlsl. What is close around it, such as a planet's glow or a shadow, goes along.
            float4 b = fill.SampleLevel(smp, uk, 0);
            float3 more_ = lin(crisp(uk)) - saturate(1 - all) * lin(b.rgb);
            float others = all - own;
            float3 body = all > 0.004 ? more_ * own / all : more_ * saturate(1 - 40 * others) * saturate(around * 30);
            c = c * (1 - own) + body * b.a;
            if (carry > 0 && own > 0.4) deep = near.SampleLevel(smp, uk, 0).r;
            cover_all = cover_all * (1 - own) + own;
            rim *= 1 - own;
            all_edge *= 1 - own;

            // Its edge: a narrow band inside and a soft one outside, which takes the colour the thing has there.
            float2 nrm = off / max(length(off), 1e-4);           // points outwards
            float inside_, outside_;
            if (way[k].z > 0) {
                float in__ = (reach - length(off)) * at[k].z;
                inside_ = own * exp(-max(in__, 0) / 0.007);
                outside_ = (1 - own) * exp(min(in__, 0) / 0.012) * 0.55 * around;
            } else {
                float fine = smooth_cut(uk, 2.5)[k], e_ = 0.030;
                float2 g = float2(cut.SampleLevel(smp, uk + float2(e_, 0) / wide, LOD + 1)[k] - cut.SampleLevel(smp, uk - float2(e_, 0) / wide, LOD + 1)[k],
                                  cut.SampleLevel(smp, uk + float2(0, e_) / wide, LOD + 1)[k] - cut.SampleLevel(smp, uk - float2(0, e_) / wide, LOD + 1)[k]);
                if (dot(g, g) > 1e-5) nrm = -normalize(g);
                inside_ = own * saturate(0.97 - fine) * 1.9;
                outside_ = (1 - own) * fine * 0.8;
            }
            float edge = saturate(inside_ + outside_);
            float3 skin = soft((way[k].z > 0 ? home + nrm * (reach * at[k].z - 0.012) : pk - nrm * 0.014) / wide, 0.016);
            float shine_ = luma(skin);
            float3 hue = skin / max(max(skin.r, max(skin.g, skin.b)), 0.04);
            // Music: the edge glows where the picture has light there already.
            rim += edge * hue * way[k].w * smoothstep(0.03, 0.36, shine_) * (way[k].z > 0 ? 0.85 : 0.50);
            // The wave lights the side it comes from first and then runs around.
            if (wave_amp != 0) {
                float2 to = normalize(from);
                float facing = -dot(nrm, to), rk = length(from);
                float lit = crest((front - rk - 0.10 * (1 - facing) * way_) * way_, 0.42);
                rim += edge * lit * (in_ * lerp(lamp.rgb, hue, 0.35) * 0.85 + out_ * 0.16 * float3(0.55, 0.75, 1.0));
            }
            // Something was plugged in: a glint runs once around it.
            if (turn.w > 0) {
                float a = frac(atan2(nrm.x, nrm.y) / TAU + 1 - turn.z);      // starts at the bottom
                float g = exp(-a * 7) + exp(-(1 - a) * 22);
                rim += edge * g * turn.w * lerp(lamp.rgb, hue, 0.45) * (way[k].z > 0 ? 0.95 : 0.75);
            }
            all_edge = max(all_edge, edge);
        }
    }

    // ---- Light. It only ever adds to what shines already, and the brighter the picture the less.
    float glow = sound.x, high_ = sound.z;
    float2 us = (p - way[0].xy * cover_all) / wide;
    if (glow > 0 || high_ > 0 || wave_amp != 0 || turn.w > 0) {
        float3 halo = soft(uq, 0.030), low = soft(uq, 0.12);
        float here = luma(halo), around_ = luma(low);
        float bright = smoothstep(0.10, 0.55, here) * smoothstep(0.0, 0.10, here - 0.72 * around_);
        if (high_ > 0) {
            // High tones: the finest lights twinkle, each at its own moment, so no larger area ever does.
            float3 fine = max(0, c - soft(uq, 0.008) - 0.02);
            c += fine * (1 - all_edge) * (1 - saturate(c)) * 2.6 * high_ * (0.5 + 0.5 * sin(t * 7 + noise(p * 34) * 11));
        }
        c += (1 - saturate(c)) * halo * bright * glow * 0.60 * lamp.w;
        // The wave: power coming in lifts the light of what it crosses, power going out takes light and colour away.
        float body_ = wash * lerp(1, 0.30, cover_all);          // it goes behind the things
        c += (1 - saturate(c)) * (c * 0.95 + halo * 0.50 + lamp.rgb * (0.004 + 0.06 * around_)) * body_ * step(0, wave_amp) * lamp.w;
        // Where there is light already it shows by the shade ahead of it.
        c *= 1 - 0.16 * saturate(ahead) * smoothstep(0.15, 0.75, around_) * (1 - held);
        if (wave_amp < 0) c = lerp(c, luma(c) * float3(0.86, 0.95, 1.04) * 0.66, saturate(0.80 * wash * lerp(1, 0.6, cover_all)));
        if (turn.w > 0 && n == 0) {
            // No things to run around: the glint crosses the picture and catches only what is bright.
            float d = (p.x + 0.5 * p.y) / (size.x + 0.5) - lerp(1.15, -0.15, turn.z);
            c += (1 - saturate(c)) * (halo * 0.8 + 0.5 * c) * exp(-sq(d / 0.10)) * turn.w;
        }
    }
    c += (1 - saturate(c)) * rim;
    c *= 1 - 0.20 * turn.y;      // coming back: as if it opened its eyes
    c = sqrt(saturate(plain() || carry > 0 ? c : toned(c)));
    float g = frac(52.9829189 * frac(dot(floor(i.pos.xy), float2(0.06711056, 0.00583715))));
    return float4((c + (g - 0.5) / 255 * saturate(8 * (stir + abs(wave_amp) + turn.y + abs(turn.x) + turn.w))) * alpha, carry > 0 ? deep : alpha);
}
