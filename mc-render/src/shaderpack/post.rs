//! Etapa 1: carregar um pack e rodar os passes de tela cheia (`prepare`, `deferred*`, `composite*`, `final`)
//! sobre o quadro que o renderizador desenhou (cor + profundidade).
//!
//! Convenção: no wgpu a linha 0 da textura é a de cima; no GL, a de baixo. Em vez de inverter as imagens,
//! o pack recebe a projeção espelhada em Y (`gbufferProjection` = flipY·P): para ele a linha 0 vira "a de
//! baixo" e tudo fecha (uv, gl_FragCoord, reconstrução pela profundidade). O tradutor inverte o Y no vértice,
//! então o quadro do composite cobre a tela na mesma orientação e o `final` grava direto na tela. O mundo
//! desenha no próprio colortex0 e a profundidade do renderizador é o depthtex0, sem cópias.

use std::borrow::Cow;
use std::path::Path;

use super::config::{buffer_index, draw_buffers, PackConfig};
use super::glsl::{self, Stage, Translated, VertexIn, Varyings};
use super::pack::PackFs;
use super::pre;
use super::uniforms::{self, Fixed, FrameUniforms, Member};

mod gbuffers;
pub use gbuffers::{GbCmd, Kind, PipeKey};

/// Programas de tela cheia na ordem do `Shaders.java` (o `prepare` antes do terreno é tratado como o primeiro).
pub const POST_PROGRAMS: &[&str] = &[
    "prepare", "deferred", "deferred1", "deferred2", "deferred3", "deferred4", "deferred5", "deferred6", "deferred7",
    "composite", "composite1", "composite2", "composite3", "composite4", "composite5", "composite6", "composite7",
    "final",
];

pub struct LoadedProgram {
    pub name: String,
    pub vs: (Translated, naga::Module),
    pub fs: (Translated, naga::Module),
    pub draw: Vec<u32>,
}

pub struct LoadedPack {
    pub name: String,
    pub config: PackConfig,
    pub post: Vec<LoadedProgram>,
    /// gbuffers/shadow presentes: nome → (.vsh, .fsh). Compilados depois, no modo de vértice de cada uso.
    pub gbuffers: std::collections::HashMap<String, (String, String)>,
    pub fs: PackFs,
    pub opts: pre::Options,
    /// `uniform.`/`variable.` do shaders.properties.
    pub customs: Vec<super::props::Custom>,
    /// `block.properties` resolvido: id do bloco (0..255) → `mc_Entity.x`.
    pub block_map: Option<Vec<f32>>,
    /// Programas que não compilaram (o OptiFine também segue sem eles).
    pub errors: Vec<String>,
}

/// Arquivo do programa na pasta da dimensão, senão na raiz (`Shaders.loadShaderPackDimensions`).
fn program_file(fs: &PackFs, dim_dir: &str, prog: &str, ext: &str) -> Option<String> {
    let in_dim = format!("{dim_dir}/{prog}.{ext}");
    if !dim_dir.is_empty() && fs.read(&in_dim).is_some() {
        return Some(in_dim);
    }
    let root = format!("{prog}.{ext}");
    fs.read(&root).map(|_| root)
}

/// Lê o pack (pasta ou zip; opções em `<pack>.txt` ao lado) para a dimensão `dim` (0, -1, 1).
/// `block_names`: nomes de registro do 1.8.9 (`minecraft:stone`) e ids, para o `block.properties`.
pub fn load_pack(path: &Path, dim: i32, rg11b10: bool, block_names: &[(u16, &str)]) -> Result<LoadedPack, String> {
    let fs = PackFs::open(path)?;
    let opts = std::fs::read_to_string(format!("{}.txt", path.display())).map(|t| pre::parse_options_txt(&t)).unwrap_or_default();
    let dim_dir = format!("world{dim}");
    let mut config = PackConfig::default();
    let mut post = Vec::new();
    let mut errors = Vec::new();
    let mut gbuffers = std::collections::HashMap::new();
    let mut toggles = std::collections::HashMap::new();
    // As `const` de configuração valem de qualquer programa, então todos são lidos.
    for prog in super::PROGRAMS {
        let is_post = POST_PROGRAMS.contains(prog);
        let (Some(vsh), Some(fsh)) = (program_file(&fs, &dim_dir, prog, "vsh"), program_file(&fs, &dim_dir, prog, "fsh")) else { continue };
        for f in [&vsh, &fsh] {
            if let Ok(raw) = pre::load(&fs, f, &opts) {
                pre::bool_options(&raw, &mut toggles);
            }
        }
        if !is_post {
            gbuffers.insert(prog.to_string(), (vsh.clone(), fsh.clone()));
        }
        let mut vary = Varyings::default();
        let r = (|| -> Result<LoadedProgram, String> {
            let (vt, vm) = compile_or_translate(&fs, &vsh, Stage::Vertex, &opts, &mut vary, is_post)?;
            let (ft, fm) = compile_or_translate(&fs, &fsh, Stage::Fragment, &opts, &mut vary, is_post)?;
            config.apply(&vt.config, rg11b10);
            config.apply(&ft.config, rg11b10);
            let draw = draw_buffers(&ft.config, &ft.outputs);
            Ok(LoadedProgram { name: prog.to_string(), vs: (vt, vm.unwrap_or_default()), fs: (ft, fm.unwrap_or_default()), draw })
        })();
        match r {
            Ok(p) if is_post => post.push(p),
            Ok(_) => {}
            Err(e) => errors.push(format!("{prog}: {e}")),
        }
    }
    // shaders.properties: condicionais com os `#define` do pack (os do final, que costuma incluir a config).
    let mut customs = Vec::new();
    if let Some(props) = fs.read_text("shaders.properties") {
        let defs = ["final.fsh", "composite.fsh", "gbuffers_terrain.fsh"]
            .iter()
            .find_map(|f| {
                let rel = program_file(&fs, &dim_dir, f.trim_end_matches(".fsh"), "fsh")?;
                let raw = pre::load(&fs, &rel, &opts).ok()?;
                pre::conditionals(&pre::strip_comments(&raw), &pre::optifine_defines()).ok().map(|(_, d)| d)
            })
            .unwrap_or_default();
        let mut predef = pre::optifine_defines();
        predef.extend(defs.into_iter());
        // Só as diretivas do pré-processador; `# texto` é comentário de properties.
        let keep = ["#if", "#ifdef", "#ifndef", "#elif", "#else", "#endif", "#define", "#undef"];
        let filtered: String = super::props::join_continuations(&props)
            .lines()
            .filter(|l| {
                let t = l.trim_start();
                !t.starts_with('#') || keep.iter().any(|k| t.starts_with(k) && t[k.len()..].chars().next().map_or(true, |c| !c.is_alphanumeric()))
            })
            .collect::<Vec<_>>()
            .join("\n");
        match pre::conditionals(&filtered, &predef) {
            Ok((active, defs)) => {
                // program.<prog>.enabled=<expr>: nomes de opção valem "definida?" (o OptiFine trata como booleano).
                for line in active.lines() {
                    let Some(rest) = line.trim().strip_prefix("program.") else { continue };
                    let Some((lhs, expr)) = rest.split_once('=') else { continue };
                    let Some(prog) = lhs.trim().strip_suffix(".enabled") else { continue };
                    if prog.contains('/') && !prog.starts_with(&format!("{dim_dir}/")) {
                        continue;
                    }
                    let prog = prog.rsplit('/').next().unwrap_or(prog);
                    let mut e = String::new();
                    let mut word = String::new();
                    for ch in expr.chars().chain(std::iter::once(' ')) {
                        if ch.is_alphanumeric() || ch == '_' {
                            word.push(ch);
                            continue;
                        }
                        if !word.is_empty() {
                            if word.chars().next().is_some_and(|c| c.is_ascii_digit()) || word == "true" || word == "false" {
                                e.push_str(if word == "true" { "1" } else if word == "false" { "0" } else { &word });
                            } else if let Some(&on) = toggles.get(&word) {
                                // Opção booleana do pack (vale o estado dela, não o `#define` do final).
                                e.push_str(if on { "1" } else { "0" });
                            } else {
                                e.push_str(&format!("defined({word})"));
                            }
                            word.clear();
                        }
                        e.push(ch);
                    }
                    if pre::eval_with(&e, &defs).map_or(false, |v| v == 0.0) {
                        post.retain(|p| p.name != prog);
                        gbuffers.remove(prog);
                    }
                }
                let (c, errs) = super::props::parse_customs(&active);
                customs = c;
                errors.extend(errs.into_iter().map(|e| format!("shaders.properties: {e}")));
            }
            Err(e) => errors.push(format!("shaders.properties: {e}")),
        }
    }
    let block_map = super::blockprops::load(&fs, &dim_dir, block_names, &mut errors);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(LoadedPack { name, config, post, errors, gbuffers, fs, opts, customs, block_map })
}

