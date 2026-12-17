// Copyright 2025-2025 Pierre F. Aubert
// SPDX-License-Identifier: ISC
//
// Permission to use, copy, modify, and/or distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
// REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
// AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
// INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
// LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
// OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
// PERFORMANCE OF THIS SOFTWARE.
//
// Vendored from gpui-toolkit (a2831b8cab29059415798b297578ebef9463d5df):
// crates/gpui-scene3d/src/gpu_render.rs
//! Offscreen GPU rendering through wgpu 31.
//!
//! This is the encoder-level half of upstream's `gpu_render.rs`, ported to the
//! `wgpu` generation Lace already resolves (`wgpu 31.0.1`, via GPUI's renderer)
//! and trimmed to what an offscreen presenter needs:
//!
//! - [`GpuRenderer`] opens a standalone device (or adopts a host one), uploads a
//!   [`Scene`]'s prepared chunks and draws them into an owned [`GpuTarget`];
//! - [`GpuRenderer::encode`] stops at a `wgpu::CommandEncoder`, so a host with
//!   its own submission order can share the draw;
//! - [`GpuRenderer::read_rgba`] copies the target back as a [`Frame`], the same
//!   boundary type the software rasterizer, the PNG writer and the GPUI
//!   presenter speak.
//!
//! The scene is uploaded once per geometry revision; drawing rewrites only the
//! 192-byte per-actor uniform block (camera and clip planes), so geometry never
//! returns to the CPU between frames.
//!
//! Transparency uses sorted source-over blending, exactly like the software
//! rasterizer: opaque geometry is z-buffered, transparent actors draw
//! afterwards back-to-front by bounds-centre distance with depth writes off.
//!
//! Dropped from upstream (and why): the budgeted incremental `sync`/paging
//! machinery, `GpuStats` counters, and the caller-owned-attachment variant.
//! Nothing in Lace pages a scene in over several frames, and the offscreen
//! presenter re-uploads on a geometry change. Everything else — surface draw,
//! scalar LUT sampling, wireframe edge overlay, line/point primitives, clip
//! planes, frustum culling, precision checks and readback — is kept as
//! upstream wrote it. See `crates/lace-viz/NOTICE.md`.

// Rust guideline compliant 2026-02-21

use std::sync::Arc;

use wgpu::util::DeviceExt;

use crate::scene3d::raster::Frame;
use crate::scene3d::retained::PreparedScene;
use crate::scene3d::scalar::ScalarTransport;
use crate::scene3d::shaders::{
    MAX_CLIP_PLANES, PackedClipPlanes, SCENE_UNIFORM_SIZE, SURFACE_WGSL, packed_clip_planes,
    scene_uniform_block_with_equations, set_viewport,
};
use crate::scene3d::{
    Actor, Camera, GpuChunk, GpuUploadLimits, RenderLimits, Scene, SceneError,
};

