//! GPU WGSL renderer for the animated sky background and its blurred frost texture.
//!
//! Registered once in [`init`] when `eframe` provides a `wgpu` [`RenderState`]. Each frame,
//! [`paint`] emits a single [`eframe::egui_wgpu::Callback`] that:
//! 1. Only when the sky parameters changed (never on static Fast or idle Full frames), uploads
//!    352 bytes of uniforms and renders the continuous low-frequency sky (`soft_sky`: mesh
//!    gradient, glows, ribbons, vignette) once into a persistent 480x300 GPU texture.
//! 2. Reuses that exact GPU texture for both the full-window sky pass (single bilinear sample +
//!    native-resolution crisp grain) and the glass frost backdrop (`frost_tex_id`), cutting
//!    fragment shader work by ~10-50x on low-end GPUs while animating and skipping the shader
//!    evaluation completely when static.
//! 3. Overlays crisp stars and meteors as cached/batched egui meshes.
//!
//! In headless tests without a `wgpu` `RenderState`, [`paint`] returns `None` and the caller
//! falls back transparently to the CPU meshes in `super`.

use std::sync::Mutex;

use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, RenderState, ScreenDescriptor};
use eframe::wgpu;
use egui::{Painter, Rect, TextureId};

use super::{Base, SkyPalette, context, focus, paint_stars_and_meteors, ribbon_alpha};

const CACHE_W: u32 = 480;
const CACHE_H: u32 = 300;
/// 22 `vec4<f32>` fields = 88 f32s = 352 bytes (std140 uniform buffer).
const UNIFORM_FLOATS: usize = 88;
const UNIFORM_BYTES: usize = UNIFORM_FLOATS * 4;

fn gpu_handle_id() -> egui::Id {
    egui::Id::unique("acrux-sky-gpu-handle")
}

#[derive(Clone, Copy)]
struct SkyGpuHandle {
    frost_tex_id: TextureId,
    target_is_srgb: bool,
}

struct SkyGpuResources {
    sky_pipeline: wgpu::RenderPipeline,
    cache_pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    sample_bind_group: wgpu::BindGroup,
    // Keep the texture alive for as long as `cache_view` is registered with egui_wgpu.
    _cache_texture: wgpu::Texture,
    cache_view: wgpu::TextureView,
    last_uniform_bytes: Mutex<Option<[u8; UNIFORM_BYTES]>>,
}

struct SkyCallback {
    uniform_bytes: [u8; UNIFORM_BYTES],
}

impl CallbackTrait for SkyCallback {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &ScreenDescriptor,
        egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(res) = callback_resources.get::<SkyGpuResources>() else {
            return Vec::new();
        };
        let mut last = res.last_uniform_bytes.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_ref() != Some(&self.uniform_bytes) {
            queue.write_buffer(&res.uniform_buffer, 0, &self.uniform_bytes);
            let mut pass = egui_encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("acrux_sky_cache_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &res.cache_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&res.cache_pipeline);
            pass.set_bind_group(0, &res.uniform_bind_group, &[]);
            pass.draw(0..3, 0..1);
            *last = Some(self.uniform_bytes);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        let Some(res) = callback_resources.get::<SkyGpuResources>() else {
            return;
        };
        render_pass.set_pipeline(&res.sky_pipeline);
        render_pass.set_bind_group(0, &res.uniform_bind_group, &[]);
        render_pass.set_bind_group(1, &res.sample_bind_group, &[]);
        render_pass.draw(0..3, 0..1);
    }
}

/// Compile the sky WGSL pipelines, create the persistent GPU sky/frost cache texture, and
/// register both with `egui_wgpu`. Call once from [`crate::app::App::start`].
pub fn init(render_state: &RenderState, ctx: &egui::Context) {
    let device = &render_state.device;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("acrux_sky_shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("sky.wgsl").into()),
    });

