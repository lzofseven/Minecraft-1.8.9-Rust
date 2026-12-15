//! Lente gravitacional do mod Buraco negro: um passe de tela sobre o quadro do mundo (antes da mão e da GUI) que
//! entorta a imagem em volta de cada buraco, como uma lente fina (a imagem no raio `r` vem de `r - Re² / r`), gira
//! o fundo perto do horizonte (o arrasto do referencial), pinta a sombra preta e o anel de fótons. Só a caixa que
//! as lentes alcançam é copiada e redesenhada: sem buraco na tela, o passe não roda.

use glam::{Mat4, Vec4};

/// Quantas lentes um quadro desenha (as mais fortes, se houver mais).
pub const MAX_LENTES: usize = 4;
/// A distorção some entre estes múltiplos do raio de Einstein (o resto da tela fica intacto).
const JANELA_INI: f32 = 2.2;
const JANELA_FIM: f32 = 5.5;
/// Teto do raio de Einstein na tela, em fração da altura: colado no olho a lente não engole a tela toda.
const RE_MAX_TELA: f32 = 0.3;
/// Menor raio de Einstein (pixels) que ainda vale desenhar.
const RE_MIN_PX: f32 = 0.75;
/// Centro mais perto do que isto (blocos, ao longo da visão) não projeta: está atrás ou dentro do olho.
const PERTO_MIN: f32 = 0.1;

const SHADER: &str = r#"
struct Lente { a: vec4<f32>, b: vec4<f32>, cor: vec4<f32> };
struct U { tela: vec4<f32>, caixa: vec4<f32>, n: vec4<f32>, lentes: array<Lente, 4> };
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

fn ler(p: vec2<f32>) -> vec3<f32> {
    let q = clamp(p, u.caixa.xy + 0.5, u.caixa.zw - 0.5);
    return textureSampleLevel(src, samp, q * u.tela.zw, 0.0).rgb;
}

// Lente `a` = (centro x, centro y, raio de Einstein, sombra / Re), `b` = (giro em radianos no raio de Einstein,
// brilho do anel, força 0..1, -), `cor` = cor do anel de fótons. Tudo em pixels da tela.
@fragment
fn fs_lente(i: FsIn) -> @location(0) vec4<f32> {
    let p = i.clip.xy;
    var desl = vec2<f32>(0.0);
    var sombra = 0.0;
    var anel = vec3<f32>(0.0);
    let n = i32(u.n.x);
    for (var k = 0; k < 4; k++) {
        if (k >= n) { break; }
        let l = u.lentes[k];
        let re = l.a.z;
        let forca = l.b.z;
        let d = p - l.a.xy;
        let r = max(length(d), 0.001);
        let dir = d / r;
        let janela = 1.0 - smoothstep(JANELA_INI * re, JANELA_FIM * re, r);
        // Lente fina: o raio `r` mostra o que está em `r - Re²/r` (dentro do anel de Einstein, o outro lado).
        let defl = min(re * re / r, 3.0 * re) * janela * forca;
        // Arrasto do referencial: o fundo gira mais perto do horizonte.
        let q = min(re / r, 2.0);
        let ang = l.b.x * q * q * janela * forca;
        let cs = vec2<f32>(cos(ang), sin(ang));
        let gir = vec2<f32>(dir.x * cs.x - dir.y * cs.y, dir.x * cs.y + dir.y * cs.x);
        desl += gir * (r - defl) - d;
        let rs = l.a.w * re;
        sombra = max(sombra, (1.0 - smoothstep(rs - 1.5, rs + 1.0, r)) * forca);
        let x = (r - rs * 1.1) / max(re * 0.07, 1.0);
        anel += l.cor.rgb * (exp(-x * x) * l.b.y * forca);
    }
    // Aberração leve: o vermelho e o azul desviam um pouco diferente (a borda da lente fica irisada).
    // Pouca e com teto: proporcional ao desvio, passava de 10 px na borda e pintava um arco-íris de plástico.
    let ab0 = desl * 0.012;
    let ab = ab0 * min(1.0, 2.5 / max(length(ab0), 0.001));
    let c = vec3<f32>(ler(p + desl - ab).r, ler(p + desl).g, ler(p + desl + ab).b);
    return vec4<f32>(mix(c, vec3<f32>(0.0), clamp(sombra, 0.0, 1.0)) + anel, 1.0);
}
"#;