/// Failures reported by the GPU renderer.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum GpuRenderError {
    /// No GPU adapter is available on this machine.
    #[error("no wgpu adapter available")]
    NoAdapter,
    /// The device could not be created.
    #[error("wgpu device request failed: {0}")]
    Device(String),
    /// The renderer/readback requires an RGBA8 or BGRA8 color format.
    #[error("unsupported scene color format: {0:?}")]
    UnsupportedFormat(wgpu::TextureFormat),
    /// The requested scene feature has no implementation in this backend.
    #[error("unsupported GPU scene feature: {0}")]
    UnsupportedFeature(&'static str),
    /// Scene preparation failed.
    #[error(transparent)]
    Scene(#[from] SceneError),
}

struct GpuChunkBuffers {
    /// Rebased-space AABB [`min_xyz`, `max_xyz`] for frustum culling.
    bounds: [[f32; 3]; 2],
    vertices: [wgpu::Buffer; 3],
    index: wgpu::Buffer,
    index_count: u32,
    edges: Option<(wgpu::Buffer, u32)>,
}

#[derive(Clone, Copy)]
enum PrimitiveKind {
    Line,
    Point,
}

struct GpuPrimitiveBuffer {
    vertices: wgpu::Buffer,
    count: u32,
    kind: PrimitiveKind,
}

struct GpuActor {
    chunks: Vec<GpuChunkBuffers>,
    primitives: Vec<GpuPrimitiveBuffer>,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    scalar_range: [f32; 2],
    opacity: f32,
    clip_coefficients: PackedClipPlanes,
    origin: [f64; 3],
    transparent: bool,
    distance: f64,
    view_projection: [f32; 16],
    /// Kept alive for the bind group's sampled LUT.
    _lut: wgpu::Texture,
}

/// A scene whose geometry lives entirely in GPU buffers.
pub struct GpuScene {
    actors: Vec<GpuActor>,
    background: [f32; 4],
    /// Total bytes of uploaded geometry (positions, normals, scalars,
    /// triangle/edge indices) — proof of residency for diagnostics.
    pub geometry_bytes: u64,
    resource_bytes: u64,
    order: Vec<usize>,
}

impl GpuScene {
    /// Requested geometry/material storage retained by this uploaded scene.
    ///
    /// Excludes targets, pipelines, driver overhead and externally retained
    /// resources. See [`GpuUploadLimits`] for the accounting scope.
    #[must_use]
    pub fn resource_bytes(&self) -> u64 {
        self.resource_bytes
    }
}

/// An offscreen render target owned by the renderer.
pub struct GpuTarget {
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    limits: RenderLimits,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl GpuTarget {
    /// Sampleable premultiplied color view, for GPU-only host compositing.
    #[must_use]
    pub fn color_view(&self) -> &wgpu::TextureView {
        &self.color_view
    }
}

/// One renderer: a device, a queue and the surface/primitive pipelines.
pub struct GpuRenderer {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    /// Which adapter this renderer opened, when it opened its own.
    adapter: Option<wgpu::AdapterInfo>,
    pipeline_opaque: wgpu::RenderPipeline,
    pipeline_transparent: wgpu::RenderPipeline,
    pipeline_wireframe: wgpu::RenderPipeline,
    line_pipelines: std::sync::OnceLock<[wgpu::RenderPipeline; 2]>,
    point_pipelines: std::sync::OnceLock<[wgpu::RenderPipeline; 2]>,
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    bind_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    format: wgpu::TextureFormat,
}

impl std::fmt::Debug for GpuRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuRenderer")
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

impl GpuRenderer {
    /// Creates a renderer for `format` (the offscreen target's format).
    ///
    /// # Errors
    ///
    /// Returns an error for unsupported color formats, unavailable adapters,
    /// or device initialization failure.
    pub fn new(format: wgpu::TextureFormat) -> Result<Self, GpuRenderError> {
        pollster::block_on(Self::new_async(format, wgpu::PowerPreference::LowPower))
    }

    /// Initializes a standalone device without blocking a platform event loop.
    ///
    /// # Errors
    ///
    /// Returns an error for unsupported formats, missing adapters or device failure.
    pub async fn new_async(
        format: wgpu::TextureFormat,
        power_preference: wgpu::PowerPreference,
    ) -> Result<Self, GpuRenderError> {
        validate_format(format)?;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference,
                compatible_surface: None,
                ..Default::default()
            })
            .await
            .map_err(|_| GpuRenderError::NoAdapter)?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("lace-viz renderer"),
                ..Default::default()
            })
            .await
            .map_err(|error| GpuRenderError::Device(error.to_string()))?;
        Ok(Self::build_with_adapter(
            Arc::new(device),
            Arc::new(queue),
            format,
            Some(adapter.get_info()),
        ))
    }

    /// Builds pipelines on a host's existing device and queue.
    ///
    /// No adapter is requested and no second device is created, so a host that
    /// already owns a wgpu context can share presentation resources.
    ///
    /// # Errors
    ///
    /// Returns an error for unsupported color formats.
    pub fn from_shared_device(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        format: wgpu::TextureFormat,
    ) -> Result<Self, GpuRenderError> {
        validate_format(format)?;
        Ok(Self::build(device, queue, format))
    }

    fn build(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        format: wgpu::TextureFormat,
    ) -> Self {
        Self::build_with_adapter(device, queue, format, None)
    }

    fn build_with_adapter(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        format: wgpu::TextureFormat,
        adapter: Option<wgpu::AdapterInfo>,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lace-viz surface"),
            source: wgpu::ShaderSource::Wgsl(SURFACE_WGSL.into()),
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lace-viz uniforms"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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
                        view_dimension: wgpu::TextureViewDimension::D1,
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
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lace-viz pipeline"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let vertex_layouts = [
            Some(wgpu::VertexBufferLayout {
                array_stride: 12,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 0,
                }],
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: 12,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 1,
                }],
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: 4,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32,
                    offset: 0,
                    shader_location: 2,
                }],
            }),
        ];
        let make_pipeline = |depth_write: bool, blend: Option<wgpu::BlendState>, wireframe: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("lace-viz surface pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &vertex_layouts,
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(if wireframe { "fs_wire" } else { "fs_main" }),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: if wireframe {
                        wgpu::PrimitiveTopology::LineList
                    } else {
                        wgpu::PrimitiveTopology::TriangleList
                    },
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("lace-viz lut sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        Self {
            adapter,
            pipeline_opaque: make_pipeline(true, None, false),
            pipeline_transparent: make_pipeline(
                false,
                Some(wgpu::BlendState::ALPHA_BLENDING),
                false,
            ),
            pipeline_wireframe: make_pipeline(false, Some(wgpu::BlendState::ALPHA_BLENDING), true),
            line_pipelines: std::sync::OnceLock::new(),
            point_pipelines: std::sync::OnceLock::new(),
            shader,
            pipeline_layout,
            device,
            queue,
            bind_layout,
            sampler,
            format,
        }
    }

    /// The underlying device, for hosts sharing the wgpu context.
    #[must_use]
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// The adapter this renderer opened, when it created its own device.
    #[must_use]
    pub fn adapter_info(&self) -> Option<&wgpu::AdapterInfo> {
        self.adapter.as_ref()
    }

    /// Uploads a scene's geometry and colour LUTs; call once per change.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid render settings, missing fields,
    /// unsupported scalar/clip precision, or device limits exceeded by a
    /// prepared chunk or by the scene's [`GpuUploadLimits`].
    pub fn upload(&self, scene: &Scene) -> Result<GpuScene, GpuRenderError> {
        scene.validate_render_state()?;
        for actor in scene.actors.iter().filter(|actor| actor.visible) {
            if actor.active_transfer().is_some() {
                ScalarTransport::of(actor)?;
            }
            if actor.clip_planes.len() > MAX_CLIP_PLANES {
                return Err(GpuRenderError::UnsupportedFeature(
                    "more than six clipping planes",
                ));
            }
        }
        let prepared = scene.prepare()?;
        let device_limits = self.device.limits();
        let plan = upload_plan(
            &prepared,
            device_limits.max_buffer_size,
            device_limits.max_texture_dimension_1d,
            scene.gpu_upload_limits,
        )?;
        let mut actors = Vec::new();
        for (index, actor) in scene
            .actors
            .iter()
            .enumerate()
            .filter(|(_, actor)| actor.visible)
        {
            actors.push(self.upload_actor(
                &prepared,
                index,
                actor,
                scene.gpu_upload_limits,
            )?);
        }
        Ok(GpuScene {
            order: (0..actors.len()).collect(),
            actors,
            background: scene.background,
            geometry_bytes: plan.geometry_bytes,
            resource_bytes: plan.resource_bytes,
        })
    }

    fn upload_actor(
        &self,
        prepared: &PreparedScene,
        index: usize,
        actor: &Actor,
        limits: GpuUploadLimits,
    ) -> Result<GpuActor, GpuRenderError> {
        let geometry = prepared.actors[index]
            .as_ref()
            .expect("visible actor prepared");
        let chunks = &geometry.chunks;
        let origin = geometry.bounds.map_or([0.0; 3], |bounds| bounds.center());
        let clip_coefficients = packed_clip_planes(&actor.clip_planes, origin)?;
        let mut gpu_chunks = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            if chunk.indices.is_empty() {
                continue;
            }
            let (index_count, edge_count, _) =
                chunk_layout(chunk, self.device.limits().max_buffer_size)?;
            let make = |data: &[f32], label: &str| {
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some(label),
                        contents: bytemuck::cast_slice(data),
                        usage: wgpu::BufferUsages::VERTEX,
                    })
            };
            gpu_chunks.push(GpuChunkBuffers {
                bounds: chunk_bounds(&chunk.positions),
                vertices: [
                    make(&chunk.positions, "positions"),
                    make(&chunk.normals, "normals"),
                    make(&chunk.scalars, "scalars"),
                ],
                index: self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("indices"),
                        contents: bytemuck::cast_slice(&chunk.indices),
                        usage: wgpu::BufferUsages::INDEX,
                    }),
                index_count,
                edges: (!chunk.edges.is_empty()).then(|| {
                    (
                        self.device
                            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some("wireframe edges"),
                                contents: bytemuck::cast_slice(&chunk.edges),
                                usage: wgpu::BufferUsages::INDEX,
                            }),
                        edge_count,
                    )
                }),
            });
        }
        let primitives = self.upload_primitives(
            actor,
            &geometry.primitives,
            geometry.scalar_transport(),
            origin,
            limits,
        )?;
        let (lut_bytes, scalar_range) = material_lut(actor, geometry.scalar_transport())?;
        let lut = self.device.create_texture_with_data(
            &self.queue,
            &wgpu::TextureDescriptor {
                label: Some("lace-viz lut"),
                size: wgpu::Extent3d {
                    width: 256,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D1,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D1),
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &lut_bytes,
        );
        let uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lace-viz uniforms"),
            size: SCENE_UNIFORM_SIZE as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = self.actor_bind_group(&uniform, &lut);
        Ok(GpuActor {
            chunks: gpu_chunks,
            primitives,
            uniform,
            bind_group,
            scalar_range,
            opacity: actor.opacity,
            clip_coefficients,
            origin,
            transparent: actor.is_transparent(),
            distance: 0.0,
            view_projection: [0.0; 16],
            _lut: lut,
        })
    }

    fn actor_bind_group(&self, uniform: &wgpu::Buffer, lut: &wgpu::Texture) -> wgpu::BindGroup {
        let view = lut.create_view(&wgpu::TextureViewDescriptor::default());
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lace-viz material"),
            layout: &self.bind_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }

    fn primitive_pipeline(&self, kind: PrimitiveKind, transparent: bool) -> &wgpu::RenderPipeline {
        let pipelines = match kind {
            PrimitiveKind::Line => &self.line_pipelines,
            PrimitiveKind::Point => &self.point_pipelines,
        };
        &pipelines.get_or_init(|| {
            std::array::from_fn(|index| {
                self.device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("lace-viz unlit primitive"),
                        layout: Some(&self.pipeline_layout),
                        vertex: wgpu::VertexState {
                            module: &self.shader,
                            entry_point: Some(match kind {
                                PrimitiveKind::Line => "vs_primitive",
                                PrimitiveKind::Point => "vs_point",
                            }),
                            buffers: &[Some(wgpu::VertexBufferLayout {
                                array_stride: 16,
                                step_mode: wgpu::VertexStepMode::Vertex,
                                attributes: &[
                                    wgpu::VertexAttribute {
                                        format: wgpu::VertexFormat::Float32x3,
                                        offset: 0,
                                        shader_location: 0,
                                    },
                                    wgpu::VertexAttribute {
                                        format: wgpu::VertexFormat::Float32,
                                        offset: 12,
                                        shader_location: 2,
                                    },
                                ],
                            })],
                            compilation_options: Default::default(),
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &self.shader,
                            entry_point: Some("fs_unlit"),
                            targets: &[Some(wgpu::ColorTargetState {
                                format: self.format,
                                blend: (index == 1).then_some(wgpu::BlendState::ALPHA_BLENDING),
                                write_mask: wgpu::ColorWrites::ALL,
                            })],
                            compilation_options: Default::default(),
                        }),
                        primitive: wgpu::PrimitiveState {
                            topology: match kind {
                                PrimitiveKind::Line => wgpu::PrimitiveTopology::LineList,
                                PrimitiveKind::Point => wgpu::PrimitiveTopology::PointList,
                            },
                            ..Default::default()
                        },
                        depth_stencil: Some(wgpu::DepthStencilState {
                            format: wgpu::TextureFormat::Depth32Float,
                            depth_write_enabled: Some(index == 0),
                            depth_compare: Some(wgpu::CompareFunction::LessEqual),
                            stencil: Default::default(),
                            bias: Default::default(),
                        }),
                        multisample: Default::default(),
                        multiview_mask: None,
                        cache: None,
                    })
            })
        })[usize::from(transparent)]
    }

    fn upload_primitives(
        &self,
        actor: &Actor,
        cells: &crate::scene3d::primitives::PrimitiveCells,
        transport: ScalarTransport,
        origin: [f64; 3],
        limits: GpuUploadLimits,
    ) -> Result<Vec<GpuPrimitiveBuffer>, SceneError> {
        let field = crate::scene3d::retained::selected_field(actor)?.map(|(_, field)| field);
        let mut buffers = Vec::new();
        for (kind, ids, arity) in [
            (PrimitiveKind::Line, &cells.lines, 2usize),
            (PrimitiveKind::Point, &cells.points, 1),
        ] {
            if ids.len() == 0 {
                continue;
            }
            let capacity = primitive_capacity(
                self.device
                    .limits()
                    .max_buffer_size
                    .min(limits.max_primitive_staging_bytes),
                arity,
            )?;
            let mut source = ids.iter();
            let mut remaining = ids.len();
            while remaining != 0 {
                let count = remaining.min(capacity);
                remaining -= count;
                let vertex_count = count * arity;
                let bytes = buffer_bytes(
                    vertex_count * 4,
                    self.device.limits().max_buffer_size,
                    "GPU primitive buffer bytes",
                )?;
                let mut vertices = Vec::new();
                vertices
                    .try_reserve_exact(vertex_count)
                    .map_err(|_| SceneError::Allocation { bytes })?;
                for _ in 0..count {
                    let cell = source.next().expect("prepared cell count");
                    for &node in actor.dataset.cells.cell(cell).expect("validated primitive") {
                        vertices.push(crate::scene3d::primitives::gpu_vertex(
                            &actor.dataset,
                            field,
                            cell,
                            node,
                            origin,
                            transport,
                        )?);
                    }
                }
                let vertices = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("lace-viz primitive vertices"),
                        contents: bytemuck::cast_slice(&vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                buffers.push(GpuPrimitiveBuffer {
                    vertices,
                    count: index_count(vertex_count, "GPU primitive vertex count")?,
                    kind,
                });
            }
            self.primitive_pipeline(kind, false);
        }
        Ok(buffers)
    }

    /// Creates an offscreen target with default render limits.
    ///
    /// # Errors
    ///
    /// Returns an error when dimensions or color/depth bytes exceed limits.
    pub fn create_target(&self, width: u32, height: u32) -> Result<GpuTarget, GpuRenderError> {
        self.create_target_with_limits(width, height, RenderLimits::default())
    }

    /// Creates a target within explicit frame-memory and device limits.
    ///
    /// # Errors
    ///
    /// Returns an error when dimensions or color/depth bytes exceed limits.
    pub fn create_target_with_limits(
        &self,
        width: u32,
        height: u32,
        mut limits: RenderLimits,
    ) -> Result<GpuTarget, GpuRenderError> {
        limits.max_dimension = limits
            .max_dimension
            .min(self.device.limits().max_texture_dimension_2d);
        limits.pixel_count(width, height, 8)?;
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lace-viz target"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        self.target_from_color(color, width, height, limits)
    }

    /// Wraps an existing color texture as a render target.
    ///
    /// `color` must live on this renderer's device with this renderer's
    /// format, `RENDER_ATTACHMENT` usage and the given dimensions; for example
    /// an external shared texture imported through `create_texture_from_hal`.
    /// The target takes ownership of `color` and creates the depth attachment.
    ///
    /// # Errors
    ///
    /// Returns an error when dimensions or color/depth bytes exceed the
    /// default limits or the device's maximum texture dimension.
    pub fn wrap_target(
        &self,
        color: wgpu::Texture,
        width: u32,
        height: u32,
    ) -> Result<GpuTarget, GpuRenderError> {
        debug_assert_eq!(color.format(), self.format);
        let mut limits = RenderLimits::default();
        limits.max_dimension = limits
            .max_dimension
            .min(self.device.limits().max_texture_dimension_2d);
        limits.pixel_count(width, height, 8)?;
        self.target_from_color(color, width, height, limits)
    }

    fn target_from_color(
        &self,
        color: wgpu::Texture,
        width: u32,
        height: u32,
        limits: RenderLimits,
    ) -> Result<GpuTarget, GpuRenderError> {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let depth = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lace-viz depth"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        Ok(GpuTarget {
            color_view: color.create_view(&Default::default()),
            depth_view: depth.create_view(&Default::default()),
            color,
            limits,
            width,
            height,
        })
    }

    /// Draws an uploaded scene into a target and submits the work.
    ///
    /// Only uniform buffers are rewritten; geometry buffers are untouched
    /// (GPU-resident between frames).
    ///
    /// # Errors
    ///
    /// Returns an error for invalid camera parameters or staging limits.
    pub fn render(
        &self,
        scene: &mut GpuScene,
        camera: &Camera,
        target: &GpuTarget,
    ) -> Result<(), GpuRenderError> {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lace-viz frame"),
            });
        self.encode(&mut encoder, scene, camera, target)?;
        self.queue.submit([encoder.finish()]);
        Ok(())
    }

    /// Encodes a scene into a host command encoder without submitting it.
    ///
    /// Uniform copies belong to the passed encoder, so several cameras can be
    /// encoded before one submission without observing each other's matrices.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid camera parameters or staging limits.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene: &mut GpuScene,
        camera: &Camera,
        target: &GpuTarget,
    ) -> Result<(), GpuRenderError> {
        let background = scene.background;
        self.encode_to_views(
            encoder,
            scene,
            camera,
            GpuAttachments {
                color: &target.color_view,
                depth: &target.depth_view,
                size: [target.width, target.height],
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: f64::from(background[0] * background[3]),
                    g: f64::from(background[1] * background[3]),
                    b: f64::from(background[2] * background[3]),
                    a: f64::from(background[3]),
                }),
            },
        )
    }

    fn encode_to_views(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene: &mut GpuScene,
        camera: &Camera,
        target: GpuAttachments<'_>,
    ) -> Result<(), GpuRenderError> {
        if target.size.contains(&0) {
            return Err(SceneError::InvalidSize(target.size[0], target.size[1]).into());
        }
        let uniform_bytes = (scene.actors.len() as u64).saturating_mul(SCENE_UNIFORM_SIZE as u64);
        if uniform_bytes > self.device.limits().max_buffer_size {
            return Err(SceneError::ResourceLimit {
                resource: "scene uniform staging bytes",
                requested: uniform_bytes,
                limit: self.device.limits().max_buffer_size,
            }
            .into());
        }
        let aspect = target.size[0] as f32 / target.size[1].max(1) as f32;
        let camera_frame = camera.gpu_frame(aspect)?;
        // Validate every actor before allocating GPU staging or adding encoder
        // commands. Scratch matrices avoid recomputing trigonometry/projection.
        for actor in &mut scene.actors {
            (actor.view_projection, actor.distance) =
                camera_frame.project_origin(actor.origin, actor.transparent)?;
        }
        // Copies belong to this encoder, so encoding two cameras before one
        // host submission preserves both views.
        let staging = (!scene.actors.is_empty()).then(|| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("lace-viz frame uniforms"),
                size: uniform_bytes,
                usage: wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            })
        });
        if let Some(staging) = &staging {
            let mut mapped = staging
                .slice(..)
                .get_mapped_range_mut()
                .map_err(|error| GpuRenderError::Device(error.to_string()))?;
            for (index, actor) in scene.actors.iter().enumerate() {
                let mut bytes = scene_uniform_block_with_equations(
                    &actor.view_projection,
                    actor.scalar_range,
                    actor.opacity,
                    &actor.clip_coefficients,
                );
                set_viewport(&mut bytes, target.size)?;
                mapped
                    .slice(index * SCENE_UNIFORM_SIZE..(index + 1) * SCENE_UNIFORM_SIZE)
                    .copy_from_slice(&bytes);
            }
            drop(mapped);
            staging.unmap();
            for (index, actor) in scene.actors.iter().enumerate() {
                encoder.copy_buffer_to_buffer(
                    staging,
                    index as u64 * SCENE_UNIFORM_SIZE as u64,
                    &actor.uniform,
                    0,
                    SCENE_UNIFORM_SIZE as u64,
                );
            }
        }
        scene.order.sort_unstable_by(|&left, &right| {
            let (a, b) = (&scene.actors[left], &scene.actors[right]);
            a.transparent.cmp(&b.transparent).then_with(|| {
                if a.transparent {
                    b.distance.total_cmp(&a.distance)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("lace-viz pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: target.load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        for &index in &scene.order {
            let actor = &scene.actors[index];
            pass.set_pipeline(if actor.transparent {
                &self.pipeline_transparent
            } else {
                &self.pipeline_opaque
            });
            pass.set_bind_group(0, &actor.bind_group, &[]);
            for chunk in &actor.chunks {
                if frustum_culls(&actor.view_projection, chunk.bounds) {
                    continue;
                }
                for (slot, buffer) in chunk.vertices.iter().enumerate() {
                    pass.set_vertex_buffer(slot as u32, buffer.slice(..));
                }
                pass.set_index_buffer(chunk.index.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..chunk.index_count, 0, 0..1);
            }
            if actor.chunks.iter().any(|chunk| chunk.edges.is_some()) {
                pass.set_pipeline(&self.pipeline_wireframe);
                for chunk in &actor.chunks {
                    if frustum_culls(&actor.view_projection, chunk.bounds) {
                        continue;
                    }
                    if let Some((edges, count)) = &chunk.edges {
                        for (slot, buffer) in chunk.vertices.iter().enumerate() {
                            pass.set_vertex_buffer(slot as u32, buffer.slice(..));
                        }
                        pass.set_index_buffer(edges.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..*count, 0, 0..1);
                    }
                }
            }
            for primitive in &actor.primitives {
                pass.set_pipeline(self.primitive_pipeline(primitive.kind, actor.transparent));
                pass.set_vertex_buffer(0, primitive.vertices.slice(..));
                pass.draw(0..primitive.count, 0..1);
            }
        }
        Ok(())
    }

    /// Reads a target back to a CPU frame (QA, thumbnails and export).
    ///
    /// # Errors
    ///
    /// Returns an error when staging/CPU storage exceeds the target's budget,
    /// allocation fails, or GPU mapping/readback fails.
    pub fn read_rgba(&self, target: &GpuTarget) -> Result<Frame, GpuRenderError> {
        let layout = readback_layout(target.width, target.height, target.limits)?;
        if layout.buffer_bytes > self.device.limits().max_buffer_size {
            return Err(SceneError::ResourceLimit {
                resource: "GPU readback buffer bytes",
                requested: layout.buffer_bytes,
                limit: self.device.limits().max_buffer_size,
            }
            .into());
        }
        let bytes_per_row = layout.bytes_per_row;
        let padded = layout.padded;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lace-viz readback"),
            size: layout.buffer_bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lace-viz readback"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(target.height),
                },
            },
            wgpu::Extent3d {
                width: target.width,
                height: target.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .map_err(|error| GpuRenderError::Device(error.to_string()))?;
        receiver
            .recv()
            .map_err(|error| GpuRenderError::Device(error.to_string()))?
            .map_err(|error| GpuRenderError::Device(error.to_string()))?;
        let data = slice
            .get_mapped_range()
            .map_err(|error| GpuRenderError::Device(error.to_string()))?;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(layout.rgba_len)
            .map_err(|_| SceneError::Allocation {
                bytes: layout.rgba_len as u64,
            })?;
        for row in 0..target.height as usize {
            let start = row * padded as usize;
            rgba.extend_from_slice(&data[start..start + bytes_per_row as usize]);
        }
        drop(data);
        buffer.unmap();
        // Swizzle BGRA targets to RGBA.
        if self.format == wgpu::TextureFormat::Bgra8Unorm
            || self.format == wgpu::TextureFormat::Bgra8UnormSrgb
        {
            for px in rgba.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
        }
        // The sampleable target is premultiplied for compositing; exported
        // frames use straight RGBA, as required by PNG and image consumers.
        for pixel in rgba.as_chunks_mut::<4>().0 {
            let alpha = u32::from(pixel[3]);
            if alpha == 255 {
                continue;
            }
            for channel in &mut pixel[..3] {
                *channel = (u32::from(*channel) * 255 + alpha / 2)
                    .checked_div(alpha)
                    .map_or(0, |straight| straight.min(255) as u8);
            }
        }
        Ok(Frame {
            width: target.width,
            height: target.height,
            rgba,
        })
    }
}

/// Caller-owned attachments for encoding a scene in a host command stream.
struct GpuAttachments<'a> {
    color: &'a wgpu::TextureView,
    depth: &'a wgpu::TextureView,
    size: [u32; 2],
    load: wgpu::LoadOp<wgpu::Color>,
}

struct ReadbackLayout {
    bytes_per_row: u32,
    padded: u32,
    buffer_bytes: u64,
    rgba_len: usize,
}

fn readback_layout(
    width: u32,
    height: u32,
    limits: RenderLimits,
) -> Result<ReadbackLayout, SceneError> {
    let pixels = limits.pixel_count(width, height, 16)?;
    let bytes_per_row = u64::from(width) * 4;
    let padded = bytes_per_row.div_ceil(256) * 256;
    let buffer_bytes = padded
        .checked_mul(u64::from(height))
        .ok_or(SceneError::ResourceLimit {
            resource: "readback bytes",
            requested: u64::MAX,
            limit: limits.max_frame_bytes,
        })?;
    // Color, depth, CPU RGBA and padded staging coexist until mapping ends.
    let working_bytes = (pixels as u64)
        .checked_mul(12)
        .and_then(|bytes| bytes.checked_add(buffer_bytes))
        .ok_or(SceneError::ResourceLimit {
            resource: "readback bytes",
            requested: u64::MAX,
            limit: limits.max_frame_bytes,
        })?;
    if working_bytes > limits.max_frame_bytes || padded > u64::from(u32::MAX) {
        return Err(SceneError::ResourceLimit {
            resource: "readback bytes",
            requested: working_bytes,
            limit: limits.max_frame_bytes,
        });
    }
    Ok(ReadbackLayout {
        bytes_per_row: bytes_per_row as u32,
        padded: padded as u32,
        buffer_bytes,
        rgba_len: pixels * 4,
    })
}

fn material_lut(actor: &Actor, transport: ScalarTransport) -> Result<(Vec<u8>, [f32; 2]), SceneError> {
    let range = transport.display_range(actor)?.map(|value| value as f32);
    if let Some(transfer) = actor.active_transfer() {
        Ok((transfer.lut_bytes(), range))
    } else {
        let color = actor.color.map(|value| (value * 255.0) as u8);
        Ok((color.repeat(256), range))
    }
}

fn validate_format(format: wgpu::TextureFormat) -> Result<(), GpuRenderError> {
    match format {
        wgpu::TextureFormat::Rgba8Unorm
        | wgpu::TextureFormat::Rgba8UnormSrgb
        | wgpu::TextureFormat::Bgra8Unorm
        | wgpu::TextureFormat::Bgra8UnormSrgb => Ok(()),
        _ => Err(GpuRenderError::UnsupportedFormat(format)),
    }
}

fn primitive_capacity(limit: u64, arity: usize) -> Result<usize, SceneError> {
    let stride = arity as u64 * 16;
    let capacity = usize::try_from(limit / stride)
        .unwrap_or(usize::MAX)
        .min(crate::scene3d::prepare::DEFAULT_MAX_TRIANGLES)
        .min(u32::MAX as usize / arity);
    if capacity == 0 {
        return Err(SceneError::ResourceLimit {
            resource: "GPU primitive buffer bytes",
            requested: stride,
            limit,
        });
    }
    Ok(capacity)
}

fn buffer_bytes(elements: usize, limit: u64, resource: &'static str) -> Result<u64, SceneError> {
    // Prepared attributes and indices are all 32-bit elements.
    let bytes = (elements as u64)
        .checked_mul(4)
        .ok_or(SceneError::ResourceLimit {
            resource,
            requested: u64::MAX,
            limit,
        })?;
    if bytes > limit {
        return Err(SceneError::ResourceLimit {
            resource,
            requested: bytes,
            limit,
        });
    }
    Ok(bytes)
}

fn index_count(elements: usize, resource: &'static str) -> Result<u32, SceneError> {
    u32::try_from(elements).map_err(|_| SceneError::ResourceLimit {
        resource,
        requested: elements as u64,
        limit: u64::from(u32::MAX),
    })
}

fn chunk_layout(chunk: &GpuChunk, limit: u64) -> Result<(u32, u32, u64), SceneError> {
    let count = index_count(chunk.indices.len(), "GPU triangle index count")?;
    let edges = index_count(chunk.edges.len(), "GPU wireframe index count")?;
    let mut bytes = 0u64;
    for (elements, resource) in [
        (chunk.positions.len(), "GPU position buffer bytes"),
        (chunk.normals.len(), "GPU normal buffer bytes"),
        (chunk.scalars.len(), "GPU scalar buffer bytes"),
        (chunk.indices.len(), "GPU triangle buffer bytes"),
        (chunk.edges.len(), "GPU wireframe buffer bytes"),
    ] {
        bytes = bytes
            .checked_add(buffer_bytes(elements, limit, resource)?)
            .ok_or(SceneError::ResourceLimit {
                resource: "GPU chunk byte sum overflow",
                requested: u64::MAX,
                limit: u64::MAX,
            })?;
    }
    Ok((count, edges, bytes))
}

const ACTOR_MATERIAL_BYTES: u64 = 256 * 4 + SCENE_UNIFORM_SIZE as u64;

struct UploadPlan {
    geometry_bytes: u64,
    resource_bytes: u64,
}

fn checked_resource_sum(current: u64, additional: u64, limit: u64) -> Result<u64, SceneError> {
    let requested = current
        .checked_add(additional)
        .ok_or(SceneError::ResourceLimit {
            resource: "GPU upload resource bytes",
            requested: u64::MAX,
            limit,
        })?;
    if requested > limit {
        return Err(SceneError::ResourceLimit {
            resource: "GPU upload resource bytes",
            requested,
            limit,
        });
    }
    Ok(requested)
}

fn upload_plan(
    prepared: &PreparedScene,
    buffer_limit: u64,
    lut_width_limit: u32,
    limits: GpuUploadLimits,
) -> Result<UploadPlan, SceneError> {
    let mut plan = UploadPlan {
        geometry_bytes: 0,
        resource_bytes: 0,
    };
    let mut live = checked_resource_sum(0, 0, limits.max_resource_bytes)?;
    for geometry in prepared.actors.iter().flatten() {
        if SCENE_UNIFORM_SIZE as u64 > buffer_limit {
            return Err(SceneError::ResourceLimit {
                resource: "GPU material uniform buffer bytes",
                requested: SCENE_UNIFORM_SIZE as u64,
                limit: buffer_limit,
            });
        }
        if lut_width_limit < 256 {
            return Err(SceneError::ResourceLimit {
                resource: "GPU material LUT width",
                requested: 256,
                limit: u64::from(lut_width_limit),
            });
        }
        live = checked_resource_sum(live, ACTOR_MATERIAL_BYTES, limits.max_resource_bytes)?;
        plan.resource_bytes += ACTOR_MATERIAL_BYTES;
        for chunk in &geometry.chunks {
            if chunk.indices.is_empty() {
                continue;
            }
            let (_, _, bytes) = chunk_layout(chunk, buffer_limit)?;
            live = checked_resource_sum(live, bytes, limits.max_resource_bytes)?;
            plan.resource_bytes += bytes;
            plan.geometry_bytes += bytes;
        }
        for (ids, arity) in [
            (&geometry.primitives.lines, 2usize),
            (&geometry.primitives.points, 1),
        ] {
            if ids.len() == 0 {
                continue;
            }
            primitive_capacity(buffer_limit.min(limits.max_primitive_staging_bytes), arity)?;
            let bytes = (ids.len() as u64).checked_mul(arity as u64 * 16).ok_or(
                SceneError::ResourceLimit {
                    resource: "GPU upload resource bytes",
                    requested: u64::MAX,
                    limit: limits.max_resource_bytes,
                },
            )?;
            live = checked_resource_sum(live, bytes, limits.max_resource_bytes)?;
            plan.resource_bytes += bytes;
            plan.geometry_bytes += bytes;
        }
    }
    Ok(plan)
}

fn chunk_bounds(positions: &[f32]) -> [[f32; 3]; 2] {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for vertex in positions.as_chunks::<3>().0 {
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex[axis]);
            max[axis] = max[axis].max(vertex[axis]);
        }
    }
    if !min[0].is_finite() {
        return [[0.0; 3], [0.0; 3]];
    }
    [min, max]
}

