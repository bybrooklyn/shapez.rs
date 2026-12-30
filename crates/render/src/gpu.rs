//! The GPU side: device setup, the atlas texture and the sprite batch
//! pipeline, plus offscreen rendering for screenshots.

use std::cell::LazyCell;

use crate::atlas::Upload;
use crate::camera::Camera;
use crate::draw::{DrawList, Instance, NEAREST};
use crate::image::Image;

/// A wgpu device and queue.
pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

/// Why the GPU couldn't be set up.
#[derive(Debug)]
pub struct GpuError(pub String);

impl core::fmt::Display for GpuError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GpuError {}

/// The instance a desktop build draws with: every backend wgpu has here,
/// or those `WGPU_BACKEND` names (`gl`, `vulkan`, `dx12`, `metal`), for a
/// machine whose default driver misbehaves.
#[cfg(not(target_arch = "wasm32"))]
pub fn native_instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env())
}

#[cfg(not(target_arch = "wasm32"))]
fn instance_backends() -> wgpu::Backends {
    wgpu::Backends::from_env().unwrap_or(wgpu::Backends::all())
}

/// A device on `adapter` with the limits shapez.rs needs (WebGL 2's on
/// OpenGL, which has no compute; nothing here uses it).
async fn request_device(
    adapter: &wgpu::Adapter,
) -> Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError> {
    adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("shapez.rs"),
            required_features: wgpu::Features::empty(),
            required_limits: if adapter.get_info().backend == wgpu::Backend::Gl {
                wgpu::Limits::downlevel_webgl2_defaults()
            } else {
                wgpu::Limits::downlevel_defaults()
            }
            .using_resolution(adapter.limits()),
            // wgpu takes memory from the driver in blocks. By default they
            // are 128 MB of the card's and 16 to 64 MB of the computer's,
            // for a game that needs about 60 and 5. These start at 16 (and
            // 8 and 2 of the computer's) and double as more is asked for.
            // Smaller ones (`MemoryHints::MemoryUsage`) were taken and
            // given back every few frames, which made frames 10% slower.
            memory_hints: wgpu::MemoryHints::Manual {
                suballocated_device_memory_block_size: 16 << 20..256 << 20,
            },
            ..Default::default()
        })
        .await
}

impl Gpu {
    /// A device for `surface` (or any adapter when `None`, for headless
    /// rendering; a software adapter is fine).
    ///
    /// The adapter wgpu prefers is tried first (`WGPU_POWER_PREF` can
    /// change the preference, and the instance's backends follow
    /// `WGPU_BACKEND`). If its driver refuses a device, every other adapter
    /// that can draw into the window is tried in turn, GPUs before
    /// software ones: a machine with a broken Vulkan driver still starts on
    /// its OpenGL one, or a laptop's other GPU.
    pub async fn new(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Gpu, GpuError> {
        let preferred = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::from_env()
                    .unwrap_or(wgpu::PowerPreference::HighPerformance),
                force_fallback_adapter: false,
                compatible_surface: surface,
                apply_limit_buckets: false,
            })
            .await;
        let mut failures = Vec::new();
        let mut candidates = Vec::new();
        match preferred {
            Ok(adapter) => candidates.push(adapter),
            Err(e) => failures.push(format!("no GPU adapter: {e}")),
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut others = instance.enumerate_adapters(instance_backends()).await;
            others.retain(|a| {
                surface.is_none_or(|s| a.is_surface_supported(s))
                    && !candidates
                        .iter()
                        .any(|c: &wgpu::Adapter| c.get_info() == a.get_info())
            });
            others.sort_by_key(|a| match a.get_info().device_type {
                wgpu::DeviceType::DiscreteGpu => 0,
                wgpu::DeviceType::IntegratedGpu => 1,
                wgpu::DeviceType::VirtualGpu => 2,
                wgpu::DeviceType::Other => 3,
                wgpu::DeviceType::Cpu => 4,
            });
            candidates.extend(others);
        }
        for adapter in candidates {
            match request_device(&adapter).await {
                Ok((device, queue)) => {
                    return Ok(Gpu {
                        instance,
                        adapter,
                        device,
                        queue,
                    });
                }
                Err(e) => failures.push(format!("{}: {e}", adapter.get_info().name)),
            }
        }
        if failures.is_empty() {
            failures.push("no GPU adapter".into());
        }
        Err(GpuError(failures.join("; ")))
    }

    /// A headless device.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn headless() -> Result<Gpu, GpuError> {
        pollster::block_on(Gpu::new(native_instance(), None))
    }

    /// Starts the texture writes queued so far and lets go of the copies
    /// they were made from once they're done, instead of keeping them until
    /// the next frame.
    pub fn flush_uploads(&self) {
        self.queue.submit([]);
        let _ = self.device.poll(wgpu::PollType::Poll);
    }

    /// The largest square texture this device allows.
    pub fn max_texture_size(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    world_scale: [f32; 2],
    world_offset: [f32; 2],
    screen_scale: [f32; 2],
    screen_offset: [f32; 2],
    /// `[1, atlas size / texture height, 0, 0]`.
    atlas_scale: [f32; 4],
}

/// The atlas's texture: as wide as the atlas, and as tall as what is packed
/// so far needs (rows fill from the top), doubling as it fills. The sprites
/// take less than a third of the atlas and few games ever need more than
/// half, which saves 45 MB of the card's memory. Sprites' uvs stay
/// fractions of the full size; the vertex shader scales them (by a power of
/// two, so exactly).
struct AtlasTexture {
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    nearest: wgpu::Sampler,
    /// The next, larger texture while the old one is copied into it a band
    /// a frame ([`AtlasTexture::grow_a_band`]).
    growing: Option<Growing>,
}

/// An atlas texture being filled from the one in use.
struct Growing {
    texture: wgpu::Texture,
    /// The rows (of the largest level) copied so far.
    copied: u32,
}

/// Rows of the atlas copied into its next texture each frame while it
/// grows: a copy of the whole is a long frame on a software GPU.
const GROW_BAND: u32 = 512;

/// The share of the atlas's rows in use (eighths) at which the next
/// texture starts to be filled, so that it is ready before it is needed.
const GROW_AT_EIGHTHS: u32 = 7;

/// The atlas texture's first height: the sprites (about 1200 rows) and
/// plenty of glyphs and shapes.
const FIRST_ATLAS_HEIGHT: u32 = 2048;

impl AtlasTexture {
    fn texture(device: &wgpu::Device, width: u32, height: u32, mips: u32) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("atlas"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    }

    fn bind(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniforms: &wgpu::Buffer,
        texture: &wgpu::Texture,
        [sampler, nearest]: [&wgpu::Sampler; 2],
    ) -> wgpu::BindGroup {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sprite"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(nearest),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        })
    }

    /// Starts filling the next texture (twice as tall), when the rows in
    /// use near the end of this one.
    fn maybe_start_growing(&mut self, gpu: &Gpu, rows_in_use: u32) {
        let (width, height) = (self.texture.width(), self.texture.height());
        if self.growing.is_some() || height >= width || rows_in_use * 8 < height * GROW_AT_EIGHTHS {
            return;
        }
        let mips = self.texture.mip_level_count();
        self.growing = Some(Growing {
            texture: Self::texture(&gpu.device, width, height * 2, mips),
            copied: 0,
        });
    }

