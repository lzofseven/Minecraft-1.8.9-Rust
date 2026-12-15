//! Partículas por instância: o cliente manda uma instância por `EntityFX` (centro interpolado, tamanho,
//! UV, cor, luz) e o vertex shader monta o quadrado com os vetores da câmera do `ActiveRenderInfo`
//! (`rotationX/XZ/Z/YZ/XY`), com as mesmas contas e a mesma ordem de vértices do `renderParticle`.
//!
//! Partículas de brilho (`GLOW`, as da Aura do LzTweaks): sem a luz do mundo e misturadas com alfa
//! pré-multiplicado. A cor soma luz ao fundo; `light[3]` diz quanto a partícula ainda cobre o que está atrás
//! (0 = só soma, como luz; 255 = cobre como uma partícula comum), e `light[2]` quanto o miolo da textura (canal
//! vermelho) puxa a cor para o branco.

use std::ops::Range;

use crate::renderer::Tex;

/// Uma partícula do quadro.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ParticleInstance {
    /// `interpPos` já somado: centro do quadrado no mundo.
    pub pos: [f32; 3],
    /// Meio lado (`0.1 * particleScale`).
    pub size: f32,
    /// u0, u1, v0, v1.
    pub uv: [f32; 4],
    pub color: [u8; 4],
    /// Céu, bloco (0..255 = 0..15), 255, 0: como `Vertex::light`.
    pub light: [u8; 4],
    /// Bit 0: UV espelhada (partículas de ícone: `EntityDiggingFX`, `EntityBreakingFX`).
    pub flags: u32,
}

pub const MIRRORED: u32 = 1;
/// Bit 1: partícula de brilho (sem luz do mundo; `light[2]` = calor do miolo, `light[3]` = cobertura do fundo).
pub const GLOW: u32 = 2;
/// Nas de brilho, os bits 8..15 giram o quadrado no plano da tela (256 passos por volta).
pub const GIRO_SHIFT: u32 = 8;
/// Bit 2, só nas de brilho: o quadrado fica deitado (plano XZ do mundo) em vez de virado para a câmera; o giro
/// dos bits 8..15 roda em volta do eixo Y (ondas de choque e anéis no chão).
pub const CHAO: u32 = 4;

/// Trecho de instâncias com a mesma textura, na ordem do `EffectRenderer.renderParticles`.
#[derive(Clone, Debug)]
pub struct ParticleDraw {
    pub tex: Tex,
    /// Camada com alfa (`translucent`): sem escrita de profundidade.
    pub translucent: bool,
    /// Partículas de brilho (`GLOW`): pipeline pré-multiplicado, sem escrita de profundidade.
    pub glow: bool,
    pub range: Range<u32>,
}

/// As partículas do quadro.
#[derive(Default)]
pub struct ParticleBatch {
    /// `rotationX`, `rotationZ`, `rotationYZ`, `rotationXY`, `rotationXZ`.
    pub rot: [f32; 5],
    pub instances: Vec<ParticleInstance>,
    pub draws: Vec<ParticleDraw>,
}

impl ParticleBatch {
    /// Os quadrados montados na CPU, como o `vs_particle` (shaderpack com gbuffers, que desenha malhas comuns).
    pub fn to_items(&self) -> Vec<crate::renderer::DrawItem> {
        let [rx0, rz0, ryz0, rxy0, rxz0] = self.rot;
        // As de brilho não têm programa equivalente nos packs (`gbuffers_textured` não soma luz): ficam de fora.
        self.draws
            .iter()
            .filter(|d| !d.glow)
            .map(|d| {
                let mut geo = mc_world::mesh::Geometry::default();
                for p in &self.instances[d.range.start as usize..d.range.end as usize] {
                    let s = p.size;
                    let (rx, rz, ryz, rxy, rxz) = (rx0 * s, rz0 * s, ryz0 * s, rxy0 * s, rxz0 * s);
                    let [u0, u1, v0, v1] = p.uv;
                    let uvs = if p.flags & MIRRORED != 0 { [[u0, v1], [u0, v0], [u1, v0], [u1, v1]] } else { [[u1, v1], [u1, v0], [u0, v0], [u0, v1]] };
                    let v = |o: [f32; 3], uv: [f32; 2]| mc_world::mesh::Vertex { pos: [p.pos[0] + o[0], p.pos[1] + o[1], p.pos[2] + o[2]], uv, color: p.color, light: p.light };
                    geo.quad_fixed([
                        v([-rx - ryz, -rxz, -rz - rxy], uvs[0]),
                        v([-rx + ryz, rxz, -rz + rxy], uvs[1]),
                        v([rx + ryz, rxz, rz + rxy], uvs[2]),
                        v([rx - ryz, -rxz, rz - rxy], uvs[3]),
                    ]);
                }
                crate::renderer::DrawItem { tex: d.tex, geo, translucent: d.translucent }
            })
            .collect()
    }
}