/// Um buraco no mundo, como o cliente o manda no quadro.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lente {
    /// Centro (blocos, coordenadas do mundo).
    pub pos: [f32; 3],
    /// Raio de Einstein em blocos (até onde o fundo se entorta inteiro).
    pub raio: f32,
    /// Raio da sombra preta em fração do raio de Einstein.
    pub sombra: f32,
    /// Giro do fundo no raio de Einstein (radianos).
    pub giro: f32,
    /// Brilho do anel de fótons (0..1).
    pub anel: f32,
    /// Cor do anel.
    pub cor: [f32; 3],
    /// Quanto da lente vale (0 = nada, 1 = inteira): o cliente apaga perto do olho e atrás de blocos.
    pub forca: f32,
}

/// A lente já na tela (pixels, origem no canto de cima à esquerda).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LenteTela {
    pub centro: [f32; 2],
    pub re: f32,
    pub lente: Lente,
}

impl LenteTela {
    /// Até onde a distorção alcança (pixels).
    pub fn alcance(&self) -> f32 {
        self.re * JANELA_FIM + 2.0
    }
}

/// Projeta a lente com a matriz `vp` do mundo numa tela `w` x `h`; `foco` = 1 / tan(fov / 2). `None` atrás do olho,
/// pequena demais ou fora da tela.
pub fn projetar(vp: &Mat4, foco: f32, w: f32, h: f32, l: &Lente) -> Option<LenteTela> {
    if !(l.forca > 0.0 && l.raio > 0.0 && w > 0.0 && h > 0.0) {
        return None;
    }
    let c = *vp * Vec4::new(l.pos[0], l.pos[1], l.pos[2], 1.0);
    if !(c.w > PERTO_MIN) {
        return None;
    }
    let centro = [(c.x / c.w * 0.5 + 0.5) * w, (0.5 - c.y / c.w * 0.5) * h];
    let re = (l.raio * foco / c.w * h * 0.5).min(h * RE_MAX_TELA);
    if !(re >= RE_MIN_PX) || !centro[0].is_finite() || !centro[1].is_finite() {
        return None;
    }
    let t = LenteTela { centro, re, lente: *l };
    let a = t.alcance();
    let fora = centro[0] + a < 0.0 || centro[0] - a > w || centro[1] + a < 0.0 || centro[1] - a > h;
    (!fora).then_some(t)
}

