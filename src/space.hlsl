// What the places with a camera share. x = right, y = up, z = ahead, and a camera that only `pose` moves.
/// The engine ends its move with a small step, from 0.998 to 1. With a camera one would see it, so the way gets shorter there.
float arrived() { float r = 1 - pose; return 1 - r * r / (r + 0.02) * 1.02; }
#define pose arrived()

struct Eye { float3 at, right, up, ahead; float zoom; };

/// `zoom`: 1 = one sees 45 degrees up and down. `near`: how far the mouse moves the eye while it keeps looking at `to`.
Eye eye(float3 at, float3 to, float roll, float zoom, float near) {
    Eye e;
    float3 a = normalize(to - at), r = normalize(cross(float3(0, 1, 0), a)), u = cross(a, r);
    at += (r * lean.x - u * lean.y) * near;
    a = normalize(to - at);
    r = normalize(cross(float3(0, 1, 0), a));
    u = cross(a, r);
    float s, c;
    sincos(roll, s, c);
    e.at = at;
    e.ahead = a;
    e.right = r * c + u * s;
    e.up = u * c - r * s;
    e.zoom = zoom;
    return e;
}

/// Through the point `p` of `plane`.
float3 ray(Eye e, float2 p) { return normalize(e.ahead * e.zoom + e.right * p.x - e.up * p.y); }

/// The other way round: where a corner of a triangle comes to lie, moved by the ripple just as `plane` moves the rest.
float4 lies(Eye e, float3 at) {
    float3 d = at - e.at;
    float z = dot(d, e.ahead);
    float2 p = float2(dot(d, e.right), -dot(d, e.up)) * e.zoom;
    p = (p - float2(0.13 * turn.x, 0) * z) / (1 - 0.05 * turn.y);
    if (z > 0.01) {
        float2 o = p / z - float2(0, 1.2);
        float r = length(o) + 1e-4, ahead = r - wave;
        float front = abs(wave_amp) * exp(-sq(ahead / (ahead > 0 ? 0.27 : 0.48)));
        p += o / r * front * (wave_amp > 0 ? 0.13 : -0.10) * z;
    }
    return float4(p.x * res.y / res.x, -p.y, 0.02, z);
}

/// How much of the night there is, 0..1. Lamps go on with it. A low battery is no night.
float night() { return smoothstep(0.90, 0.66, light) * smoothstep(0.55, 0.80, sat); }

/// Noise in space from two reads of the flat one.
float noise3(float3 p) {
    float z = floor(p.z), f = p.z - z;
    f = f * f * (3 - 2 * f);
    float2 step = float2(37, 17);
    return lerp(noise(p.xy + step * z), noise(p.xy + step * (z + 1)), f);
}

float fbm3(float3 p, int octaves) {
    float s = 0, a = 0.5;
    for (int k = 0; k < octaves; k++) {
        s += a * noise3(p);
        p = float3(1.6 * p.x + 1.2 * p.y, 1.6 * p.y - 1.2 * p.x, 2.0 * p.z) + 17.3;
        a *= 0.5;
    }
    return s;
}

float4 random(float2 cell) { return cells.Load(int3(int2(cell) & 255, 0)); }

/// Stars in a flat piece of sky, `q` in units of half a screen. `px` = one pixel.
float stars(float2 q, float px, float share) {
    float v = 0, size = 0.06;
    for (int k = 0; k < 3; k++) {
        float2 g = q / size + 60 + k * 17, cell = floor(g);
        float4 n = random(cell + k * 31), m = random(cell.yx + 91);
        float2 r = frac(float2(n.x + m.y * 0.37, n.w + m.z * 0.71));
        float2 o = (g - cell - 0.5 - (r - 0.5) * 0.5) * size;
        float bright = frac(r.x * 7.3 + r.y * 3.1);
        float on = frac(r.x * 13.7 + r.y * 5.9) < share ? 1 : 0;
        float rad = size * lerp(0.013, 0.034, bright * bright * bright), real = max(rad, px * 0.85);
        v += on * exp(-dot(o, o) / (real * real)) * sq(rad / real) * (0.3 + 1.0 * bright);
        size *= 1.8;
    }
    return v;
}

Texture2DMS<float4, 4> samples : register(t12);
float4 ps_merge(V i) : SV_Target {
    int2 at = int2(i.pos.xy);
    return (samples.Load(at, 0) + samples.Load(at, 1) + samples.Load(at, 2) + samples.Load(at, 3)) * 0.25 * alpha;
}
