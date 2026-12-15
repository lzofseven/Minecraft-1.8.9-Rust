//! Retrovisor do LzTweaks (`RearView.java`): o mundo desenhado de novo, olhando para trás, numa textura do tamanho
//! do espelho (o `Framebuffer` do Java), e o `RearView.draw` na tela: a borda arredondada e a imagem (espelhada ou não).

const SHADER: &str = r#"
struct U { rect: vec4<f32>, border: vec4<f32>, shape: vec4<f32> };
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct FsIn { @builtin(position) clip: vec4<f32> };

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> FsIn {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: FsIn;
    o.clip = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    return o;
}

fn rounded(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// rect: x, y, largura, altura da imagem (px da janela); shape: espessura da borda, raio, espelhar, mostrar a borda.
@fragment
fn fs_mirror(i: FsIn) -> @location(0) vec4<f32> {
    let p = i.clip.xy;
    let local = p - u.rect.xy;
    if (local.x >= 0.0 && local.y >= 0.0 && local.x < u.rect.z && local.y < u.rect.w) {
        var uv = local / u.rect.zw;
        if (u.shape.z > 0.5) { uv.x = 1.0 - uv.x; }
        return vec4<f32>(textureSampleLevel(src, samp, uv, 0.0).rgb, 1.0);
    }
    if (u.shape.w < 0.5) { discard; }
    let b = u.shape.x;
    let c = u.rect.xy + u.rect.zw * 0.5;
    let d = rounded(p - c, u.rect.zw * 0.5 + vec2<f32>(b), u.shape.y + b);
    if (d > 0.0) { discard; }
    let a = clamp(0.5 - d, 0.0, 1.0) * u.border.a;
    return vec4<f32>(u.border.rgb * a, a);
}
"#;

/// Onde e como o retrovisor aparece neste quadro (px da janela).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RearDraw {
    pub rect: [f32; 4],
    /// Espessura da borda (1,5 px da GUI já na escala), raio, cor ARGB da borda e se há borda.
    pub border_w: f32,
    pub radius: f32,
    pub border: u32,
    pub show_border: bool,
    pub mirror: bool,
}

pub struct RearView {
    format: wgpu::TextureFormat,
    pub color: Option<wgpu::Texture>,
    pub depth: Option<(wgpu::Texture, wgpu::TextureView)>,
    pub size: (u32, u32),
    pub ready: bool,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipe: wgpu::RenderPipeline,
    u: wgpu::Buffer,
    bg: Option<wgpu::BindGroup>,
}

impl RearView {
    /// `format`: o da visão em que a GUI desenha.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("retrovisor"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        // setFramebufferFilter(GL_LINEAR).
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("retrovisor"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("retrovisor"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("retrovisor"), bind_group_layouts: &[&bgl], push_constant_ranges: &[] });
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("retrovisor"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_mirror"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let u = device.create_buffer(&wgpu::BufferDescriptor { label: Some("retrovisor"), size: 48, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Self { format, color: None, depth: None, size: (0, 0), ready: false, bgl, sampler, pipe, u, bg: None }
    }

    /// Recria a textura do espelho (no formato do quadro `color_format`, lida como `format`) e a profundidade.
    pub fn ensure(&mut self, device: &wgpu::Device, color_format: wgpu::TextureFormat, depth: wgpu::TextureFormat, w: u32, h: u32) {
        if self.size == (w, h) && self.color.is_some() {
            return;
        }
        self.size = (w, h);
        self.ready = false;
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("retrovisor"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: color_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[self.format],
        });
        let d = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("retrovisor: profundidade"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: depth,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let dv = d.create_view(&Default::default());
        let view = color.create_view(&wgpu::TextureViewDescriptor { format: Some(self.format), ..Default::default() });
        self.bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("retrovisor"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.u.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        }));
        self.color = Some(color);
        self.depth = Some((d, dv));
    }

    /// `RearView.draw`: a borda e a imagem no quadro (`out`, a visão no formato da GUI).
    pub fn draw(&self, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, out: &wgpu::TextureView, screen: (u32, u32), d: &RearDraw) {
        let Some(bg) = self.bg.as_ref().filter(|_| self.ready) else { return };
        let c = d.border;
        let a = (c >> 24) as f32 / 255.0;
        let rgb = [(c >> 16 & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0];
        let data: [f32; 12] = [
            d.rect[0], d.rect[1], d.rect[2], d.rect[3],
            rgb[0], rgb[1], rgb[2], a,
            d.border_w, d.radius, if d.mirror { 1.0 } else { 0.0 }, if d.show_border { 1.0 } else { 0.0 },
        ];
        queue.write_buffer(&self.u, 0, bytemuck::cast_slice(&data));
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("retrovisor"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: out, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        // Só o retângulo do espelho com a borda.
        let m = d.border_w.ceil() + 1.0;
        let x0 = (d.rect[0] - m).max(0.0) as u32;
        let y0 = (d.rect[1] - m).max(0.0) as u32;
        let x1 = ((d.rect[0] + d.rect[2] + m).ceil() as u32).min(screen.0);
        let y1 = ((d.rect[1] + d.rect[3] + m).ceil() as u32).min(screen.1);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
        pass.set_pipeline(&self.pipe);
        pass.set_bind_group(0, bg, &[]);
        pass.draw(0..3, 0..1);
    }
}