/// A caixa (x0, y0, x1, y1 em pixels inteiros, dentro da tela) que as lentes alcançam; `None` se vazia.
pub fn caixa(lentes: &[LenteTela], w: u32, h: u32) -> Option<(u32, u32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for t in lentes {
        let a = t.alcance();
        x0 = x0.min(t.centro[0] - a);
        y0 = y0.min(t.centro[1] - a);
        x1 = x1.max(t.centro[0] + a);
        y1 = y1.max(t.centro[1] + a);
    }
    let x0 = x0.floor().clamp(0.0, w as f32) as u32;
    let y0 = y0.floor().clamp(0.0, h as f32) as u32;
    let x1 = x1.ceil().clamp(0.0, w as f32) as u32;
    let y1 = y1.ceil().clamp(0.0, h as f32) as u32;
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct LenteU {
    a: [f32; 4],
    b: [f32; 4],
    cor: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    tela: [f32; 4],
    caixa: [f32; 4],
    n: [f32; 4],
    lentes: [LenteU; MAX_LENTES],
}

struct Alvo {
    size: (u32, u32),
    copia: wgpu::Texture,
    bg: wgpu::BindGroup,
}

pub struct LenteFx {
    format: wgpu::TextureFormat,
    copy_format: wgpu::TextureFormat,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipe: wgpu::RenderPipeline,
    u: wgpu::Buffer,
    alvo: Option<Alvo>,
}

impl LenteFx {
    /// `copy_format`: o da textura do quadro; `format`: o da visão em que o passe desenha (a da GUI).
    pub fn new(device: &wgpu::Device, copy_format: wgpu::TextureFormat, format: wgpu::TextureFormat) -> Self {
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lente"),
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
        // Linear: a imagem entortada não pode serrilhar.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("lente"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let src = SHADER.replace("JANELA_INI", &format!("{JANELA_INI:?}")).replace("JANELA_FIM", &format!("{JANELA_FIM:?}"));
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("lente"), source: wgpu::ShaderSource::Wgsl(src.into()) });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("lente"), bind_group_layouts: &[&bgl], push_constant_ranges: &[] });
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lente"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &shader, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_lente"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let u = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lente"),
            size: std::mem::size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { format, copy_format, bgl, sampler, pipe, u, alvo: None }
    }

    fn ensure(&mut self, device: &wgpu::Device, w: u32, h: u32) {
        if self.alvo.as_ref().is_some_and(|a| a.size == (w, h)) {
            return;
        }
        let copia = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lente"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.copy_format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[self.format],
        });
        // Lida pela visão da GUI, como o blur: o passe devolve os mesmos valores gravados.
        let view = copia.create_view(&wgpu::TextureViewDescriptor { format: Some(self.format), ..Default::default() });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lente"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.u.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        self.alvo = Some(Alvo { size: (w, h), copia, bg });
    }

    /// Entorta `frame` (o quadro até aqui, `COPY_SRC`) em volta das `lentes` já projetadas, desenhando em `out` (a
    /// visão do quadro no formato da GUI). Sem lente, não faz nada.
    #[allow(clippy::too_many_arguments)]
    pub fn apply(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, frame: &wgpu::Texture, out: &wgpu::TextureView, w: u32, h: u32, lentes: &[LenteTela]) {
        let lentes = &lentes[..lentes.len().min(MAX_LENTES)];
        let Some((x0, y0, x1, y1)) = caixa(lentes, w, h) else { return };
        self.ensure(device, w, h);
        let mut un = Uniform {
            tela: [w as f32, h as f32, 1.0 / w as f32, 1.0 / h as f32],
            caixa: [x0 as f32, y0 as f32, x1 as f32, y1 as f32],
            n: [lentes.len() as f32, 0.0, 0.0, 0.0],
            ..Default::default()
        };
        for (d, t) in un.lentes.iter_mut().zip(lentes) {
            let l = &t.lente;
            *d = LenteU {
                a: [t.centro[0], t.centro[1], t.re, l.sombra],
                b: [l.giro, l.anel, l.forca.clamp(0.0, 1.0), 0.0],
                cor: [l.cor[0], l.cor[1], l.cor[2], 0.0],
            };
        }
        queue.write_buffer(&self.u, 0, bytemuck::bytes_of(&un));
        let a = self.alvo.as_ref().unwrap();
        let origem = wgpu::Origin3d { x: x0, y: y0, z: 0 };
        enc.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo { texture: frame, mip_level: 0, origin: origem, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyTextureInfo { texture: &a.copia, mip_level: 0, origin: origem, aspect: wgpu::TextureAspect::All },
            wgpu::Extent3d { width: x1 - x0, height: y1 - y0, depth_or_array_layers: 1 },
        );
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("lente"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: out,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
        pass.set_pipeline(&self.pipe);
        pass.set_bind_group(0, &a.bg, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    fn cam() -> (Mat4, f32) {
        let fov = 70f32.to_radians();
        let proj = Mat4::perspective_rh(fov, 16.0 / 9.0, 0.05, 300.0);
        let view = Mat4::look_to_rh(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y);
        (proj * view, 1.0 / (fov * 0.5).tan())
    }

    fn lente(pos: [f32; 3]) -> Lente {
        Lente { pos, raio: 1.0, sombra: 0.55, giro: 0.5, anel: 1.0, cor: [1.0; 3], forca: 1.0 }
    }

    #[test]
    fn centro_na_frente_cai_no_meio_da_tela() {
        let (vp, foco) = cam();
        let t = projetar(&vp, foco, 1600.0, 900.0, &lente([0.0, 0.0, -10.0])).unwrap();
        assert!((t.centro[0] - 800.0).abs() < 0.5 && (t.centro[1] - 450.0).abs() < 0.5, "{t:?}");
        // 1 bloco a 10 de distância: foco / 10 * metade da altura.
        assert!((t.re - foco / 10.0 * 450.0).abs() < 0.5, "{}", t.re);
    }

    #[test]
    fn cima_no_mundo_e_cima_na_tela() {
        let (vp, foco) = cam();
        let t = projetar(&vp, foco, 1600.0, 900.0, &lente([0.0, 2.0, -10.0])).unwrap();
        assert!(t.centro[1] < 450.0);
    }

    #[test]
    fn atras_do_olho_longe_demais_ou_apagada_nao_projeta() {
        let (vp, foco) = cam();
        assert!(projetar(&vp, foco, 1600.0, 900.0, &lente([0.0, 0.0, 10.0])).is_none());
        assert!(projetar(&vp, foco, 1600.0, 900.0, &lente([0.0, 0.0, -5000.0])).is_none());
        assert!(projetar(&vp, foco, 1600.0, 900.0, &Lente { forca: 0.0, ..lente([0.0, 0.0, -10.0]) }).is_none());
        assert!(projetar(&vp, foco, 1600.0, 900.0, &Lente { raio: f32::NAN, ..lente([0.0, 0.0, -10.0]) }).is_none());
        assert!(projetar(&vp, foco, 0.0, 900.0, &lente([0.0, 0.0, -10.0])).is_none());
    }

    #[test]
    fn colada_no_olho_tem_teto_de_tamanho() {
        let (vp, foco) = cam();
        let t = projetar(&vp, foco, 1600.0, 900.0, &lente([0.0, 0.0, -0.2])).unwrap();
        assert!(t.re <= 900.0 * RE_MAX_TELA + 1e-3);
    }

    #[test]
    fn fora_da_tela_mas_alcancando_a_borda_ainda_vale() {
        let (vp, foco) = cam();
        // Centro logo à esquerda da tela: o alcance ainda entra.
        let t = projetar(&vp, foco, 1600.0, 900.0, &lente([-15.0, 0.0, -10.0]));
        assert!(t.is_some_and(|t| t.centro[0] < 0.0));
        // Bem longe para o lado: nada.
        assert!(projetar(&vp, foco, 1600.0, 900.0, &lente([-60.0, 0.0, -10.0])).is_none());
    }

    #[test]
    fn caixa_junta_as_lentes_e_fica_na_tela() {
        let l = Lente::default();
        let a = LenteTela { centro: [100.0, 100.0], re: 10.0, lente: l };
        let b = LenteTela { centro: [1590.0, 400.0], re: 10.0, lente: l };
        let (x0, y0, x1, y1) = caixa(&[a, b], 1600, 900).unwrap();
        assert_eq!((x0, y0), (100 - 57, 100 - 57));
        assert_eq!(x1, 1600);
        assert_eq!(y1, 457);
        assert!(caixa(&[], 1600, 900).is_none());
        // Toda fora: vazia.
        let c = LenteTela { centro: [-500.0, -500.0], re: 10.0, lente: l };
        assert!(caixa(&[c], 1600, 900).is_none());
    }

    #[test]
    fn uniform_tem_o_tamanho_do_wgsl() {
        // 3 vec4 + 4 lentes de 3 vec4.
        assert_eq!(std::mem::size_of::<Uniform>(), 16 * 3 + MAX_LENTES * 48);
    }
}
