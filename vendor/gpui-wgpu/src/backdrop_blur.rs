//! Backdrop blur, a rexia addition: a quad painted with `backdrop_blur_marker()` asks the
//! renderer to blur what's already drawn under it, as the compositor blurs what's behind a
//! translucent window. It's clipped to the quad's corners: the top left radius rounds the
//! top two, and the bottom left the bottom two. The marker's alpha, which GPUI scales by
//! the element's opacity, is how much of the blur shows, so the blur fades with whatever
//! fades over it. How it blurs is the style set with `set_backdrop_blur_style`, the same
//! for every window: the compositor's dual Kawase passes and offset, then its noise,
//! saturation, brightness and contrast. Like the warp, the request rides on an ordinary
//! quad that's never drawn; with no style set, or where the frame can't be copied, nothing
//! is blurred.
use crate::backdrop_warp::MARKER_SATURATION;
use bytemuck::{Pod, Zeroable};
use gpui::{Hsla, Quad};
use std::{num::NonZeroU64, sync::RwLock};

/// The blur marker's hue; its saturation is the warp's.
const MARKER_HUE: f32 = 0.414_214;
/// More passes than this blur nothing further a window would notice, and cost more.
const MAX_PASSES: u32 = 8;
/// How many blurs' working textures are kept between frames.
const MAX_KEPT: usize = 8;

/// How the compositor blurs, for backdrop blurs to match.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlurStyle {
    /// Halvings of the picture: each roughly doubles the blur's reach.
    pub passes: u32,
    /// How far apart each pass samples, in device pixels.
    pub offset: f32,
    pub noise: f32,
    pub saturation: f32,
    pub brightness: f32,
    pub contrast: f32,
}

static STYLE: RwLock<Option<BlurStyle>> = RwLock::new(None);

/// Blur backdrops this way from now on, or not at all with `None`.
pub fn set_backdrop_blur_style(style: Option<BlurStyle>) {
    *STYLE.write().unwrap_or_else(|e| e.into_inner()) = style;
}

fn style() -> Option<BlurStyle> {
    *STYLE.read().unwrap_or_else(|e| e.into_inner())
}

/// The border color that marks a backdrop blur.
pub fn marker() -> Hsla {
    Hsla {
        h: MARKER_HUE,
        s: MARKER_SATURATION,
        l: 0.,
        a: 1.,
    }
}

/// What a blur quad asks for, read back from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Request {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    radius: f32,
    bottom_radius: f32,
    amount: f32,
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
            radius: quad.corner_radii.top_left.0,
            bottom_radius: quad.corner_radii.bottom_left.0,
            amount: color.a,
        })
    }

    /// The pixels to blur, clamped to the frame: x, y, width, height.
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
    offset: f32,
    radius: f32,
    noise: f32,
    saturation: f32,
    brightness: f32,
    contrast: f32,
    amount: f32,
    bottom_radius: f32,
    _pad: [f32; 2],
}

/// The textures one blur works in: the copy, then each halving.
struct Levels {
    size: (u32, u32),
    passes: u32,
    views: Vec<wgpu::TextureView>,
    copy: wgpu::Texture,
}

/// The blur's pipelines and its working textures.
pub(crate) struct BackdropBlur {
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// The working textures of the blurs drawn lately, newest last: a frame can have a
    /// few, each its own size.
    levels: Vec<Levels>,
    format: wgpu::TextureFormat,
}