    /// Copies the next band of rows into the growing texture, and switches
    /// to it once all are there.
    fn grow_a_band(&mut self, gpu: &Gpu, uniforms: &wgpu::Buffer) {
        let Some(growing) = &mut self.growing else {
            return;
        };
        let (width, old) = (self.texture.width(), self.texture.height());
        let from = growing.copied;
        let to = (from + GROW_BAND).min(old);
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for level in 0..self.texture.mip_level_count() {
            let (y0, y1) = (from >> level, to >> level);
            if y1 <= y0 {
                continue;
            }
            let at = |texture| wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: level,
                origin: wgpu::Origin3d { x: 0, y: y0, z: 0 },
                aspect: wgpu::TextureAspect::All,
            };
            encoder.copy_texture_to_texture(
                at(&self.texture),
                at(&growing.texture),
                wgpu::Extent3d {
                    width: width >> level,
                    height: y1 - y0,
                    depth_or_array_layers: 1,
                },
            );
        }
        growing.copied = to;
        if to < old {
            gpu.queue.submit([encoder.finish()]);
            return;
        }
        let texture = self.growing.take().expect("growing").texture;
        self.switch_to(gpu, uniforms, encoder, texture);
    }

    /// Makes `texture` (holding what this one does) the atlas, after
    /// `encoder`'s copies.
    fn switch_to(
        &mut self,
        gpu: &Gpu,
        uniforms: &wgpu::Buffer,
        mut encoder: wgpu::CommandEncoder,
        texture: wgpu::Texture,
    ) {
        // One pixel of the new texture too: on OpenGL and WebGL wgpu copies
        // through a framebuffer that keeps hold of the last texture copied
        // from, which would keep the old one in memory (43 MB) for good.
        let pixel = Self::texture(&gpu.device, 1, 1, 1);
        encoder.copy_texture_to_texture(
            texture.as_image_copy(),
            pixel.as_image_copy(),
            pixel.size(),
        );
        gpu.queue.submit([encoder.finish()]);
        self.bind_group = Self::bind(
            &gpu.device,
            &self.layout,
            uniforms,
            &texture,
            [&self.sampler, &self.nearest],
        );
        self.texture = texture;
    }

    /// Makes the texture at least `rows` tall, keeping what is drawn in it.
    fn grow(&mut self, gpu: &Gpu, uniforms: &wgpu::Buffer, rows: u32) {
        if rows <= self.texture.height() {
            return;
        }
        // Needed now: the rest of a growth under way at once first.
        while self.growing.is_some() {
            self.grow_a_band(gpu, uniforms);
        }
        let (width, old) = (self.texture.width(), self.texture.height());
        if rows <= old {
            return;
        }
        let height = rows.next_power_of_two().min(width);
        let mips = self.texture.mip_level_count();
        let texture = Self::texture(&gpu.device, width, height, mips);
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for level in 0..mips {
            let whole = |texture| wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            };
            encoder.copy_texture_to_texture(
                whole(&self.texture),
                whole(&texture),
                wgpu::Extent3d {
                    width: width >> level,
                    height: old >> level,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.switch_to(gpu, uniforms, encoder, texture);
    }

    /// What the shader multiplies the sprites' uvs by.
    fn scale(&self) -> [f32; 4] {
        let y = self.texture.width() as f32 / self.texture.height() as f32;
        [1.0, y, 0.0, 0.0]
    }
}

/// The sprite batch: one pipeline, one atlas texture, one instance buffer.
pub struct SpriteRenderer {
    /// Draws the smoothed sprites, and the crisp ones ([`NEAREST`]).
    smooth: wgpu::RenderPipeline,
    crisp: wgpu::RenderPipeline,
    /// The runs of either kind in the list being drawn: where each ends,
    /// and whether it is crisp.
    runs: Vec<(usize, bool)>,
    atlas: AtlasTexture,
    /// The most rows of the atlas any upload has reached.
    rows_in_use: u32,
    uniforms: wgpu::Buffer,
    instances: wgpu::Buffer,
    capacity: usize,
    backdrop: Backdrop,
    /// How many of the backdrop's pipelines are known to be made.
    ready: usize,
    pub format: wgpu::TextureFormat,
    /// The atlas areas written since the kept backdrop was last checked
    /// (normalized like a sprite's uv), so the sprites drawn from them
    /// count as changed.
    uploaded: std::cell::RefCell<Vec<[f32; 4]>>,
    /// Draws a repeated whole-frame blur from a kept copy (see
    /// [`KeptBackdrop`]); on by default, off for timing the blur itself.
    pub keep_backdrops: bool,
    /// How the whole-frame blurs were drawn: afresh, patched, reused.
    pub backdrop_counts: [u64; 3],
}

/// One blur pass's settings (`backdrop.wesl`'s `Blur`).
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BlurUniform {
    step: [i32; 2],
    /// The center texel's weight.
    center: f32,
    /// How many `taps` are used.
    pairs: i32,
    /// The overlay pass's color, its alpha the `globalAlpha`.
    color: [f32; 4],
    /// The box the blur is cut to (physical pixels: x0, y0, x1, y1).
    clip: [f32; 4],
    /// The box's corner radius (physical pixels), then padding.
    corner: [f32; 4],
    /// (offset, weight) twice per vec4: each a pair of neighboring texels
    /// read in one linear sample, mirrored on both sides.
    taps: [[f32; 4]; MAX_BLUR_PAIRS / 2],
}

/// The widest blur: 96 texels either side, read 2 at a time.
const MAX_BLUR_PAIRS: usize = 48;

/// Uniform slots are this far apart (a multiple of wgpu's dynamic offset
/// alignment, 256, that holds a `BlurUniform`).
const BLUR_STRIDE: u64 = 512;
const _: () = assert!(size_of::<BlurUniform>() as u64 <= BLUR_STRIDE);

/// A blur's normalized Gaussian weights, folded so each pair of
/// neighboring texels is one linear sample between them (the same sum as
/// reading every texel, in half the reads): the center's weight, then
/// `(offset, weight)` per pair.
fn blur_taps(sigma: f32, radius: u32) -> (f32, Vec<(f32, f32)>) {
    let k = -0.5 / (sigma * sigma);
    let g = |i: u32| ((i * i) as f32 * k).exp();
    let total = 1.0 + 2.0 * (1..=radius).map(g).sum::<f32>();
    let pairs = (1..=radius)
        .step_by(2)
        .map(|i| {
            let a = g(i);
            let b = if i < radius { g(i + 1) } else { 0.0 };
            let w = a + b;
            ((i as f32 * a + (i + 1) as f32 * b) / w, w / total)
        })
        .collect();
    (1.0 / total, pairs)
}
/// The passes that write the blur onto the scene give out the box's
/// coverage as alpha: the color is mixed in by it, the scene's alpha kept.
const COVERAGE_BLEND: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::SrcAlpha,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

/// Blurs per frame (two passes each).
const MAX_BLURS: usize = 16;

/// From these sigmas (physical pixels) up, a blur runs at half and at a
/// quarter of the size: the frame is halved (once or twice), blurred
/// there, and scaled back up. A blur that wide has nothing fine left for
/// the scaling to lose, and it saves most of the work: the frosted pages
/// blur by about 20 pixels, ~120 reads a pixel at full size and a
/// sixteenth of the pixels at a quarter; the menus' 5 pixel CSS blur
/// halves to a quarter of the pixels. Narrower blurs stay exact.
const HALF_SIGMA: f32 = 4.0;
const QUARTER_SIGMA: f32 = 12.0;

/// The taps and reach of a blur of `sigma` physical pixels, and how many
/// times the frame is halved first (the taps are then in those texels).
fn blur_plan(sigma: f32) -> (u32, f32, Vec<(f32, f32)>, u32) {
    let halvings = if sigma >= QUARTER_SIGMA {
        2
    } else if sigma >= HALF_SIGMA {
        1
    } else {
        0
    };
    let sigma = sigma / (1 << halvings) as f32;
    let radius = ((3.0 * sigma).ceil() as u32).clamp(1, 2 * MAX_BLUR_PAIRS as u32);
    let (center, pairs) = blur_taps(sigma, radius);
    (halvings, center, pairs, radius)
}

/// A pipeline made when it's first drawn with: at the start only those the
/// first frame needs are, and [`SpriteRenderer::make_ready`] makes the rest
/// over the next frames. (A browser takes several milliseconds for each,
/// some drivers more.)
type LazyPipeline = LazyCell<wgpu::RenderPipeline, Box<dyn FnOnce() -> wgpu::RenderPipeline>>;

/// What `backdrop-filter: blur()` needs: the frame is drawn into `scene`,
/// blurred through `tmp` where a blur is asked for, then copied to the
/// target.
struct Backdrop {
    blur: LazyPipeline,
    /// The blur's last pass onto the scene, cut to the (rounded) box.
    blur_final: LazyPipeline,
    blit: LazyPipeline,
    /// Halves a texture (each texel the average of the 2x2 under it).
    down: LazyPipeline,
    /// Scales a half or quarter size texture back up, bilinearly.
    up2: LazyPipeline,
    up4: LazyPipeline,
    /// `blur_final`, `up2` and `up4` without blending, for a blur that
    /// covers the whole frame (every pixel fully, nothing under it shows).
    blur_final_whole: LazyPipeline,
    up2_whole: LazyPipeline,
    up4_whole: LazyPipeline,
    /// The `"overlay"` composite of a solid color.
    overlay: LazyPipeline,
    layout: wgpu::BindGroupLayout,
    uniforms: wgpu::Buffer,
    sampler: wgpu::Sampler,
    targets: Option<BackdropTargets>,
    /// Frames drawn without a blur since the last one with.
    unused: u32,
    /// The last frame's input to a whole-frame blur (see [`KeptBackdrop`]).
    kept: KeptBackdrop,
}

/// A paused game under a menu (the pause menu freezes the canvas, as
/// upstream's `shouldPauseRendering` does) gives the same scene and the
/// same blur frame after frame. The second time in a row, the blurred
/// frame is kept in `BackdropTargets::kept`, and while the scene stays the
/// same only the menu is drawn over a copy of it: the same pixels, without
/// drawing the scene and blurring it every frame. A running game under a
/// menu (the shop) never matches and costs only the comparison.
#[derive(Default)]
struct KeptBackdrop {
    /// What made the frame under the blur: the sprites' bytes, then the
    /// globals, the blur's settings, the size, the clear and the atlas's
    /// upload count.
    input: Vec<u8>,
    /// Whether `BackdropTargets::kept` holds the blur of `input`.
    valid: bool,
}

struct BackdropTargets {
    size: [u32; 2],
    scene: wgpu::TextureView,
    tmp: wgpu::TextureView,
    /// The last whole-frame blur, kept (see [`KeptBackdrop`]).
    kept: wgpu::TextureView,
    from_kept: wgpu::BindGroup,
    /// Reads `scene`.
    from_scene: wgpu::BindGroup,
    /// Reads `tmp`.
    from_tmp: wgpu::BindGroup,
    /// Half and quarter size scratch for the wide blurs.
    mid: wgpu::TextureView,
    mid_b: wgpu::TextureView,
    low_a: wgpu::TextureView,
    low_b: wgpu::TextureView,
    mid_size: [u32; 2],
    low_size: [u32; 2],
    from_mid: wgpu::BindGroup,
    from_mid_b: wgpu::BindGroup,
    from_low_a: wgpu::BindGroup,
    from_low_b: wgpu::BindGroup,
}

impl Backdrop {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Backdrop {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop"),
            source: wgpu::ShaderSource::Wgsl(crate::BACKDROP_WGSL.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(size_of::<BlurUniform>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        // Linear, clamped to the edge: a sample between two texels is
        // their weighted sum, and the edge texels repeat like Skia's.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("blur"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry: &'static str, blend: Option<wgpu::BlendState>| -> LazyPipeline {
            let (device, pipeline_layout, shader) =
                (device.clone(), pipeline_layout.clone(), shader.clone());
            LazyCell::new(Box::new(move || {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_main"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            }))
        };
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blur"),
            size: BLUR_STRIDE * 2 * MAX_BLURS as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Backdrop {
            blur: pipeline("fs_blur", None),
            blur_final: pipeline("fs_blur_final", Some(COVERAGE_BLEND)),
            blit: pipeline("fs_blit", None),
            down: pipeline("fs_down", None),
            up2: pipeline("fs_up2", Some(COVERAGE_BLEND)),
            up4: pipeline("fs_up4", Some(COVERAGE_BLEND)),
            blur_final_whole: pipeline("fs_blur_final", None),
            up2_whole: pipeline("fs_up2", None),
            up4_whole: pipeline("fs_up4", None),
            overlay: pipeline("fs_overlay", None),
            layout,
            uniforms,
            sampler,
            targets: None,
            unused: 0,
            kept: KeptBackdrop::default(),
        }
    }

    /// The scene and scratch textures for a `size` target.
    fn targets(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: [u32; 2],
    ) -> &BackdropTargets {
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            self.kept.valid = false;
            let texture = |label, size: [u32; 2]| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: size[0].max(1),
                            height: size[1].max(1),
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                        texture_binding_view_dimension: None,
                    })
                    .create_view(&wgpu::TextureViewDescriptor::default())
            };
            let half = |s: [u32; 2]| [s[0].div_ceil(2).max(1), s[1].div_ceil(2).max(1)];
            let mid_size = half(size);
            let low_size = half(mid_size);
            let scene = texture("scene", size);
            let tmp = texture("blur", size);
            let kept = texture("blur-kept", size);
            let mid = texture("blur-half", mid_size);
            let mid_b = texture("blur-half", mid_size);
            let low_a = texture("blur-quarter", low_size);
            let low_b = texture("blur-quarter", low_size);
            let bind = |view: &wgpu::TextureView| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("backdrop"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &self.uniforms,
                                offset: 0,
                                size: wgpu::BufferSize::new(size_of::<BlurUniform>() as u64),
                            }),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                })
            };
            let from_scene = bind(&scene);
            let from_tmp = bind(&tmp);
            let from_kept = bind(&kept);
            let from_mid = bind(&mid);
            let from_mid_b = bind(&mid_b);
            let from_low_a = bind(&low_a);
            let from_low_b = bind(&low_b);
            self.targets = Some(BackdropTargets {
                size,
                scene,
                tmp,
                kept,
                from_kept,
                from_scene,
                from_tmp,
                mid,
                mid_b,
                low_a,
                low_b,
                mid_size,
                low_size,
                from_mid,
                from_mid_b,
                from_low_a,
                from_low_b,
            });
        }
        self.targets.as_ref().unwrap()
    }
}

