//! Uniforms padrão do OptiFine (`Shaders.java`: `setProgramUniform*`) e a escrita no bloco std140 que o
//! tradutor monta, achando cada membro pelo nome no módulo do naga.

use glam::{Mat3, Mat4, Vec3, Vec4};

use crate::sky::SkyWorld;

/// Estado do jogo que os uniforms precisam, preenchido pelo cliente a cada quadro.
#[derive(Clone, Copy, Debug, Default)]
pub struct ShaderInputs {
    pub world: SkyWorld,
    /// Fração do tick (`partialTicks`).
    pub pt: f32,
    /// `World.getSkyColor` (gama).
    pub sky_color: [f32; 3],
    /// 0 fora, 1 na água, 2 na lava.
    pub eye_in_water: i32,
    /// Luz de bloco e de céu no olho, 0..240 (`getBrightnessForRender`).
    pub eye_brightness: [i32; 2],
    pub night_vision: f32,
    pub blindness: f32,
    /// Id numérico do item na mão (-1 sem item) e a luz que ele emite.
    pub held_item_id: i32,
    pub held_block_light: i32,
    /// Distância de renderização em blocos (o `far` do OptiFine).
    pub far: f32,
    /// `gameSettings.gammaSetting`.
    pub screen_brightness: f32,
    pub sneaking: bool,
    pub sprinting: bool,
    /// Temperatura e umidade do bioma onde o jogador está (`BiomeGenBase`).
    pub temperature: f32,
    pub rainfall: f32,
}

/// Valores derivados a cada quadro (matrizes, tempo, posições do sol).
#[derive(Clone, Copy, Debug)]
pub struct FrameUniforms {
    pub view_width: f32,
    pub view_height: f32,
    pub near: f32,
    pub far: f32,
    pub model_view: Mat4,
    pub projection: Mat4,
    pub prev_model_view: Mat4,
    pub prev_projection: Mat4,
    pub camera: Vec3,
    pub prev_camera: Vec3,
    pub sun: Vec3,
    pub moon: Vec3,
    pub up: Vec3,
    pub sun_angle: f32,
    pub shadow_angle: f32,
    pub frame_time: f32,
    pub frame_time_counter: f32,
    pub frame_counter: i32,
    pub fog_color: [f32; 3],
    pub fog: [f32; 4],
    pub inputs: ShaderInputs,
    /// Câmera da sombra (`Shaders.setCameraShadow`): visão a partir do sol (sem a translação do olho) e o
    /// ortográfico, já espelhado como o gbufferProjection.
    pub shadow_model_view: Mat4,
    pub shadow_projection: Mat4,
}

impl FrameUniforms {
    /// Posições do sol/lua no espaço de visão (`Shaders.setCelestialPosition`): `-90°` em Y,
    /// `sunPathRotation` em Z e o ângulo celeste em X, a 100 blocos.
    pub fn celestial(model_view: Mat4, celestial_angle: f32, sun_path_rotation: f32) -> (Vec3, Vec3, Vec3) {
        let m = model_view
            * Mat4::from_rotation_y((-90f32).to_radians())
            * Mat4::from_rotation_z(sun_path_rotation.to_radians())
            * Mat4::from_rotation_x((celestial_angle * 360.0).to_radians());
        let sun = m * Vec4::new(0.0, 100.0, 0.0, 0.0);
        let moon = m * Vec4::new(0.0, -100.0, 0.0, 0.0);
        let up = model_view * Vec4::new(0.0, 100.0, 0.0, 0.0);
        (sun.truncate(), moon.truncate(), up.truncate())
    }

    /// `Shaders.setCameraShadow` do OptiFine 1.8.9: (modelview da sombra, ortográfico do GL).
    pub fn shadow_camera(celestial_angle: f32, sun_path_rotation: f32, distance: f32, interval: f32, eye: Vec3) -> (Mat4, Mat4) {
        let proj = Mat4::orthographic_rh_gl(-distance, distance, -distance, distance, 0.05, 256.0);
        let (sun_angle, _) = Self::sun_angles(celestial_angle);
        let angle = celestial_angle * -360.0;
        let rot = if sun_angle <= 0.5 { angle } else { angle + 180.0 };
        let mut mv = Mat4::from_translation(Vec3::new(0.0, 0.0, -100.0))
            * Mat4::from_rotation_x(90f32.to_radians())
            * Mat4::from_rotation_z(rot.to_radians())
            * Mat4::from_rotation_x(sun_path_rotation.to_radians());
        if interval > 0.0 {
            // A câmera anda em degraus de `interval` (o mapa não "nada" a cada passo do jogador).
            let h = interval / 2.0;
            let f = |c: f32| c % interval - h;
            mv = mv * Mat4::from_translation(Vec3::new(f(eye.x), f(eye.y), f(eye.z)));
        }
        (mv, proj)
    }