impl BackdropBlur {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("backdrop_blur_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders_backdrop_blur.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop_blur_layout"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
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
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("backdrop_blur_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |label: &str, vertex: &str, fragment: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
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
            })
        };
        let down = pipeline("backdrop_blur_down", "vs_pass", "fs_down");
        let up = pipeline("backdrop_blur_up", "vs_pass", "fs_up");
        let composite = pipeline("backdrop_blur_composite", "vs_rect", "fs_composite");
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("backdrop_blur_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            down,
            up,
            composite,
            layout,
            sampler,
            levels: Vec::new(),
            format,
        }
    }

    /// Put the copy and its halvings for a region `size` blurred in `passes` last, made anew
    /// unless they're kept. Blurs of one size share them, as each ends before the next.
    fn prepare_levels(&mut self, device: &wgpu::Device, size: (u32, u32), passes: u32) {
        let kept = self
            .levels
            .iter()
            .position(|l| l.size == size && l.passes == passes);
        let levels = if let Some(index) = kept {
            self.levels.remove(index)
        } else {
            let texture = |level: u32, usage: wgpu::TextureUsages| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("backdrop_blur_level"),
                    size: wgpu::Extent3d {
                        width: (size.0 >> level).max(1),
                        height: (size.1 >> level).max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.format,
                    usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
            };
            let copy = texture(0, wgpu::TextureUsages::COPY_DST);
            let mut views = vec![copy.create_view(&wgpu::TextureViewDescriptor::default())];
            for level in 1..=passes {
                let texture = texture(level, wgpu::TextureUsages::RENDER_ATTACHMENT);
                views.push(texture.create_view(&wgpu::TextureViewDescriptor::default()));
            }
            Levels {
                size,
                passes,
                views,
                copy,
            }
        };
        if self.levels.len() >= MAX_KEPT {
            self.levels.remove(0);
        }
        self.levels.push(levels);
    }

    /// Blur the region `request` covers in `frame`. Call it between render passes.
    pub(crate) fn apply(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        frame: &wgpu::Texture,
        frame_view: &wgpu::TextureView,
        request: Request,
    ) {
        let Some(style) = style() else {
            return;
        };
        let frame_size = (frame.width(), frame.height());
        if frame.format() != self.format {
            return;
        }
        let Some((x, y, width, height)) = request.region(frame_size) else {
            return;
        };
        // Each pass halves the picture; stop before it's smaller than a pixel.
        let fits = (width.min(height) as f32).log2().floor().max(1.) as u32;
        let passes = style.passes.clamp(1, MAX_PASSES).min(fits);
        let uniform = Uniform {
            rect: [x as f32, y as f32, width as f32, height as f32],
            frame: [frame_size.0 as f32, frame_size.1 as f32],
            offset: style.offset,
            radius: request.radius,
            noise: style.noise,
            saturation: style.saturation,
            brightness: style.brightness,
            contrast: style.contrast,
            amount: request.amount,
            bottom_radius: request.bottom_radius,
            _pad: [0.; 2],
        };
        // Each blur has its own: writes to a shared one would all land before any is drawn.
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("backdrop_blur_uniform"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, bytemuck::bytes_of(&uniform));
        self.prepare_levels(device, (width, height), passes);
        let Some(levels) = self.levels.last() else {
            return;
        };
        let (layout, sampler, uniform) = (&self.layout, &self.sampler, &buffer);
        let sharp = &levels.views[0];
        let bind = |view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("backdrop_blur_bind_group"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(sharp),
                    },
                ],
            })
        };
        let (down, up, composite) = (&self.down, &self.up, &self.composite);
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: frame,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &levels.copy,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let mut run = |pipeline: &wgpu::RenderPipeline,
                       source: &wgpu::TextureView,
                       target: &wgpu::TextureView,
                       load: wgpu::LoadOp<wgpu::Color>| {
            let bind_group = bind(source);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("backdrop_blur_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..4, 0..1);
        };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT);
        let views = &levels.views;
        for level in 1..=passes as usize {
            run(down, &views[level - 1], &views[level], clear);
        }
        for level in (1..passes as usize).rev() {
            run(up, &views[level + 1], &views[level], clear);
        }
        // The last way up draws straight into the frame, within the rounded rectangle.
        run(composite, &views[1], frame_view, wgpu::LoadOp::Load);
    }
}