/// Whether an AABB is fully outside the clip frustum of a column-major
/// view-projection matrix (wgpu clip depth `0..=w`).
fn frustum_culls(view_projection: &[f32; 16], bounds: [[f32; 3]; 2]) -> bool {
    let row = |r: usize| {
        [
            view_projection[r],
            view_projection[4 + r],
            view_projection[8 + r],
            view_projection[12 + r],
        ]
    };
    let (r0, r1, r2, r3) = (row(0), row(1), row(2), row(3));
    let add = |a: [f32; 4], b: [f32; 4]| [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]];
    let sub = |a: [f32; 4], b: [f32; 4]| [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]];
    let planes = [
        add(r3, r0),
        sub(r3, r0),
        add(r3, r1),
        sub(r3, r1),
        r2,
        sub(r3, r2),
    ];
    planes.iter().any(|plane| {
        // Positive vertex: farthest corner along the plane normal.
        let p = [
            if plane[0] >= 0.0 {
                bounds[1][0]
            } else {
                bounds[0][0]
            },
            if plane[1] >= 0.0 {
                bounds[1][1]
            } else {
                bounds[0][1]
            },
            if plane[2] >= 0.0 {
                bounds[1][2]
            } else {
                bounds[0][2]
            },
        ];
        plane[0] * p[0] + plane[1] * p[1] + plane[2] * p[2] + plane[3] < 0.0
    })
}

/// Probe helper for hosts that need to know whether a GPU adapter exists.
///
/// # Errors
///
/// Returns [`GpuRenderError::NoAdapter`] when no adapter can be opened.
pub fn gpu_available() -> Result<wgpu::AdapterInfo, GpuRenderError> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: None,
        ..Default::default()
    }))
    .map_err(|_| GpuRenderError::NoAdapter)?;
    Ok(adapter.get_info())
}