fn compile_or_translate(fs: &PackFs, rel: &str, stage: Stage, opts: &pre::Options, vary: &mut Varyings, compile: bool) -> Result<(Translated, Option<naga::Module>), String> {
    if compile {
        let (t, m) = glsl::compile(fs, rel, stage, VertexIn::Quad, None, opts, vary).map_err(|e| format!("{rel}: {e}"))?;
        return Ok((t, Some(m)));
    }
    let raw = pre::load(fs, rel, opts)?;
    let (active, defs) = pre::conditionals(&pre::strip_comments(&raw), &pre::optifine_defines())?;
    Ok((glsl::translate(&active, &defs, stage, VertexIn::Quad, None, vary)?, None))
}

/// Compila um programa gbuffers para um modo de vértice.
pub fn compile_program(pack: &LoadedPack, name: &str, vin: VertexIn) -> Result<LoadedProgram, String> {
    let (vsh, fsh) = pack.gbuffers.get(name).ok_or_else(|| format!("{name} ausente"))?;
    let mut vary = Varyings::default();
    let map = pack.block_map.as_deref();
    let vs = glsl::compile(&pack.fs, vsh, Stage::Vertex, vin, map, &pack.opts, &mut vary).map_err(|e| format!("{vsh}: {e}"))?;
    let fs = glsl::compile(&pack.fs, fsh, Stage::Fragment, vin, map, &pack.opts, &mut vary).map_err(|e| format!("{fsh}: {e}"))?;
    let draw = draw_buffers(&fs.0.config, &fs.0.outputs);
    Ok(LoadedProgram { name: name.to_string(), vs, fs, draw })
}

/// Como montar o pipeline de um programa.
pub struct PipeSpec {
    pub vin: VertexIn,
    /// Formato de cada saída, na ordem do DRAWBUFFERS.
    pub targets: Vec<wgpu::TextureFormat>,
    pub blend: Option<wgpu::BlendState>,
    pub depth: Option<wgpu::DepthStencilState>,
    pub cull: Option<wgpu::Face>,
    /// Uniforms em slots com offset dinâmico (um por contexto de desenho no quadro).
    pub dynamic: bool,
}

/// Slots de uniforms por programa gbuffers e quadro.
pub const UBO_SLOTS: u32 = 128;

// ---- GPU ---------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Res {
    Buf(usize),
    Depth,
    /// Profundidade antes dos translúcidos (depthtex1/2), cópia feita depois dos opacos.
    Depth1,
    /// Mapa de sombra: com tudo (shadowtex0) e só com os opacos (shadowtex1); cores da sombra.
    Shadow0,
    Shadow1,
    ShadowColor(usize),
    /// Textura do desenho (`texture`/`tex`/`gtexture` nos gbuffers): atlas, entidade ou céu.
    Main,
    Lightmap,
    Normals,
    Specular,
    Noise,
    DummyColor,
    DummyDepth,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Prepare,
    Deferred,
    Composite,
    All,
}

pub(crate) struct ShadowMap {
    pub(crate) tex0: (wgpu::Texture, wgpu::TextureView),
    pub(crate) tex1: (wgpu::Texture, wgpu::TextureView),
    pub(crate) color: [wgpu::TextureView; 2],
}

