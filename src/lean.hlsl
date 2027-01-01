// The desktop picture seen from a little to one side: what is near moves against what is far. Comes after alive.hlsl.
// `tex` is the picture itself, or the picture while it reacts, with its depth in alpha.
cbuffer L : register(b1) {
    float4 eye;     // how far near and far move apart, in heights of the picture; what stays where it is; 1 = depth is in alpha
    float4 span;    // width and height in pixels of the picture, pixels of the depth
};

static const int STEPS = 18;

float depth_at(float2 uv) { return eye.w > 0 ? tex.SampleLevel(smp, uv, 0).a : near.SampleLevel(smp, uv, 0).r; }

/// Catmull-Rom as in `crisp`, for a picture of `n` pixels.
float3 clear_(float2 uv, float2 n) {
    float2 p = uv * n, m = floor(p - 0.5) + 0.5, f = p - m;
    float2 w0 = f * (-0.5 + f * (1 - 0.5 * f)), w1 = 1 + f * f * (-2.5 + 1.5 * f), w2 = f * (0.5 + f * (2 - 1.5 * f)), w3 = f * f * (-0.5 + 0.5 * f);
    float2 w = w1 + w2, a = (m - 1) / n, b = (m + w2 / w) / n, c = (m + 2) / n;
    float3 s = tex.SampleLevel(smp, b, 0).rgb * w.x * w.y;
    s += tex.SampleLevel(smp, float2(b.x, a.y), 0).rgb * w.x * w0.y + tex.SampleLevel(smp, float2(b.x, c.y), 0).rgb * w.x * w3.y;
    s += tex.SampleLevel(smp, float2(a.x, b.y), 0).rgb * w0.x * w.y + tex.SampleLevel(smp, float2(c.x, b.y), 0).rgb * w3.x * w.y;
    return saturate(s / (w.x * w.y + w.x * (w0.y + w3.y) + w.y * (w0.x + w3.x)));
}

float4 ps_lean(V i) : SV_Target {
    float wide = span.x / span.y;
    // The frame of the picture stands still, as that of a window does, so nothing beyond it ever comes into view.
    float2 rim = min(i.uv, 1 - i.uv) * float2(wide, 1) / 0.15;
    rim = saturate(rim);
    float2 s = eye.xy * rim * (2 - rim) / float2(wide, 1);

    // From near to far along the line of sight: the first thing it meets is the one that is seen.
    float z = 1, was = 1, n = 0, before = 1, last = 9, miss = 9, top = 0;
    float2 u = i.uv, by = u, at_ = u;
    [loop] for (int k = 0; k <= STEPS; k++) {
        z = 1 - k / (float)STEPS;
        u = i.uv - s * (z - eye.z);
        n = depth_at(u);
        if (n >= z) break;
        // It may pass close by the edge of something. How close tells how much of the pixel that covers.
        if (z - n > last && last < miss) { miss = last; by = at_; top = before; }
        last = z - n;
        at_ = u;
        was = z;
        before = n;
    }
    if (n > z && was > z) {
        // Between this step and the one before.
        float a = was - before, b = n - z;
        z = lerp(was, z, a / max(a + b, 1e-4));
        u = i.uv - s * (z - eye.z);
    }
    float3 c = clear_(u, span.xy);
    // Past the edge of something near it looks at the side of it, which no picture shows. What lies behind is there.
    float2 on = eye.xy / max(length(eye.xy), 1e-6) / float2(wide, 1) / span.w;
    float high = max(n, max(depth_at(u + on * 1.5), depth_at(u + on * 3.5)));
    if (high - z > 0.02) {
        float2 v = u;
        float back_ = 0;
        [unroll] for (int j = 0; j < 3; j++) { back_ = behind.SampleLevel(smp, v, 0).a; v = i.uv - s * (back_ - eye.z); }
        float3 b = behind.SampleLevel(smp, v, 0).rgb;
        float jump = high - back_;
        float gap = smoothstep(0.08, 0.14, jump) * smoothstep(0.10, 0.45, (high - z) / max(jump, 0.01));
        if (eye.w > 0) {
            // While it reacts, as much brighter or darker as it is beside there.
            float3 now = 0.02, still = 0.02;
            [unroll] for (int j = 1; j <= 4; j++) {
                float2 q = u - on * 2.5 * j;
                now += lin(tex.SampleLevel(smp, q, 0).rgb);
                still += lin(pic.SampleLevel(smp, q, 1).rgb);
            }
            b = sqrt(saturate(lin(b) * clamp(now / still, 0.4, 2.5)));
        }
        c = lerp(c, b, gap);
    }
    if (top - z > 0.05) c = lerp(c, clear_(by, span.xy), saturate(1.05 - miss / (0.30 * (top - z))));
    if (!plain()) c = sqrt(saturate(toned(lin(c))));
    return float4(c * alpha, alpha);
}
