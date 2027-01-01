// ---- Paper hills: cut sheets, each casting a soft shadow on the one behind. The sun rises between them.

float ridge(float x, float f) {
    return 0.17 * sin(x * (1.1 + 0.13 * f) + f * 2.1) + 0.075 * sin(x * (2.7 - 0.12 * f) + f * 4.7) + 0.02 * sin(x * 6.1 + f * 1.3);
}

float4 ps_style(V i) : SV_Target {
    float ring;
    float2 p = plane(i.uv, ring);
    float px = 2 / res.y;
    float grain = noise(i.pos.xy * 1080 / res.y * 0.45) - 0.5;
    float3 sky = lerp(col[0].rgb, lerp(col[0].rgb, col[1].rgb, lerp(0.10, 0.45, paper())), smoothstep(-0.7, 0.9, p.y));
    float2 sun = lerp(float2(-0.05, 0.16), float2(0.86, -0.42), pose) + side(-0.5);
    float r = length(p - sun), big = lerp(0.44, 0.30, pose);
    // Two rings of paper around the sun, as if the sky were cut too.
    float3 c = sky;
    for (int n = 2; n >= 0; n--) {
        float e = r - big * (1 + 0.55 * n * (1 + 0.25 * energy));
        float3 sheet = n == 0 ? lerp(col[1].rgb, 1, 0.12) * (1.12 - 0.30 * saturate((p.y - sun.y) / big * 0.5 + 0.5)) : lerp(sky, lerp(col[1].rgb, 1, 0.35), lerp(0.16, 0.30, paper()) - lerp(0.05, 0.11, paper()) * n);
        c *= 1 - (n == 0 ? 0.20 : 0.07) * exp(-max(e, 0) * 16);
        c = lerp(c, sheet, saturate(0.5 - e / px));
    }
    for (int k = 0; k < 6; k++) {
        float f = k;
        float near = (f + 1) / 6;
        float2 at = p - side(near - 0.5);
        float x = at.x + (0.10 + 0.30 * near) * sin(t * 0.17) + pose * 0.9 * near + f * 3.1;
        // On the lock screen the sheets form a valley.
        float valley = lerp(0.30, 0.05, pose) * sq(at.x * 0.75) * near;
        float y = lerp(0.12, 0.30, pose) + 0.165 * f - valley - ridge(x, f) * (1.1 - 0.35 * near) * (1 + 0.18 * energy + 0.45 * beat);
        float e = at.y - y;
        c *= 1 - 0.34 * exp(-max(-e, 0) * 9) * step(e, px);
        float3 sheet = near < 0.5 ? lerp(lerp(col[1].rgb, col[0].rgb, lerp(0.70, 0.35, paper())), col[2].rgb, near * 2) : lerp(col[2].rgb, col[3].rgb, near * 2 - 1);
        sheet *= 1.10 - 0.28 * smoothstep(0, 0.7, e);
        sheet += 0.20 * sheet * exp(-max(e, 0) / (2.5 / 540));
        c = lerp(c, sheet, saturate(e / px + 0.5));
    }
    return finish(c * (1 + 0.07 * grain), ring, i.pos);
}