/// Vertex shader, acrescentado ao shader do mundo (usa `VsOut`, `light_at` e o `fs_particle` de lá).
pub const WGSL: &str = r#"
struct ParticleCam {
    // rotationX, rotationZ, rotationYZ, rotationXY
    a: vec4<f32>,
    // rotationXZ
    b: vec4<f32>,
};
@group(1) @binding(1) var<uniform> pcam: ParticleCam;

struct ParticleIn {
    @location(0) pos: vec3<f32>,
    @location(1) size: f32,
    @location(2) uv: vec4<f32>,
    @location(3) color: vec4<f32>,
    @location(4) light: vec4<f32>,
    @location(5) flags: u32,
};

@vertex
fn vs_particle(@builtin(vertex_index) vi: u32, p: ParticleIn) -> VsOut {
    // Os dois triângulos do `quad_fixed`: 0 1 2, 0 2 3.
    var corners = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    let k = corners[vi];
    let s = p.size;
    let rx = pcam.a.x * s;
    let rz = pcam.a.y * s;
    let ryz = pcam.a.z * s;
    let rxy = pcam.a.w * s;
    let rxz = pcam.b.x * s;
    // (-rx - ryz, -rxz, -rz - rxy), (-rx + ryz, rxz, -rz + rxy), (rx + ryz, rxz, rz + rxy), (rx - ryz, -rxz, rz - rxy)
    // Canto em (lado, cima) = (±1, ±1): lado * (rx, 0, rz) + cima * (ryz, rxz, rxy). As de brilho giram no plano
    // da tela pelo ângulo dos bits 8..15.
    var c = vec2<f32>(-1.0, -1.0);
    if (k == 1u) {
        c = vec2<f32>(-1.0, 1.0);
    } else if (k == 2u) {
        c = vec2<f32>(1.0, 1.0);
    } else if (k == 3u) {
        c = vec2<f32>(1.0, -1.0);
    }
    if ((p.flags & 2u) != 0u) {
        let ang = f32((p.flags >> 8u) & 255u) * 0.024543693;
        let cs = cos(ang);
        let sn = sin(ang);
        c = vec2<f32>(c.x * cs - c.y * sn, c.x * sn + c.y * cs);
    }
    var off = c.x * vec3<f32>(rx, 0.0, rz) + c.y * vec3<f32>(ryz, rxz, rxy);
    if ((p.flags & 6u) == 6u) {
        off = vec3<f32>(c.x * s, 0.0, c.y * s);
    }
    let pos = p.pos + off;
    let mirrored = (p.flags & 1u) != 0u;
    let left = k < 2u;
    let u = select(select(p.uv.x, p.uv.y, mirrored), select(p.uv.y, p.uv.x, mirrored), left);
    let v = select(p.uv.z, p.uv.w, k == 0u || k == 3u);

    var o: VsOut;
    o.clip = g.view_proj * vec4<f32>(pos, 1.0);
    o.uv = vec2<f32>(u, v);
    let glow = (p.flags & 2u) != 0u;
    let lit = select(light_at(p.light.x * 15.0, p.light.y * 15.0) * p.light.z, vec3<f32>(1.0), glow);
    o.color = vec4<f32>(p.color.rgb * lit, p.color.a);
    o.wpos = pos;
    // Nas de brilho: x = calor do miolo, y = cobertura do fundo (no `fs_particle_glow`).
    o.ov = select(vec4<f32>(0.0), vec4<f32>(p.light.z, p.light.w, 0.0, 0.0), glow);
    return o;
}