/// The blur's textures are dropped after this many frames without a blur
/// (10 seconds at 60 a second).
const BACKDROP_KEEP_FRAMES: u32 = 600;

/// More atlas writes than this between frames and a kept backdrop is
/// blurred afresh rather than checked sprite by sprite.
const MAX_KEPT_UPLOADS: usize = 64;

/// What a frame does with the kept whole-frame blur.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Keep {
    /// Not kept: blurred onto the target.
    No,
    /// Blurred into the kept copy, then drawn from it.
    Fill,
    /// Drawn from the kept copy as it is.
    Hit,
    /// The kept copy blurred again in the first box (physical pixels:
    /// x0, y0, x1, y1), from the scene redrawn in the second.
    Patch([u32; 4], [u32; 4]),
}

/// The physical-pixel box a sprite covers (rotation included, a pixel
/// more each way), from where it stands on the screen.
fn sprite_box(inst: &Instance, camera: &Camera, scale: f32) -> [f32; 4] {
    let (center, half) = if inst.flags & 1 == 0 {
        let z = camera.zoom;
        (
            [
                (inst.center[0] - camera.center[0]) * z + camera.viewport[0] / 2.0,
                (inst.center[1] - camera.center[1]) * z + camera.viewport[1] / 2.0,
            ],
            [inst.half_size[0] * z, inst.half_size[1] * z],
        )
    } else {
        (inst.center, inst.half_size)
    };
    let [c, s] = [inst.rotation[0].abs(), inst.rotation[1].abs()];
    let ex = (c * half[0] + s * half[1]) * scale + 1.0;
    let ey = (s * half[0] + c * half[1]) * scale + 1.0;
    let [x, y] = [center[0] * scale, center[1] * scale];
    [x - ex, y - ey, x + ex, y + ey]
}

