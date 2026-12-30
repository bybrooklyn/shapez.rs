// The sprite batch: one instanced quad per sprite, sampled from the atlas
// and tinted. Colors and the atlas are premultiplied alpha, blended the way
// a 2D canvas composites (source over, in gamma space).

import package::transform::{Globals, to_clip};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var atlas_sampler: sampler;
// For pixel art drawn with image smoothing off (the map overview). The
// atlas is bound twice, once for each sampler: WebGL 2 (GLSL) pairs a
// texture with a single sampler.
@group(0) @binding(3) var nearest_sampler: sampler;
@group(0) @binding(4) var atlas_crisp: texture_2d<f32>;

struct Instance {
    // Quad center and half extents, before rotation.
    @location(0) center: vec2f,
    @location(1) half_size: vec2f,
    // cos and sin of the rotation about the center.
    @location(2) rotation: vec2f,
    // Atlas rectangle: u0, v0, u1, v1.
    @location(3) uv: vec4f,
    // Premultiplied tint.
    @location(4) color: vec4f,
    // Bit 0: screen space (else world). Bit 1: nearest sampling. Bit 2:
    // inverted colors (CSS `filter: invert(1)`).
    @location(5) flags: u32,
}

struct VertexOut {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
    @location(2) @interpolate(flat) flags: u32,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32, instance: Instance) -> VertexOut {
    // Two triangles: (0,0) (1,0) (0,1) / (0,1) (1,0) (1,1).
    var corners = array<vec2f, 6>(
        vec2f(0.0, 0.0), vec2f(1.0, 0.0), vec2f(0.0, 1.0),
        vec2f(0.0, 1.0), vec2f(1.0, 0.0), vec2f(1.0, 1.0),
    );
    let corner = corners[vertex];
    let local = (corner * 2.0 - 1.0) * instance.half_size;
    let c = instance.rotation.x;
    let s = instance.rotation.y;
    let rotated = vec2f(local.x * c - local.y * s, local.x * s + local.y * c);
    var out: VertexOut;
    out.position = to_clip(globals, instance.center + rotated, instance.flags & 1u);
    out.uv = mix(instance.uv.xy, instance.uv.zw, corner) * globals.atlas_scale.xy;
    out.color = instance.color;
    out.flags = instance.flags;
    return out;
}

// The atlas is read once a pixel, so the smoothed sprites and the crisp ones
// (`flags` bit 1) have a pipeline each: runs of one kind are one draw.
@fragment
fn fs_smooth(in: VertexOut) -> @location(0) vec4f {
    return tinted(textureSample(atlas, atlas_sampler, in.uv), in);
}

@fragment
fn fs_crisp(in: VertexOut) -> @location(0) vec4f {
    return tinted(textureSample(atlas_crisp, nearest_sampler, in.uv), in);
}

fn tinted(texel: vec4f, in: VertexOut) -> vec4f {
    let color = texel * in.color;
    // invert(1) on premultiplied color: rgb' = a - rgb.
    return select(color, vec4f(color.a - color.rgb, color.a), (in.flags & 4u) != 0u);
}
