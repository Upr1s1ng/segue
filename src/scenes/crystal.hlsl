// ---- Glass shapes that float in front of soft lamps. The eye walks around them.

/// What the glass stands in: a soft room with lamps. It is also what one sees bent through it.
float3 room(float3 d) {
    float w = paper();
    // A glow low down that goes from one colour to the other, under a calm sky.
    float3 glow = mix(col[1].rgb, col[2].rgb, smoothstep(-0.55, 0.50, d.x - 0.35 * d.y));
    float high = d.y + 0.16 * d.x + 0.10, on = exp(-sq(high / (high > 0 ? 0.34 : 0.46)));
    float3 c = mix(col[0].rgb * lerp(1, 1.02 - 0.06 * d.y, w), glow, lerp(0.90, 0.80, w) * lerp(1, 0.60, pose) * on);
    return mix(c, col[3].rgb, 0.55 * exp(-sq((d.x - 0.18) / 0.34) - sq((d.y + 0.10) / 0.16)));
}
/// Lamps that only show as reflections: two long windows.
float3 shine(float3 d) {
    float2 q = float2(atan2(d.x, d.y), d.z);
    float a = smoothstep(0.10, 0.04, abs(q.x + 0.75) - 0.16) * smoothstep(0.62, 0.50, abs(q.y + 0.1));
    float b = smoothstep(0.08, 0.03, abs(q.x - 0.9) - 0.05) * smoothstep(0.7, 0.55, abs(q.y));
    return (a * 1.5 + b * 0.8) * lerp(col[3].rgb, 1, 0.65) * (1 + 0.5 * night());
}