/// The color of a list that starts by filling the whole frame with one.
fn background(list: &DrawList, camera: &Camera, scale: f32, size: [u32; 2]) -> Option<[f64; 4]> {
    let first = list.instances.first()?;
    let covers = |inst: &Instance| {
        // `sprite_box` is a pixel larger each way.
        let [x0, y0, x1, y1] = sprite_box(inst, camera, scale);
        let near = 0.01;
        x0 + 1.0 <= near
            && y0 + 1.0 <= near
            && x1 - 1.0 >= size[0] as f32 - near
            && y1 - 1.0 >= size[1] as f32 - near
    };
    let plain = Some(first.uv) == list.white.map(|w| w.uv)
        && first.color[3] == 1.0
        && first.rotation == [1.0, 0.0]
        && first.flags >> 1 == 0
        // Something blurred under it would be the clear color.
        && list.backdrop_blurs.first().is_none_or(|b| b.at > 0);
    (plain && covers(first)).then(|| first.color.map(f64::from))
}

/// The first big opaque box drawn after `at` (a dialog's sheet): its place
/// in the list and the whole pixels it covers, where nothing drawn before
/// it shows.
fn sheet(
    list: &DrawList,
    at: usize,
    camera: &Camera,
    scale: f32,
    size: [u32; 2],
) -> Option<(usize, [u32; 4])> {
    let white = list.white?.uv;
    (list.instances.iter().enumerate())
        .skip(at)
        // A sheet follows its backdrop closely.
        .take(64)
        .filter(|(_, inst)| {
            inst.uv == white
                && inst.color[3] == 1.0
                && inst.rotation == [1.0, 0.0]
                && inst.flags >> 1 == 0
        })
        .map(|(i, inst)| {
            // `sprite_box` is a pixel larger each way; the pixels whose
            // centers the rest surely covers are at most half in from it.
            let [x0, y0, x1, y1] = sprite_box(inst, camera, scale);
            let whole = |v: f32, most: u32| v.clamp(0.0, most as f32) as u32;
            let covered = [
                whole((x0 + 1.0).ceil(), size[0]),
                whole((y0 + 1.0).ceil(), size[1]),
                whole((x1 - 1.0).floor(), size[0]),
                whole((y1 - 1.0).floor(), size[1]),
            ];
            (i, covered)
        })
        .find(|(_, [x0, y0, x1, y1])| {
            let area = x1.saturating_sub(*x0) as u64 * y1.saturating_sub(*y0) as u64;
            area * 8 >= size[0] as u64 * size[1] as u64
        })
}

/// `hidden` cut by `x` pixels left and right and `y` above and below.
fn shrink(hidden: Option<[u32; 4]>, x: u32, y: u32) -> Option<[u32; 4]> {
    let [x0, y0, x1, y1] = hidden?;
    let r = [x0 + x, y0 + y, x1.saturating_sub(x), y1.saturating_sub(y)];
    (r[0] < r[2] && r[1] < r[3]).then_some(r)
}

/// What is left of a box without its `hidden` part: up to four boxes that
/// don't overlap.
fn around([x0, y0, x1, y1]: [u32; 4], hidden: Option<[u32; 4]>) -> impl Iterator<Item = [u32; 4]> {
    let [hx0, hy0, hx1, hy1] = match hidden {
        Some([a, b, c, d]) => [a.max(x0), b.max(y0), c.min(x1), d.min(y1)],
        None => [x0; 4],
    };
    let boxes = if hx0 < hx1 && hy0 < hy1 {
        [
            [x0, y0, x1, hy0],
            [x0, hy0, hx0, hy1],
            [hx1, hy0, x1, hy1],
            [x0, hy1, x1, y1],
        ]
    } else {
        [[x0, y0, x1, y1], [0; 4], [0; 4], [0; 4]]
    };
    boxes.into_iter().filter(|b| b[0] < b[2] && b[1] < b[3])
}

/// Draws the pass's triangle in every box of [`around`].
fn draw_around(pass: &mut wgpu::RenderPass<'_>, outer: [u32; 4], hidden: Option<[u32; 4]>) {
    for [x0, y0, x1, y1] in around(outer, hidden) {
        pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
        pass.draw(0..3, 0..1);
    }
}

/// The box around every sprite of `now` that differs from the same one in
/// `before` (the bytes of last frame's list) or is drawn from an atlas
/// area in `uploaded` (written since), where it was and where it is;
/// `None` when nothing changed.
fn changed_box(
    before: &[u8],
    now: &[Instance],
    uploaded: &[[f32; 4]],
    camera: &Camera,
    scale: f32,
) -> Option<[f32; 4]> {
    let size = size_of::<Instance>();
    let mut out: Option<[f32; 4]> = None;
    for (k, inst) in now.iter().enumerate() {
        let old = &before[k * size..(k + 1) * size];
        let [u0, v0, u1, v1] = inst.uv;
        let (ul, ur, vt, vb) = (u0.min(u1), u0.max(u1), v0.min(v1), v0.max(v1));
        let redrawn = uploaded
            .iter()
            .any(|a| a[0] < ur && ul < a[2] && a[1] < vb && vt < a[3]);
        if old == bytemuck::bytes_of(inst) && !redrawn {
            continue;
        }
        let old: Instance = bytemuck::pod_read_unaligned(old);
        for b in [
            sprite_box(&old, camera, scale),
            sprite_box(inst, camera, scale),
        ] {
            out = Some(match out {
                None => b,
                Some(o) => [
                    o[0].min(b[0]),
                    o[1].min(b[1]),
                    o[2].max(b[2]),
                    o[3].max(b[3]),
                ],
            });
        }
    }
    out
}

/// `r` grown by `by` pixels each way, in whole pixels, cut to the frame.
fn grow<T: Into<f64> + Copy>(r: [T; 4], by: u32, size: [u32; 2]) -> [u32; 4] {
    let by = by as f64;
    let w = size[0] as f64;
    let h = size[1] as f64;
    [
        (r[0].into() - by).floor().clamp(0.0, w) as u32,
        (r[1].into() - by).floor().clamp(0.0, h) as u32,
        (r[2].into() + by).ceil().clamp(0.0, w) as u32,
        (r[3].into() + by).ceil().clamp(0.0, h) as u32,
    ]
}

/// A pass over `view` that keeps (`None`) or clears to its contents.
fn color_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    clear: Option<[f64; 4]>,
) -> wgpu::RenderPass<'e> {
    let load = match clear {
        Some(c) => wgpu::LoadOp::Clear(wgpu::Color {
            r: c[0],
            g: c[1],
            b: c[2],
            a: c[3],
        }),
        None => wgpu::LoadOp::Load,
    };
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

impl Backdrop {
    /// Every pipeline, for [`SpriteRenderer::make_ready`].
    fn pipelines(&self) -> [&LazyPipeline; 10] {
        [
            &self.blit,
            &self.blur,
            &self.down,
            &self.up2_whole,
            &self.up2,
            &self.blur_final,
            &self.blur_final_whole,
            &self.up4_whole,
            &self.up4,
            &self.overlay,
        ]
    }
}

impl SpriteRenderer {
    /// Makes one of the pipelines no frame has needed yet, if any are
    /// left: called once a frame a little after the start, they're all made
    /// before a menu asks for one, and no frame waits for more than one.
    pub fn make_ready(&mut self) {
        if let Some(pipeline) = self.backdrop.pipelines().get(self.ready) {
            LazyCell::force(pipeline);
            self.ready += 1;
        }
    }

