// The fluid. Everything is a pure function of the values below, so the exported lock image,
// the overlay and the desktop layer can never disagree about a frame.
cbuffer C : register(b0) {
    float2 res;     // pixels
    float t;        // fluid clock. engine.rs wraps it at 200 pi, so every rate here is a multiple of 0.01
    float pose;     // 0 = lock screen composition, 1 = desktop composition
    float energy;   // how fast the fluid is being pushed, 0..1
    float beat;     // loudness of the music, 0..1
    float wave;     // radius of the charger ripple
    float wave_amp; // > 0 bright (plugged in), < 0 dim (unplugged)
    float4 col[4];  // linear light, 0 = background
    float3 tint;
    float sat;
    float light;
    float blur;     // px radius, overlay only
    float alpha;
    float taps;     // the rest is for the overlay only: samples of the blur
    float2 part;    // share of the source texture that holds the picture
    float lod;      // mip level to read
    float carry;    // 1 = a picture that reacts writes how near it is into alpha, and leaves the light of the day to ps_lean
    float4 sound;   // light of the beat; middle and high tones; how much music stirs a picture
    float4 turn;    // a glance aside; coming back; a glint: how far it is, how strong
    float4 lean;    // from how far to one side it is seen, -1..1 each way
};
Texture2D tex : register(t0);
Texture2D cells : register(t1);  // random corners of each noise cell, made in gfx.rs
SamplerState smp : register(s0);

struct V { float4 pos : SV_Position; float2 uv : TEXCOORD0; };

