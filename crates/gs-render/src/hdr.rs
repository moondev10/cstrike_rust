//! The plugins' high-range target ([`crate::HdrResolve`]): its colour and depth at the resolve's
//! own format and samples, which the view is drawn into.

/// The high-range colour and depth of a frame size.
pub(crate) struct HdrTarget {
    pub size: (u32, u32),
    pub format: wgpu::TextureFormat,
    pub samples: u32,
    pub color: wgpu::TextureView,
    pub depth: wgpu::TextureView,
}

impl HdrTarget {
    pub fn new(device: &wgpu::Device, size: (u32, u32), format: wgpu::TextureFormat, depth: wgpu::TextureFormat, samples: u32) -> HdrTarget {
        let make = |label: &str, format: wgpu::TextureFormat| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        HdrTarget { size, format, samples, color: make("plugin high range", format), depth: make("plugin high range depth", depth) }
    }

    /// The layers' depth: the depth `prepass` the resolve drew before the pass
    /// ([`crate::HdrResolve::prepass`]), else its own.
    pub fn depth<'a>(&'a self, prepass: Option<&'a wgpu::TextureView>) -> &'a wgpu::TextureView {
        prepass.unwrap_or(&self.depth)
    }

    /// The view's pass into it: cleared (but for the depth `prepass`, loaded), or resumed
    /// after it was ended (a copy of the frame drawn so far, [`crate::HdrResolve::copy_frame`]).
    pub fn pass<'a>(&self, encoder: &'a mut wgpu::CommandEncoder, resumed: bool, prepass: Option<&wgpu::TextureView>) -> wgpu::RenderPass<'a> {
        let color = if resumed { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::BLACK) };
        let depth = if resumed || prepass.is_some() { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(1.0) };
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("plugin layers, high range"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &self.color, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: color, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: self.depth(prepass), depth_ops: Some(wgpu::Operations { load: depth, store: wgpu::StoreOp::Store }), stencil_ops: None }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }

    /// A pass into it resumed with its depth (the depth `prepass`, else its own) read-only,
    /// for a layer that reads that depth ([`crate::LayerDraw::reads_depth`]).
    pub fn pass_reading_depth<'a>(&self, encoder: &'a mut wgpu::CommandEncoder, prepass: Option<&wgpu::TextureView>) -> wgpu::RenderPass<'a> {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("plugin layers, high range, depth read"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &self.color, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: self.depth(prepass), depth_ops: None, stencil_ops: None }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }
}