    /// A renderer drawing into `format` targets with an atlas of
    /// `atlas_size` pixels and `mip_levels` levels.
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat, atlas_size: u32, mip_levels: u32) -> Self {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sprite"),
            source: wgpu::ShaderSource::Wgsl(crate::SPRITE_WGSL.into()),
        });
        let texture = AtlasTexture::texture(
            device,
            atlas_size,
            FIRST_ATLAS_HEIGHT.min(atlas_size),
            mip_levels,
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("atlas"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("atlas-nearest"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprite"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                // The atlas again, for the nearest sampler: WebGL 2 pairs
                // each texture with one sampler.
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let bind_group =
            AtlasTexture::bind(device, &layout, &uniforms, &texture, [&sampler, &nearest]);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sprite"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x2, 1 => Float32x2, 2 => Float32x2,
            3 => Float32x4, 4 => Float32x4, 5 => Uint32
        ];
        let pipeline = |entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Instance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attributes,
                    })],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let capacity = 4096;
        let instances = Self::instance_buffer(device, capacity);
        SpriteRenderer {
            smooth: pipeline("fs_smooth"),
            crisp: pipeline("fs_crisp"),
            runs: Vec::new(),
            atlas: AtlasTexture {
                texture,
                bind_group,
                layout,
                sampler,
                nearest,
                growing: None,
            },
            rows_in_use: 0,
            uniforms,
            instances,
            capacity,
            backdrop: Backdrop::new(device, format),
            ready: 0,
            format,
            uploaded: std::cell::RefCell::new(Vec::new()),
            keep_backdrops: true,
            backdrop_counts: [0; 3],
        }
    }

    fn instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instances"),
            size: (capacity * size_of::<Instance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Writes atlas uploads into the texture, every mip level.
    pub fn upload(&mut self, gpu: &Gpu, uploads: &[Upload]) {
        let rows = uploads
            .iter()
            .map(|u| u.y + u.levels.first().map_or(0, |l| l.height))
            .max();
        let rows = rows.unwrap_or(0);
        self.atlas.grow(gpu, &self.uniforms, rows);
        self.rows_in_use = self.rows_in_use.max(rows);
        if self.atlas.growing.is_some() {
            self.atlas.grow_a_band(gpu, &self.uniforms);
        } else {
            self.atlas.maybe_start_growing(gpu, self.rows_in_use);
        }
        {
            let size = self.atlas.texture.width() as f32;
            let mut uploaded = self.uploaded.borrow_mut();
            for u in uploads {
                if uploaded.len() > MAX_KEPT_UPLOADS {
                    break;
                }
                let w = u.levels.first().map_or(0, |l| l.width) as f32;
                let h = u.levels.first().map_or(0, |l| l.height) as f32;
                let (x, y) = (u.x as f32, u.y as f32);
                uploaded.push([x / size, y / size, (x + w) / size, (y + h) / size]);
            }
        }
        // While the next texture fills, what is written goes to both.
        let textures = std::iter::once(&self.atlas.texture)
            .chain(self.atlas.growing.as_ref().map(|g| &g.texture));
        for (texture, upload) in textures.flat_map(|t| uploads.iter().map(move |u| (t, u))) {
            for (level, image) in upload.levels.iter().enumerate() {
                gpu.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: level as u32,
                        origin: wgpu::Origin3d {
                            x: upload.x >> level,
                            y: upload.y >> level,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &image.data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(image.width * 4),
                        rows_per_image: Some(image.height),
                    },
                    wgpu::Extent3d {
                        width: image.width,
                        height: image.height,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }

    /// Records the passes that clear `target` (`size` physical pixels) to
    /// `clear` and draw `list`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: [u32; 2],
        clear: [f64; 4],
        camera: &Camera,
        list: &DrawList,
    ) {
        let [vw, vh] = camera.viewport;
        let z = camera.zoom;
        // world -> logical screen: (p - center) * zoom + viewport / 2;
        // logical screen -> clip: x * 2 / vw - 1, 1 - y * 2 / vh.
        let globals = Globals {
            world_scale: [2.0 * z / vw, -2.0 * z / vh],
            world_offset: [
                (-camera.center[0] * z + vw / 2.0) * 2.0 / vw - 1.0,
                1.0 - (-camera.center[1] * z + vh / 2.0) * 2.0 / vh,
            ],
            screen_scale: [2.0 / vw, -2.0 / vh],
            screen_offset: [-1.0, 1.0],
            atlas_scale: self.atlas.scale(),
        };
        gpu.queue
            .write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&globals));
        // One more than the list: room for the clearing sprite of a
        // patched backdrop.
        if list.instances.len() + 1 > self.capacity {
            self.capacity = (list.instances.len() + 1).next_power_of_two();
            self.instances = Self::instance_buffer(&gpu.device, self.capacity);
        }
        if !list.instances.is_empty() {
            gpu.queue
                .write_buffer(&self.instances, 0, bytemuck::cast_slice(&list.instances));
        }
        self.runs.clear();
        for (i, inst) in list.instances.iter().enumerate() {
            let crisp = inst.flags & NEAREST != 0;
            match self.runs.last_mut() {
                Some((end, kind)) if *kind == crisp => *end = i + 1,
                _ => self.runs.push((i + 1, crisp)),
            }
        }
        // The world starts with its background over the whole frame: cleared
        // to instead, which costs a graphics card next to nothing.
        let scale = size[0] as f32 / vw.max(1.0);
        let (clear, skip) = match background(list, camera, scale, size) {
            Some(color) => (color, 1),
            None => (clear, 0),
        };
        if list.backdrop_blurs.is_empty() {
            // The blur's textures (about five windows of pixels) are given
            // back once no menu has been open for a while.
            self.backdrop.unused += 1;
            if self.backdrop.unused == BACKDROP_KEEP_FRAMES {
                self.backdrop.targets = None;
                self.backdrop.kept = KeptBackdrop::default();
            }
            let mut pass = color_pass(encoder, "sprites", target, Some(clear));
            self.sprites(&mut pass, skip, list.instances.len());
            return;
        }
        // With blurs, the frame is drawn offscreen so it can be read back.
        self.backdrop.unused = 0;
        let blurs = &list.backdrop_blurs[..list.backdrop_blurs.len().min(MAX_BLURS)];
        for (i, b) in blurs.iter().enumerate() {
            let sigma = (b.sigma * scale).max(0.01);
            let color = b.overlay.map(|c| c.0).unwrap_or([0.0; 4]);
            let (_, center, pairs, _) = blur_plan(sigma);
            let mut taps = [[0.0; 4]; MAX_BLUR_PAIRS / 2];
            for (j, (offset, weight)) in pairs.iter().enumerate() {
                taps[j / 2][2 * (j % 2)] = *offset;
                taps[j / 2][2 * (j % 2) + 1] = *weight;
            }
            let clip = [
                b.rect.x * scale,
                b.rect.y * scale,
                (b.rect.x + b.rect.w) * scale,
                (b.rect.y + b.rect.h) * scale,
            ];
            let corner = [b.radius * scale, 0.0, 0.0, 0.0];
            for (pass, step) in [[1, 0], [0, 1]].into_iter().enumerate() {
                let uniform = BlurUniform {
                    step,
                    center,
                    pairs: pairs.len() as i32,
                    color,
                    clip,
                    corner,
                    taps,
                };
                gpu.queue.write_buffer(
                    &self.backdrop.uniforms,
                    (2 * i + pass) as u64 * BLUR_STRIDE,
                    bytemuck::bytes_of(&uniform),
                );
            }
        }
        self.backdrop.targets(&gpu.device, self.format, size);
        // One blur over the whole frame (a menu's backdrop): a repeat of the
        // last frame's is drawn from the kept copy, and a few sprites moved
        // under it are blurred again only where they were and are (see
        // [`KeptBackdrop`]).
        let mut keep = Keep::No;
        if let [b] = blurs
            && self.keep_backdrops
            && b.overlay.is_none()
            && b.radius * scale <= 0.0
            && clear[3] >= 1.0
            && b.rect.x * scale <= 0.0
            && b.rect.y * scale <= 0.0
            && (b.rect.x + b.rect.w) * scale >= size[0] as f32
            && (b.rect.y + b.rect.h) * scale >= size[1] as f32
        {
            let at = b.at.min(list.instances.len());
            let sprites = at * size_of::<Instance>();
            let mut input: Vec<u8> = Vec::with_capacity(sprites + 256);
            input.extend_from_slice(bytemuck::cast_slice(&list.instances[..at]));
            input.extend_from_slice(bytemuck::bytes_of(&globals));
            input.extend_from_slice(bytemuck::bytes_of(&b.sigma));
            input.extend_from_slice(bytemuck::bytes_of(&size));
            for c in clear {
                input.extend_from_slice(&c.to_le_bytes());
            }
            let uploaded = std::mem::take(&mut *self.uploaded.borrow_mut());
            let kept = &mut self.backdrop.kept;
            if kept.input.len() == input.len()
                && kept.input[sprites..] == input[sprites..]
                && uploaded.len() <= MAX_KEPT_UPLOADS
            {
                // The same frame but perhaps for some sprites (moved, or
                // drawn from atlas areas written since): patched where they
                // were and are, if that's a small part of it.
                let (halvings, _, _, radius) = blur_plan((b.sigma * scale).max(0.01));
                let reach = ((radius + 2) << halvings) + 2;
                let changed = changed_box(
                    &kept.input[..sprites],
                    &list.instances[..at],
                    &uploaded,
                    camera,
                    scale,
                )
                .map(|r| grow(r, reach, size));
                let small = |r: [u32; 4]| {
                    (r[2] - r[0]) as u64 * (r[3] - r[1]) as u64 * 3
                        < size[0] as u64 * size[1] as u64
                };
                keep = match changed {
                    None if kept.valid => Keep::Hit,
                    None => Keep::Fill,
                    Some(r) if kept.valid && list.white.is_some() && small(r) => {
                        Keep::Patch(r, grow(r, reach, size))
                    }
                    Some(r) if small(r) => Keep::Fill,
                    Some(_) => Keep::No,
                };
                kept.input = input;
                kept.valid = false;
            } else {
                kept.input = input;
                kept.valid = false;
            }
        } else {
            self.backdrop.kept.valid = false;
        }
        match keep {
            Keep::No | Keep::Fill => self.backdrop_counts[0] += 1,
            Keep::Patch(..) => self.backdrop_counts[1] += 1,
            Keep::Hit => self.backdrop_counts[2] += 1,
        }
        if let Keep::Hit | Keep::Patch(..) = keep {
            let at = blurs[0].at.min(list.instances.len());
            if let Keep::Patch(out_box, scene_box) = keep {
                self.patch_kept(gpu, encoder, list, at, clear, scale, out_box, scene_box);
            }
            self.backdrop.kept.valid = true;
            let targets = self.backdrop.targets.as_ref().unwrap();
            {
                let mut pass = color_pass(encoder, "blur-kept", target, Some(clear));
                pass.set_pipeline(&self.backdrop.blit);
                pass.set_bind_group(0, &targets.from_kept, &[0]);
                pass.draw(0..3, 0..1);
            }
            let mut pass = color_pass(encoder, "sprites", target, None);
            self.sprites(&mut pass, at, list.instances.len());
            return;
        }
        let keep = keep == Keep::Fill;
        let targets = self.backdrop.targets.as_ref().unwrap();
        let mut start = skip;
        let mut first = Some(clear);
        // A last blur over the whole frame (the menus' and pages' backdrop)
        // writes straight onto the target, and what follows is drawn there:
        // the copy of the scene is skipped. It covers every pixel fully, so
        // what was under it never shows; the frame is opaque, so the alpha
        // the copy would have brought is the clear's.
        let mut direct = false;
        let last = blurs.len() - 1;
        let frame = [0, 0, size[0], size[1]];
        // An open dialog's sheet hides much of that blur: neither the blur
        // nor what only it reads is drawn there.
        let mut dialog = None;
        for (i, b) in blurs.iter().enumerate() {
            let at = b.at.min(list.instances.len());
            let whole = b.rect.x * scale <= 0.0
                && b.rect.y * scale <= 0.0
                && (b.rect.x + b.rect.w) * scale >= size[0] as f32
                && (b.rect.y + b.rect.h) * scale >= size[1] as f32;
            direct = i == last
                && whole
                && b.overlay.is_none()
                && b.radius * scale <= 0.0
                && clear[3] >= 1.0;
            let (halvings, _, _, radius) = blur_plan((b.sigma * scale).max(0.01));
            if direct && !keep {
                dialog = sheet(list, at, camera, scale, size);
            }
            let hidden = dialog.map(|(_, r)| r);
            {
                let reach = ((radius + 2) << halvings) + 2;
                let unread = shrink(hidden, reach, reach);
                let mut pass = color_pass(encoder, "sprites", &targets.scene, first.take());
                self.sprites_around(&mut pass, start, at, frame, unread);
            }
            start = at;
            // The physical rectangle the blur covers.
            let x0 = (b.rect.x * scale).floor().clamp(0.0, size[0] as f32) as u32;
            let y0 = (b.rect.y * scale).floor().clamp(0.0, size[1] as f32) as u32;
            let x1 = ((b.rect.x + b.rect.w) * scale)
                .ceil()
                .clamp(0.0, size[0] as f32) as u32;
            let y1 = ((b.rect.y + b.rect.h) * scale)
                .ceil()
                .clamp(0.0, size[1] as f32) as u32;
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let (out, load) = if direct && keep {
                (&targets.kept, Some(clear))
            } else if direct {
                (target, Some(clear))
            } else {
                (&targets.scene, None)
            };
            if b.overlay.is_some() {
                {
                    let mut pass = color_pass(encoder, "overlay", &targets.tmp, None);
                    pass.set_pipeline(&self.backdrop.overlay);
                    pass.set_bind_group(
                        0,
                        &targets.from_scene,
                        &[(2 * i) as u32 * BLUR_STRIDE as u32],
                    );
                    pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                    pass.draw(0..3, 0..1);
                }
                let mut pass = color_pass(encoder, "overlay-blit", &targets.scene, None);
                pass.set_pipeline(&self.backdrop.blit);
                pass.set_bind_group(0, &targets.from_tmp, &[0]);
                pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                pass.draw(0..3, 0..1);
                continue;
            }
            if halvings > 0 {
                self.scaled_blur(
                    encoder,
                    targets,
                    i,
                    [x0, y0, x1, y1],
                    hidden,
                    halvings,
                    radius,
                    (out, load),
                );
                continue;
            }
            {
                // The vertical pass reads `radius` rows above and below the
                // rectangle; nothing else of the horizontal pass is used.
                let hy0 = y0.saturating_sub(radius);
                let hy1 = (y1 + radius).min(size[1]);
                let mut pass = color_pass(encoder, "blur-h", &targets.tmp, None);
                pass.set_pipeline(&self.backdrop.blur);
                pass.set_bind_group(
                    0,
                    &targets.from_scene,
                    &[(2 * i) as u32 * BLUR_STRIDE as u32],
                );
                let unread = shrink(hidden, 0, radius);
                draw_around(&mut pass, [x0, hy0, x1, hy1], unread);
            }
            {
                let mut pass = color_pass(encoder, "blur-v", out, load);
                pass.set_pipeline(if direct {
                    &self.backdrop.blur_final_whole
                } else {
                    &self.backdrop.blur_final
                });
                pass.set_bind_group(
                    0,
                    &targets.from_tmp,
                    &[(2 * i + 1) as u32 * BLUR_STRIDE as u32],
                );
                draw_around(&mut pass, [x0, y0, x1, y1], hidden);
            }
        }
        if direct && keep {
            {
                let mut pass = color_pass(encoder, "blur-kept", target, Some(clear));
                pass.set_pipeline(&self.backdrop.blit);
                pass.set_bind_group(0, &targets.from_kept, &[0]);
                pass.draw(0..3, 0..1);
            }
            self.backdrop.kept.valid = true;
        }
        if direct {
            if start < list.instances.len() {
                let mut pass = color_pass(encoder, "sprites", target, None);
                if let Some((sheet, hidden)) = dialog {
                    self.sprites_around(&mut pass, start, sheet, frame, Some(hidden));
                    pass.set_scissor_rect(0, 0, size[0], size[1]);
                    start = sheet;
                }
                self.sprites(&mut pass, start, list.instances.len());
            }
            return;
        }
        {
            let mut pass = color_pass(encoder, "sprites", &targets.scene, first.take());
            self.sprites(&mut pass, start, list.instances.len());
        }
        let mut pass = color_pass(encoder, "blit", target, Some(clear));
        pass.set_pipeline(&self.backdrop.blit);
        pass.set_bind_group(0, &targets.from_scene, &[0]);
        pass.draw(0..3, 0..1);
    }

    /// Blur `i` over the physical rectangle `[x0, y0, x1, y1]` of the scene
    /// at half (`halvings` 1) or a quarter (2) of the size, `radius` of
    /// those texels either side, but for a `hidden` part.
    #[allow(clippy::too_many_arguments)]
    fn scaled_blur(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        t: &BackdropTargets,
        i: usize,
        [x0, y0, x1, y1]: [u32; 4],
        hidden: Option<[u32; 4]>,
        halvings: u32,
        radius: u32,
        (out, load): (&wgpu::TextureView, Option<[f64; 4]>),
    ) {
        // Onto a cleared target: the blur covers the whole frame.
        let whole = load.is_some();
        let k = 1 << halvings;
        let [sw, sh] = if halvings == 2 {
            t.low_size
        } else {
            t.mid_size
        };
        let [mw, mh] = t.mid_size;
        // The small texels the rectangle's scaling-up reads (one more each
        // side for the bilinear filter), then those the blur reads.
        let rx0 = (x0 / k).saturating_sub(1);
        let ry0 = (y0 / k).saturating_sub(1);
        let rx1 = (x1.div_ceil(k) + 1).min(sw);
        let ry1 = (y1.div_ceil(k) + 1).min(sh);
        let ex0 = rx0.saturating_sub(radius);
        let ey0 = ry0.saturating_sub(radius);
        let ex1 = (rx1 + radius).min(sw);
        let ey1 = (ry1 + radius).min(sh);
        let uniform = |pass: usize| [(2 * i + pass) as u32 * BLUR_STRIDE as u32];
        // The small texels only the hidden part's scaling-up would read,
        // then those no pass around it reads.
        let unused = shrink(
            hidden.map(|[a, b, c, d]| [a.div_ceil(k), b.div_ceil(k), c / k, d / k]),
            1,
            1,
        );
        let unread = shrink(unused, radius, radius);
        let mut run = |label: &str,
                       pipeline: &wgpu::RenderPipeline,
                       target: &wgpu::TextureView,
                       from: &wgpu::BindGroup,
                       offset: [u32; 1],
                       [a, b, c, d]: [u32; 4],
                       hidden: Option<[u32; 4]>,
                       load: Option<[f64; 4]>| {
            if c <= a || d <= b {
                return;
            }
            let mut pass = color_pass(encoder, label, target, load);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, from, &offset);
            draw_around(&mut pass, [a, b, c, d], hidden);
        };
        let bd = &self.backdrop;
        // The half-size texels under the region the blur reads.
        let m = if halvings == 2 {
            [2 * ex0, 2 * ey0, 2 * ex1, 2 * ey1]
        } else {
            [ex0, ey0, ex1, ey1]
        };
        let m = [m[0].min(mw), m[1].min(mh), m[2].min(mw), m[3].min(mh)];
        run(
            "blur-half",
            &bd.down,
            &t.mid,
            &t.from_scene,
            uniform(0),
            m,
            unread.map(|r| if halvings == 2 { r.map(|v| 2 * v) } else { r }),
            None,
        );
        // Where the blur runs: (a, its other) at that size.
        let (a, from_a, b, from_b, up) = if halvings == 2 {
            let e = [ex0, ey0, ex1, ey1];
            run(
                "blur-quarter",
                &bd.down,
                &t.low_a,
                &t.from_mid,
                uniform(0),
                e,
                unread,
                None,
            );
            let up = if whole { &bd.up4_whole } else { &bd.up4 };
            (&t.low_a, &t.from_low_a, &t.low_b, &t.from_low_b, up)
        } else {
            let up = if whole { &bd.up2_whole } else { &bd.up2 };
            (&t.mid, &t.from_mid, &t.mid_b, &t.from_mid_b, up)
        };
        run(
            "blur-h",
            &bd.blur,
            b,
            from_a,
            uniform(0),
            [rx0, ey0, rx1, ey1],
            shrink(unused, 0, radius),
            None,
        );
        run(
            "blur-v",
            &bd.blur,
            a,
            from_b,
            uniform(1),
            [rx0, ry0, rx1, ry1],
            unused,
            None,
        );
        run(
            "blur-up",
            up,
            out,
            from_a,
            uniform(0),
            [x0, y0, x1, y1],
            hidden,
            load,
        );
    }

    /// Brings the kept whole-frame blur up to date where some sprites
    /// under it changed: the scene is redrawn in `scene_box` (cleared, then
    /// the sprites up to `at`, cut to the box) and blurred again into the
    /// kept copy in `out_box`, the pixels the changes can reach. The rest of
    /// the kept copy is already this frame's.
    #[allow(clippy::too_many_arguments)]
    fn patch_kept(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        list: &DrawList,
        at: usize,
        clear: [f64; 4],
        scale: f32,
        out_box: [u32; 4],
        scene_box: [u32; 4],
    ) {
        let targets = self.backdrop.targets.as_ref().unwrap();
        let [sx0, sy0, sx1, sy1] = scene_box;
        let (Some(white), true) = (list.white, sx1 > sx0 && sy1 > sy0) else {
            return;
        };
        // The clear color over the box, as a sprite after the list's.
        let clearing = Instance {
            center: [
                (sx0 + sx1) as f32 / 2.0 / scale,
                (sy0 + sy1) as f32 / 2.0 / scale,
            ],
            half_size: [
                (sx1 - sx0) as f32 / 2.0 / scale + 1.0,
                (sy1 - sy0) as f32 / 2.0 / scale + 1.0,
            ],
            rotation: [1.0, 0.0],
            uv: white.uv,
            color: clear.map(|c| c as f32),
            flags: crate::draw::Space::Screen as u32,
        };
        let end = list.instances.len();
        gpu.queue.write_buffer(
            &self.instances,
            (end * size_of::<Instance>()) as u64,
            bytemuck::bytes_of(&clearing),
        );
        {
            let mut pass = color_pass(encoder, "scene-patch", &targets.scene, None);
            pass.set_scissor_rect(sx0, sy0, sx1 - sx0, sy1 - sy0);
            self.sprites(&mut pass, end, end + 1);
            self.sprites(&mut pass, 0, at);
        }
        let b = &list.backdrop_blurs[0];
        let (halvings, _, _, radius) = blur_plan((b.sigma * scale).max(0.01));
        if halvings > 0 {
            self.scaled_blur(
                encoder,
                targets,
                0,
                out_box,
                None,
                halvings,
                radius,
                (&targets.kept, None),
            );
            return;
        }
        let [x0, y0, x1, y1] = out_box;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        {
            let hy0 = y0.saturating_sub(radius);
            let hy1 = (y1 + radius).min(targets.size[1]);
            let mut pass = color_pass(encoder, "blur-h", &targets.tmp, None);
            pass.set_pipeline(&self.backdrop.blur);
            pass.set_bind_group(0, &targets.from_scene, &[0]);
            pass.set_scissor_rect(x0, hy0, x1 - x0, hy1 - hy0);
            pass.draw(0..3, 0..1);
        }
        let mut pass = color_pass(encoder, "blur-v", &targets.kept, None);
        pass.set_pipeline(&self.backdrop.blur_final);
        pass.set_bind_group(0, &targets.from_tmp, &[BLUR_STRIDE as u32]);
        pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
        pass.draw(0..3, 0..1);
    }

    /// [`SpriteRenderer::sprites`] in every box of [`around`].
    fn sprites_around(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        start: usize,
        end: usize,
        frame: [u32; 4],
        hidden: Option<[u32; 4]>,
    ) {
        for [x0, y0, x1, y1] in around(frame, hidden) {
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            self.sprites(pass, start, end);
        }
    }

    /// Draws instances `start..end` of the uploaded list.
    fn sprites(&self, pass: &mut wgpu::RenderPass<'_>, start: usize, end: usize) {
        if start >= end {
            return;
        }
        pass.set_bind_group(0, &self.atlas.bind_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        let mut from = start;
        let first = self.runs.partition_point(|&(run_end, _)| run_end <= start);
        // Past the list's end is the clearing sprite of a patched backdrop.
        let rest = self.runs[first..].iter().copied().chain([(end, false)]);
        for (run_end, crisp) in rest {
            let to = run_end.min(end);
            if from < to {
                pass.set_pipeline(if crisp { &self.crisp } else { &self.smooth });
                pass.draw(0..6, from as u32..to as u32);
                from = to;
            }
        }
    }
}

