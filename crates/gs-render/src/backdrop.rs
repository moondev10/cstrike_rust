//! The blurred world under 2D panels that ask for it ([`gs_draw::Texture::Backdrop`]; not in
//! the original, a plugin's panels): the frame's world drawn into a texture of its own, blurred at half size
//! (a gaussian, horizontal then vertical), the world copied back for the 2D pass, which shows
//! the blurred copy through each panel's mask.

/// The blur's deviation in half-size texels.
const SIGMA: f32 = 2.5;

struct Textures {
    size: (u32, u32),
    /// The world, full size.
    scene: wgpu::TextureView,
    /// Horizontal blur, then vertical, half size.
    half: [wgpu::TextureView; 2],
    /// Sources of the two blur passes and of the copy back: the scene, the first half.
    blur_groups: [wgpu::BindGroup; 2],
    blit_group: wgpu::BindGroup,
    /// The blurred world for the 2D pass.
    overlay_group: wgpu::BindGroup,
}

pub(crate) struct Backdrop {
    blur: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    /// The 2D pass's group of the blurred world (texture and sampler).
    pub(crate) sample_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// The two passes' steps: horizontal, vertical; and none for the copy.
    params: [wgpu::Buffer; 3],
    color_format: wgpu::TextureFormat,
    textures: Option<Textures>,
}

impl Backdrop {
    pub(crate) fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat) -> Self {
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let sampler_entry = |binding| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("backdrop"),
            entries: &[
                texture(0),
                sampler_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
            ],
        });
        let sample_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("backdrop sample"), entries: &[texture(0), sampler_entry(1)] });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("backdrop.wgsl"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/backdrop.wgsl").into()) });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("backdrop"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = |entry: &str, depth: Option<wgpu::DepthStencilState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("backdrop"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: depth,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: color_format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let blur = pipeline("fs_blur", None);
        // The copy back opens the 2D pass, which has the depth target the 2D pipelines expect.
        let blit = pipeline(
            "fs_blit",
            Some(wgpu::DepthStencilState { format: depth_format, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::Always), stencil: Default::default(), bias: Default::default() }),
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("backdrop"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let param = |label, step: [f32; 4]| {
            use wgpu::util::DeviceExt;
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytemuck::cast_slice(&step), usage: wgpu::BufferUsages::UNIFORM })
        };
        let params = [param("backdrop horizontal", [1.0, 0.0, SIGMA, 0.0]), param("backdrop vertical", [0.0, 1.0, SIGMA, 0.0]), param("backdrop copy", [0.0; 4])];
        Self { blur, blit, layout, sample_layout, sampler, params, color_format, textures: None }
    }

    /// The texture the world is drawn into for a frame of `size`.
    pub(crate) fn scene(&mut self, device: &wgpu::Device, size: (u32, u32)) -> wgpu::TextureView {
        if let Some(t) = self.textures.as_ref().filter(|t| t.size == size) {
            return t.scene.clone();
        }
        let texture = |label, (w, h): (u32, u32)| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.color_format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let half_size = (size.0.div_ceil(2), size.1.div_ceil(2));
        let scene = texture("backdrop scene", size);
        let half = [texture("backdrop blur 1", half_size), texture("backdrop blur 2", half_size)];
        let group = |source: &wgpu::TextureView, params: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("backdrop"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(source) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: params.as_entire_binding() },
                ],
            })
        };
        let blur_groups = [group(&scene, &self.params[0]), group(&half[0], &self.params[1])];
        let blit_group = group(&scene, &self.params[2]);
        let overlay_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("backdrop blurred"),
            layout: &self.sample_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&half[1]) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) }],
        });
        self.textures = Some(Textures { size, scene: scene.clone(), half, blur_groups, blit_group, overlay_group });
        scene
    }

    /// Blurs the scene drawn this frame into the half-size textures: only about `area` (the
    /// panels' box, frame pixels `x y w h`), which is all the 2D pass reads of the blur.
    pub(crate) fn blur(&self, encoder: &mut wgpu::CommandEncoder, area: [u32; 4]) {
        let Some(t) = &self.textures else { return };
        let [x, y, w, h] = area;
        let half = (t.size.0.div_ceil(2), t.size.1.div_ceil(2));
        // The box at half size, a texel wider each side for the 2D pass's filtering; the first
        // pass's also holds the rows the second's taps read (8 above and below).
        let boxed = |rows: u32| {
            let (x0, y0) = ((x / 2).saturating_sub(1).min(half.0), (y / 2).saturating_sub(1 + rows).min(half.1));
            let (x1, y1) = (((x + w).div_ceil(2) + 1).min(half.0), ((y + h).div_ceil(2) + 1 + rows).min(half.1));
            [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)]
        };
        for ((target, group), [sx, sy, sw, sh]) in t.half.iter().zip(&t.blur_groups).zip([boxed(8), boxed(0)]) {
            if sw == 0 || sh == 0 {
                return;
            }
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("backdrop blur"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.blur);
            pass.set_bind_group(0, group, &[]);
            pass.set_scissor_rect(sx, sy, sw, sh);
            pass.draw(0..3, 0..1);
        }
    }

    /// Copies the scene into the pass's (single-sampled) target.
    pub(crate) fn blit(&self, pass: &mut wgpu::RenderPass) {
        let Some(t) = &self.textures else { return };
        pass.set_pipeline(&self.blit);
        pass.set_bind_group(0, &t.blit_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// The blurred world for the 2D pass.
    pub(crate) fn overlay_group(&self) -> Option<&wgpu::BindGroup> {
        self.textures.as_ref().map(|t| &t.overlay_group)
    }
}
