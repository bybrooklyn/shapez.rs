// Space transforms shared by the shaders.
//
// Every instance is in one of two spaces: the world (upstream's world
// pixels, 32 per tile, moved and zoomed by the camera) or the screen (CSS
// pixels of the window, for the HUD). Both map to clip space with a scale
// and an offset computed on the CPU.

struct Globals {
    world_scale: vec2f,
    world_offset: vec2f,
    screen_scale: vec2f,
    screen_offset: vec2f,
    // xy: how much larger the atlas's full size, which sprites' uvs are
    // fractions of, is than its texture (which grows as it fills).
    atlas_scale: vec4f,
}

fn to_clip(globals: Globals, pos: vec2f, space: u32) -> vec4f {
    var p: vec2f;
    if space == 0u {
        p = pos * globals.world_scale + globals.world_offset;
    } else {
        p = pos * globals.screen_scale + globals.screen_offset;
    }
    return vec4f(p, 0.0, 1.0);
}