/// Renders into an offscreen texture of `width` x `height` physical
/// pixels and reads it back as an image.
pub fn render_offscreen(
    gpu: &Gpu,
    renderer: &mut SpriteRenderer,
    width: u32,
    height: u32,
    clear: [f64; 4],
    camera: &Camera,
    list: &DrawList,
) -> Image {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: renderer.format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let padded_row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (padded_row * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    renderer.draw(
        gpu,
        &mut encoder,
        &view,
        [width, height],
        clear,
        camera,
        list,
    );
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| r.expect("map readback"));
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    let mapped = slice.get_mapped_range().expect("mapped readback");
    let mut image = Image::new(width, height);
    let bgra = matches!(
        renderer.format,
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    );
    for y in 0..height {
        let src = &mapped[(y * padded_row) as usize..][..(width * 4) as usize];
        let dst = &mut image.data[(y * width * 4) as usize..][..(width * 4) as usize];
        dst.copy_from_slice(src);
        if bgra {
            for px in dst.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
        }
    }
    drop(mapped);
    readback.unmap();
    image
}

/// [`render_offscreen`] at any size: in tiles as large as the device
/// allows, each with the camera moved over its part, pasted together.
/// The list must be in world space (no screen-space parts).
pub fn render_offscreen_tiled(
    gpu: &Gpu,
    renderer: &mut SpriteRenderer,
    width: u32,
    height: u32,
    clear: [f64; 4],
    camera: &Camera,
    list: &DrawList,
) -> Image {
    let max = gpu.max_texture_size().clamp(256, 8192);
    if width <= max && height <= max {
        return render_offscreen(gpu, renderer, width, height, clear, camera, list);
    }
    let mut image = Image::new(width, height);
    let [left, top, _, _] = camera.visible_world();
    for ty in (0..height).step_by(max as usize) {
        for tx in (0..width).step_by(max as usize) {
            let tw = max.min(width - tx);
            let th = max.min(height - ty);
            let part = Camera {
                center: [
                    left + (tx as f32 + tw as f32 / 2.0) / camera.zoom,
                    top + (ty as f32 + th as f32 / 2.0) / camera.zoom,
                ],
                zoom: camera.zoom,
                viewport: [tw as f32, th as f32],
            };
            let tile = render_offscreen(gpu, renderer, tw, th, clear, &part, list);
            for y in 0..th {
                let src = &tile.data[(y * tw * 4) as usize..][..(tw * 4) as usize];
                let at = (((ty + y) * width + tx) * 4) as usize;
                image.data[at..at + (tw * 4) as usize].copy_from_slice(src);
            }
        }
    }
    image
}