    pub fn sun_angles(celestial_angle: f32) -> (f32, f32) {
        let sun = if celestial_angle < 0.75 { celestial_angle + 0.25 } else { celestial_angle - 0.75 };
        let shadow = if sun < 0.5 { sun } else { sun - 0.5 };
        (sun, shadow)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum UVal {
    F(f32),
    I(i32),
    V2([f32; 2]),
    V3([f32; 3]),
    V4([f32; 4]),
    IV2([i32; 2]),
    M3(Mat3),
    M4(Mat4),
}

/// Contexto do programa: matrizes do GL fixo (no composite, a projeção ortográfica do quadro inteiro).
#[derive(Clone, Copy)]
pub struct Fixed {
    pub model_view: Mat4,
    pub projection: Mat4,
    /// `alphaFunc(GREATER, ref)` (-1 = sem teste).
    pub alpha_ref: f32,
}

impl Fixed {
    /// `Shaders.renderComposite`: `glOrtho(0, 1, 0, 1, 0, 1)` e modelview identidade.
    pub fn composite() -> Self {
        Self { model_view: Mat4::IDENTITY, projection: Mat4::orthographic_rh_gl(0.0, 1.0, 0.0, 1.0, 0.0, 1.0), alpha_ref: -1.0 }
    }
}

/// Valor de um uniform pelo nome (como o pack declarou). `None` = desconhecido (fica zero).
pub fn value(name: &str, u: &FrameUniforms, fx: &Fixed) -> Option<UVal> {
    use UVal::*;
    let i = &u.inputs;
    let w = &i.world;
    Some(match name {
        // Built-ins do GL fixo trocados pelo tradutor.
        "_mc_ModelViewMatrix" => M4(fx.model_view),
        "_mc_ProjectionMatrix" => M4(fx.projection),
        "_mc_ModelViewProjectionMatrix" => M4(fx.projection * fx.model_view),
        "_mc_ModelViewMatrixInverse" => M4(fx.model_view.inverse()),
        "_mc_ProjectionMatrixInverse" => M4(fx.projection.inverse()),
        "_mc_ModelViewMatrixTranspose" => M4(fx.model_view.transpose()),
        "_mc_NormalMatrix" => M3(Mat3::from_mat4(fx.model_view).inverse().transpose()),
        "_mc_AlphaRef" => F(fx.alpha_ref),
        // Tamanho e tempo.
        "viewWidth" => F(u.view_width),
        "viewHeight" => F(u.view_height),
        "aspectRatio" => F(u.view_width / u.view_height),
        "near" => F(u.near),
        "far" => F(u.far),
        "frameTime" => F(u.frame_time),
        "frameTimeCounter" => F(u.frame_time_counter),
        "frameCounter" => I(u.frame_counter),
        "worldTime" => I((w.time % 24000) as i32),
        "worldDay" => I((w.time / 24000) as i32),
        "moonPhase" => I(w.moon_phase()),
        "sunAngle" => F(u.sun_angle),
        "shadowAngle" => F(u.shadow_angle),
        "celestialAngle" => F(w.celestial_angle(i.pt)),
        // Câmera.
        "shadowModelView" => M4(u.shadow_model_view),
        "shadowModelViewInverse" => M4(u.shadow_model_view.inverse()),
        "shadowProjection" => M4(u.shadow_projection),
        "shadowProjectionInverse" => M4(u.shadow_projection.inverse()),
        "gbufferModelView" => M4(u.model_view),
        "gbufferModelViewInverse" => M4(u.model_view.inverse()),
        "gbufferProjection" => M4(u.projection),
        "gbufferProjectionInverse" => M4(u.projection.inverse()),
        "gbufferPreviousModelView" => M4(u.prev_model_view),
        "gbufferPreviousProjection" => M4(u.prev_projection),
        "cameraPosition" => V3(u.camera.to_array()),
        "previousCameraPosition" => V3(u.prev_camera.to_array()),
        "eyeAltitude" => F(u.camera.y),
        "sunPosition" => V3(u.sun.to_array()),
        "moonPosition" => V3(u.moon.to_array()),
        "shadowLightPosition" => V3(if u.sun_angle <= 0.5 { u.sun } else { u.moon }.to_array()),
        "upPosition" => V3(u.up.to_array()),
        // Mundo e jogador.
        "rainStrength" => F(w.rain_strength()),
        "wetness" => F(w.rain_strength()),
        "thunderStrength" => F(w.thunder_strength()),
        "isEyeInWater" => I(i.eye_in_water),
        "eyeBrightness" => IV2(i.eye_brightness),
        "eyeBrightnessSmooth" => IV2(i.eye_brightness),
        "nightVision" => F(i.night_vision),
        "blindness" => F(i.blindness),
        "screenBrightness" => F(i.screen_brightness),
        "heldItemId" => I(i.held_item_id),
        "heldBlockLightValue" => I(i.held_block_light),
        "heldItemId2" => I(-1),
        "heldBlockLightValue2" => I(0),
        "fogColor" => V3(u.fog_color),
        "skyColor" => V3(i.sky_color),
        "fogMode" => I(if u.fog[3] < 0.5 { 9729 } else { 2048 }),
        "fogDensity" => F(u.fog[2]),
        "fogStart" => F(u.fog[0]),
        "fogEnd" => F(u.fog[1]),
        "temperature" => F(i.temperature),
        "rainfall" => F(i.rainfall),
        "isSneaking" => I(i.sneaking as i32),
        "isSprinting" => I(i.sprinting as i32),
        "centerDepthSmooth" => F(1.0),
        "entityColor" => V4([0.0; 4]),
        "entityId" | "blockEntityId" => I(-1),
        "terrainTextureSize" => IV2([0, 0]),
        "terrainIconSize" => I(16),
        "atlasSize" => IV2([0, 0]),
        "renderStage" => I(0),
        _ => return None,
    })
}

/// Um membro do bloco de uniforms: nome, deslocamento e tipo (do módulo do naga).
#[derive(Clone, Debug)]
pub struct Member {
    pub name: String,
    pub offset: u32,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Float,
    Int,
    Uint,
    Bool,
    Vec(u8, Scalar),
    Mat(u8, u8),
    /// gl_Fog (struct McFog).
    Fog,
    /// gl_TextureMatrix: `mat4[n]` com passo `stride`.
    MatArray(u32, u32),
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scalar {
    F,
    I,
    U,
}

/// Bloco de uniforms do módulo (o único global `uniform` não opaco): tamanho e membros.
pub fn reflect_block(module: &naga::Module) -> Option<(u32, Vec<Member>)> {
    let mut layouter = naga::proc::Layouter::default();
    layouter.update(module.to_ctx()).ok()?;
    for (_, var) in module.global_variables.iter() {
        if var.space != naga::AddressSpace::Uniform {
            continue;
        }
        let naga::TypeInner::Struct { members, span } = &module.types[var.ty].inner else { continue };
        let out = members
            .iter()
            .map(|m| {
                let kind = match &module.types[m.ty].inner {
                    naga::TypeInner::Scalar(s) => match s.kind {
                        naga::ScalarKind::Float => Kind::Float,
                        naga::ScalarKind::Sint => Kind::Int,
                        naga::ScalarKind::Uint => Kind::Uint,
                        naga::ScalarKind::Bool => Kind::Bool,
                        _ => Kind::Other,
                    },
                    naga::TypeInner::Vector { size, scalar } => Kind::Vec(
                        *size as u8,
                        match scalar.kind {
                            naga::ScalarKind::Sint => Scalar::I,
                            naga::ScalarKind::Uint => Scalar::U,
                            _ => Scalar::F,
                        },
                    ),
                    naga::TypeInner::Matrix { columns, rows, .. } => Kind::Mat(*columns as u8, *rows as u8),
                    naga::TypeInner::Struct { .. } if m.name.as_deref() == Some("_mc_Fog") => Kind::Fog,
                    naga::TypeInner::Array { base, size: naga::ArraySize::Constant(n), stride } if matches!(module.types[*base].inner, naga::TypeInner::Matrix { .. }) => {
                        Kind::MatArray(n.get(), *stride)
                    }
                    _ => Kind::Other,
                };
                Member { name: m.name.clone().unwrap_or_default(), offset: m.offset, kind }
            })
            .collect();
        return Some((*span, out));
    }
    None
}

fn put(buf: &mut [u8], off: usize, vals: &[u32]) {
    for (k, v) in vals.iter().enumerate() {
        let o = off + k * 4;
        if o + 4 <= buf.len() {
            buf[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
}

/// Converte o valor para o tipo que o pack declarou (um `uniform int` com valor float etc.).
fn write_member(buf: &mut [u8], m: &Member, v: UVal) {
    let off = m.offset as usize;
    let as_f = |v: UVal| -> Vec<f32> {
        match v {
            UVal::F(x) => vec![x],
            UVal::I(x) => vec![x as f32],
            UVal::V2(a) => a.to_vec(),
            UVal::V3(a) => a.to_vec(),
            UVal::V4(a) => a.to_vec(),
            UVal::IV2(a) => a.iter().map(|&x| x as f32).collect(),
            UVal::M3(m) => m.to_cols_array().to_vec(),
            UVal::M4(m) => m.to_cols_array().to_vec(),
        }
    };
    match m.kind {
        Kind::Float => put(buf, off, &[as_f(v)[0].to_bits()]),
        Kind::Int | Kind::Uint | Kind::Bool => put(buf, off, &[as_f(v)[0] as i32 as u32]),
        Kind::Vec(n, s) => {
            let f = as_f(v);
            let vals: Vec<u32> = (0..n as usize)
                .map(|k| {
                    let x = f.get(k).copied().unwrap_or(0.0);
                    match s {
                        Scalar::F => x.to_bits(),
                        _ => x as i32 as u32,
                    }
                })
                .collect();
            put(buf, off, &vals);
        }
        Kind::Mat(c, r) => {
            let m4 = match v {
                UVal::M4(m) => m,
                UVal::M3(m) => Mat4::from_mat3(m),
                _ => return,
            };
            let cols = m4.to_cols_array_2d();
            // std140: cada coluna ocupa 16 bytes.
            for ci in 0..c as usize {
                let vals: Vec<u32> = (0..r as usize).map(|ri| cols[ci][ri].to_bits()).collect();
                put(buf, off + ci * 16, &vals);
            }
        }
        Kind::Fog | Kind::Other | Kind::MatArray(..) => {}
    }
}

/// Só os membros que mudam por desenho (matrizes do GL fixo e o alfa de teste), sobre um bloco já cheio.
pub fn fill_fixed(buf: &mut [u8], members: &[Member], u: &FrameUniforms, fx: &Fixed) {
    for m in members.iter().filter(|m| m.name.starts_with("_mc_") && m.name != "_mc_Fog" && m.name != "_mc_TextureMatrix") {
        if let Some(v) = value(&m.name, u, fx) {
            write_member(buf, m, v);
        }
    }
}

/// Preenche o bloco inteiro. Membros `x_mcB` (bool do pack) leem `x`.
pub fn fill(buf: &mut [u8], members: &[Member], u: &FrameUniforms, fx: &Fixed, custom: &std::collections::HashMap<String, UVal>) {
    buf.fill(0);
    for m in members {
        if m.kind == Kind::Fog {
            // struct McFog { vec4 color; float density, start, end, scale; }
            let o = m.offset as usize;
            let c = u.fog_color;
            put(buf, o, &[c[0].to_bits(), c[1].to_bits(), c[2].to_bits(), 1f32.to_bits()]);
            let scale = 1.0 / (u.fog[1] - u.fog[0]).max(1e-4);
            put(buf, o + 16, &[u.fog[2].to_bits(), u.fog[0].to_bits(), u.fog[1].to_bits(), scale.to_bits()]);
            continue;
        }
        if let Kind::MatArray(n, stride) = m.kind {
            // gl_TextureMatrix: [0] identidade, [1] o do lightmap (`(luz + 8) / 256`), [2] identidade.
            if m.name == "_mc_TextureMatrix" {
                let lm = Mat4::from_scale(Vec3::splat(1.0 / 256.0)) * Mat4::from_translation(Vec3::splat(8.0));
                for k in 0..n {
                    let mat = if k == 1 { lm } else { Mat4::IDENTITY };
                    let sub = Member { name: String::new(), offset: m.offset + k * stride, kind: Kind::Mat(4, 4) };
                    write_member(buf, &sub, UVal::M4(mat));
                }
            }
            continue;
        }
        let name = m.name.strip_suffix("_mcB").unwrap_or(&m.name);
        // Os do `shaders.properties` têm prioridade (o OptiFine deixa o pack redefinir os padrão).
        if let Some(v) = custom.get(name).copied().or_else(|| value(name, u, fx)) {
            write_member(buf, m, v);
        }
    }
}