// Brilho em alfa pré-multiplicado: soma `cor x alfa` e cobre o fundo só na fração `ov.y`. O canal vermelho da
// textura é o miolo, que vai para o branco com o calor `ov.x`. A neblina apaga o brilho (misturar com a cor da
// neblina somaria uma névoa clara).
@fragment
fn fs_particle_glow(i: VsOut) -> @location(0) vec4<f32> {
    let t = textureSample(tex, samp, i.uv);
    let a = t.a * i.color.a;
    if (a < 0.003921569) {
        discard;
    }
    let rgb = mix(i.color.rgb, vec3<f32>(1.0), clamp(t.r * i.ov.x, 0.0, 1.0));
    let k = fog_mix(vec3<f32>(1.0), length(i.wpos - g.camera.xyz), g.fog, vec3<f32>(0.0)).x;
    return vec4<f32>(rgb * a * k, a * i.ov.y * k);
}
"#;

/// Câmera e os pipelines (com e sem escrita de profundidade, e o de brilho).
pub struct ParticlePass {
    with_depth: wgpu::RenderPipeline,
    no_depth: wgpu::RenderPipeline,
    glow: wgpu::RenderPipeline,
    cam: wgpu::Buffer,
    cam_bg: wgpu::BindGroup,
}

impl ParticlePass {
    /// `shader`: o shader do mundo com `WGSL` no fim; `world` = layout do grupo 0.
    pub fn new(device: &wgpu::Device, shader: &str, world: &wgpu::BindGroupLayout, target: wgpu::TextureFormat, depth: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("partículas"), source: wgpu::ShaderSource::Wgsl(shader.into()) });
        let cam_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("câmera das partículas"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let cam = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("câmera das partículas"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cam_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &cam_bgl,
            entries: &[wgpu::BindGroupEntry { binding: 1, resource: cam.as_entire_binding() }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("partículas"), bind_group_layouts: &[world, &cam_bgl], push_constant_ranges: &[] });
        let attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32, 2 => Float32x4, 3 => Unorm8x4, 4 => Unorm8x4, 5 => Uint32];
        let pipeline = |write: bool, fs: &str, blend: wgpu::BlendState| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("partículas"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_particle"),
                    compilation_options: Default::default(),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<ParticleInstance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &attrs,
                    }],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: target, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: depth,
                    depth_write_enabled: write,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let alpha = wgpu::BlendState::ALPHA_BLENDING;
        Self {
            with_depth: pipeline(true, "fs_particle", alpha),
            no_depth: pipeline(false, "fs_particle", alpha),
            glow: pipeline(false, "fs_particle_glow", wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            cam,
            cam_bg,
        }
    }

    /// Sobe a câmera do quadro (antes do passe). As instâncias vão no buffer de geometria do quadro, num envio só.
    pub fn upload(&mut self, queue: &wgpu::Queue, b: &ParticleBatch) {
        if b.instances.is_empty() {
            return;
        }
        let r = b.rot;
        let cam: [f32; 8] = [r[0], r[1], r[2], r[3], r[4], 0.0, 0.0, 0.0];
        queue.write_buffer(&self.cam, 0, bytemuck::cast_slice(&cam));
    }

    /// Um trecho; `bg` é o grupo 0 da textura dele e `instances` a faixa das instâncias do quadro.
    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, d: &ParticleDraw, bg: &'a wgpu::BindGroup, instances: wgpu::BufferSlice<'a>) {
        if d.range.is_empty() {
            return;
        }
        pass.set_pipeline(if d.glow {
            &self.glow
        } else if d.translucent {
            &self.no_depth
        } else {
            &self.with_depth
        });
        pass.set_bind_group(0, bg, &[]);
        pass.set_bind_group(1, &self.cam_bg, &[]);
        pass.set_vertex_buffer(0, instances);
        pass.draw(0..6, d.range.clone());
    }
}