struct Mips {
    full: wgpu::TextureView,
    levels: Vec<wgpu::TextureView>,
}

/// Redução 2x2 para os níveis do mipmap (filtro linear no centro dos 4 texels).
const MIP_WGSL: &str = r#"
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
struct V { @builtin(position) p: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
    let q = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: V;
    o.p = vec4<f32>(q * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(q.x, 1.0 - q.y);
    return o;
}
@fragment fn fs(v: V) -> @location(0) vec4<f32> {
    return textureSampleLevel(src, samp, v.uv, 0.0);
}
"#;

/// O que muda de um desenho para outro na hora de montar as texturas.
pub(crate) struct BindCtx<'a> {
    depth: &'a wgpu::TextureView,
    /// Textura do desenho e se é o atlas de blocos (mipmap).
    main: Option<(&'a wgpu::TextureView, bool)>,
    /// Buffers que o passe grava.
    writing: &'a [u32],
    /// Passe da sombra: o mapa e as cores da sombra estão sendo gravados (lê-se a textura vazia).
    shadow: bool,
}

struct Slot {
    tex: u32,
    samp: u32,
    res: Res,
    /// Textura amostrada como depth (`sampler2DShadow`) e sampler de comparação.
    #[allow(dead_code)]
    depth: bool,
    comparison: bool,
    filtering: bool,
}

struct Ubo {
    binding: u32,
    buf: wgpu::Buffer,
    bytes: Vec<u8>,
    members: Vec<Member>,
}

struct GpuProgram {
    name: String,
    pipeline: wgpu::RenderPipeline,
    ubos: Vec<Ubo>,
    bgl0: wgpu::BindGroupLayout,
    bgl_f: wgpu::BindGroupLayout,
    slots_f: Vec<Slot>,
    bgl_v: wgpu::BindGroupLayout,
    slots_v: Vec<Slot>,
    draw: Vec<u32>,
    is_final: bool,
    /// Uniforms em slots (gbuffers): passo entre slots e o próximo livre no quadro.
    stride: u32,
    next_slot: u32,
    /// Grupo 0 fixo (buffers com offset dinâmico) e o bloco do quadro de cada estágio, preenchido uma vez.
    bg0_fixed: Option<wgpu::BindGroup>,
    staging: Vec<Vec<u8>>,
    base_ready: bool,
    /// Último contexto gravado (matrizes e alfa) e o slot dele: desenhos iguais reaproveitam.
    last_fixed: Option<([f32; 33], u32)>,
}

pub struct PostGpu {
    pub name: String,
    /// Programas que o wgpu recusou ao criar o pipeline.
    pub skipped: Vec<String>,
    config: PackConfig,
    programs: Vec<GpuProgram>,
    size: (u32, u32),
    bufs: Vec<[wgpu::TextureView; 2]>,
    /// `colortexNMipmapEnabled`: vista com todos os níveis (para ler) e uma por nível (para gerar), por lado.
    mips: Vec<Option<[Mips; 2]>>,
    /// Lado gravado desde a última geração dos níveis.
    mip_dirty: [[bool; 2]; 8],
    mip_pipes: std::collections::HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    mip_bgl: wgpu::BindGroupLayout,
    mip_module: wgpu::ShaderModule,
    linear_mip: wgpu::Sampler,
    /// Lado com o conteúdo mais novo de cada colortex.
    read: [usize; 8],
    /// Colortex que algum programa lê ou grava (o colortex0 sempre): só esses têm tamanho de tela e são limpos.
    used: [bool; 8],
    /// Cena própria quando o colortex0 do pack não é RGBA8 (o mundo desenha no formato da tela e é copiado).
    scene: Option<wgpu::TextureView>,
    scene_format: wgpu::TextureFormat,
    noise: wgpu::TextureView,
    /// Mapa de sombra (só com programa `shadow`).
    pub(crate) shadow_map: Option<ShadowMap>,
    /// Profundidade copiada depois dos opacos (depthtex1/2 e a profundidade lida nos gbuffers).
    depth1: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// `lightmap` dos gbuffers: o mapa de luz 16x16 do quadro.
    lightmap: (wgpu::Texture, wgpu::TextureView),
    dummy_normal: wgpu::TextureView,
    dummy_black: wgpu::TextureView,
    atlas_sampler: wgpu::Sampler,
    entity_sampler: wgpu::Sampler,
    /// Fonte dos gbuffers (compilados sob demanda por modo de vértice) e os pipelines prontos.
    src: Option<LoadedPack>,
    gb: std::collections::HashMap<PipeKey, Option<GpuProgram>>,
    gb_compiled: std::collections::HashMap<(String, VertexIn), Option<std::rc::Rc<LoadedProgram>>>,
    /// Uniforms do quadro, guardados para os slots dos gbuffers.
    frame_u: Option<FrameUniforms>,
    /// Valores dos uniforms do shaders.properties neste quadro.
    custom_vals: std::collections::HashMap<String, uniforms::UVal>,
    /// Erros dos gbuffers (uma vez por programa).
    pub gb_errors: Vec<String>,
    /// Grupos de textura dos gbuffers por (chave, textura do desenho, lados de leitura), entre quadros.
    gb_groups: std::cell::RefCell<std::collections::HashMap<(PipeKey, u64, u8), (wgpu::BindGroup, wgpu::BindGroup)>>,
    dummy_color: wgpu::TextureView,
    dummy_depth: wgpu::TextureView,
    linear: wgpu::Sampler,
    nearest: wgpu::Sampler,
    repeat: wgpu::Sampler,
    shadow: wgpu::Sampler,
    quad: wgpu::Buffer,
    /// Cópia sem filtro: cena → colortex0 (formato diferente) e colortex0 → tela (pack sem `final`).
    copy_bgl: wgpu::BindGroupLayout,
    copy_in: Option<wgpu::RenderPipeline>,
    copy_out: wgpu::RenderPipeline,
    start: std::time::Instant,
    last: std::time::Instant,
    frames: i32,
    prev: Option<(glam::Mat4, glam::Mat4, glam::Vec3)>,
}

const COPY_WGSL: &str = r#"
@group(0) @binding(0) var src: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn fs_copy(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(src, vec2<i32>(p.xy), 0);
}
"#;

/// Quadro inteiro como o `drawComposite` do OptiFine: pos (0..1), cor, uv0, uv1 e normal.
const QUAD_STRIDE: u64 = 4 * (4 + 4 + 4 + 4 + 3);

fn quad_vertices() -> Vec<f32> {
    let mut v = Vec::new();
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        v.extend_from_slice(&[x, y, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, x, y, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
    }
    v
}

fn is_filterable(f: wgpu::TextureFormat) -> bool {
    !matches!(f, wgpu::TextureFormat::R32Float | wgpu::TextureFormat::Rg32Float | wgpu::TextureFormat::Rgba32Float)
}

fn tex2d(device: &wgpu::Device, label: &str, w: u32, h: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

/// Recurso que um nome de sampler do pack recebe. Nos gbuffers a profundidade é o anexo do passe, então
/// as três apontam para a cópia de antes dos translúcidos.
fn resource_for(name: &str, gbuffers: bool) -> Res {
    if let Some(i) = buffer_index(name) {
        return Res::Buf(i);
    }
    match name {
        "texture" | "tex" | "gtexture" if gbuffers => Res::Main,
        "lightmap" if gbuffers => Res::Lightmap,
        "normals" => Res::Normals,
        "specular" => Res::Specular,
        "depthtex0" | "gdepthtex" if !gbuffers => Res::Depth,
        "depthtex0" | "gdepthtex" | "depthtex1" | "depthtex2" => Res::Depth1,
        "noisetex" => Res::Noise,
        "shadow" | "watershadow" | "shadowtex0" => Res::Shadow0,
        "shadowtex1" => Res::Shadow1,
        "shadowcolor" | "shadowcolor0" => Res::ShadowColor(0),
        "shadowcolor1" => Res::ShadowColor(1),
        _ => Res::DummyColor,
    }
}

impl PostGpu {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, pack: &LoadedPack, size: (u32, u32), out_format: wgpu::TextureFormat, scene_format: wgpu::TextureFormat) -> Result<Self, String> {
        let attach = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let sampler = |label: &str, filter: wgpu::FilterMode, mode: wgpu::AddressMode, compare: Option<wgpu::CompareFunction>| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: mode,
                address_mode_v: mode,
                address_mode_w: mode,
                mag_filter: filter,
                min_filter: filter,
                compare,
                ..Default::default()
            })
        };
        let linear = sampler("pack linear", wgpu::FilterMode::Linear, wgpu::AddressMode::ClampToEdge, None);
        let nearest = sampler("pack nearest", wgpu::FilterMode::Nearest, wgpu::AddressMode::ClampToEdge, None);
        let repeat = sampler("pack repeat", wgpu::FilterMode::Linear, wgpu::AddressMode::Repeat, None);
        let shadow = sampler("pack shadow", wgpu::FilterMode::Linear, wgpu::AddressMode::ClampToEdge, Some(wgpu::CompareFunction::LessEqual));

