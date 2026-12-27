//! The GPU side: device setup, the atlas texture and the sprite batch
//! pipeline, plus offscreen rendering for screenshots.

use crate::atlas::Upload;
use crate::camera::Camera;
use crate::draw::{DrawList, Instance};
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
}

/// The sprite batch: one pipeline, one atlas texture, one instance buffer.
pub struct SpriteRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    texture: wgpu::Texture,
    uniforms: wgpu::Buffer,
    instances: wgpu::Buffer,
    capacity: usize,
    backdrop: Backdrop,
    pub format: wgpu::TextureFormat,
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

/// What `backdrop-filter: blur()` needs: the frame is drawn into `scene`,
/// blurred through `tmp` where a blur is asked for, then copied to the
/// target.
struct Backdrop {
    blur: wgpu::RenderPipeline,
    /// The blur's last pass onto the scene, cut to the (rounded) box.
    blur_final: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    /// Halves a texture (each texel the average of the 2x2 under it).
    down: wgpu::RenderPipeline,
    /// Scales a half or quarter size texture back up, bilinearly.
    up2: wgpu::RenderPipeline,
    up4: wgpu::RenderPipeline,
    /// `blur_final`, `up2` and `up4` without blending, for a blur that
    /// covers the whole frame (every pixel fully, nothing under it shows).
    blur_final_whole: wgpu::RenderPipeline,
    up2_whole: wgpu::RenderPipeline,
    up4_whole: wgpu::RenderPipeline,
    /// The `"overlay"` composite of a solid color.
    overlay: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniforms: wgpu::Buffer,
    sampler: wgpu::Sampler,
    targets: Option<BackdropTargets>,
}

struct BackdropTargets {
    size: [u32; 2],
    scene: wgpu::TextureView,
    tmp: wgpu::TextureView,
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
        let pipeline = |entry: &str, blend: Option<wgpu::BlendState>| {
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
            let from_mid = bind(&mid);
            let from_mid_b = bind(&mid_b);
            let from_low_a = bind(&low_a);
            let from_low_b = bind(&low_b);
            self.targets = Some(BackdropTargets {
                size,
                scene,
                tmp,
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

impl SpriteRenderer {
    /// A renderer drawing into `format` targets with an atlas of
    /// `atlas_size` pixels and `mip_levels` levels.
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat, atlas_size: u32, mip_levels: u32) -> Self {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sprite"),
            source: wgpu::ShaderSource::Wgsl(crate::SPRITE_WGSL.into()),
        });
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("atlas"),
            size: wgpu::Extent3d {
                width: atlas_size,
                height: atlas_size,
                depth_or_array_layers: 1,
            },
            mip_level_count: mip_levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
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
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sprite"),
            layout: &layout,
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
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&nearest),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sprite"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x2, 1 => Float32x2, 2 => Float32x2,
            3 => Float32x4, 4 => Float32x4, 5 => Uint32
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sprite"),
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
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let capacity = 4096;
        let instances = Self::instance_buffer(device, capacity);
        SpriteRenderer {
            pipeline,
            bind_group,
            texture,
            uniforms,
            instances,
            capacity,
            backdrop: Backdrop::new(device, format),
            format,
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
    pub fn upload(&self, gpu: &Gpu, uploads: &[Upload]) {
        for upload in uploads {
            for (level, image) in upload.levels.iter().enumerate() {
                gpu.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.texture,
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
        };
        gpu.queue
            .write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&globals));
        if list.instances.len() > self.capacity {
            self.capacity = list.instances.len().next_power_of_two();
            self.instances = Self::instance_buffer(&gpu.device, self.capacity);
        }
        if !list.instances.is_empty() {
            gpu.queue
                .write_buffer(&self.instances, 0, bytemuck::cast_slice(&list.instances));
        }
        if list.backdrop_blurs.is_empty() {
            let mut pass = color_pass(encoder, "sprites", target, Some(clear));
            self.sprites(&mut pass, 0, list.instances.len());
            return;
        }
        // With blurs, the frame is drawn offscreen so it can be read back.
        let scale = size[0] as f32 / vw.max(1.0);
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
        let targets = self.backdrop.targets.as_ref().unwrap();
        let mut start = 0;
        let mut first = Some(clear);
        // A last blur over the whole frame (the menus' and pages' backdrop)
        // writes straight onto the target, and what follows is drawn there:
        // the copy of the scene is skipped. It covers every pixel fully, so
        // what was under it never shows; the frame is opaque, so the alpha
        // the copy would have brought is the clear's.
        let mut direct = false;
        let last = blurs.len() - 1;
        for (i, b) in blurs.iter().enumerate() {
            let at = b.at.min(list.instances.len());
            {
                let mut pass = color_pass(encoder, "sprites", &targets.scene, first.take());
                self.sprites(&mut pass, start, at);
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
            let whole = b.rect.x * scale <= 0.0
                && b.rect.y * scale <= 0.0
                && (b.rect.x + b.rect.w) * scale >= size[0] as f32
                && (b.rect.y + b.rect.h) * scale >= size[1] as f32;
            direct = i == last
                && whole
                && b.overlay.is_none()
                && b.radius * scale <= 0.0
                && clear[3] >= 1.0;
            let (out, load) = if direct {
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
            let (halvings, _, _, radius) = blur_plan((b.sigma * scale).max(0.01));
            if halvings > 0 {
                self.scaled_blur(
                    encoder,
                    targets,
                    i,
                    [x0, y0, x1, y1],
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
                pass.set_scissor_rect(x0, hy0, x1 - x0, hy1 - hy0);
                pass.draw(0..3, 0..1);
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
                pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                pass.draw(0..3, 0..1);
            }
        }
        if direct {
            if start < list.instances.len() {
                let mut pass = color_pass(encoder, "sprites", target, None);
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
    /// those texels either side.
    #[allow(clippy::too_many_arguments)]
    fn scaled_blur(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        t: &BackdropTargets,
        i: usize,
        [x0, y0, x1, y1]: [u32; 4],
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
        let mut run = |label: &str,
                       pipeline: &wgpu::RenderPipeline,
                       target: &wgpu::TextureView,
                       from: &wgpu::BindGroup,
                       offset: [u32; 1],
                       [a, b, c, d]: [u32; 4],
                       load: Option<[f64; 4]>| {
            if c <= a || d <= b {
                return;
            }
            let mut pass = color_pass(encoder, label, target, load);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, from, &offset);
            pass.set_scissor_rect(a, b, c - a, d - b);
            pass.draw(0..3, 0..1);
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
            None,
        );
        run(
            "blur-v",
            &bd.blur,
            a,
            from_b,
            uniform(1),
            [rx0, ry0, rx1, ry1],
            None,
        );
        run(
            "blur-up",
            up,
            out,
            from_a,
            uniform(0),
            [x0, y0, x1, y1],
            load,
        );
    }

    /// Draws instances `start..end` of the uploaded list.
    fn sprites(&self, pass: &mut wgpu::RenderPass<'_>, start: usize, end: usize) {
        if start < end {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.instances.slice(..));
            pass.draw(0..6, start as u32..end as u32);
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
    use super::{blur_plan, blur_taps};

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
