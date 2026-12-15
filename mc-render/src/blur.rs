//! Blur do LzTweaks (`Blur.java`): o `shaders/post/lzblur.json` dele são dois passes do programa `blur` do
//! Minecraft 1.8.9 (`shaders/program/blur.fsh`), na horizontal (`minecraft:main` → `swap`) e na vertical (`swap` →
//! `minecraft:main`), com o `Radius` em pixels do framebuffer. Roda sobre o quadro do mundo, antes da GUI.

const SHADER: &str = r#"
struct U { one: vec2<f32>, radius: f32, horizontal: f32 };
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct FsIn { @builtin(position) clip: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> FsIn {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: FsIn;
    o.clip = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}

// blur.fsh: for (r = -Radius; r <= Radius; r += 1) soma texture2D(DiffuseSampler, texCoord + oneTexel * r * BlurDir);
// a cor é a soma / (Radius * 2 + 1).
@fragment
fn fs_blur(i: FsIn) -> @location(0) vec4<f32> {
    let dir = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), u.horizontal > 0.5);
    var sum = vec3<f32>(0.0);
    var r = -u.radius;
    for (var k = 0; k < 128; k++) {
        if (r > u.radius) { break; }
        sum += textureSampleLevel(src, samp, i.uv + u.one * r * dir, 0.0).rgb;
        r += 1.0;
    }
    return vec4<f32>(sum / (u.radius * 2.0 + 1.0), 1.0);
}
"#;

struct Targets {
    size: (u32, u32),
    /// Cópia do quadro (formato da superfície) e o `swap`.
    copy: wgpu::Texture,
    swap_view: wgpu::TextureView,
    h_bg: wgpu::BindGroup,
    v_bg: wgpu::BindGroup,
}

pub struct BlurFx {
    format: wgpu::TextureFormat,
    copy_format: wgpu::TextureFormat,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipe: wgpu::RenderPipeline,
    h_u: wgpu::Buffer,
    v_u: wgpu::Buffer,
    targets: Option<Targets>,
}

impl BlurFx {
    /// `copy_format`: o da textura do quadro; `format`: o da visão em que a GUI desenha (o destino do passe vertical).
    pub fn new(device: &wgpu::Device, copy_format: wgpu::TextureFormat, format: wgpu::TextureFormat) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blur"),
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
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering), count: None },
            ],
        });
        // Framebuffer do Minecraft: GL_NEAREST e GL_CLAMP.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("blur"), ..Default::default() });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("blur"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("blur"), bind_group_layouts: &[&bgl], push_constant_ranges: &[] });
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blur"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_blur"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let buf = || device.create_buffer(&wgpu::BufferDescriptor { label: Some("blur"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Self { format, copy_format, bgl, sampler, pipe, h_u: buf(), v_u: buf(), targets: None }
    }

    fn ensure(&mut self, device: &wgpu::Device, w: u32, h: u32) {
        if self.targets.as_ref().is_some_and(|t| t.size == (w, h)) {
            return;
        }
        let tex = |fmt: wgpu::TextureFormat| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("blur"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: fmt,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
                view_formats: &[self.format],
            })
        };
        let copy = tex(self.copy_format);
        let swap = tex(self.format);
        // A cópia é lida pela visão sem sRGB, como a GUI (o blur do Minecraft soma os valores gravados).
        let copy_view = copy.create_view(&wgpu::TextureViewDescriptor { format: Some(self.format), ..Default::default() });
        let swap_view = swap.create_view(&Default::default());
        let bind = |view: &wgpu::TextureView, u: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("blur"),
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: u.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            })
        };
        let h_bg = bind(&copy_view, &self.h_u);
        let v_bg = bind(&swap_view, &self.v_u);
        self.targets = Some(Targets { size: (w, h), copy, swap_view, h_bg, v_bg });
    }

    /// Desfoca `frame` (o quadro até aqui, `COPY_SRC`) com raio `radius` em pixels: horizontal para o `swap` e
    /// vertical de volta em `out` (a visão do quadro no formato da GUI).
    #[allow(clippy::too_many_arguments)]
    pub fn apply(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, frame: &wgpu::Texture, out: &wgpu::TextureView, w: u32, h: u32, radius: f32) {
        if radius <= 0.0 || w == 0 || h == 0 {
            return;
        }
        self.ensure(device, w, h);
        let one = [1.0 / w as f32, 1.0 / h as f32];
        queue.write_buffer(&self.h_u, 0, bytemuck::cast_slice(&[one[0], one[1], radius, 1.0]));
        queue.write_buffer(&self.v_u, 0, bytemuck::cast_slice(&[one[0], one[1], radius, 0.0]));
        let t = self.targets.as_ref().unwrap();
        enc.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo { texture: frame, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyTextureInfo { texture: &t.copy, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        for (view, bg) in [(&t.swap_view, &t.h_bg), (out, &t.v_bg)] {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("blur"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipe);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
