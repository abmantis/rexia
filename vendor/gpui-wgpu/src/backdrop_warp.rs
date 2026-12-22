//! Backdrop warp, a rexia addition: a quad painted with the marker color below asks the
//! renderer to redraw what's already been drawn under it, bent by a swell toward one edge,
//! with its colors split there as a lens splits them, or both.
//! GPUI has no primitive for this, and adding one would mean patching its core too, so the
//! request rides on an ordinary quad:
//!
//! - `border_color`: hue and saturation are the marker; lightness is the edge, a quarter per
//!   edge in the order left, right, top, bottom; alpha is the swell's strength.
//! - `corner_radii`: the top left is the swell's center along the quad, and the top right its
//!   width; the bottom right is how far apart the swell splits red and blue at its strongest,
//!   and the bottom left how far it pulls the content. All are in device pixels, as GPUI
//!   scales them.
//!
//! The quad itself is never drawn. Where the frame can't be copied, nothing is.
use bytemuck::{Pod, Zeroable};
use gpui::{Hsla, Quad};
use std::num::NonZeroU64;

/// The marker's hue and saturation: values no theme or element would pick together.
const MARKER_HUE: f32 = 0.618_034;
pub(crate) const MARKER_SATURATION: f32 = 0.314_159;

/// The border color that marks a warp along `edge` (0 left, 1 right, 2 top, 3 bottom) at
/// `strength`.
pub fn marker(edge: u32, strength: f32) -> Hsla {
    Hsla {
        h: MARKER_HUE,
        s: MARKER_SATURATION,
        l: edge.min(3) as f32 / 4.,
        a: strength.clamp(0., 1.),
    }
}

/// What a warp quad asks for, read back from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Request {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub center: f32,
    pub spread: f32,
    pub split: f32,
    pub pull: f32,
    pub strength: f32,
    pub edge: u32,
}

impl Request {
    pub(crate) fn of(quad: &Quad) -> Option<Self> {
        let color = quad.border_color;
        if color.h != MARKER_HUE || color.s != MARKER_SATURATION {
            return None;
        }
        let bounds = quad.bounds;
        Some(Self {
            x: bounds.origin.x.0,
            y: bounds.origin.y.0,
            width: bounds.size.width.0,
            height: bounds.size.height.0,
            center: quad.corner_radii.top_left.0,
            spread: quad.corner_radii.top_right.0,
            split: quad.corner_radii.bottom_right.0,
            pull: quad.corner_radii.bottom_left.0,
            strength: color.a,
            edge: (color.l * 4.).round() as u32,
        })
    }

    /// The pixels to copy, clamped to the frame: x, y, width, height.
    fn region(&self, frame: (u32, u32)) -> Option<(u32, u32, u32, u32)> {
        let x0 = self.x.floor().max(0.) as u32;
        let y0 = self.y.floor().max(0.) as u32;
        let x1 = ((self.x + self.width).ceil() as u32).min(frame.0);
        let y1 = ((self.y + self.height).ceil() as u32).min(frame.1);
        (x1 > x0 && y1 > y0).then(|| (x0, y0, x1 - x0, y1 - y0))
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    rect: [f32; 4],
    frame: [f32; 2],
    center: f32,
    width: f32,
    strength: f32,
    edge: u32,
    split: f32,
    pull: f32,
}

/// The warp's pipeline and the copy of the frame it samples.
pub(crate) struct BackdropWarp {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    copy: Option<(wgpu::Texture, wgpu::TextureView, (u32, u32))>,
    format: wgpu::TextureFormat,
}

impl BackdropWarp {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop_warp_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders_backdrop_warp.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop_warp_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(std::mem::size_of::<Uniform>() as u64),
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
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop_warp_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("backdrop_warp"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_warp"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_warp"),
                // The copy already holds the blended result, so it replaces what's there.
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("backdrop_warp_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("backdrop_warp_uniform"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            layout,
            sampler,
            uniform,
            copy: None,
            format,
        }
    }

    /// Copy the strip `request` covers out of `frame`, then draw it back warped. Call it
    /// between render passes; one warp per frame, since they share a uniform.
    pub(crate) fn apply(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame: &wgpu::Texture,
        frame_view: &wgpu::TextureView,
        request: Request,
    ) {
        let size = (frame.width(), frame.height());
        if frame.format() != self.format {
            return;
        }
        let Some((x, y, width, height)) = request.region(size) else {
            return;
        };
        if self.copy.as_ref().is_none_or(|(_, _, copied)| *copied != size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("backdrop_warp_copy"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.copy = Some((texture, view, size));
        }
        let Some((copy, copy_view, _)) = &self.copy else {
            return;
        };
        let origin = wgpu::Origin3d { x, y, z: 0 };
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: frame,
                mip_level: 0,
                origin,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: copy,
                mip_level: 0,
                origin,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let uniform = Uniform {
            rect: [x as f32, y as f32, width as f32, height as f32],
            frame: [size.0 as f32, size.1 as f32],
            // The center is measured from the quad's start; the copy may start further on.
            center: request.center
                + if request.edge < 2 {
                    request.y - y as f32
                } else {
                    request.x - x as f32
                },
            width: request.spread,
            strength: request.strength,
            edge: request.edge,
            split: request.split,
            pull: request.pull,
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("backdrop_warp_bind_group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(copy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("backdrop_warp_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: frame_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..4, 0..1);
    }
}

