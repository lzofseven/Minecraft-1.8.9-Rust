//! Etapa 2: os programas `gbuffers_*` desenhando o mundo nos colortex (MRT), com a cadeia de fallback do
//! OptiFine. O renderizador pede um `GbCmd` por desenho (pipeline + grupos prontos) antes de abrir os passes,
//! e depois só grava os comandos.

use std::rc::Rc;

use super::*;

/// O que está sendo desenhado (decide o programa, o vértice e o estado do GL fixo).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Sky,
    SkyTextured,
    Solid,
    CutoutMip,
    Cutout,
    Entities,
    Particles,
    Weather,
    Water,
    EntitiesTranslucent,
    Clouds,
    /// Terreno no mapa de sombra (programa `shadow`).
    Shadow,
}

impl Kind {
    /// `Shaders.java`: programa e seus substitutos quando o pack não tem o arquivo.
    pub fn chain(self) -> &'static [&'static str] {
        match self {
            Kind::Sky => &["gbuffers_skybasic", "gbuffers_basic"],
            Kind::SkyTextured => &["gbuffers_skytextured", "gbuffers_textured", "gbuffers_basic"],
            Kind::Solid | Kind::CutoutMip | Kind::Cutout => &["gbuffers_terrain", "gbuffers_textured_lit", "gbuffers_textured", "gbuffers_basic"],
            Kind::Water => &["gbuffers_water", "gbuffers_terrain", "gbuffers_textured_lit", "gbuffers_textured", "gbuffers_basic"],
            Kind::Entities | Kind::EntitiesTranslucent => &["gbuffers_entities", "gbuffers_textured_lit", "gbuffers_textured", "gbuffers_basic"],
            Kind::Particles => &["gbuffers_textured_lit", "gbuffers_textured", "gbuffers_basic"],
            Kind::Weather => &["gbuffers_weather", "gbuffers_textured_lit", "gbuffers_textured", "gbuffers_basic"],
            Kind::Clouds => &["gbuffers_clouds", "gbuffers_textured", "gbuffers_basic"],
            Kind::Shadow => &["shadow"],
        }
    }

    fn vin(self) -> VertexIn {
        match self {
            Kind::Solid | Kind::CutoutMip | Kind::Cutout | Kind::Water | Kind::Shadow => VertexIn::Terrain,
            Kind::Entities | Kind::EntitiesTranslucent | Kind::Particles => VertexIn::Entity,
            Kind::Sky | Kind::SkyTextured | Kind::Weather | Kind::Clouds => VertexIn::Sky,
        }
    }

    /// `alphaFunc(GREATER, ref)` que o jogo deixa ligado (-1 = sem teste).
    pub fn alpha_ref(self) -> f32 {
        match self {
            Kind::Solid | Kind::Sky => -1.0,
            Kind::CutoutMip | Kind::Cutout => 0.5,
            Kind::Shadow => 0.1,
            Kind::Particles => 0.003_921_569,
            _ => 0.1,
        }
    }
}

/// Programa + estado fixo: um pipeline por chave.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PipeKey {
    pub kind: Kind,
    /// 0 sem mistura, 1 alfa, 2 aditiva (`blendFunc(SRC_ALPHA, ONE)`), 3 aditiva pura (`ONE, ONE`).
    pub blend: u8,
    pub depth_test: bool,
    pub depth_write: bool,
}

impl PipeKey {
    pub fn new(kind: Kind) -> Self {
        let translucent = matches!(kind, Kind::Water | Kind::EntitiesTranslucent | Kind::Particles | Kind::Weather | Kind::Clouds);
        Self { kind, blend: translucent as u8, depth_test: true, depth_write: !matches!(kind, Kind::Particles | Kind::Weather) }
    }
}

/// Um desenho pronto para gravar: pipeline (pela chave) e os três grupos.
pub struct GbCmd {
    pub key: PipeKey,
    pub bg0: wgpu::BindGroup,
    pub offsets: Vec<u32>,
    /// Textura do desenho; os grupos de textura são montados na gravação (`gb_groups_for`), quando os lados
    /// de leitura dos colortex já são os do passe (o prepare e o deferred trocam os lados no meio do quadro).
    pub main: Option<(wgpu::TextureView, bool)>,
    pub main_id: u64,
}

fn blend_state(b: u8) -> Option<wgpu::BlendState> {
    use wgpu::{BlendComponent, BlendFactor as F, BlendOperation as O};
    let c = |src, dst| BlendComponent { src_factor: src, dst_factor: dst, operation: O::Add };
    match b {
        1 => Some(wgpu::BlendState { color: c(F::SrcAlpha, F::OneMinusSrcAlpha), alpha: c(F::One, F::OneMinusSrcAlpha) }),
        2 => Some(wgpu::BlendState { color: c(F::SrcAlpha, F::One), alpha: c(F::One, F::One) }),
        3 => Some(wgpu::BlendState { color: c(F::One, F::One), alpha: c(F::One, F::One) }),
        _ => None,
    }
}