static const int SHAPES = 5;
float3 turned(float3 q, float2 a, float2 b) {
    q.xz = float2(q.x * a.y + q.z * a.x, q.z * a.y - q.x * a.x);
    q.yz = float2(q.y * b.y - q.z * b.x, q.z * b.y + q.y * b.x);
    return q;
}
float shape(float3 q, int k) {
    if (k == 0) { float2 r = float2(length(q.xy) - 0.96, q.z); return length(r) - 0.21; }                       // ring
    if (k == 1) { float3 b = abs(q) - 0.37; return length(max(b, 0)) + min(max(b.x, max(b.y, b.z)), 0) - 0.13; } // cube
    if (k == 2) return length(q) - 0.44;                                                                         // ball
    if (k == 3) { q.y -= clamp(q.y, -0.42, 0.42); return length(q) - 0.21; }                                     // pill
    float2 r = float2(length(q.xz) - 0.44, abs(q.y) - 0.07); return length(max(r, 0)) + min(max(r.x, r.y), 0) - 0.09; // coin
}
float3 slope(float3 q, int k) {
    const float e = 0.004;
    return normalize(float3(1, -1, -1) * shape(q + e * float3(1, -1, -1), k) + float3(-1, -1, 1) * shape(q + e * float3(-1, -1, 1), k)
                   + float3(-1, 1, -1) * shape(q + e * float3(-1, 1, -1), k) + shape(q + e, k));
}

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    // Through the ring and on to what floats behind it.
    float3 at = float3(lerp(0, -0.25, pose), lerp(0.10, -0.02, pose), lerp(-2.35, 1.25, pose));
    Eye e = eye(at, at + 3.5 * float3(lerp(0.0, 0.02, pose), lerp(0.07, 0.0, pose), 1), lerp(0, 0.14, pose), lerp(1.55, 1.45, pose), 0.20);
    float3 rd = ray(e, p);
    // The lamps stay with the eye, so that the picture keeps its light on the way.
    float3 back_of = float3(dot(rd, e.right), dot(rd, e.up), dot(rd, e.ahead));
    float3 c = room(back_of);
    static const float4 AT[SHAPES] = { float4(0.0, -0.16, 0.0, 1.20), float4(0.92, 0.30, 3.9, 0.82), float4(0.30, -0.66, 3.3, 0.46), float4(1.72, -0.34, 3.5, 0.66), float4(-0.26, 0.52, 4.9, 0.62) };
    float px = 2 / res.y / e.zoom;
    float best = 1e3; int who = -1; float3 hit = 0; float cover = 0;
    for (int k = 0; k < SHAPES; k++) {
        float4 s = AT[k];
        s.xyz += float3(0, 0.07 * sin(t * 0.30 + k * 1.9) * (1 + 1.2 * beat), 0) + 0.10 * energy * s.xyz;
        float3 o = e.at - s.xyz;
        float b = -dot(o, rd), h = s.w * s.w - dot(o, o) + b * b;
        if (h < 0) continue;
        h = sqrt(h);
        if (b - h > best || b + h < 0.05) continue;
        float2 u, v;
        // The ring only sways, so that there is a way through it.
        sincos(k ? t * 0.11 * (k & 1 ? 1 : -1) + k * 1.3 + 0.4 : 0.20 * sin(t * 0.20 + 0.6), u.x, u.y);
        sincos(k ? 0.25 * sin(t * 0.17 + k) + k * 0.9 + 0.35 : 0.16 * sin(t * 0.16 + 2.0), v.x, v.y);
        float3 from = turned(o, u, v), dir = turned(rd, u, v);
        float z = max(b - h, 0.02), end = b + h, near = 1e3, near_z = z;
        if (k == 0) {
            // The ring is flat: only what lies between its two faces counts.
            float2 s = (float2(-0.212, 0.212) - from.z) / (abs(dir.z) < 1e-3 ? 1e-3 : dir.z);
            z = max(z, min(s.x, s.y));
            end = min(end, max(s.x, s.y));
            if (z > end) continue;
        }
        [loop] for (int j = 0; j < 28; j++) {
            float d = shape(from + dir * z, k);
            if (d < near) { near = d; near_z = z; }
            z += d;
            if (d < 0.0015 || z > end) break;
        }
        float in_ = saturate(0.5 - near / (px * near_z) + 0.5);
        if (near < 0.002) in_ = 1;
        if (in_ <= 0 || near_z > best) continue;
        best = near_z;
        who = k;
        cover = in_;
        hit = 0;
        // Through the glass and out on the other side.
        float3 q = from + dir * near_z, n = slope(q, k);
        float face = saturate(-dot(n, dir));
        float3 in_dir = refract(dir, n, 1 / 1.42);
        float w = 0.03;
        [loop] for (int m = 0; m < 14; m++) {
            float d = -shape(q + in_dir * w, k);
            w += max(d, 0.004);
            if (d < 0.003) break;
        }
        float3 n2 = -slope(q + in_dir * w, k);
        float3 out_dir = refract(in_dir, n2, 1.42);
        float trapped = dot(out_dir, out_dir) < 0.5 ? 1 : 0;
        if (trapped > 0) out_dir = reflect(in_dir, n2);
        // Back to the eye's own directions.
        float3 o2 = float3(out_dir.x, out_dir.y * v.y + out_dir.z * v.x, out_dir.z * v.y - out_dir.y * v.x);
        o2 = float3(o2.x * u.y - o2.z * u.x, o2.y, o2.z * u.y + o2.x * u.x);
        float3 r = reflect(dir, n);
        float3 r2 = float3(r.x, r.y * v.y + r.z * v.x, r.z * v.y - r.y * v.x);
        r2 = float3(r2.x * u.y - r2.z * u.x, r2.y, r2.z * u.y + r2.x * u.x);
        float3 see = float3(dot(o2, e.right), dot(o2, e.up), dot(o2, e.ahead)), mir = float3(dot(r2, e.right), dot(r2, e.up), dot(r2, e.ahead));
        float3 split = float3(0.10, -0.06, 0);
        see = normalize(float3(see.xy * 1.7, see.z));
        float3 body = float3(room(normalize(see + split)).r, room(see).g, room(normalize(see - split)).b);
        // In a dark room the glass itself holds the two colours.
        body = lerp(body, mix(col[1].rgb, col[2].rgb, smoothstep(-0.5, 0.6, see.x - 0.6 * see.y)) * (0.35 + 0.9 * luma(body)), 0.60 * (1 - paper()));
        // A thin film on it that breaks the light into colours.
        float3 film = 0.5 + 0.5 * cos(6.2831853 * (1.3 * face + 0.5 * w + float3(0, 0.33, 0.67)));
        body = body * lerp(1, 0.55 + film, 0.45) + film * lerp(0.07, 0.02, paper()) * (1 - face);
        float3 tint_ = lerp(1, lerp(col[1 + (uint)k % 3].rgb, 1, 0.45), saturate(w * 0.75));
        body *= tint_ * lerp(1, 0.72, trapped);
        float fres = 0.04 + 0.96 * pow(1 - face, 4.5);
        hit = lerp(body, room(mir) * 1.1, fres) + shine(mir) * (0.35 + 0.65 * fres) * (1 + 0.5 * beat);
        // Light gathers where it leaves.
        hit += col[3].rgb * 0.35 * pow(saturate(dot(n2, -in_dir)), 8) * w;
    }
    if (who >= 0) c = lerp(c, hit, cover);
    return finish(c * lerp(1.0, lerp(0.90, 0.97, paper()), pose), ring, i.pos);
}
