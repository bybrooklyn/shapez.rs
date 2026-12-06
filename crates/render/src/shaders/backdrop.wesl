// CSS `backdrop-filter: blur()`: a separable Gaussian over what was drawn so
// far, and the blit that copies the finished frame to the window. Both read
// texels directly, in gamma space like the sprite blending.

struct Blur {
    // One texel along the pass's axis: (1, 0) or (0, 1).
    step: vec2i,
    // The standard deviation in physical pixels.
    sigma: f32,
    // Taps either side of the center.
    radius: i32,
    // The overlay pass's color; its alpha is the canvas `globalAlpha`.
    color: vec4f,
}

@group(0) @binding(0) var<uniform> blur: Blur;
@group(0) @binding(1) var source: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4f {
    // One triangle covering the target.
    let p = vec2f(f32((vertex << 1u) & 2u), f32(vertex & 2u));
    return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}

// Skia's backdrop filters repeat the edge texels (clamp).
fn texel(p: vec2i) -> vec4f {
    let size = vec2i(textureDimensions(source));
    return textureLoad(source, clamp(p, vec2i(0), size - 1), 0);
}

@fragment
fn fs_blur(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let p = vec2i(position.xy);
    let k = -0.5 / (blur.sigma * blur.sigma);
    var sum = texel(p);
    var total = 1.0;
    for (var i = 1; i <= blur.radius; i++) {
        let w = exp(f32(i * i) * k);
        sum += w * (texel(p + blur.step * i) + texel(p - blur.step * i));
        total += 2.0 * w;
    }
    return sum / total;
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