#[cfg(test)]
mod tests {
    use super::{around, blur_plan, blur_taps, shrink};

    #[test]
    fn the_boxes_around_a_hidden_part_cover_the_rest_once() {
        let outer = [2, 1, 20, 15];
        for hidden in [
            None,
            Some([5, 4, 12, 9]),
            Some([0, 0, 9, 30]),
            Some([0, 0, 40, 40]),
            Some([30, 3, 40, 9]),
        ] {
            let mut drawn = [[0; 24]; 24];
            for [x0, y0, x1, y1] in around(outer, hidden) {
                for row in &mut drawn[y0 as usize..y1 as usize] {
                    for cell in &mut row[x0 as usize..x1 as usize] {
                        *cell += 1;
                    }
                }
            }
            let inside = |[x0, y0, x1, y1]: [u32; 4], x: usize, y: usize| {
                (x0..x1).contains(&(x as u32)) && (y0..y1).contains(&(y as u32))
            };
            for (y, row) in drawn.iter().enumerate() {
                for (x, &n) in row.iter().enumerate() {
                    let want = inside(outer, x, y) && !hidden.is_some_and(|h| inside(h, x, y));
                    assert_eq!(n, want as i32, "{hidden:?} at {x}, {y}");
                }
            }
        }
        assert_eq!(shrink(Some([5, 4, 12, 9]), 3, 2), Some([8, 6, 9, 7]));
        assert_eq!(shrink(Some([5, 4, 12, 9]), 4, 0), None);
    }