V vs(uint id : SV_VertexID) {
    V o;
    o.uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(o.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}

float sq(float x) { return x * x; }
float luma(float3 c) { return dot(c, float3(0.2126, 0.7152, 0.0722)); }
float3 root(float3 c) { return pow(max(c, 1e-6), 1 / 2.4); }
float3 unroot(float3 c) { return pow(max(c, 1e-6), 2.4); }
/// Fine detail is mixed as roots, close to how the finished picture is stored. Then a line that is only part of a
/// pixel wide counts as much as the same line in a bigger picture that is blurred afterwards.
float3 mix(float3 a, float3 b, float x) { return unroot(lerp(root(a), root(b), x)); }
/// Light and colour of the day and of a low battery over the user's own picture `c`, in squared light.
/// Without either the picture is left alone to the last bit.
float3 toned(float3 c) { return max(0, lerp(luma(c).xxx, c, sat)) * tint * light; }
bool plain() { return tint.r == 1 && tint.g == 1 && tint.b == 1 && sat == 1 && light == 1; }
/// 0 on a dark background, 1 on a light one.
float paper() { return smoothstep(0.10, 0.45, luma(col[0].rgb)); }
/// The background darkens towards its corners. On a light one the same amount would look like dirt.
float corner(float v) { return lerp(v, 1 + 0.22 * (v - 1.05), paper()); }

/// Where something has moved to when it is seen from the side. `near`: -0.5 = farthest, 0.5 = nearest.
float2 side(float near) { return lean.xy * 0.06 * near; }

/// y runs from -1 (top) to 1, x as wide as the screen. The ripple bends whatever is drawn after it.
/// `ring`: > 0 light of the charger on its way up, < 0 what it leaves behind on its way out.
float2 plane(float2 uv, out float ring) {
    float2 p = (uv - 0.5) * float2(res.x / res.y, 1) * 2;
    p = p * (1 - 0.05 * turn.y) + float2(0.13 * turn.x, 0);
    float2 d = p - float2(0, 1.2);
    float r = length(d) + 1e-4;
    float ahead = r - wave;
    float front = abs(wave_amp) * exp(-sq(ahead / (ahead > 0 ? 0.27 : 0.48)));
    // On a light background light only shows next to some shade.
    ring = wave_amp > 0 ? front - 0.45 * paper() * wave_amp * exp(-sq((ahead - 0.40) / 0.24))
                        : wave_amp * smoothstep(-0.25, 0.38, ahead) * exp(-max(0, ahead) * 0.55);
    return p - d / r * front * (wave_amp > 0 ? 0.13 : -0.10);
}

float4 finish(float3 c, float ring, float4 pos) {
    // What is there lights up by itself. Only a trace of light lies on an empty background.
    c = ring > 0 ? c * (1 + lerp(0.95, 0.55, paper()) * ring) + ring * 0.014 * col[3].rgb : lerp(luma(c).xxx, c, 1 + 0.45 * ring) * (1 + 0.50 * ring);
    // A glint runs over it from the right, and the beat glows where it is bright already.
    float across = (pos.x / res.x - 0.5) * 2 + 0.45 * (pos.y / res.y - 0.5);
    c *= 1 + 1.1 * turn.w * exp(-sq((across - lerp(1.5, -1.5, turn.z)) / 0.20));
    c *= (1 + 0.34 * sound.x * smoothstep(0, 0.25, luma(c))) * (1 - 0.22 * turn.y);
    c = max(0, lerp(luma(c).xxx, c, sat)) * tint * light;
    c = c < 0.8 ? c : 0.8 + 0.2 * (1 - exp((0.8 - c) / 0.2)); // soft shoulder instead of clipping
    c = c < 0.0031308 ? c * 12.92 : 1.055 * pow(max(c, 1e-6), 1 / 2.4) - 0.055;
    // Fixed pattern, so smooth gradients never band and a frozen frame stays bit-identical.
    float n = frac(52.9829189 * frac(dot(floor(pos.xy), float2(0.06711056, 0.00583715))));
    return float4((c + (n - 0.5) / 255) * alpha, alpha);
}

// ---- Silky ribbons: flat bands that twist around their own middle line.

float4 ps_ribbons(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float ang = lerp(-0.62, -0.30, pose);
    float2 q = float2(p.x * cos(ang) - p.y * sin(ang), p.x * sin(ang) + p.y * cos(ang));
    q.y -= lerp(0.0, 0.34, pose);
    float2 go = float2(lean.x * cos(ang) - lean.y * sin(ang), lean.x * sin(ang) + lean.y * cos(ang)) * 0.06;
    float swing = 1 + 0.35 * energy + 0.30 * beat;

    float3 c = col[0].rgb * corner(1.25 - 0.45 * length(p - float2(0.5, -0.3)));
    for (int k = 0; k < 6; k++) {
        float f = k;
        float2 by = go * (f / 5 - 0.5);          // the last one lies in front
        float x = (q.x - by.x) * (0.85 + 0.06 * f);
        float2 s1, c1;
        sincos(float2(x * 1.10 + f * 0.55 + t * 0.21, x * 2.30 - f * 0.90 + t * 0.34), s1, c1);
        float mid = (f - 2.5) * lerp(0.15, 0.20, pose) + swing * (0.26 * s1.x + 0.11 * s1.y);
        // Twist angle along the band. Seen edge-on it gets thin, past that its back shows.
        float th = x * 1.05 + f * 0.62 + t * 0.27 + 0.7 * sin(x * 0.70 + f * 1.7 - t * 0.16);
        float wide = lerp(0.30, 0.36, pose) * (0.75 + 0.25 * sin(f * 2.4 + 1.0));
        float half_w = wide * abs(cos(th)) + 0.004;
        float dy = q.y - by.y - mid;
        float edge = half_w - abs(dy);
        if (edge < -0.65) continue;             // too far away even for the shadow
        float s = clamp(dy / half_w, -1, 1) * sign(cos(th));
        float slope = swing * (0.85 + 0.06 * f) * (0.286 * c1.x + 0.253 * c1.y);
        float cover = saturate(edge / (length(float2(1, slope)) * 2 / res.y) + 0.5);

        // Soft shadow on what lies behind.
        c *= 1 - 0.42 * exp(-max(0, -edge) * 9) * smoothstep(-0.25, 0.25, dy + 0.1);

        float bend = th + s * 0.85;             // the cloth is slightly curled across its width
        float lit = 0.5 + 0.5 * cos(bend * 2 - 0.9);
        float3 a = col[1 + k % 3].rgb, b = col[1 + (k + 1) % 3].rgb;
        float3 cloth = lerp(a, b, smoothstep(-1.1, 1.1, s + 0.8 * sin(x * 0.8 + f)));
        cloth = lerp(cloth * cloth * 0.55 + col[0].rgb * 0.25, cloth, lit);
        float thread = sin(s * 34 + 3 * sin(x * 1.4 + f)) * 0.5 + 0.5;
        float sheen = pow(lit, 9) * (0.45 + 0.35 * energy) + 0.05 * thread * lit;
        cloth += sheen * lerp(cloth, 1, 0.45) * 0.55;
        cloth += 0.30 * cloth * exp(-max(0, edge) * 70);  // bright hem
        c = lerp(c, cloth, cover * 0.94);
    }
    return finish(c * lerp(1.0, lerp(0.86, 0.95, paper()), pose), ring, i.pos);
}

// ---- Liquid blobs: round drops that merge. The field of one drop alone gives an exact sphere.

static const int BLOBS = 8;
struct Drops {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
    nointerpolation float3 at[BLOBS] : DROP;    // centre and squared radius, worked out once per frame
};

float3 drop(int k) {
    float f = k;
    float2 orbit = float2(sin(t * 0.17 + f * 2.40) + 0.45 * sin(t * 0.31 + f * 4.1), cos(t * 0.13 + f * 1.90) + 0.45 * sin(t * 0.29 + f * 5.3));
    float2 lock = orbit * float2(0.50, 0.40);
    float2 desk = float2(0.50, 0.10) + orbit * float2(0.84, 0.56);
    float size = frac(f * 0.618 + 0.2);         // big ones are near
    return float3(lerp(lock, desk, pose) * (1 + 0.10 * energy) + lean.xy * 0.08 * (size - 0.5),
                  sq((0.16 + 0.15 * size) * lerp(1.12, 1.0, pose) * (1 + 0.14 * beat)));
}

Drops vs_blobs(uint id : SV_VertexID) {
    V v = vs(id);
    Drops o;
    o.pos = v.pos;
    o.uv = v.uv;
    for (int k = 0; k < BLOBS; k++) o.at[k] = drop(k);
    return o;
}

float4 ps_blobs(Drops i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float field = 0, under = 0, ws = 0;
    float2 grad = 0;
    float3 rgb = 0;
    for (int k = 0; k < BLOBS; k++) {
        float r2 = i.at[k].z;
        float2 d = p - i.at[k].xy;
        float d2 = dot(d, d) + 0.25 * r2;     // rounded core, so small drops do not dent big ones
        float g = 1.25 * r2 / d2;
        field += g;
        grad += -2 * g / d2 * d;
        rgb += col[1 + k % 3].rgb * g * g;
        ws += g * g;
        float2 e = d - float2(0.05, 0.16);
        under += r2 / (dot(e, e) + 0.02);
    }
    rgb /= ws;

    float3 back = col[0].rgb * corner(1.30 - 0.45 * length(p - float2(-0.4, -0.7)));
    back = lerp(back, back * 0.45, saturate(under * 0.75 - 0.25));     // shadow
    back += rgb * 0.10 * saturate(field - 0.25);                         // colour bleeding out

    // Slope of the height sqrt(1 - 1 / field): a sphere for one drop, smooth where drops meet.
    float3 n = normalize(float3(-grad * 0.13 / sq(max(field, 1)), sqrt(saturate(1 - 1 / max(field, 1))) + 1e-3));
    float nz = n.z;
    float3 l = normalize(float3(-0.45, -0.75, 0.62));
    float dif = 0.5 + 0.5 * dot(n, l);
    float rim = pow(1 - nz, 2.5);
    float3 c = rgb * (0.16 + 1.05 * dif * dif);
    c += rgb * lerp(rgb, 1, 0.3) * 0.55 * pow(saturate(dot(n, normalize(float3(0.5, 0.8, 0.35)))), 3); // light through the drop
    c += rim * lerp(rgb, col[3].rgb, 0.5) * 0.35;
    float3 h = normalize(l + float3(0, 0, 1));
    c += (0.55 * pow(saturate(dot(n, h)), 60) + 0.10 * pow(saturate(dot(n, h)), 9)) * (1 + 0.5 * energy);
    float cover = saturate((field - 1) / (length(grad) * 2 / res.y) + 0.5);
    return finish(lerp(back, c, cover) * lerp(1.0, lerp(0.90, 0.96, paper()), pose), ring, i.pos);
}

// ---- Ink in water: folded noise, coloured by how much light the ink lets through.

float noise(float2 p) {
    float2 c = floor(p), f = p - c;
    f = f * f * f * (f * (f * 6 - 15) + 10);
    float4 n = cells.Load(int3(int2(c) & 255, 0));
    float2 m = lerp(n.xz, n.yw, f.x);
    return lerp(m.x, m.y, f.y);
}

float fbm(float2 p, int octaves) {
    float s = 0, a = 0.5;
    for (int k = 0; k < octaves; k++) {
        s += a * noise(p);
        p = float2(1.6 * p.x + 1.2 * p.y, 1.6 * p.y - 1.2 * p.x) + 17.3;
        a *= 0.5;
    }
    return s;
}

float2 circle(float rate, float r, float ph) { return r * float2(cos(t * rate + ph), sin(t * rate + ph)); }

float4 ps_ink(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float2 z = (p - side(-0.3)) * lerp(0.95, 0.80, pose) + 20;
    float2 a = float2(fbm(z + circle(0.11, 1.3, 0.0), 3), fbm(z + 5.2 + circle(0.09, 1.3, 2.0), 3));
    float2 b = float2(fbm(z + 2.4 * a + circle(0.13, 1.0, 1.0), 4), fbm(z + 2.4 * a + 8.3 + circle(0.10, 1.1, 4.0), 4));
    float f = fbm((z - side(0.5)) * float2(1.15, 0.80) + (2.9 + 0.5 * energy + 0.30 * beat) * b, 5);

    // Where the ink is: a falling plume on the lock screen, a cloud on the right on the desktop.
    float2 w = p - side(0.3) + (b - 0.5) * 1.5;
    float plume = exp(-sq(w.x / (0.42 + 0.30 * (w.y + 1)))) * smoothstep(1.35, 0.1, w.y);
    float cloud = exp(-sq((w.x - 0.95) / 0.95) - sq((w.y + 0.15) / 0.85));
    float body = lerp(plume, cloud, pose);

    float fold = 1 - abs(2 * frac(f * 2.2) - 1);                 // thin sheets seen edge-on
    float dens = body * (smoothstep(0.30, 0.62, f) * 1.5 + 1.1 * pow(fold, 5) * smoothstep(0.2, 0.5, f));
    float m1 = smoothstep(0.38, 0.62, a.x), m2 = smoothstep(0.42, 0.64, b.y);
    float3 ink = lerp(lerp(col[1].rgb, col[2].rgb, m1), col[3].rgb, m2 * 0.85);

    float3 water = col[0].rgb * (1.06 - 0.10 * length(p));
    float3 thin = water * exp(-dens * 1.5 * -log(clamp(ink, 0.004, 0.98)));
    float3 glow = lerp(water, ink * (0.75 + 0.6 * fold), 1 - exp(-dens * 1.7));
    // Light water filters light through the ink. In dark water that would be black, so the ink shines instead.
    float3 c = lerp(glow, thin, paper());
    return finish(c * lerp(1.0, 0.92, pose), ring, i.pos);
}

// ---- Overlay: blur and fade over the finished scene.

float3 source(float2 uv) {
    if (part.x < 1 || part.y < 1) {
        uv = 1 - abs(1 - abs(uv));                                   // mirrored, as the sampler does at the real edge
        uv = min(uv * part, part - 0.5 * exp2(ceil(lod)) / res);     // and never beyond the last pixel of the picture
    }
    return tex.SampleLevel(smp, uv, lod).rgb;
}

float4 ps_overlay(V i) : SV_Target {
    float3 c;
    if (blur < 0.12) {
        c = source(i.uv);
    } else {
        float3 s = 0; float ws = 0;
        int n = min((int)taps, 48);
        [loop] for (int k = 0; k < 48; k++) {
            if (k >= n) break;
            float r = sqrt((k + 0.5) / n);
            float th = k * 2.39996323;
            float w = exp(-2.0 * r * r);
            s += w * source(i.uv + float2(cos(th), sin(th)) * r * blur / res);
            ws += w;
        }
        c = s / ws;
    }
    return float4(c * alpha, alpha);
}