impl PostGpu {
    /// Guarda o pack para compilar os gbuffers sob demanda.
    pub fn set_source(&mut self, pack: LoadedPack) {
        self.src = Some(pack);
    }

    /// O pack tem algum gbuffers: o mundo passa pelos programas dele.
    pub fn has_gbuffers(&self) -> bool {
        self.src.as_ref().is_some_and(|p| p.gbuffers.keys().any(|k| k.starts_with("gbuffers_")))
    }

    /// Começo do quadro: mapa de luz, uniforms e slots zerados.
    pub fn gb_begin(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, lightmap: &[[u8; 3]; 256], u: FrameUniforms) {
        // depthtex1 existe desde o começo: os opacos leem a do quadro anterior (o anexo não pode ser lido).
        let (w, h) = self.size;
        if self.depth1.as_ref().map_or(true, |d| d.0.size().width != w || d.0.size().height != h) {
            let t = tex2d(device, "depthtex1", w, h, wgpu::TextureFormat::Depth32Float, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
            let v = t.create_view(&Default::default());
            self.depth1 = Some((t, v));
        }
        let mut rgba = [0u8; 16 * 16 * 4];
        // Textura 16x16 do OptiFine: x = luz de bloco, y = luz do céu.
        for sky in 0..16 {
            for blk in 0..16 {
                let c = lightmap[sky * 16 + blk];
                let o = (sky * 16 + blk) * 4;
                rgba[o..o + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.lightmap.0, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(64), rows_per_image: None },
            wgpu::Extent3d { width: 16, height: 16, depth_or_array_layers: 1 },
        );
        for p in self.gb.values_mut().flatten() {
            p.next_slot = 0;
            p.base_ready = false;
            p.staging.clear();
            p.last_fixed = None;
        }
        // Os gbuffers vão gravar: os níveis do mipmap ficam velhos.
        self.mip_dirty = [[true; 2]; 8];
        self.frame_u = Some(u);
    }

    fn compiled(&mut self, name: &str, vin: VertexIn) -> Option<Rc<LoadedProgram>> {
        let key = (name.to_string(), vin);
        if let Some(c) = self.gb_compiled.get(&key) {
            return c.clone();
        }
        let src = self.src.as_ref()?;
        let r = if src.gbuffers.contains_key(name) {
            match compile_program(src, name, vin) {
                Ok(p) => Some(Rc::new(p)),
                Err(e) => {
                    eprintln!("shaderpack: {name} ({vin:?}): {e}");
                    self.gb_errors.push(format!("{name}: {e}"));
                    None
                }
            }
        } else {
            None
        };
        self.gb_compiled.insert(key, r.clone());
        r
    }

    /// Garante o pipeline da chave. `false` = nenhum programa da cadeia serve (o desenho é pulado).
    pub fn gb_ensure(&mut self, device: &wgpu::Device, key: PipeKey) -> bool {
        if let Some(p) = self.gb.get(&key) {
            return p.is_some();
        }
        let mut built = None;
        for name in key.kind.chain() {
            let Some(prog) = self.compiled(name, key.kind.vin()) else { continue };
            // A sombra grava nos shadowcolor (RGBA8), não nos colortex.
            let shadow = key.kind == Kind::Shadow;
            let targets = prog.draw.iter().map(|&d| if shadow { wgpu::TextureFormat::Rgba8Unorm } else { self.config.buffers[d.min(7) as usize].format }).collect();
            let depth = Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: key.depth_write,
                depth_compare: if key.depth_test { wgpu::CompareFunction::LessEqual } else { wgpu::CompareFunction::Always },
                stencil: Default::default(),
                bias: Default::default(),
            });
            // A sombra desenha as duas faces (o OptiFine desliga o culling no passe da sombra).
            let cull = matches!(key.kind, Kind::Solid | Kind::CutoutMip | Kind::Cutout | Kind::Water).then_some(wgpu::Face::Back);
            let spec = PipeSpec { vin: key.kind.vin(), targets, blend: blend_state(key.blend), depth, cull, dynamic: true };
            device.push_error_scope(wgpu::ErrorFilter::Validation);
            let r = Self::build_program(device, &self.config, &prog, &spec);
            let err = pollster::block_on(device.pop_error_scope());
            match (r, err) {
                (Ok(g), None) => {
                    built = Some(g);
                    break;
                }
                (Err(e), _) => {
                    eprintln!("shaderpack: {name}: {e}");
                    self.gb_errors.push(format!("{name}: {e}"));
                }
                (_, Some(e)) => {
                    eprintln!("shaderpack: {name}: {e:?}");
                    self.gb_errors.push(format!("{name}: {e}"));
                }
            }
        }
        // Buffers que os gbuffers gravam passam a ter o tamanho da tela.
        if let Some(g) = built.as_ref().filter(|_| key.kind != Kind::Shadow) {
            let mut grew = false;
            for &d in &g.draw {
                let d = d.min(7) as usize;
                grew |= !self.used[d];
                self.used[d] = true;
            }
            if grew {
                let size = self.size;
                self.size = (0, 0);
                self.resize(device, size);
            }
        }
        let ok = built.is_some();
        self.gb.insert(key, built);
        ok
    }