        // noisetex: ruído RGB do OptiFine (`HFNoiseTexture`), aqui de um gerador fixo.
        let n = pack.config.noise_resolution.clamp(1, 4096);
        let mut rgba = vec![255u8; (n * n * 4) as usize];
        let mut s: u32 = 0x9E37_79B9;
        for (k, b) in rgba.iter_mut().enumerate() {
            if k % 4 != 3 {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                *b = (s >> 24) as u8;
            }
        }
        let noise_t = tex2d(device, "noisetex", n, n, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &noise_t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(n * 4), rows_per_image: None },
            wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
        );
        let dummy_t = tex2d(device, "pack vazio", 1, 1, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        let one = |label: &str, rgba: [u8; 4]| {
            let t = tex2d(device, label, 1, 1, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &rgba,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: None },
                wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            );
            t.create_view(&Default::default())
        };
        // Padrões do OptiFine sem textura do pacote: normal "para fora" e specular zerado.
        let dummy_normal = one("pack normals", [128, 128, 255, 255]);
        let dummy_black = one("pack specular", [0, 0, 0, 0]);
        let lightmap_t = tex2d(device, "pack lightmap", 16, 16, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST);
        let lightmap_v = lightmap_t.create_view(&Default::default());
        let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("pack atlas"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let entity_sampler = sampler("pack entidade", wgpu::FilterMode::Nearest, wgpu::AddressMode::Repeat, None);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &dummy_t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &[255, 255, 255, 255],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: None },
            wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        );
        // Sombra vazia: profundidade 1 (nada faz sombra).
        let dummy_depth_t = tex2d(device, "pack sombra vazia", 1, 1, wgpu::TextureFormat::Depth32Float, attach);
        {
            // O wgpu zera a textura: profundidade 0 deixaria tudo "na sombra". 1 = nada faz sombra.
            let mut enc = device.create_command_encoder(&Default::default());
            let v = dummy_depth_t.create_view(&Default::default());
            enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("pack sombra vazia"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &v,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            queue.submit([enc.finish()]);
        }
        let quad = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor { label: Some("pack quadro"), contents: bytemuck::cast_slice(&quad_vertices()), usage: wgpu::BufferUsages::VERTEX },
        );

        // Com colortex0 RGBA8 (o padrão) o mundo desenha direto nele, no formato da tela.
        let mut config = pack.config.clone();
        let direct = config.buffers[0].format == wgpu::TextureFormat::Rgba8Unorm;
        if direct {
            config.buffers[0].format = scene_format;
        }
        let copy_module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("pack cópia"), source: wgpu::ShaderSource::Wgsl(COPY_WGSL.into()) });
        let copy_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pack cópia"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                count: None,
            }],
        });
        let copy_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("pack cópia"), bind_group_layouts: &[&copy_bgl], push_constant_ranges: &[] });
        let copy_to = |format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("pack cópia"),
                layout: Some(&copy_layout),
                vertex: wgpu::VertexState { module: &copy_module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState {
                    module: &copy_module,
                    entry_point: Some("fs_copy"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let copy_in = (!direct).then(|| copy_to(config.buffers[0].format));
        let copy_out = copy_to(out_format);

        let mut programs = Vec::new();
        let mut skipped = Vec::new();
        for p in &pack.post {
            // Erro de validação do wgpu num programa não derruba o jogo: o programa fica de fora (como no OptiFine).
            device.push_error_scope(wgpu::ErrorFilter::Validation);
            let draw: Vec<u32> = if p.name == "final" { vec![0] } else { p.draw.clone() };
            let targets = draw.iter().map(|&d| if p.name == "final" { out_format } else { config.buffers[d.min(7) as usize].format }).collect();
            let spec = PipeSpec { vin: VertexIn::Quad, targets, blend: None, depth: None, cull: None, dynamic: false };
            let built = Self::build_program(device, &config, p, &spec);
            let err = pollster::block_on(device.pop_error_scope());
            match (built, err) {
                (Ok(g), None) => programs.push(g),
                (Err(e), _) => skipped.push(format!("{}: {e}", p.name)),
                (_, Some(e)) => skipped.push(format!("{}: {e}", p.name)),
            }
        }
        let mut me = Self {
            name: pack.name.clone(),
            skipped: Vec::new(),
            config,
            programs,
            size: (0, 0),
            bufs: Vec::new(),
            mips: Vec::new(),
            mip_dirty: [[true; 2]; 8],
            mip_pipes: Default::default(),
            mip_bgl: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("pack mipmap"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                ],
            }),
            mip_module: device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("pack mipmap"), source: wgpu::ShaderSource::Wgsl(MIP_WGSL.into()) }),
            linear_mip: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("pack mipmap"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            read: [0; 8],
            used: [false; 8],
            scene: None,
            scene_format,
            noise: noise_t.create_view(&Default::default()),
            depth1: None,
            shadow_map: None,
            lightmap: (lightmap_t, lightmap_v),
            dummy_normal,
            dummy_black,
            atlas_sampler,
            entity_sampler,
            src: None,
            gb: Default::default(),
            gb_compiled: Default::default(),
            frame_u: None,
            custom_vals: Default::default(),
            gb_errors: Vec::new(),
            gb_groups: Default::default(),
            dummy_color: dummy_t.create_view(&Default::default()),
            dummy_depth: dummy_depth_t.create_view(&Default::default()),
            linear,
            nearest,
            repeat,
            shadow,
            quad,
            copy_bgl,
            copy_in,
            copy_out,
            start: std::time::Instant::now(),
            last: std::time::Instant::now(),
            frames: 0,
            prev: None,
        };
        me.skipped = skipped;
        me.used[0] = true;
        for p in &me.programs {
            for d in &p.draw {
                me.used[(*d).min(7) as usize] = true;
            }
            for s in p.slots_f.iter().chain(&p.slots_v) {
                if let Res::Buf(i) = s.res {
                    me.used[i] = true;
                }
            }
        }
        me.resize(device, size);
        Ok(me)
    }

    fn build_program(device: &wgpu::Device, cfg: &PackConfig, p: &LoadedProgram, spec: &PipeSpec) -> Result<GpuProgram, String> {
        let is_final = p.name == "final";
        let gbuffers = spec.vin != VertexIn::Quad;
        let align = device.limits().min_uniform_buffer_offset_alignment.max(16);
        let mut stride = 0;
        let vs = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(&p.name), source: wgpu::ShaderSource::Naga(Cow::Owned(p.vs.1.clone())) });
        let fs = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(&p.name), source: wgpu::ShaderSource::Naga(Cow::Owned(p.fs.1.clone())) });
        let mut ubos = Vec::new();
        let mut entries0 = Vec::new();
        for (stage, module, vis) in [(Stage::Vertex, &p.vs.1, wgpu::ShaderStages::VERTEX), (Stage::Fragment, &p.fs.1, wgpu::ShaderStages::FRAGMENT)] {
            if let Some((size, members)) = uniforms::reflect_block(module) {
                let binding = stage.block_binding();
                let slot = size.max(16).div_ceil(align) * align;
                stride = stride.max(slot);
                entries0.push(wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: vis,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: spec.dynamic,
                        min_binding_size: wgpu::BufferSize::new(size.max(16) as u64),
                    },
                    count: None,
                });
                let buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(&p.name),
                    size: if spec.dynamic { slot as u64 * UBO_SLOTS as u64 } else { size.max(16) as u64 },
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                ubos.push(Ubo { binding, buf, bytes: vec![0; size.max(16) as usize], members });
            }
        }
        let bgl0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(&p.name), entries: &entries0 });
        let bg0_fixed = spec.dynamic.then(|| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&p.name),
                layout: &bgl0,
                entries: &ubos
                    .iter()
                    .map(|b: &Ubo| wgpu::BindGroupEntry {
                        binding: b.binding,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &b.buf, offset: 0, size: wgpu::BufferSize::new(b.bytes.len() as u64) }),
                    })
                    .collect::<Vec<_>>(),
            })
        });
        let mut groups = Vec::new();
        for (stage, (tr, module), vis) in [(Stage::Fragment, &p.fs, wgpu::ShaderStages::FRAGMENT), (Stage::Vertex, &p.vs, wgpu::ShaderStages::VERTEX)] {
            let g = stage.texture_group();
            let mut entries = Vec::new();
            let mut slots = Vec::new();
            for sm in &tr.samplers {
                let mut depth = false;
                let mut comparison = false;
                let mut found = false;
                for (_, var) in module.global_variables.iter() {
                    let Some(rb) = &var.binding else { continue };
                    if rb.group != g {
                        continue;
                    }
                    match &module.types[var.ty].inner {
                        naga::TypeInner::Image { class, .. } if rb.binding == sm.binding => {
                            found = true;
                            depth = matches!(class, naga::ImageClass::Depth { .. });
                        }
                        naga::TypeInner::Sampler { comparison: c } if rb.binding == sm.binding + 1 => comparison = *c,
                        _ => {}
                    }
                }
                // O naga tira do módulo o que o shader não usa.
                if !found {
                    continue;
                }
                let mut res = resource_for(&sm.name, gbuffers);
                // `sampler2DShadow` só serve com profundidade: o mapa de sombra ou a vazia.
                if depth && !matches!(res, Res::Shadow0 | Res::Shadow1) {
                    res = Res::DummyDepth;
                } else if !depth && res == Res::DummyDepth {
                    res = Res::DummyColor;
                }
                let filterable = match res {
                    Res::Buf(i) => is_filterable(cfg.buffers[i].format),
                    Res::Depth | Res::Depth1 | Res::Shadow0 | Res::Shadow1 => false,
                    _ => true,
                };
                let sample_type = if depth { wgpu::TextureSampleType::Depth } else { wgpu::TextureSampleType::Float { filterable } };
                entries.push(wgpu::BindGroupLayoutEntry {
                    binding: sm.binding,
                    visibility: vis,
                    ty: wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                });
                let samp_ty = if comparison {
                    wgpu::SamplerBindingType::Comparison
                } else if filterable && !depth {
                    wgpu::SamplerBindingType::Filtering
                } else {
                    wgpu::SamplerBindingType::NonFiltering
                };
                entries.push(wgpu::BindGroupLayoutEntry { binding: sm.binding + 1, visibility: vis, ty: wgpu::BindingType::Sampler(samp_ty), count: None });
                slots.push(Slot { tex: sm.binding, samp: sm.binding + 1, res, depth, comparison, filtering: samp_ty == wgpu::SamplerBindingType::Filtering });
            }
            let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(&p.name), entries: &entries });
            groups.push((bgl, slots));
        }
        let (bgl_v, slots_v) = groups.pop().unwrap();
        let (bgl_f, slots_f) = groups.pop().unwrap();
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(&p.name), bind_group_layouts: &[&bgl0, &bgl_f, &bgl_v], push_constant_ranges: &[] });
        // Atributos: o vértice gordo do quadro, o `mesh::Vertex` (28 bytes) ou o `SkyVertex` (36 bytes).
        let mut attrs = Vec::new();
        let stride_v = match spec.vin {
            VertexIn::Quad => QUAD_STRIDE,
            VertexIn::Terrain | VertexIn::Entity => {
                attrs.extend_from_slice(&wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Unorm8x4, 3 => Unorm8x4]);
                28
            }
            VertexIn::Sky => {
                attrs.extend_from_slice(&wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4]);
                36
            }
        };
        for (name, loc) in p.vs.0.attributes.iter().filter(|_| spec.vin == VertexIn::Quad) {
            let (offset, format) = match name.as_str() {
                "gl_Vertex" => (0, wgpu::VertexFormat::Float32x4),
                "gl_Color" => (16, wgpu::VertexFormat::Float32x4),
                "gl_MultiTexCoord0" => (32, wgpu::VertexFormat::Float32x4),
                "gl_MultiTexCoord1" | "gl_MultiTexCoord2" => (48, wgpu::VertexFormat::Float32x4),
                "gl_Normal" => (64, wgpu::VertexFormat::Float32x3),
                // Atributos do pack (mc_Entity...) no quadro: zeros da normal.
                _ => (64, wgpu::VertexFormat::Float32x3),
            };
            attrs.push(wgpu::VertexAttribute { format, offset, shader_location: *loc });
        }
        let draw: Vec<u32> = if is_final { vec![0] } else { p.draw.clone() };
        let targets: Vec<Option<wgpu::ColorTargetState>> =
            spec.targets.iter().map(|&format| Some(wgpu::ColorTargetState { format, blend: spec.blend, write_mask: wgpu::ColorWrites::ALL })).collect();
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(&p.name),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &vs,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout { array_stride: stride_v, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attrs }],
            },
            fragment: Some(wgpu::FragmentState { module: &fs, entry_point: Some("main"), compilation_options: Default::default(), targets: &targets }),
            primitive: wgpu::PrimitiveState { cull_mode: spec.cull, ..Default::default() },
            depth_stencil: spec.depth.clone(),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        Ok(GpuProgram { name: p.name.clone(), pipeline, ubos, bgl0, bgl_f, slots_f, bgl_v, slots_v, draw, is_final, stride, next_slot: 0, bg0_fixed, staging: Vec::new(), base_ready: false, last_fixed: None })
    }

    fn view_of<'a>(&'a self, res: Res, ctx: &BindCtx<'a>) -> &'a wgpu::TextureView {
        match res {
            // Nos gbuffers, o buffer que o passe grava não pode ser lido: lê-se o outro lado (quadro anterior).
            Res::Buf(i) => {
                let side = if ctx.writing.contains(&(i as u32)) { 1 - self.read[i] } else { self.read[i] };
                match &self.mips[i] {
                    Some(m) => &m[side].full,
                    None => &self.bufs[i][side],
                }
            }
            Res::Depth => ctx.depth,
            Res::Depth1 => self.depth1.as_ref().map_or(ctx.depth, |d| &d.1),
            Res::Shadow0 | Res::Shadow1 | Res::ShadowColor(_) if ctx.shadow => if matches!(res, Res::ShadowColor(_)) { &self.dummy_color } else { &self.dummy_depth },
            Res::Shadow0 => self.shadow_map.as_ref().map_or(&self.dummy_depth, |s| &s.tex0.1),
            Res::Shadow1 => self.shadow_map.as_ref().map_or(&self.dummy_depth, |s| &s.tex1.1),
            Res::ShadowColor(k) => self.shadow_map.as_ref().map_or(&self.dummy_color, |s| &s.color[k]),
            Res::Main => ctx.main.map_or(&self.dummy_color, |m| m.0),
            Res::Lightmap => &self.lightmap.1,
            Res::Normals => &self.dummy_normal,
            Res::Specular => &self.dummy_black,
            Res::Noise => &self.noise,
            Res::DummyColor => &self.dummy_color,
            Res::DummyDepth => &self.dummy_depth,
        }
    }

    fn texture_group(&self, device: &wgpu::Device, bgl: &wgpu::BindGroupLayout, slots: &[Slot], ctx: &BindCtx) -> wgpu::BindGroup {
        let mut entries = Vec::new();
        for s in slots {
            entries.push(wgpu::BindGroupEntry { binding: s.tex, resource: wgpu::BindingResource::TextureView(self.view_of(s.res, ctx)) });
            let samp = if s.comparison {
                &self.shadow
            } else if !s.filtering {
                &self.nearest
            } else if matches!(s.res, Res::Buf(i) if self.mips[i].is_some()) {
                &self.linear_mip
            } else if s.res == Res::Noise {
                &self.repeat
            } else if s.res == Res::Main {
                if ctx.main.is_some_and(|m| m.1) { &self.atlas_sampler } else { &self.entity_sampler }
            } else if s.res == Res::Lightmap {
                &self.linear
            } else {
                &self.linear
            };
            entries.push(wgpu::BindGroupEntry { binding: s.samp, resource: wgpu::BindingResource::Sampler(samp) });
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: bgl, entries: &entries })
    }

    /// Monta os uniforms do quadro. `model_view` sem a translação do olho, `projection` no padrão do GL.
    pub fn frame_uniforms(&mut self, model_view: glam::Mat4, projection: glam::Mat4, camera: glam::Vec3, fog_color: [f32; 3], fog: [f32; 4], inputs: super::ShaderInputs) -> FrameUniforms {
        let now = std::time::Instant::now();
        let frame_time = now.duration_since(self.last).as_secs_f32();
        self.last = now;
        self.frames = self.frames.wrapping_add(1) % 720720;
        // Espelho em Y: a linha 0 das texturas do wgpu vira "a de baixo" do GL para o pack.
        let projection = glam::Mat4::from_scale(glam::Vec3::new(1.0, -1.0, 1.0)) * projection;
        let (prev_mv, prev_p, prev_cam) = self.prev.unwrap_or((model_view, projection, camera));
        self.prev = Some((model_view, projection, camera));
        let angle = inputs.world.celestial_angle(inputs.pt);
        let (sun, moon, up) = FrameUniforms::celestial(model_view, angle, self.config.sun_path_rotation);
        let (sun_angle, shadow_angle) = FrameUniforms::sun_angles(angle);
        let c = &self.config;
        let (shadow_model_view, shadow_gl) = FrameUniforms::shadow_camera(angle, c.sun_path_rotation, c.shadow_distance, c.shadow_interval, camera);
        let shadow_projection = glam::Mat4::from_scale(glam::Vec3::new(1.0, -1.0, 1.0)) * shadow_gl;
        let fu = FrameUniforms {
            shadow_model_view,
            shadow_projection,
            view_width: self.size.0 as f32,
            view_height: self.size.1 as f32,
            near: 0.05,
            far: inputs.far,
            model_view,
            projection,
            prev_model_view: prev_mv,
            prev_projection: prev_p,
            camera,
            prev_camera: prev_cam,
            sun,
            moon,
            up,
            sun_angle,
            shadow_angle,
            frame_time,
            frame_time_counter: self.start.elapsed().as_secs_f32() % 3600.0,
            frame_counter: self.frames,
            fog_color,
            fog,
            inputs,
        };
        if let Some(src) = &self.src {
            let fx = Fixed::composite();
            self.custom_vals = super::props::evaluate(&src.customs, &|n| uniforms::value(n, &fu, &fx));
        }
        fu
    }

    /// Onde o renderizador desenha o mundo neste quadro: o colortex0 (ou a cena, se o formato não bate).
    pub fn scene_view(&self) -> &wgpu::TextureView {
        self.scene.as_ref().unwrap_or(&self.bufs[0][self.read[0]])
    }

    fn copy(&self, device: &wgpu::Device, enc: &mut wgpu::CommandEncoder, pipe: &wgpu::RenderPipeline, src: &wgpu::TextureView, dst: &wgpu::TextureView) {
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pack cópia"),
            layout: &self.copy_bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src) }],
        });
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("pack cópia"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: dst, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            ..Default::default()
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Roda o pack sobre o mundo já desenhado em `scene_view()` com a profundidade `depth`, e grava em `out`.
    pub fn run(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView, out: &wgpu::TextureView, u: &FrameUniforms) {
        self.run_phase(device, queue, enc, depth, out, u, Phase::All);
    }

    /// Com gbuffers: `Phase::Prepare` antes do céu, `Phase::Deferred` entre opacos e translúcidos e
    /// `Phase::Composite` no fim (composite*, final e a saída). `Phase::All`: pack sem gbuffers.
    pub fn run_phase(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView, out: &wgpu::TextureView, u: &FrameUniforms, phase: Phase) {
        let phase_of = |n: &str| {
            if n == "prepare" {
                Phase::Prepare
            } else if n.starts_with("deferred") {
                Phase::Deferred
            } else {
                Phase::Composite
            }
        };
        if phase == Phase::All {
            self.clear_buffers(enc, None);
        }
        if let (Some(pipe), Some(scene), Phase::All) = (&self.copy_in, &self.scene, phase) {
            self.copy(device, enc, pipe, scene, &self.bufs[0][self.read[0]]);
        }
        let mut wrote_final = false;
        let fixed = Fixed::composite();
        for k in 0..self.programs.len() {
            let p = &self.programs[k];
            if phase != Phase::All && phase_of(&p.name) != phase {
                continue;
            }
            self.run_program(device, queue, enc, k, depth, out, u, &fixed);
            if self.programs[k].is_final {
                wrote_final = true;
            }
        }
        if matches!(phase, Phase::Prepare | Phase::Deferred) {
            return;
        }
        // Sem `final`, o colortex0 vai para a tela (como o OptiFine).
        if !wrote_final {
            self.copy(device, enc, &self.copy_out, &self.bufs[0][self.read[0]], out);
        }
    }

    /// Limpa os colortex com `Clear` usados (o 0 só quando `gcolor` é dado, com a cor da neblina).
    pub(crate) fn clear_buffers(&self, enc: &mut wgpu::CommandEncoder, gcolor: Option<[f32; 3]>) {
        let first = if gcolor.is_some() { 0 } else { 1 };
        let clears: Vec<usize> = (first..8).filter(|&i| self.used[i] && self.config.buffers[i].clear).collect();
        for chunk in clears.chunks(8) {
            let atts: Vec<Option<wgpu::RenderPassColorAttachment>> = chunk
                .iter()
                .map(|&i| {
                    // O gcolor limpa com a cor da neblina (`glClearColor` do jogo), salvo `ClearColor` próprio.
                    let mut c = self.config.buffers[i].clear_color;
                    if let (0, Some(g)) = (i, gcolor) {
                        if c == [0.0; 4] {
                            c = [g[0], g[1], g[2], 1.0];
                        }
                    }
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.bufs[i][self.read[i]],
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: c[0] as f64, g: c[1] as f64, b: c[2] as f64, a: c[3] as f64 }), store: wgpu::StoreOp::Store },
                    })
                })
                .collect();
            enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("pack limpa"), color_attachments: &atts, ..Default::default() });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_program(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, k: usize, depth: &wgpu::TextureView, out: &wgpu::TextureView, u: &FrameUniforms, fixed: &Fixed) {
        let reads: Vec<usize> = self.programs[k].slots_f.iter().chain(&self.programs[k].slots_v).filter_map(|s| if let Res::Buf(i) = s.res { Some(i) } else { None }).collect();
        for i in reads {
            self.gen_mips(device, enc, i);
        }
            let p = &self.programs[k];
            for ubo in &p.ubos {
                let mut bytes = ubo.bytes.clone();
                uniforms::fill(&mut bytes, &ubo.members, u, fixed, &self.custom_vals);
                queue.write_buffer(&ubo.buf, 0, &bytes);
            }
            let bg0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &p.bgl0,
                entries: &p.ubos.iter().map(|b| wgpu::BindGroupEntry { binding: b.binding, resource: b.buf.as_entire_binding() }).collect::<Vec<_>>(),
            });
            let ctx = BindCtx { depth, main: None, writing: &[], shadow: false };
            let bgf = self.texture_group(device, &p.bgl_f, &p.slots_f, &ctx);
            let bgv = self.texture_group(device, &p.bgl_v, &p.slots_v, &ctx);
            // `Load` e não `Clear`: o passe cobre a tela toda, e o fast clear da Intel obrigaria um resolve antes da leitura.
            let load = wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store };
            let atts: Vec<Option<wgpu::RenderPassColorAttachment>> = if p.is_final {
                vec![Some(wgpu::RenderPassColorAttachment { view: out, resolve_target: None, ops: load })]
            } else {
                p.draw
                    .iter()
                    .map(|&d| {
                        let d = d.min(7) as usize;
                        Some(wgpu::RenderPassColorAttachment { view: &self.bufs[d][1 - self.read[d]], resolve_target: None, ops: load })
                    })
                    .collect()
            };
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some(&p.name), color_attachments: &atts, ..Default::default() });
                pass.set_pipeline(&p.pipeline);
                pass.set_bind_group(0, &bg0, &[]);
                pass.set_bind_group(1, &bgf, &[]);
                pass.set_bind_group(2, &bgv, &[]);
                pass.set_vertex_buffer(0, self.quad.slice(..));
                pass.draw(0..6, 0..1);
            }
            if !p.is_final {
                // Os buffers gravados trocam de lado: o próximo programa lê o que este escreveu.
                for d in p.draw.clone() {
                    let d = d.min(7) as usize;
                    self.read[d] = 1 - self.read[d];
                    self.mip_dirty[d][self.read[d]] = true;
                }
            }
    }

    /// Gera os níveis do lado atual do colortex `i` se ele tem mipmap e foi gravado desde a última vez.
    fn gen_mips(&mut self, device: &wgpu::Device, enc: &mut wgpu::CommandEncoder, i: usize) {
        let side = self.read[i];
        if self.mips[i].is_none() || !self.mip_dirty[i][side] {
            return;
        }
        self.mip_dirty[i][side] = false;
        let format = self.config.buffers[i].format;
        if !self.mip_pipes.contains_key(&format) {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("pack mipmap"), bind_group_layouts: &[&self.mip_bgl], push_constant_ranges: &[] });
            let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("pack mipmap"),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &self.mip_module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState {
                    module: &self.mip_module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            });
            self.mip_pipes.insert(format, pipe);
        }
        let pipe = &self.mip_pipes[&format];
        let levels = &self.mips[i].as_ref().unwrap()[side].levels;
        for l in 1..levels.len() {
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.mip_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&levels[l - 1]) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.linear) },
                ],
            });
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("pack mipmap"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &levels[l],
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    pub fn resize(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if self.size == size {
            return;
        }
        self.size = size;
        self.gb_groups.borrow_mut().clear();
        let attach = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        self.mips = Vec::new();
        self.mip_dirty = [[true; 2]; 8];
        let mut bufs = Vec::new();
        for i in 0..8 {
            let f = self.config.buffers[i].format;
            let (w, h) = if self.used[i] { size } else { (1, 1) };
            let mip = self.used[i] && self.config.buffers[i].mipmap && is_filterable(f);
            let levels = if mip { 32 - w.max(h).max(1).leading_zeros() } else { 1 };
            let make = |side: &str| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(&format!("colortex{i}{side}")),
                    size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
                    mip_level_count: levels,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: f,
                    usage: attach,
                    view_formats: &[],
                })
            };
            let (ta, tb) = (make("a"), make("b"));
            let level = |t: &wgpu::Texture, l: u32| t.create_view(&wgpu::TextureViewDescriptor { base_mip_level: l, mip_level_count: Some(1), ..Default::default() });
            bufs.push([level(&ta, 0), level(&tb, 0)]);
            self.mips.push(mip.then(|| {
                [&ta, &tb].map(|t| Mips { full: t.create_view(&Default::default()), levels: (0..levels).map(|l| level(t, l)).collect() })
            }));
        }
        self.bufs = bufs;
        self.read = [0; 8];
        if self.copy_in.is_some() {
            self.scene = Some(tex2d(device, "cena do shaderpack", size.0, size.1, self.scene_format, attach).create_view(&Default::default()));
        }
    }
}