    let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("acrux_sky_uniform_bgl"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(UNIFORM_BYTES as u64),
            },
            count: None,
        }],
    });

    let sample_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("acrux_sky_sample_bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });

    let cache_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("acrux_sky_cache_pipeline_layout"),
        bind_group_layouts: &[Some(&uniform_bgl)],
        immediate_size: 0,
    });

    let sky_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("acrux_sky_pipeline_layout"),
        bind_group_layouts: &[Some(&uniform_bgl), Some(&sample_bgl)],
        immediate_size: 0,
    });

    let make_pipeline = |label, layout, entry, format| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    };

    let sky_pipeline = make_pipeline(
        "acrux_sky_pipeline",
        &sky_pipeline_layout,
        "fs_sky",
        render_state.target_format,
    );
    let cache_pipeline = make_pipeline(
        "acrux_sky_cache_pipeline",
        &cache_pipeline_layout,
        "fs_frost",
        wgpu::TextureFormat::Rgba8Unorm,
    );

    let cache_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("acrux_sky_cache_texture"),
        size: wgpu::Extent3d { width: CACHE_W, height: CACHE_H, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let cache_view = cache_texture.create_view(&wgpu::TextureViewDescriptor::default());

    let sky_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("acrux_sky_cache_sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    });

    let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("acrux_sky_uniforms"),
        size: UNIFORM_BYTES as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("acrux_sky_uniform_bg"),
        layout: &uniform_bgl,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform_buffer.as_entire_binding(),
        }],
    });

    let sample_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("acrux_sky_sample_bg"),
        layout: &sample_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&cache_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sky_sampler),
            },
        ],
    });

    let mut renderer = render_state.renderer.write();
    let frost_tex_id =
        renderer.register_native_texture(device, &cache_view, wgpu::FilterMode::Linear);
    renderer.callback_resources.insert(SkyGpuResources {
        sky_pipeline,
        cache_pipeline,
        uniform_buffer,
        uniform_bind_group,
        sample_bind_group,
        _cache_texture: cache_texture,
        cache_view,
        last_uniform_bytes: Mutex::new(None),
    });
    drop(renderer);

    let handle = SkyGpuHandle {
        frost_tex_id,
        target_is_srgb: render_state.target_format.is_srgb(),
    };
    ctx.data_mut(|d| d.insert_temp(gpu_handle_id(), handle));
}

/// Paint the sky via the WGSL GPU shader and keep the shared GPU sky/frost cache up to date.
/// Returns `Some(frost_tex_id)` if GPU rendering is active, or `None` when running headless
/// without `wgpu` so the caller can fall back to the CPU meshes.
pub fn paint(
    painter: &Painter,
    rect: Rect,
    stage: Rect,
    pal: &SkyPalette,
    clock: f64,
    busy: f32,
    _want_frost: bool,
) -> Option<TextureId> {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    let handle = painter.ctx().data(|d| d.get_temp::<SkyGpuHandle>(gpu_handle_id()))?;
    let uniform_bytes = pack_uniforms(rect, stage, pal, clock, busy, handle.target_is_srgb);

    let clipped = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    clipped.add(egui_wgpu::Callback::new_paint_callback(
        rect,
        SkyCallback { uniform_bytes },
    ));
    paint_stars_and_meteors(&clipped, rect, pal, clock, busy);
    Some(handle.frost_tex_id)
}

fn pack_uniforms(
    rect: Rect,
    stage: Rect,
    pal: &SkyPalette,
    clock: f64,
    busy: f32,
    target_is_srgb: bool,
) -> [u8; UNIFORM_BYTES] {
    let cx = context(pal, clock, busy);
    let base = Base::new(rect, &cx, focus(rect, stage));
    let (w, h) = (rect.width(), rect.height());

    let mut f = [0.0f32; UNIFORM_FLOATS];
    let mut k = 0usize;
    let mut push4 = |a: f32, b: f32, c: f32, d: f32| {
        f[k] = a;
        f[k + 1] = b;
        f[k + 2] = c;
        f[k + 3] = d;
        k += 4;
    };

    let dark_flag = if cx.dark { 1.0 } else { 0.0 };
    push4(cx.mesh[0][0], cx.mesh[0][1], cx.mesh[0][2], dark_flag);
    push4(cx.mesh[1][0], cx.mesh[1][1], cx.mesh[1][2], 0.0);
    push4(cx.mesh[2][0], cx.mesh[2][1], cx.mesh[2][2], 0.0);
    for r in cx.ramp {
        push4(r[0], r[1], r[2], 0.0);
    }
    push4(cx.nebula, cx.detail, cx.clock, cx.busy);
    push4(w, h, if target_is_srgb { 1.0 } else { 0.0 }, 0.0);
    for &(centre, radius, _, strength) in &base.glows {
        let gx = (centre.x - rect.left()) / w;
        let gy = (centre.y - rect.top()) / h;
        let inv_r = if radius > 0.0 { 1.0 / radius } else { 0.0 };
        push4(gx, gy, inv_r, strength);
    }
    for &(_, _, col, _) in &base.glows {
        push4(col[0], col[1], col[2], 0.0);
    }
    push4(ribbon_alpha(0, &cx), ribbon_alpha(1, &cx), ribbon_alpha(2, &cx), 0.0);
    debug_assert_eq!(k, UNIFORM_FLOATS);

    let mut out = [0u8; UNIFORM_BYTES];
    for (i, val) in f.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&val.to_ne_bytes());
    }
    out
}