    pub fn gb_pipeline(&self, key: PipeKey) -> Option<&wgpu::RenderPipeline> {
        self.gb.get(&key)?.as_ref().map(|p| &p.pipeline)
    }

    /// Buffers que o programa da chave grava (na ordem das saídas).
    pub fn gb_targets(&self, key: PipeKey) -> Vec<u32> {
        self.gb.get(&key).and_then(|p| p.as_ref()).map(|p| p.draw.clone()).unwrap_or_default()
    }

    /// Anexos de cor de um passe de gbuffers: o lado atual de cada buffer, sem limpar.
    pub fn gb_attachments(&self, targets: &[u32]) -> Vec<Option<wgpu::RenderPassColorAttachment<'_>>> {
        targets
            .iter()
            .map(|&d| {
                let d = d.min(7) as usize;
                Some(wgpu::RenderPassColorAttachment {
                    view: &self.bufs[d][self.read[d]],
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })
            })
            .collect()
    }

    /// Prepara um desenho: slot de uniforms com as matrizes do contexto e as texturas (`main_id` identifica a
    /// textura do desenho para reaproveitar o grupo no quadro). `projection` é a do GL, sem espelho.
    #[allow(clippy::too_many_arguments)]
    pub fn gb_cmd(
        &mut self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: PipeKey,
        model_view: glam::Mat4,
        projection: glam::Mat4,
        main: Option<(&wgpu::TextureView, bool)>,
        main_id: u64,
        _depth: &wgpu::TextureView,
    ) -> Option<GbCmd> {
        let u = self.frame_u?;
        // Mesmo espelho do gbufferProjection: o Y invertido no vértice volta à orientação do renderizador.
        let fixed = Fixed { model_view, projection: glam::Mat4::from_scale(glam::Vec3::new(1.0, -1.0, 1.0)) * projection, alpha_ref: key.kind.alpha_ref() };
        let custom = &self.custom_vals;
        let p = self.gb.get_mut(&key)?.as_mut()?;
        // O bloco inteiro uma vez por quadro; por desenho só as matrizes e o alfa de teste.
        if !p.base_ready {
            p.staging = p
                .ubos
                .iter()
                .map(|ubo| {
                    let mut bytes = ubo.bytes.clone();
                    uniforms::fill(&mut bytes, &ubo.members, &u, &fixed, custom);
                    bytes
                })
                .collect();
            p.base_ready = true;
        }
        let mut sig = [0f32; 33];
        sig[..16].copy_from_slice(&fixed.model_view.to_cols_array());
        sig[16..32].copy_from_slice(&fixed.projection.to_cols_array());
        sig[32] = fixed.alpha_ref;
        let slot = match p.last_fixed {
            Some((s, slot)) if s == sig => slot,
            _ => {
                if p.next_slot >= UBO_SLOTS {
                    return None;
                }
                let slot = p.next_slot;
                p.next_slot += 1;
                for (ubo, base) in p.ubos.iter().zip(&mut p.staging) {
                    uniforms::fill_fixed(base, &ubo.members, &u, &fixed);
                    queue.write_buffer(&ubo.buf, (slot * p.stride) as u64, base);
                }
                p.last_fixed = Some((sig, slot));
                slot
            }
        };
        let offsets = p.ubos.iter().map(|_| slot * p.stride).collect();
        let bg0 = p.bg0_fixed.clone()?;
        let main = main.map(|(v, atlas)| (v.clone(), atlas));
        Some(GbCmd { key, bg0, offsets, main, main_id })
    }

    /// O pack tem passe de sombra.
    pub fn has_shadow(&self) -> bool {
        self.src.as_ref().is_some_and(|p| p.gbuffers.contains_key("shadow"))
    }

    pub fn shadow_distance(&self) -> f32 {
        self.config.shadow_distance
    }

    /// Cria o mapa de sombra no tamanho do pack, se ainda não existe.
    pub fn shadow_ensure(&mut self, device: &wgpu::Device) {
        let r = self.config.shadow_resolution;
        if self.shadow_map.is_some() {
            return;
        }
        let depth = |label: &str, usage| {
            let t = tex2d(device, label, r, r, wgpu::TextureFormat::Depth32Float, usage);
            let v = t.create_view(&Default::default());
            (t, v)
        };
        let usage0 = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC;
        let color = |label: &str| tex2d(device, label, r, r, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING).create_view(&Default::default());
        self.shadow_map = Some(ShadowMap {
            tex0: depth("shadowtex0", usage0),
            tex1: depth("shadowtex1", wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST),
            color: [color("shadowcolor0"), color("shadowcolor1")],
        });
        self.gb_groups.borrow_mut().clear();
    }

    /// Anexos do passe de sombra: os shadowcolor que o programa grava e o shadowtex0. `clear` no primeiro passe.
    pub fn shadow_pass(&self, enc: &mut wgpu::CommandEncoder, clear: bool) -> Option<wgpu::RenderPass<'static>> {
        let s = self.shadow_map.as_ref()?;
        let targets = self.gb_targets(PipeKey::new(Kind::Shadow));
        let ops = if clear {
            // Cor da sombra limpa com branco (nada colorido), como o OptiFine.
            wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store }
        } else {
            wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }
        };
        let atts: Vec<Option<wgpu::RenderPassColorAttachment>> = targets
            .iter()
            .map(|&d| Some(wgpu::RenderPassColorAttachment { view: &s.color[(d as usize).min(1)], resolve_target: None, ops }))
            .collect();
        Some(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("pack sombra"),
            color_attachments: &atts,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &s.tex0.1,
                depth_ops: Some(wgpu::Operations { load: if clear { wgpu::LoadOp::Clear(1.0) } else { wgpu::LoadOp::Load }, store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            ..Default::default()
        }).forget_lifetime())
    }

    /// shadowtex1: o mapa só com os opacos (antes da água).
    pub fn shadow_copy_opaque(&self, enc: &mut wgpu::CommandEncoder) {
        if let Some(s) = &self.shadow_map {
            enc.copy_texture_to_texture(s.tex0.0.as_image_copy(), s.tex1.0.as_image_copy(), s.tex0.0.size());
        }
    }

    /// Matrizes do passe de sombra para um vértice em coordenadas do mundo.
    pub fn shadow_matrices(&self, eye: glam::Vec3) -> Option<(glam::Mat4, glam::Mat4)> {
        let u = self.frame_u?;
        // O pack recebe a projeção espelhada; o `gb_cmd` espelha de novo, então vai a do GL.
        let gl = glam::Mat4::from_scale(glam::Vec3::new(1.0, -1.0, 1.0)) * u.shadow_projection;
        Some((u.shadow_model_view * glam::Mat4::from_translation(-eye), gl))
    }

    /// Grupos de textura (fragmento, vértice) do desenho com os lados de leitura de agora.
    pub fn gb_groups_for(&self, device: &wgpu::Device, key: PipeKey, main: Option<(&wgpu::TextureView, bool)>, main_id: u64, depth: &wgpu::TextureView) -> Option<(wgpu::BindGroup, wgpu::BindGroup)> {
        let read_bits = self.read.iter().enumerate().fold(0u8, |b, (i, &r)| b | ((r as u8) << i));
        let gk = (key, main_id, read_bits);
        if let Some(g) = self.gb_groups.borrow().get(&gk) {
            return Some(g.clone());
        }
        let p = self.gb.get(&key)?.as_ref()?;
        // Na sombra o `draw` aponta para os shadowcolor, não para os colortex.
        let shadow = key.kind == Kind::Shadow;
        let ctx = BindCtx { depth, main, writing: if shadow { &[] } else { &p.draw }, shadow };
        let g = (self.texture_group(device, &p.bgl_f, &p.slots_f, &ctx), self.texture_group(device, &p.bgl_v, &p.slots_v, &ctx));
        let mut cache = self.gb_groups.borrow_mut();
        if cache.len() > 4096 {
            cache.clear();
        }
        cache.insert(gk, g.clone());
        Some(g)
    }

    /// Texturas do jogo trocadas (recarga de recursos): os grupos guardados apontam para as antigas.
    pub fn gb_invalidate(&mut self) {
        self.gb_groups.borrow_mut().clear();
    }

    /// depthtex1: cópia da profundidade depois dos opacos (os translúcidos e o composite leem).
    pub fn gb_copy_depth(&mut self, device: &wgpu::Device, enc: &mut wgpu::CommandEncoder, depth: &wgpu::Texture) {
        let size = depth.size();
        if self.depth1.as_ref().map_or(true, |d| d.0.size() != size) {
            let t = tex2d(device, "depthtex1", size.width, size.height, wgpu::TextureFormat::Depth32Float, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
            let v = t.create_view(&Default::default());
            self.depth1 = Some((t, v));
        }
        let d1 = &self.depth1.as_ref().unwrap().0;
        enc.copy_texture_to_texture(depth.as_image_copy(), d1.as_image_copy(), size);
    }
}