    /// The folded taps give every texel the weight a plain Gaussian would.
    #[test]
    fn wide_blurs_run_on_a_smaller_frame_with_the_same_spread() {
        // The menus' CSS blur (5 px) halves once, the frosted pages' (about
        // 20 px) twice; each still spreads as far in screen pixels.
        assert_eq!(blur_plan(3.0).0, 0);
        assert_eq!(blur_plan(4.8).0, 1);
        assert_eq!(blur_plan(19.2).0, 2);
        for sigma in [4.8f32, 9.6, 19.2, 38.4] {
            let (halvings, center, pairs, _) = blur_plan(sigma);
            let k = (1 << halvings) as f32;
            let variance: f32 = pairs.iter().map(|(o, w)| 2.0 * w * o * o).sum::<f32>();
            let spread = variance.sqrt() * k;
            assert!((spread - sigma).abs() < 0.1 * sigma, "{sigma}: {spread}");
            let total = center + 2.0 * pairs.iter().map(|p| p.1).sum::<f32>();
            assert!((total - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn blur_taps_spread_the_same_weights_as_reading_every_texel() {
        for (sigma, radius) in [(4.1, 13), (0.4, 2), (10.0, 30), (1.0, 1)] {
            let k = -0.5 / (sigma * sigma);
            let g = |i: u32| ((i * i) as f32 * k).exp();
            let total = 1.0 + 2.0 * (1..=radius).map(g).sum::<f32>();
            let (center, pairs) = blur_taps(sigma, radius);
            let mut weights = vec![0.0f32; radius as usize + 2];
            weights[0] = center;
            for (offset, weight) in pairs {
                // A linear sample at `offset` splits between its texels.
                let lo = offset.floor();
                let f = offset - lo;
                weights[lo as usize] += weight * (1.0 - f);
                weights[lo as usize + 1] += weight * f;
            }
            for i in 0..=radius {
                assert!(
                    (weights[i as usize] - g(i) / total).abs() < 1e-6,
                    "{sigma} {i}"
                );
            }
            assert!(weights[radius as usize + 1].abs() < 1e-7);
        }
    }
}
