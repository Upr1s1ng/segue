// ---- A theatre of cut paper. The eye flies through the frames into the land behind them.
static const int SHEETS = 9;

/// Three tiers on a stem. Negative inside.
float pine(float2 q, float h) {
    float y = q.y / h, tier = frac(y * 3), wide = (1 - floor(y * 3) / 3.6) * (1 - 0.62 * tier) * 0.26 * h;
    return max(abs(q.x) - wide, max(-q.y - 0.05, q.y - h));
}
float puff(float2 q, float2 at, float r) { return length(q - at) - r; }
/// A cloud on a string.
float cloud(float2 q, float2 at, float s) {
    q = (q - at) / s;
    if (abs(q.x) > 0.75) return (abs(q.x) - 0.45) * s;
    float d = min(min(puff(q, float2(0, 0.06), 0.17), puff(q, float2(-0.19, 0), 0.12)), min(puff(q, float2(0.19, 0.01), 0.13), puff(q, float2(0.34, -0.03), 0.08)));
    d = min(d, max(abs(q.y + 0.05) - 0.07, abs(q.x - 0.05) - 0.28));
    d = max(d, -0.12 - q.y);
    return min(d, max(abs(q.x) - 0.004, -q.y)) * s;
}
float hill(float x, int k) {
    float f = k - 4;
    // The last ones are mountains.
    [branch] if (k == 7) return 0.34 - 0.80 * abs(frac(x * 0.62 + 0.24) - 0.5) + 0.34 * abs(frac(x * 0.97 + 0.1) - 0.5) + 0.12 * abs(frac(x * 2.9) - 0.5) + 0.05 * abs(frac(x * 7.1) - 0.5);
    return -0.66 + 0.21 * f + (0.12 + 0.07 * f) * sin(x * (1.5 + 0.5 * f) + f * 2.1 + 0.6) + 0.05 * sin(x * 4.1 + f * 1.3);
}

/// How far outside the paper of sheet `k` the point is; negative = on paper. Roughly a distance.
float cut(float2 q, int k) {
    if (k < 4) {
        // Clouds all around an opening.
        const float n = 15;
        float2 wide = float2(1.74, 1.05) * (1 - 0.02 * k);
        float around = length(q / wide);
        if (around < 0.59) return 0.5;                   // the free middle
        if (around > 1.12) return -0.11;                 // nothing but paper
        float a = atan2(q.y / wide.y, q.x / wide.x) / 6.2831853 * n, cell = floor(a), d = (1 - around) * 0.9;
        [unroll] for (int i = -1; i <= 1; i++) {
            float c = cell + i + 0.5;
            float4 r = random(float2(fmod(c + n, n), 20 + k * 3));
            float2 v;
            sincos((c + (r.x - 0.5) * 0.5) / n * 6.2831853, v.y, v.x);
            d = min(d, length(q - v * wide * (1.0 + 0.05 * r.z)) - lerp(0.30, 0.42, r.y));
        }
        return d;
    }
    float d = (q.y - hill(q.x, k)) * 0.8;
    if (k < 6 && d > 0.45) return d;                     // above the tallest tree
    if (k < 7 && d > -0.1) {
        float step_ = k == 4 ? 0.34 : 0.22, cell = floor(q.x / step_);
        float4 n = random(float2(cell + 40, k * 5));
        // In front they stand at the sides and leave the middle free.
        float xm = (cell + 0.5 + (n.y - 0.5) * 0.35) * step_;
        if (n.x > (k == 4 ? 0.62 - 0.5 * smoothstep(0.6, 1.3, abs(xm)) : 0.36)) d = min(d, pine(float2(q.x - xm, q.y - hill(xm, k) + 0.04), (k == 4 ? 0.34 : 0.17) + 0.18 * n.z));
    }
    if (k == 5) {
        // A house.
        float2 h = q - float2(0.22, hill(0.22, 5) - 0.03);
        d = min(d, max(abs(h.x) - 0.10, abs(h.y - 0.06) - 0.08));
        d = min(d, max(h.y - 0.245 + abs(h.x) * 0.85, 0.13 - h.y));
        d = min(d, max(abs(h.x - 0.07) - 0.014, abs(h.y - 0.19) - 0.06));
    }
    if (k == 6) d = min(d, cloud(q, float2(0.06, 0.80), 1.0));
    if (k == 7) d = min(d, min(cloud(q, float2(1.95, 0.95), 1.3), cloud(q, float2(-1.25, 1.12), 0.9)));
    return d;
}

