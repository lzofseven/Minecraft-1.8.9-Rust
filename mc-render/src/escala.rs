//! Resolução interna: o mundo 3D desenhado num alvo menor e ampliado (bilinear) para o quadro.
//! A GUI, o texto e a mira continuam na resolução nativa, por cima. A 100% nada disto é criado.

use crate::renderer::create_depth;

/// Menor escala aceita (metade da resolução em cada eixo).
pub const ESCALA_MIN: f32 = 0.5;
/// Escala cheia: o comportamento de sempre, sem alvo intermediário nem passe extra.
pub const ESCALA_MAX: f32 = 1.0;
/// Variável de ambiente para teste e benchmark (ex.: `0.67`); vale mais que a opção.
pub const ENV_ESCALA: &str = "MINE_RS_ESCALA";

/// Escala dentro dos limites; valor inválido (NaN) volta para 100%.
pub fn limitar(e: f32) -> f32 {
    if e.is_nan() {
        ESCALA_MAX
    } else {
        e.clamp(ESCALA_MIN, ESCALA_MAX)
    }
}

/// Lê a escala de um texto como `0.67` (ou `0,67`); `None` se não for número.
pub fn de_texto(s: &str) -> Option<f32> {
    let v: f32 = s.trim().replace(',', ".").parse().ok()?;
    v.is_finite().then(|| limitar(v))
}

/// Escala pedida pela variável de ambiente, se houver e for válida.
pub fn do_ambiente() -> Option<f32> {
    std::env::var(ENV_ESCALA).ok().as_deref().and_then(de_texto)
}

/// Liga o alvo intermediário só abaixo de 100%.
pub fn ativa(e: f32) -> bool {
    limitar(e) < ESCALA_MAX
}

/// Tamanho do alvo do mundo para a janela `w` x `h` (arredondado, nunca zero).
pub fn tamanho_alvo(w: u32, h: u32, e: f32) -> (u32, u32) {
    let e = limitar(e);
    (((w as f32 * e).round() as u32).max(1), ((h as f32 * e).round() as u32).max(1))
}

const WGSL: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var amostra: sampler;

struct Saida {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

// Triângulo que cobre a tela inteira, sem buffer de vértices.
@vertex
fn vs_ampliar(@builtin(vertex_index) i: u32) -> Saida {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: Saida;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}

@fragment
fn fs_ampliar(v: Saida) -> @location(0) vec4<f32> {
    return textureSample(tex, amostra, v.uv);
}
"#;

/// Cor, profundidade e o grupo de ligação do passe de ampliação, no tamanho reduzido.
pub struct Alvo {
    pub cor: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    bg: wgpu::BindGroup,
    size: (u32, u32),
}

pub struct Escalador {
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    format: wgpu::TextureFormat,
    alvo: Option<Alvo>,
}

impl Escalador {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("ampliar"), source: wgpu::ShaderSource::Wgsl(WGSL.into()) });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ampliar"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("ampliar"), bind_group_layouts: &[&bgl], push_constant_ranges: &[] });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ampliar"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_ampliar"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_ampliar"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ampliar"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { pipeline, bgl, sampler, format, alvo: None }
    }

    /// Cria, recria ou descarta o alvo para a janela `w` x `h` e a escala `e`. Só mexe na GPU se o tamanho mudou.
    pub fn ajustar(&mut self, device: &wgpu::Device, w: u32, h: u32, e: f32) {
        if !ativa(e) {
            self.alvo = None;
            return;
        }
        let size = tamanho_alvo(w, h, e);
        if self.alvo.as_ref().is_some_and(|a| a.size == size) {
            return;
        }
        let cor = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("mundo reduzido"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ampliar"),
            layout: &self.bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&cor) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) }],
        });
        self.alvo = Some(Alvo { cor, depth: create_depth(device, size.0, size.1), bg, size });
    }

    pub fn alvo(&self) -> Option<&Alvo> {
        self.alvo.as_ref()
    }

    /// Amplia o mundo reduzido para `destino` (a janela inteira).
    pub fn ampliar(&self, enc: &mut wgpu::CommandEncoder, alvo: &Alvo, destino: &wgpu::TextureView) {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ampliar"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: destino,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &alvo.bg, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cem_por_cento_nao_liga_o_alvo() {
        assert!(!ativa(1.0));
        assert!(!ativa(1.5));
        assert!(!ativa(f32::NAN));
        assert!(ativa(0.99));
        assert!(ativa(0.5));
    }

    #[test]
    fn escala_fica_entre_os_limites() {
        assert_eq!(limitar(0.1), ESCALA_MIN);
        assert_eq!(limitar(3.0), ESCALA_MAX);
        assert_eq!(limitar(0.75), 0.75);
        assert_eq!(limitar(f32::NAN), ESCALA_MAX);
    }

    #[test]
    fn tamanho_do_alvo_arredonda_e_nunca_zera() {
        assert_eq!(tamanho_alvo(1920, 1080, 1.0), (1920, 1080));
        assert_eq!(tamanho_alvo(1920, 1080, 0.5), (960, 540));
        assert_eq!(tamanho_alvo(1920, 1080, 0.67), (1286, 724));
        assert_eq!(tamanho_alvo(1366, 768, 0.75), (1025, 576));
        assert_eq!(tamanho_alvo(1, 1, 0.5), (1, 1));
        assert_eq!(tamanho_alvo(0, 0, 0.5), (1, 1));
        // Abaixo do mínimo vale o mínimo.
        assert_eq!(tamanho_alvo(1000, 1000, 0.1), (500, 500));
    }

    #[test]
    fn le_a_escala_do_texto() {
        assert_eq!(de_texto("0.67"), Some(0.67));
        assert_eq!(de_texto(" 0,75 "), Some(0.75));
        assert_eq!(de_texto("2"), Some(1.0));
        assert_eq!(de_texto("0.2"), Some(ESCALA_MIN));
        assert_eq!(de_texto("abc"), None);
        assert_eq!(de_texto("NaN"), None);
        assert_eq!(de_texto("inf"), None);
        assert_eq!(de_texto(""), None);
    }
}
