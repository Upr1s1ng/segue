// ---- Contours: land that slowly rises and sinks, drawn only with its height lines. Lines that face
// the light are bright, the others lie in shade, so the eye sees hills.

float land(float2 q) {
    return 0.76 * noise(q) + 0.24 * noise(q * 2.03 + 11);
}

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float px = 2 / res.y;
    float light_ = paper();
    float zoom = lerp(1.00, 0.88, pose);
    float2 from = float2(lerp(31.2, 31.8, pose), 14.4) + circle(0.09, 0.6, 0);
    float swell = 1 + 0.20 * energy + 0.42 * beat;
    const float e = 0.01;
    float2 peak = lerp(float2(0.05, 0.10), float2(0.72, 0.20), pose);
    float tight = lerp(1.5, 1.1, pose);
    // What is high is near.
    [branch] if (lean.x != 0 || lean.y != 0) p -= side(0.8 * (land(p * zoom + from) + 0.70 * swell * exp(-dot(p - peak, p - peak) * tight)) - 0.5);
    float2 z = p * zoom + from;
    float2 d = p - peak;
    float hill = 0.70 * swell * exp(-dot(d, d) * tight);
    float h = land(z) + hill;
    float2 g = (float2(land(z + float2(e, 0)), land(z + float2(0, e))) - land(z)) / e * zoom - 2 * tight * d * hill;
    float steep = length(g);
    const float N = 24;
    float level = h * N - t * 1.50 / 6.2831853;
    float to = abs(frac(level) - 0.5) / max(steep * N, 1e-3);     // distance to the line
    float light = dot(g / max(steep, 1e-3), normalize(float2(0.55, 0.83)));
    float lit = smoothstep(-0.55, 0.85, light);
    float wide = lerp(0.0016, 0.0042, abs(light)) * saturate(0.35 + steep) * (1 + 0.3 * light_);
    float w = max(wide, px * 0.7);
    float a = saturate((w - to) / px + 0.5) * min(1, wide / w);
    float high = saturate((h - 0.25) / 1.0);
    float3 hue = lerp(lerp(col[1].rgb, col[2].rgb, smoothstep(0.10, 0.50, high)), col[3].rgb, smoothstep(0.45, 0.90, high));
    float3 ground = col[0].rgb * (1 + 0.28 * light * saturate(steep * 0.8));
    ground = lerp(ground, hue, lerp(0.012, 0.06, light_) * high * high);
    float3 shade = lerp(hue * 0.22, hue * 0.60, light_);
    float3 bright = lerp(hue * 1.25, lerp(hue, 1, 0.25), light_);
    float calm = lerp(1, 0.35 + 0.65 * smoothstep(-1.4, 0.4, p.x), pose);
    a = lerp(a, saturate(2 * wide * steep * N), smoothstep(3.0, 1.5, 1 / max(steep * N * px, 1e-3)));
    return finish(mix(ground, lerp(shade, bright, lit), a * calm), ring, i.pos);
}
