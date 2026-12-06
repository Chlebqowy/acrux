//! GPU WGSL renderer for the animated sky background and its blurred frost texture.
//!
//! Registered once in [`init`] when `eframe` provides a `wgpu` [`RenderState`]. Each frame,
//! [`paint`] emits a single [`eframe::egui_wgpu::Callback`] that:
//! 1. Uploads 352 bytes of uniforms to the GPU.
//! 2. When `want_frost` is true and the sky parameters changed, renders the 96x64 frost backdrop
//!    directly into a GPU texture on `egui_encoder` (zero CPU pixel loops, zero CPU->GPU uploads).
//! 3. Draws the full-window sky (mesh gradient, glows, ribbons, vignette, grain) in one fullscreen
//!    triangle inside egui's own render pass, then overlays stars and meteors.
//!
//! In headless tests without a `wgpu` `RenderState`, [`paint`] returns `None` and the caller
//! falls back transparently to the CPU meshes in `super`.

use std::sync::Mutex;

use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, RenderState, ScreenDescriptor};
use eframe::wgpu;
use egui::{Painter, Rect, TextureId};

use super::{Base, SkyPalette, context, focus, paint_stars_and_meteors, ribbon_alpha};

const FROST_W: u32 = 96;
const FROST_H: u32 = 64;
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
    frost_pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    // Keep the texture alive for as long as `frost_view` is registered with egui_wgpu.
    _frost_texture: wgpu::Texture,
    frost_view: wgpu::TextureView,
    last_frost_bytes: Mutex<Option<[u8; UNIFORM_BYTES]>>,
}

struct SkyCallback {
    uniform_bytes: [u8; UNIFORM_BYTES],
    update_frost: bool,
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
        queue.write_buffer(&res.uniform_buffer, 0, &self.uniform_bytes);

        if self.update_frost {
            let mut last = res.last_frost_bytes.lock().unwrap_or_else(|e| e.into_inner());
            if last.as_ref() != Some(&self.uniform_bytes) {
                let mut pass = egui_encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("acrux_sky_frost_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &res.frost_view,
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
                pass.set_pipeline(&res.frost_pipeline);
                pass.set_bind_group(0, &res.bind_group, &[]);
                pass.draw(0..3, 0..1);
                *last = Some(self.uniform_bytes);
            }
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
        render_pass.set_bind_group(0, &res.bind_group, &[]);
        render_pass.draw(0..3, 0..1);
    }
}

/// Compile the sky WGSL pipelines, create the persistent GPU frost texture, and register both
/// with `egui_wgpu`. Call once from [`crate::app::App::start`].
pub fn init(render_state: &RenderState, ctx: &egui::Context) {
    let device = &render_state.device;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("acrux_sky_shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("sky.wgsl").into()),
    });

    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("acrux_sky_bgl"),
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

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("acrux_sky_pipeline_layout"),
        bind_group_layouts: &[Some(&bind_group_layout)],
        immediate_size: 0,
    });

    let make_pipeline = |label, entry, format| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&pipeline_layout),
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

    let sky_pipeline = make_pipeline("acrux_sky_pipeline", "fs_sky", render_state.target_format);
    let frost_pipeline = make_pipeline(
        "acrux_sky_frost_pipeline",
        "fs_frost",
        wgpu::TextureFormat::Rgba8Unorm,
    );

    let frost_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("acrux_sky_frost_texture"),
        size: wgpu::Extent3d { width: FROST_W, height: FROST_H, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let frost_view = frost_texture.create_view(&wgpu::TextureViewDescriptor::default());

    let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("acrux_sky_uniforms"),
        size: UNIFORM_BYTES as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("acrux_sky_bg"),
        layout: &bind_group_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform_buffer.as_entire_binding(),
        }],
    });

    let mut renderer = render_state.renderer.write();
    let frost_tex_id =
        renderer.register_native_texture(device, &frost_view, wgpu::FilterMode::Linear);
    renderer.callback_resources.insert(SkyGpuResources {
        sky_pipeline,
        frost_pipeline,
        uniform_buffer,
        bind_group,
        _frost_texture: frost_texture,
        frost_view,
        last_frost_bytes: Mutex::new(None),
    });
    drop(renderer);

    let handle = SkyGpuHandle {
        frost_tex_id,
        target_is_srgb: render_state.target_format.is_srgb(),
    };
    ctx.data_mut(|d| d.insert_temp(gpu_handle_id(), handle));
}

/// Paint the sky via the WGSL GPU shader and (when `want_frost`) update the GPU frost texture.
/// Returns `Some(frost_tex_id)` if GPU rendering is active, or `None` when running headless
/// without `wgpu` so the caller can fall back to the CPU meshes.
pub fn paint(
    painter: &Painter,
    rect: Rect,
    stage: Rect,
    pal: &SkyPalette,
    clock: f64,
    busy: f32,
    want_frost: bool,
) -> Option<TextureId> {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    let handle = painter.ctx().data(|d| d.get_temp::<SkyGpuHandle>(gpu_handle_id()))?;
    let uniform_bytes = pack_uniforms(rect, stage, pal, clock, busy, handle.target_is_srgb);

    let clipped = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    clipped.add(egui_wgpu::Callback::new_paint_callback(
        rect,
        SkyCallback { uniform_bytes, update_frost: want_frost },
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