float3 dye(int k) {
    float w = paper();
    // Clouds get lighter towards the sky, and so do the hills.
    return k < 4 ? mix(col[2].rgb, mix(col[1].rgb, col[0].rgb, w), 0.04 + 0.26 * k) : mix(mix(col[1].rgb, col[2].rgb, 0.68), mix(col[1].rgb, lerp(col[3].rgb, col[0].rgb, w), lerp(0.14, 0.52, w)), (k - 4) / 3.0);
}

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float px = 2 / res.y;
    const float gap = 0.42;
    float3 at = float3(lerp(0, 0.10, pose) + lean.x * 0.16, lerp(0.02, -0.06, pose) - lean.y * 0.12, lerp(-1.55, 0.98, pose));
    float2 rd = float2(p.x, -p.y) / lerp(1.32, 1.20, pose);
    float2 lamp = float2(-0.34, 0.52);              // towards the light, per unit of depth

    // The back wall: sky, sun and its rings.
    float zb = 8 * gap + 1.1;
    float2 qb = at.xy + rd * (zb - at.z);
    float2 sun_at = float2(0.72, 0.62);
    float ds = length(qb - sun_at) * (1 - 0.22 * beat);
    float3 c = lerp(col[0].rgb, col[3].rgb, 0.22 * step(ds, 1.15) + 0.25 * step(ds, 0.78));
    float pb = px * (zb - at.z);
    c = lerp(c, lerp(col[3].rgb, 1, 0.3), saturate((0.42 - ds) / pb + 0.5));
    float back_z = zb;
    float hitz = zb; int who = 8;
    float3 paper_ = c; float cover_left = 1; float3 sum = 0;
    [loop] for (int k = 0; k < SHEETS - 1; k++) {
        float z = k * gap + (k >= 4 ? 0.55 : 0), d = z - at.z;
        if (d < 0.02) continue;
        float2 q = at.xy + rd * d;
        q.x += 0.10 * beat * cos(t * 0.9 + k * 1.3) * (k >= 4 ? saturate(q.y + 0.9) : 0);
        float far_ = cut(q, k), one = px * d;
        float in_ = saturate(0.5 - far_ / one);
        if (in_ <= 0) continue;
        float3 body = dye(k) * (0.97 + 0.06 * noise(q * 160)) * (0.97 + 0.06 * noise(q * 23));
        // Shade of the sheet in front of it.
        float shade = 1;
        [branch] if (k != 0 && k != 4) {
            float g = gap, s = cut(q + lamp * g * 0.28, k - 1);
            shade = 1 - (k < 4 ? 0.42 : 0.50) * smoothstep(0.13 * g + 0.02, -0.10 * g - 0.02, s);
        }
        if (k >= 6 && q.y > lerp(0.45, 0.36 + 0.05 * sin(q.x * 23), k - 6)) body = lerp(col[3].rgb, lerp(col[3].rgb, 1, 0.5), 0.5);                       // clouds
        body *= shade;
        if (k == 5) {
            float2 o = abs(q - float2(0.20, hill(0.22, 5) + 0.045)) - float2(0.030, 0.026);
            body = lerp(body, lerp(col[3].rgb, 1, 0.2) * lerp(1, 1.35, night()), saturate(0.5 - max(o.x, o.y) / one));
        }
        body += lerp(body, 1, 0.5) * 0.42 * smoothstep(-0.0035 - one, -0.001, far_) * step(far_, one) * 0.005 / (0.005 + one);      // the cut edge catches the light
        body *= lerp(1, smoothstep(0.02, 0.5, d), 0.6);
        sum += body * in_ * cover_left;
        cover_left *= 1 - in_;
        if (cover_left < 0.01) break;
    }
    // Shade of the clouds and the mountains on the wall.
    c *= 1 - 0.30 * smoothstep(0.10, -0.06, cut(at.xy + rd * (zb - at.z) + lamp * 0.20, 7));
    c = sum + c * cover_left;
    return finish(c * lerp(1.0, lerp(0.90, 0.96, paper()), pose), ring, i.pos);
}
