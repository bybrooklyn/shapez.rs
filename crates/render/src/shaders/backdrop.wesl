// CSS `backdrop-filter: blur()`: a separable Gaussian over what was drawn so
// far, and the blit that copies the finished frame to the window, in gamma
// space like the sprite blending.

struct Blur {
    // One texel along the pass's axis: (1, 0) or (0, 1).
    step: vec2i,
    // The center texel's weight.
    center: f32,
    // How many taps are used.
    pairs: i32,
    // The overlay pass's color; its alpha is the canvas `globalAlpha`.
    color: vec4f,
    // The box the blur is cut to, physical pixels: x0, y0, x1, y1.
    clip: vec4f,
    // x: the box's corner radius in physical pixels.
    corner: vec4f,
    // (offset, weight) twice per vec4: a pair of neighboring texels read
    // in one linear sample, mirrored on both sides (weights normalized).
    taps: array<vec4f, 24>,
}

@group(0) @binding(0) var<uniform> blur: Blur;
@group(0) @binding(1) var source: texture_2d<f32>;
// Linear and clamped to the edge (Skia's backdrop filters repeat the edge
// texels).
@group(0) @binding(2) var linear: sampler;

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4f {
    // One triangle covering the target.
    let p = vec2f(f32((vertex << 1u) & 2u), f32(vertex & 2u));
    return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}

// How much of the pixel at `p` the rounded box covers (antialiased over
// one pixel).
fn coverage(p: vec2f) -> f32 {
    let half = (blur.clip.zw - blur.clip.xy) * 0.5;
    let r = min(blur.corner.x, min(half.x, half.y));
    let q = abs(p - (blur.clip.xy + half)) - half + vec2f(r);
    let d = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
    return clamp(0.5 - d, 0.0, 1.0);
}

// The blur's last pass, onto the scene: the color with the box's coverage
// as alpha (blended over the scene).
@fragment
fn fs_blur_final(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return vec4f(blurred(position).rgb, coverage(position.xy));
}

@fragment
fn fs_blur(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return blurred(position);
}

fn blurred(position: vec4f) -> vec4f {
    // `position` is the texel's center, so the other axis reads exactly
    // one texel; along the pass, each sample between two texels is their
    // weighted sum.
    let size = vec2f(textureDimensions(source));
    let uv = position.xy / size;
    let step = vec2f(blur.step) / size;
    var sum = blur.center * textureSampleLevel(source, linear, uv, 0.0);
    for (var j = 0; j < blur.pairs; j++) {
        let t = blur.taps[j / 2];
        let tap = select(t.zw, t.xy, (j & 1) == 0);
        let d = step * tap.x;
        sum += tap.y * (textureSampleLevel(source, linear, uv + d, 0.0)
            + textureSampleLevel(source, linear, uv - d, 0.0));
    }
    return sum;
}

// Half the size: each texel is the linear sample at the corner of the 2x2
// texels under it, their average.
@fragment
fn fs_down(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let uv = position.xy * 2.0 / vec2f(textureDimensions(source));
    return textureSampleLevel(source, linear, uv, 0.0);
}

// Back up from half or a quarter: a small texel's center is two or four
// pixels' worth along, so pixel `p` reads the small texture at `p / 2` or
// `p / 4`.
@fragment
fn fs_up2(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let uv = position.xy / (vec2f(textureDimensions(source)) * 2.0);
    return vec4f(textureSampleLevel(source, linear, uv, 0.0).rgb, coverage(position.xy));
}

@fragment
fn fs_up4(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let uv = position.xy / (vec2f(textureDimensions(source)) * 4.0);
    return vec4f(textureSampleLevel(source, linear, uv, 0.0).rgb, coverage(position.xy));
}

@fragment
fn fs_blit(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return textureLoad(source, vec2i(position.xy), 0);
}

// Canvas `globalCompositeOperation = "overlay"`, an opaque `color` filled
// at `globalAlpha` = `color.a` over an opaque frame: hard light with the
// layers swapped, per channel.
@fragment
fn fs_overlay(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let dst = textureLoad(source, vec2i(position.xy), 0);
    let src = blur.color.rgb;
    let low = 2.0 * dst.rgb * src;
    let high = 1.0 - 2.0 * (1.0 - dst.rgb) * (1.0 - src);
    let blended = select(high, low, dst.rgb <= vec3f(0.5));
    return vec4f(mix(dst.rgb, blended, blur.color.a), dst.a);
}
