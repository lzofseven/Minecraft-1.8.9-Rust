use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat4, Vec3, Vec4};
use mc_world::mesh::{Geometry, MeshData, Vertex};
use wgpu::util::DeviceExt;
use winit::window::Window;

use crate::skygeo::{SkyBlend, SkyDraw, SkyTex, SkyVertex};
use crate::ui::{UiBatch, UiVertex, UI_H, UI_SIZE};
use crate::AtlasImage;

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

const SHADER: &str = r#"
struct Globals {
    view_proj: mat4x4<f32>,
    // rgb = cor da neblina (gama), w = 0
    fog_color: vec4<f32>,
    // x = início, y = fim, z = densidade, w = modo (0 linear, 1 exp)
    fog: vec4<f32>,
    camera: vec4<f32>,
    // largura, altura, escala da GUI
    screen: vec4<f32>,
    // EntityRenderer.updateLightmap: índice = céu * 16 + bloco (rgb em gama)
    lightmap: array<vec4<f32>, 256>,
    // Terreno de longe (opção "Distância LOD"): xy = coluna do jogador.
    lod: vec4<f32>,
    // Colunas desenhadas pelo terreno de perto, numa grade 65 x 65 em volta de `lod.xy` (bit z * 65 + x).
    near_mask: array<vec4<u32>, 34>,
    // Luz pontual de uma explosão (mod Explosões): xyz = centro, w = raio (0 = nenhuma); rgb = cor x força.
    luz_pos: vec4<f32>,
    luz_cor: vec4<f32>,
};
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) light: vec4<f32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) wpos: vec3<f32>,
    // Tinta de dano/piscar: rgb já vezes o mapa de luz e o alfa da mistura (`setBrightness`).
    @location(3) ov: vec4<f32>,
};

// GL_LINEAR sobre o lightmap 16x16 (u = bloco, v = céu), como a unidade de textura 1 do jogo.
fn light_at(sky: f32, blk: f32) -> vec3<f32> {
    let s = clamp(sky, 0.0, 15.0);
    let b = clamp(blk, 0.0, 15.0);
    let s0 = floor(s);
    let b0 = floor(b);
    let s1 = min(s0 + 1.0, 15.0);
    let b1 = min(b0 + 1.0, 15.0);
    let fs = s - s0;
    let fb = b - b0;
    let a = mix(g.lightmap[u32(s0) * 16u + u32(b0)].rgb, g.lightmap[u32(s0) * 16u + u32(b1)].rgb, fb);
    let c = mix(g.lightmap[u32(s1) * 16u + u32(b0)].rgb, g.lightmap[u32(s1) * 16u + u32(b1)].rgb, fb);
    return mix(a, c, fs);
}

fn fog_mix(rgb: vec3<f32>, dist: f32, fog: vec4<f32>, fog_rgb: vec3<f32>) -> vec3<f32> {
    if (fog.w < 0.0) {
        return rgb;
    }
    var f = 1.0;
    if (fog.w < 0.5) {
        f = clamp((fog.y - dist) / (fog.y - fog.x), 0.0, 1.0);
    } else {
        f = clamp(exp(-fog.z * dist), 0.0, 1.0);
    }
    return mix(fog_rgb, rgb, f);
}

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = g.view_proj * vec4<f32>(v.pos, 1.0);
    o.uv = v.uv;
    // Tudo em espaço gama, como o OpenGL fixo: textura * cor do vértice * mapa de luz.
    o.color = vec4<f32>(v.color.rgb * light_at(v.light.x * 15.0, v.light.y * 15.0) * v.light.z, v.color.a);
    o.wpos = v.pos;
    // light.w: bit 7 = branco (senão vermelho); 7 bits baixos = alfa da mistura * 127.
    let w = round(v.light.w * 255.0);
    let white = w >= 128.0;
    let a = select(w, w - 128.0, white) / 127.0;
    let lm = light_at(v.light.x * 15.0, v.light.y * 15.0);
    o.ov = vec4<f32>(select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(1.0), white) * lm * a, a);
    return o;
}

fn shade(i: VsOut) -> vec4<f32> {
    return shade_texel(i, textureSample(tex, samp, i.uv));
}

fn shade_texel(i: VsOut, t: vec4<f32>) -> vec4<f32> {
    // lerp(textura x cor, cor da tinta, a) x luz: a luz já está em `color` e em `ov`.
    var c = vec4<f32>(t.rgb * i.color.rgb * (1.0 - i.ov.a) + i.ov.rgb, t.a * i.color.a);
    // Clarão da explosão: soma luz à textura, caindo com o quadrado da distância até sumir no raio.
    if (g.luz_pos.w > 0.0) {
        let k = max(1.0 - length(i.wpos - g.luz_pos.xyz) / g.luz_pos.w, 0.0);
        c = vec4<f32>(c.rgb + t.rgb * g.luz_cor.rgb * (k * k), c.a);
    }
    // GL_NV_fog_distance (radial): distância 3D até o olho.
    return vec4<f32>(fog_mix(c.rgb, length(i.wpos - g.camera.xyz), g.fog, g.fog_color.rgb), c.a);
}

@fragment
fn fs_cutout(i: VsOut) -> @location(0) vec4<f32> {
    let c = shade(i);
    if (c.a < 0.1) {
        discard;
    }
    return vec4<f32>(c.rgb, 1.0);
}

// SOLID: `EntityRenderer.renderWorldPass` desliga o teste de alfa. Sem `discard`, o teste de profundidade
// roda antes do sombreamento e corta o que fica escondido.
@fragment
fn fs_solid_block(i: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(shade(i).rgb, 1.0);
}

// CUTOUT: o mesmo recorte, mas `setBlurMipmap(false, false)`: só o nível 0 da textura.
@fragment
fn fs_cutout_block_nomip(i: VsOut) -> @location(0) vec4<f32> {
    let c = shade_texel(i, textureSampleLevel(tex, samp, i.uv, 0.0));
    if (c.a <= 0.5) {
        discard;
    }
    return vec4<f32>(c.rgb, 1.0);
}

// CUTOUT_MIPPED: `alphaFunc(GREATER, 0.5)` do `EntityRenderer.renderWorld`.
// As entidades e a mão mantêm o limiar 0,1 (`fs_cutout`).
@fragment
fn fs_cutout_block(i: VsOut) -> @location(0) vec4<f32> {
    let c = shade(i);
    if (c.a <= 0.5) {
        discard;
    }
    return vec4<f32>(c.rgb, 1.0);
}

// Terreno de longe: some onde o terreno de perto desenha a coluna (sem faixa dupla nem buraco na borda).
fn near_drawn(p: vec3<f32>) -> bool {
    let c = vec2<i32>(floor(p.xz / 16.0)) - vec2<i32>(g.lod.xy) + vec2<i32>(32, 32);
    if (c.x < 0 || c.y < 0 || c.x > 64 || c.y > 64) {
        return false;
    }
    let i = u32(c.y * 65 + c.x);
    let w = g.near_mask[i / 128u][(i / 32u) % 4u];
    return ((w >> (i % 32u)) & 1u) != 0u;
}

@fragment
fn fs_far(i: VsOut) -> @location(0) vec4<f32> {
    if (near_drawn(i.wpos)) {
        discard;
    }
    return vec4<f32>(shade(i).rgb, 1.0);
}

// Água de longe: como a de perto (`fs_translucent`), com o mesmo recorte.
@fragment
fn fs_far_water(i: VsOut) -> @location(0) vec4<f32> {
    if (near_drawn(i.wpos)) {
        discard;
    }
    return shade(i);
}

// Partículas: mistura com recorte em 1/255 (`alphaFunc(GREATER, 0.003921569)`).
@fragment
fn fs_particle(i: VsOut) -> @location(0) vec4<f32> {
    let c = shade(i);
    if (c.a < 0.003921569) {
        discard;
    }
    return c;
}

@fragment
fn fs_translucent(i: VsOut) -> @location(0) vec4<f32> {
    return shade(i);
}

// Transparência pontilhada (bit DITHER do id da textura): o limiar de Bayer 4x4 do pixel da tela, em (0, 1).
// A cobertura 1 passa em todos os pixels (o maior limiar é 15,5/16) e a cobertura 0 em nenhum.
fn bayer4(p: vec2<f32>) -> f32 {
    var m = array<f32, 16>(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    let x = u32(p.x) % 4u;
    let y = u32(p.y) % 4u;
    return (m[y * 4u + x] + 0.5) / 16.0;
}

// O recorte das entidades (fs_cutout) com o pontilhado: o alfa da cor do vértice é a cobertura, não entra no recorte.
@fragment
fn fs_cutout_dither(i: VsOut) -> @location(0) vec4<f32> {
    let t = textureSample(tex, samp, i.uv);
    let c = shade_texel(i, t);
    if (t.a < 0.1 || i.color.a <= bayer4(i.clip.xy)) {
        discard;
    }
    return vec4<f32>(c.rgb, 1.0);
}

// As peças translúcidas (vidro) com o pontilhado: a mistura usa só o alfa da textura.
@fragment
fn fs_translucent_dither(i: VsOut) -> @location(0) vec4<f32> {
    let t = textureSample(tex, samp, i.uv);
    let c = shade_texel(i, t);
    if (i.color.a <= bayer4(i.clip.xy)) {
        discard;
    }
    return vec4<f32>(c.rgb, t.a);
}

// Geometria do céu/nuvens/chuva: posições relativas ao olho, uma matriz por desenho.
struct Obj {
    mvp: mat4x4<f32>,
    model: mat4x4<f32>,
    color: vec4<f32>,
    // parâmetros da neblina (w < 0 desliga)
    fog: vec4<f32>,
    // x = teste alfa (> 0.1)
    flags: vec4<f32>,
};
@group(1) @binding(0) var<uniform> obj: Obj;

struct SkyIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};
struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) rel: vec3<f32>,
    /// Profundidade na direção da câmera (`-z` da vista = `w` da projeção perspectiva).
    @location(3) depth: f32,
};

@vertex
fn vs_skygeo(v: SkyIn) -> SkyOut {
    var o: SkyOut;
    o.clip = obj.mvp * vec4<f32>(v.pos, 1.0);
    o.uv = v.uv;
    o.color = v.color * obj.color;
    o.rel = (obj.model * vec4<f32>(v.pos, 1.0)).xyz;
    o.depth = o.clip.w;
    return o;
}

@fragment
fn fs_skygeo(i: SkyOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, i.uv) * i.color;
    // alphaFunc(GL_GREATER, 0.1): passa só o que está acima de 0,1.
    if (obj.flags.x > 0.5 && c.a <= 0.1) {
        discard;
    }
    // flags.y: névoa radial (fancy); senão a do plano do olho, como o GL sem NV_fog_distance.
    let dist = select(i.depth, length(i.rel), obj.flags.y > 0.5);
    return vec4<f32>(fog_mix(c.rgb, dist, obj.fog, g.fog_color.rgb), c.a);
}

struct UiIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};
struct UiOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_ui(v: UiIn) -> UiOut {
    var o: UiOut;
    let p = v.pos * g.screen.z;
    o.clip = vec4<f32>(p.x / g.screen.x * 2.0 - 1.0, 1.0 - p.y / g.screen.y * 2.0, 0.0, 1.0);
    o.uv = v.uv;
    // A GUI mistura em espaço gama (textura e alvo sem sRGB), como o jogo original.
    o.color = v.color;
    return o;
}

// misc/vignette guardada com a luminância no alfa: a saída é luminância x cor, para o ZERO, ONE_MINUS_SRC_COLOR.
@fragment
fn fs_vignette(i: UiOut) -> @location(0) vec4<f32> {
    let l = textureSample(tex, samp, i.uv).a;
    return vec4<f32>(l * i.color.rgb, 1.0);
}

@fragment
fn fs_ui(i: UiOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, i.uv) * i.color;
    if (c.a < 0.01) {
        discard;
    }
    return c;
}

struct OverlayOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_overlay(@location(0) pos: vec2<f32>, @location(1) uv: vec2<f32>) -> OverlayOut {
    var o: OverlayOut;
    o.clip = vec4<f32>(pos, 0.0, 1.0);
    o.uv = uv;
    return o;
}

// Mira do `gui/icons` (`GuiIngame`): `enableAlpha` (GL_GREATER 0,1) e a cor da textura, que o blend inverte.
@fragment
fn fs_overlay(i: OverlayOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, i.uv);
    if (c.a <= 0.1) {
        discard;
    }
    return vec4<f32>(c.rgb, 1.0);
}
"#;

pub struct Camera {
    pub eye: Vec3,
    /// Graus, convenção do Minecraft (0 = +Z, cresce no sentido horário).
    pub yaw: f32,
    /// Graus, positivo olha para baixo.
    pub pitch: f32,
    pub fov_deg: f32,
    /// Em blocos.
    pub view_distance: f32,
    /// Matriz de visão completa (balanço, dano, terceira pessoa); `None` = olho + yaw/pitch.
    pub view: Option<Mat4>,
    /// A visão do céu: a mesma câmera com a origem no olho do jogador (sem a posição no mundo); `None` = só os giros
    /// do yaw/pitch.
    pub sky_view: Option<Mat4>,
}

impl Camera {
    /// A visão em que o céu, as nuvens e a chuva são desenhados (`renderSky` usa a modelview do mundo). Sem a visão
    /// completa, os giros do `orientCamera` (pitch em X e yaw + 180 em Y): ao contrário de um `look_to` com o Y
    /// para cima, não degeneram olhando reto para cima ou para baixo (o céu "pulava" de posição no nadir).
    pub fn sky_view(&self) -> Mat4 {
        self.sky_view.unwrap_or_else(|| Mat4::from_rotation_x(self.pitch.to_radians()) * Mat4::from_rotation_y((self.yaw + 180.0).to_radians()))
    }

    pub fn forward(&self) -> Vec3 {
        let (y, p) = (self.yaw.to_radians(), self.pitch.to_radians());
        Vec3::new(-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos())
    }

    /// Direita na tela (para textos virados para a câmera).
    pub fn right(&self) -> Vec3 {
        let y = self.yaw.to_radians();
        Vec3::new(-y.cos(), 0.0, -y.sin())
    }
}

/// Céu e luz do momento (cores em gama, como o OpenGL fixo do jogo).
#[derive(Clone)]
pub struct Sky {
    /// `glClearColor` e cor da neblina (`EntityRenderer.updateFogColor`).
    pub fog_color: [f32; 3],
    /// Neblina do mundo (`setupFog(0)`): início, fim, densidade, modo (0 linear, 1 exp).
    pub fog_world: [f32; 4],
    /// Neblina do céu (`setupFog(-1)`).
    pub fog_sky: [f32; 4],
    /// Distância da névoa do céu, nuvens e chuva: radial (`NV_EYE_RADIAL`, só a névoa fancy do OptiFine) ou a do
    /// plano do olho (padrão do GL: a profundidade na direção da câmera, o degradê reto no horizonte).
    pub fog_radial: bool,
    /// `EntityRenderer.lightmapColors`: índice = céu * 16 + bloco.
    pub lightmap: [[u8; 3]; 256],
}

impl Default for Sky {
    fn default() -> Self {
        Self { fog_color: [0.0; 3], fog_world: [0.0, 1.0, 0.0, 0.0], fog_sky: [0.0, 1.0, 0.0, 0.0], fog_radial: false, lightmap: [[255; 3]; 256] }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tex {
    Blocks,
    Ui,
    Custom(u32),
}

/// Geometria montada a cada quadro (entidades, nomes, seleção).
pub struct DrawItem {
    pub tex: Tex,
    pub geo: Geometry,
    pub translucent: bool,
}

/// Mão/item em primeira pessoa (`EntityRenderer.renderHand`): geometria já no espaço
/// da câmera, desenhada por cima do mundo com o depth limpo e projeção própria.
pub struct HandPass {
    pub proj: Mat4,
    pub models: Vec<DrawItem>,
    /// `ItemRenderer.renderOverlays` depois da mão: sem teste de profundidade (`depthFunc(519)`).
    pub overlays: Vec<DrawItem>,
}

pub struct Frame<'a> {
    pub cam: &'a Camera,
    pub hand: Option<&'a HandPass>,
    pub sky: &'a Sky,
    /// Antes do terreno: céu e, com o olho abaixo de 128, as nuvens.
    pub sky_draws: &'a [SkyDraw],
    /// Chuva e neve (depois do sólido, antes do translúcido).
    pub weather_draws: &'a [SkyDraw],
    /// Depois de tudo: nuvens quando o olho está em 128 ou mais.
    pub late_draws: &'a [SkyDraw],
    pub models: &'a [DrawItem],
    /// Entidades com mistura aditiva `blendFunc(SRC_ALPHA, ONE)` (raio, brilho do TNT): sem escrita de profundidade.
    pub additive: &'a [DrawItem],
    /// Rótulos de nome: fundo e texto fraco sem teste de profundidade (`disableDepth`), depois de tudo do mundo.
    pub overlay: &'a [DrawItem],
    /// Rótulos de nome: o texto claro com profundidade, depois de `overlay` (o fundo fica atrás das letras).
    pub labels: &'a [DrawItem],
    /// Itens de `models` (o próprio jogador em terceira pessoa) cuja parte opaca é desenhada de novo depois de
    /// `overlay`: o corpo cobre os textos sem profundidade que estão atrás dele (hologramas e nomes).
    pub front: std::ops::Range<usize>,
    /// Quantos itens do começo de `overlay` ficam atrás de `front` (o corpo os cobre); o resto vai por cima dele.
    pub overlay_far: usize,
    /// Partículas (`EffectRenderer`) por instância, na ordem: `translucent` = camada sem escrita de profundidade.
    pub particles: &'a crate::ParticleBatch,
    pub ui: &'a UiBatch,
    pub gui_scale: f32,
    pub crosshair: bool,
    /// Modelo 3D dentro de uma tela (jogador do inventário, livro do encantamento).
    pub gui_models: Option<&'a GuiModels>,
    /// Seções que a câmera alcança (`culling`); `None` desenha todas que passam no frustum e no alcance.
    pub visible: Option<&'a crate::SectionSet>,
    /// Retrovisor do LzTweaks na tela (a imagem do último `render_mirror`).
    pub rear_view: Option<crate::rearview::RearDraw>,
    /// Estado do jogo para os uniforms do shaderpack (só usado com um pack ligado).
    pub shader: Option<&'a crate::shaderpack::ShaderInputs>,
    /// Blur do LzTweaks: raio em pixels da janela do desfoque do mundo antes da GUI (0 = nenhum).
    pub blur: f32,
    /// Opção "Distância LOD": com ela, o terreno de perto desenha as colunas da máscara e o de longe o resto.
    pub far: Option<&'a FarFrame>,
    /// Clarão de uma explosão (mod Explosões) iluminando o terreno, as entidades e as partículas comuns.
    pub luz: Option<LuzPontual>,
    /// Buracos negros (mod Buraco negro) entortando o mundo na tela; vazio = o passe não roda.
    pub lentes: &'a [crate::lente::Lente],
    /// Animações de abate do LzTweaks (vidro, poeira, glitch, supernova): desenhadas antes da mão.
    pub abate: Option<&'a crate::abate::AbateLote>,
}

/// Luz pontual do quadro: some no `raio` (blocos), com a `cor` já vezes a força.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LuzPontual {
    pub pos: [f32; 3],
    pub raio: f32,
    pub cor: [f32; 3],
}

/// Terreno de longe no quadro.
#[derive(Clone, Copy)]
pub struct FarFrame {
    /// Coluna do jogador (centro da máscara).
    pub center: (i32, i32),
    /// Colunas que o terreno de perto desenha: bit `z * 65 + x` da grade 65 x 65 que começa em `center - 32`.
    pub mask: [u32; 136],
    /// Alcance do terreno de longe, em blocos.
    pub distance: f32,
}

impl FarFrame {
    pub fn new(center: (i32, i32), distance: f32) -> Self {
        Self { center, mask: [0; 136], distance }
    }

    pub fn set(&mut self, cx: i32, cz: i32) {
        let (x, z) = (cx - self.center.0 + 32, cz - self.center.1 + 32);
        if (0..65).contains(&x) && (0..65).contains(&z) {
            let i = (z * 65 + x) as usize;
            self.mask[i / 32] |= 1 << (i % 32);
        }
    }

    pub fn contains(&self, cx: i32, cz: i32) -> bool {
        let (x, z) = (cx - self.center.0 + 32, cz - self.center.1 + 32);
        if !(0..65).contains(&x) || !(0..65).contains(&z) {
            return false;
        }
        let i = (z * 65 + x) as usize;
        self.mask[i / 32] & (1 << (i % 32)) != 0
    }
}

/// Bloco do terreno de longe na GPU.
struct FarTile {
    /// Parte opaca e água (translúcida).
    parts: [Option<Part>; 2],
    min: Vec3,
    max: Vec3,
}


/// Geometria 3D desenhada no meio da GUI: entre os índices `0..at` e `at..` do `UiBatch`, com a própria
/// projeção (`proj`), profundidade limpa e, se houver, um `glViewport` em pixels da janela (x, y, w, h,
/// com y a partir de cima).
pub struct GuiModels {
    pub at: u32,
    pub proj: Mat4,
    pub viewport: Option<[f32; 4]>,
    pub models: Vec<DrawItem>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    fog_color: [f32; 4],
    fog: [f32; 4],
    camera: [f32; 4],
    screen: [f32; 4],
    lightmap: [[f32; 4]; 256],
    lod: [f32; 4],
    near_mask: [[u32; 4]; 34],
    luz_pos: [f32; 4],
    luz_cor: [f32; 4],
}

/// Uniforme por desenho do céu (um slot de 256 bytes cada).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ObjUniform {
    mvp: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    color: [f32; 4],
    fog: [f32; 4],
    flags: [f32; 4],
    _pad: [f32; 20],
}

const OBJ_SLOTS: usize = 64;

/// Bit do id de textura personalizada que pede mistura aditiva (`mc-client::mobs::ADDITIVE`).
pub const ADDITIVE: u32 = 1 << 30;
/// Bit do id de textura personalizada que pede transparência pontilhada (dithering): o alfa da cor do vértice é a
/// cobertura (255 = inteiro, 0 = some) e a matriz de Bayer 4x4 decide, pixel a pixel da tela, quem aparece. Não é
/// mistura: o pixel que aparece é opaco e escreve profundidade como qualquer peça. Os passes sem a versão
/// pontilhada (shaderpack) ignoram o bit e tratam o alfa como alfa comum.
pub const DITHER: u32 = 1 << 29;

fn is_dither(t: Tex) -> bool {
    matches!(t, Tex::Custom(id) if id & DITHER != 0)
}

/// Amostragem de uma textura personalizada.
#[derive(Clone, Copy)]
enum Filtro {
    Nearest,
    NearestClamp,
    LinearClamp,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct SkyKey {
    blend: SkyBlend,
    depth_test: bool,
    depth_write: bool,
    color_write: bool,
    cull: bool,
}

/// Uma camada de uma seção nos buffers grandes (`arena`).
#[derive(Clone, Copy)]
struct Part {
    v: crate::arena::Slice,
    i: crate::arena::Slice,
    /// Grupos por direção das faces (`mc_world::faces`): o desenho pula os de costas para o olho.
    faces: Option<mc_world::faces::Faces>,
}

/// Camadas da seção: SOLID, CUTOUT_MIPPED, CUTOUT e TRANSLUCENT.
#[derive(Default)]
struct SectionGpu {
    parts: [Option<Part>; 4],
    /// Cópia da camada TRANSLUCENT para reordenar os quads quando o olho anda (`resortTransparency`).
    ordem: Option<Box<crate::translucent_sort::Ordenavel>>,
}

/// `DrawIndexedIndirectArgs`: contagem, instâncias, primeiro índice, vértice base, primeira instância.
fn draw_args(p: &Part) -> [u32; 5] {
    [p.i.len, 1, p.i.start, p.v.start, 0]
}

/// Os desenhos de uma parte só com os grupos de faces que podem estar de frente para `olho` (o
/// `ModelQuadFacing` do Sodium); sem grupos ou sem olho, a parte inteira.
fn draw_args_olho(p: &Part, olho: Option<[f32; 3]>, out: &mut Vec<[u32; 5]>) {
    match (&p.faces, olho) {
        (Some(f), Some(olho)) => f.faixas(olho, |a, n| out.push([n, 1, p.i.start + a, p.v.start, 0])),
        _ => out.push(draw_args(p)),
    }
}

/// Intervalo de uma geometria do quadro dentro do lote: índices a partir de `first`, vértices somados a `base`.
#[derive(Clone, Copy)]
struct FrameGeom {
    first: u32,
    base: i32,
    count: u32,
}

/// Vértices e índices de todas as geometrias dinâmicas do quadro, enviados de uma vez.
#[derive(Default)]
struct Lote {
    verts: Vec<Vertex>,
    indices: Vec<u32>,
}

impl Lote {
    /// Acrescenta a geometria ao lote; `None` se ela estiver vazia (como antes, nada é desenhado).
    fn push(&mut self, g: &Geometry) -> Option<FrameGeom> {
        if g.is_empty() {
            return None;
        }
        let geo = FrameGeom { first: self.indices.len() as u32, base: self.verts.len() as i32, count: g.indices.len() as u32 };
        self.verts.extend_from_slice(&g.vertices);
        self.indices.extend_from_slice(&g.indices);
        Some(geo)
    }

    fn push_all(&mut self, items: &[DrawItem]) -> Vec<(Tex, bool, FrameGeom)> {
        items.iter().filter_map(|m| self.push(&m.geo).map(|g| (m.tex, m.translucent, g))).collect()
    }
}

/// Tamanho mínimo dos buffers do quadro.
const FRAME_BUF_MIN: u64 = 64 * 1024;

/// Buffer que o quadro reaproveita: só é recriado (com o dobro do tamanho) quando o conteúdo não cabe.
struct FrameBuf {
    buf: wgpu::Buffer,
    cap: u64,
    usage: wgpu::BufferUsages,
}

impl FrameBuf {
    fn new(device: &wgpu::Device, usage: wgpu::BufferUsages) -> Self {
        Self { buf: Self::alloc(device, FRAME_BUF_MIN, usage), cap: FRAME_BUF_MIN, usage }
    }

    fn alloc(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor { label: Some("quadro"), size, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
    }

    /// Escreve `bytes` no começo do buffer, crescendo antes se não couber.
    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) {
        let need = bytes.len() as u64;
        if need == 0 {
            return;
        }
        if need > self.cap {
            self.cap = need.max(self.cap * 2);
            self.buf = Self::alloc(device, self.cap, self.usage);
        }
        queue.write_buffer(&self.buf, 0, bytes);
    }
}

/// Faixa (início e tamanho em bytes) de uma região do buffer de geometria do quadro.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Regiao {
    ini: u64,
    len: u64,
}

impl Regiao {
    /// A fatia do buffer, ou `None` se a região está vazia: `Buffer::slice` entra em pânico com faixa vazia.
    fn slice<'a>(&self, buf: &'a wgpu::Buffer) -> Option<wgpu::BufferSlice<'a>> {
        (self.len > 0).then(|| buf.slice(self.ini..self.ini + self.len))
    }
}

/// Onde cada geometria dinâmica do quadro caiu no `GeoBuf`. É local de `render` (o retrovisor reentra nele e
/// escreve a própria geometria), nunca estado do `Renderer`.
#[derive(Clone, Copy, Default)]
struct GeoQuadro {
    sky: Regiao,
    mesh_v: Regiao,
    mesh_i: Regiao,
    ui_v: Regiao,
    ui_i: Regiao,
    particulas: Regiao,
}

/// Cada região começa alinhada a 16 bytes (o wgpu pede 4 para vértice, índice e instância).
const GEO_ALINHA: u64 = 16;

/// Põe as regiões em sequência, cada uma alinhada; devolve as faixas e o tamanho total (múltiplo de 16).
fn dispor_regioes(tamanhos: [u64; 6]) -> ([Regiao; 6], u64) {
    let alinha = |n: u64| n.div_ceil(GEO_ALINHA) * GEO_ALINHA;
    let mut fim = 0;
    let regioes = tamanhos.map(|len| {
        let r = Regiao { ini: fim, len };
        fim = alinha(fim + len);
        r
    });
    (regioes, fim)
}

/// Copia cada fonte para a sua região de `dst`, só escrevendo e em ordem (a janela do `write_buffer_with` é
/// memória de escrita combinada: não se lê dela).
fn preencher_regioes(dst: &mut [u8], regioes: &[Regiao; 6], fontes: &[&[u8]; 6]) {
    for (r, src) in regioes.iter().zip(fontes) {
        dst[r.ini as usize..(r.ini + r.len) as usize].copy_from_slice(src);
    }
}

/// Um buffer só para a geometria dinâmica do quadro (céu, malhas, GUI, instâncias das partículas), escrito com
/// UM envio por quadro: cada `write_buffer` do wgpu cria um staging próprio, barreiras e uma cópia na GPU.
struct GeoBuf {
    buf: wgpu::Buffer,
    cap: u64,
    /// Reaproveitado pelo caminho sem janela mapeada (`write_buffer_with` devolveu `None`), para não alocar por quadro.
    reserva: Vec<u8>,
}

/// Nova capacidade do `GeoBuf`: a mesma se o total cabe, senão o dobro (ou o total, se o dobro não basta).
fn capacidade_geo(cap: u64, total: u64) -> u64 {
    if total > cap { total.max(cap * 2) } else { cap }
}

impl GeoBuf {
    fn new(device: &wgpu::Device) -> Self {
        Self { buf: Self::alloc(device, FRAME_BUF_MIN), cap: FRAME_BUF_MIN, reserva: Vec::new() }
    }

    fn alloc(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("geometria do quadro"),
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Cresce (ao dobro) se o total não couber, escreve as seis fontes numa só janela e devolve as faixas.
    /// Ordem: céu, vértices e índices das malhas, vértices e índices da GUI, instâncias das partículas.
    fn enviar(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, fontes: [&[u8]; 6]) -> GeoQuadro {
        let (regioes, total) = dispor_regioes(fontes.map(|s| s.len() as u64));
        let [sky, mesh_v, mesh_i, ui_v, ui_i, particulas] = regioes;
        let geo = GeoQuadro { sky, mesh_v, mesh_i, ui_v, ui_i, particulas };
        let Some(tam) = wgpu::BufferSize::new(total) else { return geo };
        let cap = capacidade_geo(self.cap, total);
        if cap != self.cap {
            self.cap = cap;
            self.buf = Self::alloc(device, self.cap);
        }
        match queue.write_buffer_with(&self.buf, 0, tam) {
            Some(mut janela) => preencher_regioes(&mut janela, &regioes, &fontes),
            None => {
                self.reserva.clear();
                self.reserva.resize(total as usize, 0);
                preencher_regioes(&mut self.reserva, &regioes, &fontes);
                queue.write_buffer(&self.buf, 0, &self.reserva);
            }
        }
        geo
    }
}

struct CustomTex {
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    hand_bind_group: wgpu::BindGroup,
    gui_bind_group: wgpu::BindGroup,
    size: (u32, u32),
}

/// Tamanho (px) do atlas da GUI a partir do RGBA: `UI_SIZE` x `UI_H` vezes o fator de escala HD.
fn ui_dims(rgba: &[u8]) -> (u32, u32) {
    let k = ((rgba.len() / 4) as f64 / (UI_SIZE as f64 * UI_H as f64)).sqrt().round().max(1.0) as u32;
    (UI_SIZE * k, UI_H * k)
}

fn make_texture(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, w: u32, h: u32, levels: &[Vec<u8>], tex_format: wgpu::TextureFormat) -> wgpu::Texture {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: tex_format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, data) in levels.iter().enumerate() {
        let (lw, lh) = ((w >> level).max(1), (h >> level).max(1));
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &t, mip_level: level as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * lw), rows_per_image: Some(lh) },
            wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
        );
    }
    t
}

/// A apresentação desde a última leitura ([`Renderer::tirar_info_tela`]), para o F3.
#[derive(Clone, Copy, Debug, Default)]
pub struct InfoTela {
    /// Taxa da tela recebida em [`Renderer::set_taxa_tela`].
    pub hz: Option<f32>,
    pub desacoplado: bool,
    /// Imagens entregues à tela (`present`).
    pub apresentados: u32,
    /// Tempo parado esperando uma imagem livre da tela, somado e o pior caso.
    pub espera_total: std::time::Duration,
    pub espera_max: std::time::Duration,
}

impl InfoTela {
    fn contar(&mut self, espera: std::time::Duration) {
        self.apresentados += 1;
        self.espera_total += espera;
        self.espera_max = self.espera_max.max(espera);
    }
}

/// Ritmo da cópia para a tela no modo desacoplado ([`Renderer::set_taxa_tela`]).
struct Desacoplado {
    /// Quando copiar o próximo quadro para a tela.
    proximo: std::time::Instant,
    /// Fim do quadro anterior (mede quanto dura um quadro).
    ultimo: std::time::Instant,
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    /// Alvo fora da tela. `MINE_RS_FORA_DA_TELA` ([`Renderer::sem_tela`]): na GPU de alto desempenho, sem
    /// apresentar (benchmark no display escondido com a GPU de verdade). No modo desacoplado o quadro também é
    /// desenhado aqui. `None` = desenha no surface da janela.
    offscreen: Option<wgpu::Texture>,
    /// `MINE_RS_FORA_DA_TELA`: não há superfície, só o `offscreen`.
    sem_tela: bool,
    /// Android com VSync OFF: o Android não entrega à tela mais quadros que a taxa dela e segura o jogo esperando
    /// uma imagem livre do swapchain (120 FPS num celular de 120 Hz mesmo em `Mailbox`). Aqui o jogo desenha no
    /// `offscreen` sem esperar e copia o quadro mais novo para a superfície uma vez por atualização da tela.
    desacoplado: Option<Desacoplado>,
    /// A superfície aceita receber a cópia (`COPY_DST`); condição do modo desacoplado.
    sup_copy_dst: bool,
    /// A superfície deixa copiar dela (`COPY_SRC`, o vidro da GUI).
    sup_copy_src: bool,
    vsync: bool,
    /// Período de atualização da tela ([`Renderer::set_taxa_tela`]); sem ele o modo desacoplado não liga.
    periodo_tela: Option<std::time::Duration>,
    info_tela: InfoTela,
    /// Espera pela imagem da tela no quadro em curso (modo direto).
    espera_tela: std::time::Duration,
    /// Envios ainda na GPU no modo fora da tela: no máximo 2, como o `desired_maximum_frame_latency`.
    inflight: std::collections::VecDeque<wgpu::SubmissionIndex>,
    /// Teste no modo fora da tela: o próximo quadro é lido da GPU e salvo neste PNG.
    pub pedido_print: Option<std::path::PathBuf>,
    /// Tempo do último `render` parado esperando a GPU (textura do surface ou envio antigo), para o perfil.
    pub espera_gpu: std::time::Duration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    depth: wgpu::TextureView,
    depth_tex: wgpu::Texture,
    cutout: wgpu::RenderPipeline,
    solid_blocks: wgpu::RenderPipeline,
    cutout_blocks: wgpu::RenderPipeline,
    cutout_nomip_blocks: wgpu::RenderPipeline,
    translucent_blocks: wgpu::RenderPipeline,
    translucent: wgpu::RenderPipeline,
    /// `blendFunc(1, 1)` das camadas de brilho (olhos, carga do creeper); id de textura com o bit `ADDITIVE`.
    additive: wgpu::RenderPipeline,
    /// As versões pontilhadas de `cutout` e `translucent`; id de textura com o bit `DITHER`.
    cutout_dither: wgpu::RenderPipeline,
    translucent_dither: wgpu::RenderPipeline,
    particles: crate::particle_pass::ParticlePass,
    particle_nodepth: wgpu::RenderPipeline,
    label_nodepth: wgpu::RenderPipeline,
    /// `blendFunc(770, 1)` com `doPolygonOffset(-3, -3)` (TNT, raio): `Frame.additive`.
    additive_alpha: wgpu::RenderPipeline,
    ui_pipeline: wgpu::RenderPipeline,
    ui_vignette: wgpu::RenderPipeline,
    /// Vidro líquido da GUI dos mods (`crate::glass`) e se a superfície pode ser copiada (sem isso, sem vidro).
    glass: crate::glass::GlassFx,
    /// Blur do LzTweaks atrás das telas (`crate::blur`).
    blur: crate::blur::BlurFx,
    /// Lente gravitacional do mod Buraco negro (passe de tela antes da mão).
    lente: crate::lente::LenteFx,
    abate: crate::abate::AbateFx,
    /// Regiões do glitch do quadro já projetadas (reaproveitado entre quadros).
    abate_telas: Vec<crate::abate::TelaPx>,
    /// Retrovisor do LzTweaks (`crate::rearview`) e se o quadro em curso é o dele.
    rear: crate::rearview::RearView,
    mirror_pass: bool,
    can_copy: bool,
    overlay: wgpu::RenderPipeline,
    globals: wgpu::Buffer,
    hand_globals: wgpu::Buffer,
    gui_globals: wgpu::Buffer,
    bgl: wgpu::BindGroupLayout,
    nearest: wgpu::Sampler,
    nearest_clamp: wgpu::Sampler,
    /// Filtro linear com a borda presa: sprites suaves feitos pelo cliente (`create_texture_smooth`).
    linear_clamp: wgpu::Sampler,
    mipmapped: wgpu::Sampler,
    /// Lado de cada tile do atlas de blocos (16 no jogo padrão).
    atlas_tile: u32,
    /// Fator de escala do atlas da GUI (1 = 2048 px; 2 e 4 para pacotes HD).
    ui_scale: u32,
    /// Sobe a cada troca do atlas da GUI (recarga de recursos): o que foi gravado depois precisa voltar.
    ui_generation: u32,
    blocks_bg: wgpu::BindGroup,
    blocks_hand_bg: wgpu::BindGroup,
    blocks_gui_bg: wgpu::BindGroup,
    blocks_tex: wgpu::Texture,
    ui_tex: wgpu::Texture,
    ui_format: wgpu::TextureFormat,
    ui_bg: wgpu::BindGroup,
    /// O atlas da GUI com os globais da mão (traços brancos na passada da mão: os eixos do F3).
    ui_hand_bg: wgpu::BindGroup,
    custom: HashMap<u32, CustomTex>,
    next_custom: u32,
    crosshair: wgpu::Buffer,
    /// Tamanho da tela e escala da GUI com que o `crosshair` foi gravado.
    crosshair_for: (u32, u32, u32),
    shader: wgpu::ShaderModule,
    sky_layout: wgpu::PipelineLayout,
    sky_pipes: HashMap<SkyKey, wgpu::RenderPipeline>,
    sky_bgs: HashMap<SkyTex, wgpu::BindGroup>,
    /// Texturas do céu para os gbuffers do shaderpack.
    sky_views: HashMap<SkyTex, wgpu::TextureView>,
    repeat: wgpu::Sampler,
    obj_buf: wgpu::Buffer,
    obj_bg: wgpu::BindGroup,
    /// Geometria dinâmica do quadro (entidades, partículas, mão, GUI): buffers persistentes e o lote da vez.
    geo_buf: GeoBuf,
    mesh_lote: Lote,
    sky_lote: Vec<SkyVertex>,
    sections: mc_world::Mapa<(i32, i32, i32), SectionGpu>,
    far_tiles: HashMap<(i32, i32), FarTile>,
    far_blocks: wgpu::RenderPipeline,
    far_water_blocks: wgpu::RenderPipeline,
    /// Vértices e índices de todas as seções, e os argumentos dos desenhos indiretos do quadro.
    sec_vb: crate::arena::Pool,
    sec_ib: crate::arena::Pool,
    /// Rascunhos da reordenação dos translúcidos, reaproveitados entre quadros.
    ordem_tmp: (crate::translucent_sort::Rascunho, Vec<((i32, i32, i32), f32)>),
    indirect: FrameBuf,
    /// `Features::MULTI_DRAW_INDIRECT`: uma camada inteira num comando; sem ele, um `draw_indexed` por seção.
    multi_draw: bool,
    pub adapter_name: String,
    /// O que o F3 mostra no lugar de `GL_VENDOR`/`GL_RENDERER`/`GL_VERSION`.
    pub adapter_info: wgpu::AdapterInfo,
    /// Sobe a cada `surface.configure` (Android/GL: o jogo reaplica o swap interval 0 depois de cada um).
    pub configuracoes: u64,
    /// Seções com malha desenhadas no último quadro (o `C:` do F3).
    pub drawn_sections: std::cell::Cell<usize>,
    present_modes: Vec<wgpu::PresentMode>,
    /// Shaderpack ligado (`crate::shaderpack`): o mundo vai para `scene` e o pack desenha na tela.
    shaderpack: Option<crate::shaderpack::PostGpu>,
    /// O pack foi desligado por erro do wgpu (o cliente refaz as malhas e mostra no log).
    pub shaderpack_failed: bool,
    /// `Features::RG11B10UFLOAT_RENDERABLE` (formato R11F_G11F_B10F dos packs).
    rg11b10: bool,
    /// Tempo de GPU por etapa (`crate::gpu_tempo`); `None` sem timestamps dentro dos passes (GL).
    gpu: Option<crate::gpu_tempo::GpuTempo>,
    /// Tempo de CPU por etapa do `render` (`crate::cpu_tempo`), ligado pelo jogo quando mede.
    pub cpu: crate::cpu_tempo::CpuTempo,
    /// Texturas animadas que mudaram desde o último quadro, enviadas juntas no começo do próximo.
    anim: AnimUpload,
}

/// Uma região de `AnimUpload::dados` copiada para um nível do atlas de blocos.
struct AnimCopia {
    offset: u64,
    /// Bytes por linha no buffer (múltiplo de `COPY_BYTES_PER_ROW_ALIGNMENT`).
    row: u32,
    level: u32,
    x: u32,
    y: u32,
    size: u32,
}

/// `TextureUtil.uploadTextureMipmap` das texturas animadas, em lote: os níveis de todos os tiles que mudaram vão
/// para um buffer só e viram cópias no começo do quadro. Um `write_texture` por nível criava um buffer de envio
/// para cada um (~130 por tick com um pacote 32x e mipmaps).
#[derive(Default)]
struct AnimUpload {
    buf: Option<wgpu::Buffer>,
    dados: Vec<u8>,
    /// (tile, primeira cópia dele em `copias`).
    tiles: Vec<(u16, usize)>,
    copias: Vec<AnimCopia>,
}

impl AnimUpload {
    /// Guarda os níveis de `tile`. O mesmo tile duas vezes antes do quadro (dois ticks) fica só com a última imagem.
    /// Níveis que o atlas não tem (`levels_atlas`) ou com tamanho errado são ignorados.
    fn gravar(&mut self, tile: u16, levels: &[Vec<u8>], atlas_tile: u32, levels_atlas: u32) {
        if levels.is_empty() {
            return;
        }
        let first = match self.tiles.iter().find(|t| t.0 == tile) {
            Some(&(_, first)) => first,
            None => {
                let first = self.copias.len();
                self.tiles.push((tile, first));
                for level in 0..(levels.len() as u32).min(levels_atlas) {
                    let (x, y, size) = crate::anim::tile_rect(tile, level, atlas_tile);
                    let row = (4 * size).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
                    let offset = self.dados.len() as u64;
                    self.dados.resize(self.dados.len() + (row * size) as usize, 0);
                    self.copias.push(AnimCopia { offset, row, level, x, y, size });
                }
                first
            }
        };
        let end = self.tiles.iter().find(|t| t.1 > first).map_or(self.copias.len(), |t| t.1);
        for (c, rgba) in self.copias[first..end].iter().zip(levels) {
            let line = (4 * c.size) as usize;
            if rgba.len() < line * c.size as usize {
                continue;
            }
            for (r, src) in rgba.chunks_exact(line).take(c.size as usize).enumerate() {
                let at = c.offset as usize + r * c.row as usize;
                self.dados[at..at + line].copy_from_slice(src);
            }
        }
    }

    /// Um `write_buffer` e as cópias para o atlas, no começo do encoder do quadro (antes de qualquer desenho).
    fn enviar(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, atlas: &wgpu::Texture) {
        if self.copias.is_empty() {
            return;
        }
        let need = self.dados.len() as u64;
        if self.buf.as_ref().is_none_or(|b| b.size() < need) {
            self.buf = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("texturas animadas"),
                size: need.next_power_of_two(),
                usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let buf = self.buf.as_ref().unwrap();
        queue.write_buffer(buf, 0, &self.dados);
        for c in &self.copias {
            enc.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo { buffer: buf, layout: wgpu::TexelCopyBufferLayout { offset: c.offset, bytes_per_row: Some(c.row), rows_per_image: Some(c.size) } },
                wgpu::TexelCopyTextureInfo { texture: atlas, mip_level: c.level, origin: wgpu::Origin3d { x: c.x, y: c.y, z: 0 }, aspect: wgpu::TextureAspect::All },
                wgpu::Extent3d { width: c.size, height: c.size, depth_or_array_layers: 1 },
            );
        }
        self.dados.clear();
        self.tiles.clear();
        self.copias.clear();
    }
}

/// `sampled`: com shaderpack a profundidade também é lida (depthtex0) e copiada (depthtex1). Sem ele fica só
/// anexo, para o driver poder comprimir.
fn create_depth(device: &wgpu::Device, w: u32, h: u32, sampled: bool) -> (wgpu::Texture, wgpu::TextureView) {
    let t = device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: if sampled {
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC
            } else {
                wgpu::TextureUsages::RENDER_ATTACHMENT
            },
            view_formats: &[],
        });
    let v = t.create_view(&Default::default());
    (t, v)
}

/// Lado da mira em pixels de GUI e o deslocamento até o centro (`drawTexturedModalRect(i / 2 - 7, j / 2 - 7, 0, 0, 16, 16)`).
const CROSSHAIR_SIZE: u32 = 16;
const CROSSHAIR_HALF: i32 = 7;

/// Mistura de cada `SkyBlend`: as do jogo com o alfa separado (`tryBlendFuncSeparate(..., 1, 0)`); as outras do
/// `Blender` do OptiFine com `blendFunc` (o alfa com os mesmos fatores da cor). O `alpha` e o `add` das camadas
/// usam as do jogo: só o alfa do alvo, que não aparece, difere.
fn sky_blend_state(b: SkyBlend) -> Option<wgpu::BlendState> {
    use wgpu::BlendFactor as F;
    let add = |src_factor, dst_factor| wgpu::BlendComponent { src_factor, dst_factor, operation: wgpu::BlendOperation::Add };
    let separate = |src, dst| Some(wgpu::BlendState { color: add(src, dst), alpha: add(F::One, F::Zero) });
    let same = |src, dst| Some(wgpu::BlendState { color: add(src, dst), alpha: add(src, dst) });
    match b {
        SkyBlend::Opaque => None,
        SkyBlend::Alpha => separate(F::SrcAlpha, F::OneMinusSrcAlpha),
        SkyBlend::Additive => separate(F::SrcAlpha, F::One),
        SkyBlend::Subtract => same(F::OneMinusDst, F::Zero),
        SkyBlend::Multiply => same(F::Dst, F::OneMinusSrcAlpha),
        SkyBlend::Dodge => same(F::One, F::One),
        SkyBlend::Burn => same(F::Zero, F::OneMinusSrc),
        SkyBlend::Screen => same(F::One, F::OneMinusSrc),
        SkyBlend::Overlay => same(F::Dst, F::Src),
    }
}

/// Mira de `GuiIngame.renderGameOverlay`: o quadro 16x16 do canto (0, 0) do `gui/icons` em
/// `(i / 2 - 7, j / 2 - 7)` pixels de GUI, com `i`, `j` do `ScaledResolution` (teto de tela / escala).
/// Devolve dois triângulos em clip (x, y) com a UV no atlas da GUI (`ui::ICONS`).
fn crosshair_vertices(w: u32, h: u32, scale: f32) -> [[f32; 4]; 6] {
    let s = scale.max(1.0);
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let (gw, gh) = ((w / s).ceil() as i32, (h / s).ceil() as i32);
    let (x0, y0) = ((gw / 2 - CROSSHAIR_HALF) as f32 * s, (gh / 2 - CROSSHAIR_HALF) as f32 * s);
    let side = CROSSHAIR_SIZE as f32 * s;
    let clip = |x: f32, y: f32| [x / w * 2.0 - 1.0, 1.0 - y / h * 2.0];
    let (ou, ov) = crate::ui::ICONS;
    let (u0, v0) = (ou as f32 / UI_SIZE as f32, ov as f32 / UI_H as f32);
    let (u1, v1) = ((ou + CROSSHAIR_SIZE) as f32 / UI_SIZE as f32, (ov + CROSSHAIR_SIZE) as f32 / UI_H as f32);
    let v = |x: f32, y: f32, u: f32, t: f32| {
        let [cx, cy] = clip(x, y);
        [cx, cy, u, t]
    };
    let (a, b, c, d) = (v(x0, y0, u0, v0), v(x0 + side, y0, u1, v0), v(x0 + side, y0 + side, u1, v1), v(x0, y0 + side, u0, v1));
    [a, b, c, a, c, d]
}

/// Planos do frustum (clip z de 0 a w).
fn frustum_planes(m: &Mat4) -> [Vec4; 5] {
    let r = [m.row(0), m.row(1), m.row(2), m.row(3)];
    [r[3] + r[0], r[3] - r[0], r[3] + r[1], r[3] - r[1], r[2]]
}

/// Caixa dentro do frustum (ou tocando as faces dos planos).
pub fn aabb_visible(planes: &[Vec4; 5], min: Vec3, max: Vec3) -> bool {
    planes.iter().all(|p| {
        let v = Vec3::new(
            if p.x >= 0.0 { max.x } else { min.x },
            if p.y >= 0.0 { max.y } else { min.y },
            if p.z >= 0.0 { max.z } else { min.z },
        );
        p.truncate().dot(v) + p.w >= 0.0
    })
}

/// Formato da superfície e da vista em que tudo é desenhado. Com vistas de outro formato: o sRGB da lista, com a
/// vista sem sRGB. Sem elas: um formato sem sRGB nos dois; se a superfície só tiver sRGB, a vista é ela mesma
/// (cores mais claras, mas o jogo abre em vez de fechar no `configure`).
fn surface_formats(formats: &[wgpu::TextureFormat], view_formats_ok: bool) -> (wgpu::TextureFormat, wgpu::TextureFormat) {
    let first = formats.first().copied().unwrap_or(wgpu::TextureFormat::Bgra8Unorm);
    if view_formats_ok {
        let f = formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(first);
        return (f, f.remove_srgb_suffix());
    }
    let f = formats.iter().copied().find(|f| !f.is_srgb()).unwrap_or(first);
    (f, f)
}

/// Alvo do modo fora da tela: mesmo formato e tamanho do surface.
fn create_offscreen(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("fora_da_tela"),
        size: wgpu::Extent3d { width: config.width.max(1), height: config.height.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: config.format,
        // COPY_SRC: a captura dos testes (`pedido_print`) lê a imagem de volta da GPU.
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &config.view_formats,
    })
}

impl Renderer {
    pub async fn new(window: Arc<Window>, atlas: &AtlasImage, ui_rgba: &[u8]) -> Result<Self, String> {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            // DX12: Windows (fora dele a flag não acha adaptador). `WGPU_BACKEND=vulkan|dx12|gl` força um.
            backends: wgpu::Backends::from_env().unwrap_or(wgpu::Backends::VULKAN | wgpu::Backends::GL | wgpu::Backends::DX12),
            ..Default::default()
        });
        let surface = instance.create_surface(window).map_err(|e| e.to_string())?;
        let offscreen = std::env::var_os("MINE_RS_FORA_DA_TELA").is_some();
        let sem_tela = offscreen;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: if offscreen { None } else { Some(&surface) },
                force_fallback_adapter: false,
            })
            .await
            .ok_or("nenhuma GPU compatível")?;
        let info = adapter.get_info();
        let rg11b10 = adapter.features().contains(wgpu::Features::RG11B10UFLOAT_RENDERABLE);
        let adapter_name = format!("{} ({:?})", info.name, info.backend);
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("mc"),
                    required_features: adapter.features() & (wgpu::Features::MULTI_DRAW_INDIRECT | wgpu::Features::RG11B10UFLOAT_RENDERABLE | crate::gpu_tempo::FEATURES),
                    // Buffers das seções do tamanho que a GPU aceitar (o padrão é 256 MB). Os shaderpacks
                    // gravam até 8 buffers por passe e usam muitas texturas e varyings.
                    required_limits: {
                        let a = adapter.limits();
                        wgpu::Limits {
                            max_buffer_size: a.max_buffer_size,
                            max_color_attachments: a.max_color_attachments,
                            max_color_attachment_bytes_per_sample: a.max_color_attachment_bytes_per_sample,
                            max_sampled_textures_per_shader_stage: a.max_sampled_textures_per_shader_stage,
                            max_samplers_per_shader_stage: a.max_samplers_per_shader_stage,
                            max_inter_stage_shader_components: a.max_inter_stage_shader_components,
                            max_uniform_buffer_binding_size: a.max_uniform_buffer_binding_size,
                            max_vertex_attributes: a.max_vertex_attributes,
                            ..wgpu::Limits::downlevel_defaults().using_resolution(a)
                        }
                    },
                    memory_hints: wgpu::MemoryHints::Performance,
                },
                None,
            )
            .await
            .map_err(|e| e.to_string())?;

        let caps = if offscreen {
            wgpu::SurfaceCapabilities {
                formats: vec![wgpu::TextureFormat::Rgba8UnormSrgb, wgpu::TextureFormat::Rgba8Unorm],
                present_modes: vec![wgpu::PresentMode::Immediate],
                alpha_modes: vec![wgpu::CompositeAlphaMode::Opaque],
                usages: wgpu::TextureUsages::RENDER_ATTACHMENT,
            }
        } else {
            surface.get_capabilities(&adapter)
        };
        // Tudo é desenhado pela vista sem sRGB (`ui_format`, gama como no Java). Sem `SURFACE_VIEW_FORMATS` (GL) a
        // superfície não aceita outra vista: usa direto um formato sem sRGB, que dá os mesmos bytes na tela.
        let flags = adapter.get_downlevel_capabilities().flags;
        let view_formats_ok = flags.contains(if offscreen { wgpu::DownlevelFlags::VIEW_FORMATS } else { wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS });
        let (format, ui_format) = surface_formats(&caps.formats, view_formats_ok);
        // COPY_SRC quando a superfície deixa: o vidro da GUI copia o quadro para desfocar.
        let can_copy = offscreen || caps.usages.contains(wgpu::TextureUsages::COPY_SRC);
        let sup_copy_src = !offscreen && caps.usages.contains(wgpu::TextureUsages::COPY_SRC);
        // MINE_RS_TETO_TELA=1: desliga o modo desacoplado (volta a desenhar direto na superfície).
        let sup_copy_dst = cfg!(target_os = "android")
            && !offscreen
            && caps.usages.contains(wgpu::TextureUsages::COPY_DST)
            && std::env::var_os("MINE_RS_TETO_TELA").is_none();
        let config = wgpu::SurfaceConfiguration {
            usage: {
                let mut u = wgpu::TextureUsages::RENDER_ATTACHMENT;
                if sup_copy_src {
                    u |= wgpu::TextureUsages::COPY_SRC;
                }
                if sup_copy_dst {
                    u |= wgpu::TextureUsages::COPY_DST;
                }
                u
            },
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            // Sem vsync (como o lzofseven Java) e sem bloquear com a janela coberta.
            present_mode: [wgpu::PresentMode::Mailbox, wgpu::PresentMode::Immediate]
                .into_iter()
                .find(|m| caps.present_modes.contains(m))
                .unwrap_or(wgpu::PresentMode::Fifo),
            alpha_mode: caps.alpha_modes[0],
            view_formats: if ui_format != format { vec![ui_format] } else { vec![] },
            desired_maximum_frame_latency: 2,
        };
        let offscreen = if offscreen {
            Some(create_offscreen(&device, &config))
        } else {
            surface.configure(&device, &config);
            None
        };
        let (depth_tex, depth) = create_depth(&device, config.width, config.height, false);

        let blocks_tex = make_texture(&device, &queue, "atlas", atlas.size, atlas.size, &atlas.levels, wgpu::TextureFormat::Rgba8Unorm);
        let (ui_w, ui_h) = ui_dims(ui_rgba);
        let ui_tex = make_texture(&device, &queue, "ui", ui_w, ui_h, &[ui_rgba.to_vec()], wgpu::TextureFormat::Rgba8Unorm);

        let mipmapped = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("blocos"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // GL_REPEAT é o padrão do OpenGL para as texturas de entidade (o raio do guardião passa de 0..1).
        let nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nearest"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });
        // `"clamp": true` no .mcmeta (`misc/shadow`): GL_CLAMP, para a sombra não se repetir fora do bloco.
        let nearest_clamp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nearest_clamp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let linear_clamp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear_clamp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let globals_buffer = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<Globals>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let globals = globals_buffer("globals");
        let hand_globals = globals_buffer("globals da mão");
        let gui_globals = globals_buffer("globals dos modelos da GUI");
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bind_with = |g: &wgpu::Buffer, t: &wgpu::Texture, s: &wgpu::Sampler| {
            let view = t.create_view(&Default::default());
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: g.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(s) },
                ],
            })
        };
        let bind = |t: &wgpu::Texture, s: &wgpu::Sampler| bind_with(&globals, t, s);
        let blocks_bg = bind(&blocks_tex, &mipmapped);
        let blocks_hand_bg = bind_with(&hand_globals, &blocks_tex, &nearest);
        let blocks_gui_bg = bind_with(&gui_globals, &blocks_tex, &nearest);
        let ui_bg = bind(&ui_tex, &nearest);
        let ui_hand_bg = bind_with(&hand_globals, &ui_tex, &nearest);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("mc"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("world"), bind_group_layouts: &[&bgl], push_constant_ranges: &[] });
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Unorm8x4, 3 => Unorm8x4],
        };
        let ui_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<UiVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4],
        };
        let depth_state = |write: bool, compare: wgpu::CompareFunction| wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: write,
            depth_compare: compare,
            stencil: Default::default(),
            bias: Default::default(),
        };
        let pipeline_cull = |target: wgpu::TextureFormat,
                             vs: &str,
                             fs: &str,
                             buffers: &[wgpu::VertexBufferLayout],
                             blend: Option<wgpu::BlendState>,
                             depth: Option<wgpu::DepthStencilState>,
                             cull_mode: Option<wgpu::Face>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &shader, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: target, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: wgpu::PrimitiveState { cull_mode, ..Default::default() },
                depth_stencil: depth,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let pipeline_for = |target: wgpu::TextureFormat, vs: &str, fs: &str, buffers: &[wgpu::VertexBufferLayout], blend: Option<wgpu::BlendState>, depth: Option<wgpu::DepthStencilState>| {
            pipeline_cull(target, vs, fs, buffers, blend, depth, None)
        };
        // Camadas do terreno: `GlStateManager.enableCull` no renderWorldPass (faces de costas não aparecem).
        let terrain = |fs: &str, buffers: &[wgpu::VertexBufferLayout], blend: Option<wgpu::BlendState>, depth: wgpu::DepthStencilState| {
            pipeline_cull(ui_format, "vs_main", fs, buffers, blend, Some(depth), Some(wgpu::Face::Back))
        };
        // O mundo também é desenhado em espaço gama (alvo sem sRGB), como o OpenGL fixo.
        let pipeline = |vs: &str, fs: &str, buffers: &[wgpu::VertexBufferLayout], blend: Option<wgpu::BlendState>, depth: wgpu::DepthStencilState| {
            pipeline_for(ui_format, vs, fs, buffers, blend, Some(depth))
        };
        let always = wgpu::CompareFunction::Always;
        let cutout = pipeline("vs_main", "fs_cutout", &[vertex_layout.clone()], None, depth_state(true, wgpu::CompareFunction::LessEqual));
        let solid_blocks = terrain("fs_solid_block", &[vertex_layout.clone()], None, depth_state(true, wgpu::CompareFunction::LessEqual));
        let far_blocks = terrain("fs_far", &[vertex_layout.clone()], None, depth_state(true, wgpu::CompareFunction::LessEqual));
        let far_water_blocks = terrain("fs_far_water", &[vertex_layout.clone()], Some(wgpu::BlendState::ALPHA_BLENDING), depth_state(false, wgpu::CompareFunction::LessEqual));
        let cutout_blocks = terrain("fs_cutout_block", &[vertex_layout.clone()], None, depth_state(true, wgpu::CompareFunction::LessEqual));
        let cutout_nomip_blocks = terrain("fs_cutout_block_nomip", &[vertex_layout.clone()], None, depth_state(true, wgpu::CompareFunction::LessEqual));
        let translucent_blocks = terrain("fs_translucent", &[vertex_layout.clone()], Some(wgpu::BlendState::ALPHA_BLENDING), depth_state(false, wgpu::CompareFunction::LessEqual));
        let translucent = pipeline(
            "vs_main",
            "fs_translucent",
            &[vertex_layout.clone()],
            Some(wgpu::BlendState::ALPHA_BLENDING),
            depth_state(false, wgpu::CompareFunction::LessEqual),
        );
        let additive = pipeline(
            "vs_main",
            "fs_translucent",
            &[vertex_layout.clone()],
            Some(wgpu::BlendState {
                color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
                alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
            }),
            depth_state(false, wgpu::CompareFunction::LessEqual),
        );
        let cutout_dither = pipeline("vs_main", "fs_cutout_dither", &[vertex_layout.clone()], None, depth_state(true, wgpu::CompareFunction::LessEqual));
        let translucent_dither = pipeline(
            "vs_main",
            "fs_translucent_dither",
            &[vertex_layout.clone()],
            Some(wgpu::BlendState::ALPHA_BLENDING),
            depth_state(false, wgpu::CompareFunction::LessEqual),
        );
        let particles = crate::particle_pass::ParticlePass::new(&device, &format!("{SHADER}{}", crate::particle_pass::WGSL), &bgl, ui_format, DEPTH);
        let particle_nodepth = pipeline(
            "vs_main",
            "fs_particle",
            &[vertex_layout.clone()],
            Some(wgpu::BlendState::ALPHA_BLENDING),
            depth_state(false, wgpu::CompareFunction::LessEqual),
        );
        // `renderLivingLabel` com `disableDepth`: o fundo e o texto fraco aparecem através dos blocos.
        let label_nodepth = pipeline(
            "vs_main",
            "fs_particle",
            &[vertex_layout.clone()],
            Some(wgpu::BlendState::ALPHA_BLENDING),
            depth_state(false, wgpu::CompareFunction::Always),
        );
        // `blendFunc(770, 1)`: soma a cor vezes o alfa; o desvio de profundidade do `doPolygonOffset(-3, -3)` do TNT.
        let additive_alpha = pipeline(
            "vs_main",
            "fs_particle",
            &[vertex_layout.clone()],
            Some(wgpu::BlendState {
                color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
                alpha: wgpu::BlendComponent::OVER,
            }),
            wgpu::DepthStencilState { bias: wgpu::DepthBiasState { constant: -3, slope_scale: -3.0, clamp: 0.0 }, ..depth_state(false, wgpu::CompareFunction::LessEqual) },
        );
        let ui_pipeline = pipeline_for(ui_format, "vs_ui", "fs_ui", &[ui_layout.clone()], Some(wgpu::BlendState::ALPHA_BLENDING), None);
        // tryBlendFuncSeparate(0, 769, 1, 0): o fundo vezes 1 - cor da fonte; o alfa do alvo fica.
        let multiply = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::OneMinusSrc, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
        };
        let ui_vignette = pipeline_for(ui_format, "vs_ui", "fs_vignette", &[ui_layout], Some(multiply), None);

        // Mira de `GuiIngame`: `tryBlendFuncSeparate(775, 769, 1, 0)`, cor = (1 - fundo) x textura + fundo x (1 - textura).
        let invert = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::OneMinusDst,
            dst_factor: wgpu::BlendFactor::OneMinusSrc,
            operation: wgpu::BlendOperation::Add,
        };
        let overlay = pipeline(
            "vs_overlay",
            "fs_overlay",
            &[wgpu::VertexBufferLayout { array_stride: 16, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2] }],
            Some(wgpu::BlendState { color: invert, alpha: wgpu::BlendComponent::OVER }),
            depth_state(false, always),
        );
        let crosshair = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mira"),
            contents: bytemuck::cast_slice(&crosshair_vertices(config.width, config.height, 1.0)),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let crosshair_for = (config.width, config.height, 1.0f32.to_bits());

        let repeat = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("repeat"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });
        let obj_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("obj"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<ObjUniform>() as u64) },
                count: None,
            }],
        });
        let obj_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("obj"),
            size: (OBJ_SLOTS * std::mem::size_of::<ObjUniform>()) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let obj_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("obj"),
            layout: &obj_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &obj_buf, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<ObjUniform>() as u64) }),
            }],
        });
        let sky_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("sky"), bind_group_layouts: &[&bgl, &obj_bgl], push_constant_ranges: &[] });
        // Textura branca 1x1 para o que não tem textura.
        let white = make_texture(&device, &queue, "branco", 1, 1, &[vec![255, 255, 255, 255]], wgpu::TextureFormat::Rgba8Unorm);
        let mut sky_bgs = HashMap::new();
        sky_bgs.insert(SkyTex::White, bind(&white, &repeat));
        let mut sky_views = HashMap::new();
        sky_views.insert(SkyTex::White, white.create_view(&Default::default()));

        let sec_vb = crate::arena::Pool::new(&device, "secoes_v", std::mem::size_of::<Vertex>() as u64, wgpu::BufferUsages::VERTEX, 1 << 20, device.limits().max_buffer_size);
        let sec_ib = crate::arena::Pool::new(&device, "secoes_i", 4, wgpu::BufferUsages::INDEX, 3 << 19, device.limits().max_buffer_size);
        let indirect = FrameBuf::new(&device, wgpu::BufferUsages::INDIRECT);
        // MINE_RS_SEM_MDI=1 (benchmark): força um `draw_indexed` por seção para comparar com o indireto.
        let multi_draw = device.features().contains(wgpu::Features::MULTI_DRAW_INDIRECT) && std::env::var_os("MINE_RS_SEM_MDI").is_none();
        // O alvo fora da tela tem o formato da superfície (`create_offscreen`).
        let glass = crate::glass::GlassFx::new(&device, format, ui_format);
        let rear = crate::rearview::RearView::new(&device, ui_format);
        let blur = crate::blur::BlurFx::new(&device, format, ui_format);
        let lente = crate::lente::LenteFx::new(&device, format, ui_format);
        let abate = crate::abate::AbateFx::new(&device, &format!("{SHADER}{}", crate::abate::WGSL), &bgl, format, ui_format, DEPTH);
        let gpu = crate::gpu_tempo::GpuTempo::new(&device, &queue);
        Ok(Self {
            shader,
            sky_layout,
            sky_pipes: HashMap::new(),
            sky_bgs,
            sky_views,
            repeat,
            obj_buf,
            obj_bg,
            geo_buf: GeoBuf::new(&device),
            mesh_lote: Lote::default(),
            sky_lote: Vec::new(),
            surface,
            offscreen,
            sem_tela,
            desacoplado: None,
            sup_copy_dst,
            sup_copy_src,
            vsync: false,
            periodo_tela: None,
            info_tela: InfoTela::default(),
            espera_tela: std::time::Duration::ZERO,
            inflight: std::collections::VecDeque::new(),
            espera_gpu: std::time::Duration::ZERO,
            pedido_print: None,
            device,
            queue,
            config,
            depth,
            depth_tex,
            cutout,
            solid_blocks,
            cutout_blocks,
            cutout_nomip_blocks,
            translucent_blocks,
            translucent,
            additive,
            cutout_dither,
            translucent_dither,
            particles,
            particle_nodepth,
            label_nodepth,
            additive_alpha,
            ui_pipeline,
            ui_vignette,
            glass,
            blur,
            abate,
            abate_telas: Vec::new(),
            rear,
            mirror_pass: false,
            can_copy,
            lente,
            overlay,
            globals,
            hand_globals,
            gui_globals,
            bgl,
            nearest,
            nearest_clamp,
            linear_clamp,
            mipmapped,
            atlas_tile: atlas.tile,
            ui_scale: (ui_w / UI_SIZE).max(1),
            ui_generation: 0,
            blocks_bg,
            blocks_hand_bg,
            blocks_gui_bg,
            blocks_tex,
            ui_tex,
            ui_format,
            ui_bg,
            ui_hand_bg,
            custom: HashMap::new(),
            next_custom: 1,
            crosshair,
            crosshair_for,
            sections: Default::default(),
            ordem_tmp: Default::default(),
            far_tiles: HashMap::new(),
            far_blocks,
            far_water_blocks,
            sec_vb,
            sec_ib,
            indirect,
            multi_draw,
            adapter_name,
            adapter_info: info.clone(),
            configuracoes: 1,
            drawn_sections: std::cell::Cell::new(0),
            present_modes: caps.present_modes.clone(),
            shaderpack: None,
            shaderpack_failed: false,
            rg11b10,
            gpu,
            cpu: Default::default(),
            anim: AnimUpload::default(),
        })
    }

    /// Liga (`Some`) ou desliga o shaderpack. Devolve o nome e os programas que não compilaram.
    /// `block_names`: nomes de registro dos blocos do 1.8.9 e ids (para o `block.properties` do pack).
    pub fn set_shaderpack(&mut self, path: Option<&std::path::Path>, dimension: i32, block_names: &[(u16, &str)]) -> Result<(String, Vec<String>), String> {
        let Some(path) = path else {
            self.shaderpack = None;
            mc_world::mesh::SHADER_DATA.store(false, std::sync::atomic::Ordering::Relaxed);
            (self.depth_tex, self.depth) = create_depth(&self.device, self.config.width, self.config.height, false);
            return Ok((String::new(), Vec::new()));
        };
        let mut pack = crate::shaderpack::load_pack(path, dimension, self.rg11b10, block_names)?;
        let size = (self.config.width, self.config.height);
        // Um pack com erro de validação não derruba o jogo: o erro vai para o log e o pack é desligado no
        // próximo quadro (`PACK_FALHOU`).
        self.device.on_uncaptured_error(Box::new(|e| {
            eprintln!("shaderpack: erro do wgpu, pack desligado: {e}");
            PACK_FALHOU.store(true, std::sync::atomic::Ordering::Relaxed);
        }));
        let mut gpu = crate::shaderpack::PostGpu::new(&self.device, &self.queue, &pack, size, self.ui_format, self.ui_format)?;
        let mut errors = std::mem::take(&mut pack.errors);
        errors.extend(gpu.skipped.iter().cloned());
        let name = pack.name.clone();
        gpu.set_source(pack);
        // gbuffers: o terreno passa a levar normal e id do bloco (malhas novas; o cliente refaz as que já existem).
        mc_world::mesh::SHADER_DATA.store(gpu.has_gbuffers(), std::sync::atomic::Ordering::Relaxed);
        self.shaderpack = Some(gpu);
        (self.depth_tex, self.depth) = create_depth(&self.device, size.0, size.1, true);
        Ok((name, errors))
    }

    pub fn shaderpack_name(&self) -> Option<&str> {
        self.shaderpack.as_ref().map(|p| p.name.as_str())
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Modo de apresentação em uso (o F3 mostra: no Android diz se o VSync OFF virou `Mailbox` ou caiu no `Fifo`).
    /// Formato da superfície (F3).
    pub fn formato(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    pub fn present_mode(&self) -> wgpu::PresentMode {
        self.config.present_mode
    }

    /// O modo desacoplado está ligado (o F3 mostra junto do modo de apresentação).
    pub fn desacoplado(&self) -> bool {
        self.desacoplado.is_some()
    }

    /// Lê e zera os números da apresentação (o F3 lê uma vez por segundo).
    pub fn tirar_info_tela(&mut self) -> InfoTela {
        let hz = self.periodo_tela.map(|p| 1.0 / p.as_secs_f32());
        let i = std::mem::take(&mut self.info_tela);
        InfoTela { hz, desacoplado: self.desacoplado.is_some(), ..i }
    }

    /// Taxa de atualização da tela em Hz (Android: a maior que o aparelho oferece). `None` ou fora de 20..=1000
    /// desliga o modo desacoplado.
    pub fn set_taxa_tela(&mut self, hz: Option<f32>) {
        let p = hz.filter(|h| h.is_finite() && (20.0..=1000.0).contains(h)).map(|h| std::time::Duration::from_secs_f64(1.0 / h as f64));
        if p != self.periodo_tela {
            self.periodo_tela = p;
            self.ajustar_desacoplado();
        }
    }

    /// Liga o modo desacoplado com VSync OFF quando a superfície aceita a cópia e a taxa da tela é conhecida.
    fn ajustar_desacoplado(&mut self) {
        let on = !self.vsync && self.sup_copy_dst && self.periodo_tela.is_some() && !self.sem_tela;
        if on == self.desacoplado.is_some() {
            return;
        }
        if on {
            self.offscreen = Some(create_offscreen(&self.device, &self.config));
            let agora = std::time::Instant::now();
            self.desacoplado = Some(Desacoplado { proximo: agora, ultimo: agora });
        } else {
            self.offscreen = None;
            self.desacoplado = None;
        }
        self.can_copy = on || self.sup_copy_src;
        // Uma imagem a mais no swapchain: uma cópia adiantada não espera a tela liberar outra.
        self.config.desired_maximum_frame_latency = if on { 3 } else { 2 };
        self.configuracoes += 1;
        self.surface.configure(&self.device, &self.config);
    }

    /// Modo desacoplado: copia o `offscreen` (o quadro que acabou de ser enviado) para a superfície e apresenta,
    /// no máximo uma vez por atualização da tela. Os quadros entre uma cópia e outra não aparecem, mas a imagem
    /// mostrada é sempre a mais nova.
    fn apresentar_copia(&mut self) {
        let Some(periodo) = self.periodo_tela else { return };
        let Some(d) = &mut self.desacoplado else { return };
        let agora = std::time::Instant::now();
        let quadro = agora.saturating_duration_since(d.ultimo);
        d.ultimo = agora;
        // Copia no quadro mais perto da hora marcada (o seguinte já passaria dela).
        if agora + quadro / 2 < d.proximo {
            return;
        }
        let Some(tex) = &self.offscreen else { return };
        let fr = match self.surface.get_current_texture() {
            Ok(fr) => fr,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.configuracoes += 1;
                self.surface.configure(&self.device, &self.config);
                return;
            }
            Err(_) => return,
        };
        let esperou = agora.elapsed();
        self.espera_gpu += esperou;
        self.info_tela.contar(esperou);
        let s = fr.texture.size();
        let (w, h) = (s.width.min(tex.width()), s.height.min(tex.height()));
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("copia_tela") });
        enc.copy_texture_to_texture(tex.as_image_copy(), fr.texture.as_image_copy(), wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
        self.queue.submit([enc.finish()]);
        fr.present();
        let depois = std::time::Instant::now();
        // Um pouco mais rápido que a tela (nunca deixa uma atualização sem quadro novo); se a imagem demorou a sair, a
        // tela ainda não tinha liberado: recomeça a contagem a partir de agora.
        let passo = periodo.mul_f64(0.995);
        if let Some(d) = &mut self.desacoplado {
            let p = d.proximo + passo;
            d.proximo = if esperou > std::time::Duration::from_millis(2) || p < depois { depois + passo } else { p };
        }
    }

    /// Liga/desliga o vsync (`Display.setVSyncEnabled`): Fifo com, Mailbox/Immediate sem.
    pub fn set_vsync(&mut self, on: bool) {
        self.vsync = on;
        self.ajustar_desacoplado();
        let mode = if on {
            wgpu::PresentMode::Fifo
        } else {
            [wgpu::PresentMode::Mailbox, wgpu::PresentMode::Immediate]
                .into_iter()
                .find(|m| self.present_modes.contains(m))
                .unwrap_or(wgpu::PresentMode::Fifo)
        };
        if self.config.present_mode != mode && !self.sem_tela {
            self.config.present_mode = mode;
            { self.configuracoes += 1; self.surface.configure(&self.device, &self.config) };
        }
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        if let Some(t) = &mut self.offscreen {
            *t = create_offscreen(&self.device, &self.config);
        }
        if !self.sem_tela {
            self.configuracoes += 1;
            self.surface.configure(&self.device, &self.config);
        }
        (self.depth_tex, self.depth) = create_depth(&self.device, w, h, self.shaderpack.is_some());
        if let Some(p) = &mut self.shaderpack {
            p.resize(&self.device, (w, h));
        }
    }

    /// Regrava a mira só quando a tela ou a escala da GUI mudam.
    fn sync_crosshair(&mut self, scale: f32) {
        let key = (self.config.width, self.config.height, scale.to_bits());
        if key != self.crosshair_for {
            self.crosshair_for = key;
            self.queue.write_buffer(&self.crosshair, 0, bytemuck::cast_slice(&crosshair_vertices(key.0, key.1, scale)));
        }
    }

    /// Regrava um tile do atlas de blocos (todos os mipmaps), como `TextureUtil.uploadTextureMipmap` das texturas
    /// animadas. Vai para a GPU no começo do próximo quadro, junto com os outros tiles que mudaram.
    pub fn write_atlas_tile(&mut self, tile: u16, levels: &[Vec<u8>]) {
        self.anim.gravar(tile, levels, self.atlas_tile, self.blocks_tex.mip_level_count());
    }

    /// A GPU mede o tempo de cada etapa do quadro (timestamps)?
    pub fn gpu_disponivel(&self) -> bool {
        self.gpu.is_some()
    }

    /// Liga ou desliga a medição do tempo de GPU. Ligar zera as médias.
    pub fn medir_gpu(&mut self, ligado: bool) {
        if let Some(g) = &mut self.gpu {
            if ligado && !g.ligado {
                g.zerar();
            }
            g.ligado = ligado;
        }
    }

    /// Médias por etapa e o tempo de GPU de cada quadro desde que a medição foi ligada.
    pub fn gpu_resumo(&self) -> Option<crate::gpu_tempo::GpuResumo> {
        self.gpu.as_ref().filter(|g| g.ligado).map(|g| g.resumo())
    }

    /// Grava um retângulo RGBA no atlas da GUI (ícones, páginas da fonte). Coordenadas lógicas
    /// (a grade de `UI_SIZE`); com atlas HD a imagem é ampliada pelo fator de escala.
    pub fn write_ui(&mut self, x: u32, y: u32, w: u32, h: u32, rgba: &[u8]) {
        let k = self.ui_scale;
        let scaled;
        let (rgba, w, h) = if k > 1 {
            let (nw, nh) = (w * k, h * k);
            let mut out = Vec::with_capacity((nw * nh * 4) as usize);
            for py in 0..nh {
                for px in 0..nw {
                    let o = (((py / k) * w + px / k) * 4) as usize;
                    out.extend_from_slice(&rgba[o..o + 4]);
                }
            }
            scaled = out;
            (scaled.as_slice(), nw, nh)
        } else {
            (rgba, w, h)
        };
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.ui_tex, mip_level: 0, origin: wgpu::Origin3d { x: x * k, y: y * k, z: 0 }, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }

    /// Fator do atlas da GUI (px físicos por px lógico).
    pub fn ui_scale(&self) -> u32 {
        self.ui_scale
    }

    /// O vidro da GUI funciona nesta superfície.
    pub fn glass_available(&self) -> bool {
        self.can_copy
    }

    pub fn ui_generation(&self) -> u32 {
        self.ui_generation
    }

    /// Grava RGBA no atlas da GUI em px físicos (sem ampliar): `x, y` são lógicos, `w, h` físicos.
    pub fn write_ui_physical(&mut self, x: u32, y: u32, w: u32, h: u32, rgba: &[u8]) {
        let k = self.ui_scale;
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.ui_tex, mip_level: 0, origin: wgpu::Origin3d { x: x * k, y: y * k, z: 0 }, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }

    /// Troca os atlas de blocos e da GUI (recarga de recursos): refaz texturas e bind groups.
    pub fn replace_atlases(&mut self, atlas: &AtlasImage, ui_rgba: &[u8]) {
        if let Some(p) = &mut self.shaderpack {
            p.gb_invalidate();
        }
        let (ui_w, ui_h) = ui_dims(ui_rgba);
        self.blocks_tex = make_texture(&self.device, &self.queue, "atlas", atlas.size, atlas.size, &atlas.levels, wgpu::TextureFormat::Rgba8Unorm);
        self.ui_tex = make_texture(&self.device, &self.queue, "ui", ui_w, ui_h, &[ui_rgba.to_vec()], wgpu::TextureFormat::Rgba8Unorm);
        self.atlas_tile = atlas.tile;
        self.ui_scale = (ui_w / UI_SIZE).max(1);
        self.ui_generation += 1;
        let bind = |g: &wgpu::Buffer, t: &wgpu::Texture, s: &wgpu::Sampler| {
            let view = t.create_view(&Default::default());
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: g.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(s) },
                ],
            })
        };
        self.blocks_bg = bind(&self.globals, &self.blocks_tex, &self.mipmapped);
        self.blocks_hand_bg = bind(&self.hand_globals, &self.blocks_tex, &self.nearest);
        self.blocks_gui_bg = bind(&self.gui_globals, &self.blocks_tex, &self.nearest);
        self.ui_bg = bind(&self.globals, &self.ui_tex, &self.nearest);
        self.ui_hand_bg = bind(&self.hand_globals, &self.ui_tex, &self.nearest);
    }

    /// Tamanho de uma textura própria.
    pub fn custom_size(&self, id: u32) -> Option<(u32, u32)> {
        self.custom.get(&id).map(|t| t.size)
    }

    /// Regrava uma textura própria inteira (mesmo tamanho da criação).
    pub fn update_texture(&mut self, id: u32, rgba: &[u8]) {
        let Some(t) = self.custom.get(&id) else { return };
        let (w, h) = t.size;
        if rgba.len() != (w * h * 4) as usize {
            return;
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &t.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }

    /// Textura própria (skins, entidades). Devolve o id para usar em `Tex::Custom`.
    pub fn create_texture(&mut self, w: u32, h: u32, rgba: &[u8]) -> u32 {
        self.create_texture_clamp(w, h, rgba, false)
    }

    /// Como `create_texture`; `clamp` = `"clamp": true` do .mcmeta (a amostra não repete as bordas).
    pub fn create_texture_clamp(&mut self, w: u32, h: u32, rgba: &[u8], clamp: bool) -> u32 {
        self.create_texture_filtered(w, h, rgba, if clamp { Filtro::NearestClamp } else { Filtro::Nearest })
    }

    /// Textura de sprites suaves gerada pelo cliente (o brilho da Aura): filtro linear e borda presa, para o degradê
    /// não virar escada quando o sprite aparece maior que a textura.
    pub fn create_texture_smooth(&mut self, w: u32, h: u32, rgba: &[u8]) -> u32 {
        self.create_texture_filtered(w, h, rgba, Filtro::LinearClamp)
    }

    fn create_texture_filtered(&mut self, w: u32, h: u32, rgba: &[u8], filtro: Filtro) -> u32 {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("custom"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let view = texture.create_view(&Default::default());
        let sampler = match filtro {
            Filtro::Nearest => &self.nearest,
            Filtro::NearestClamp => &self.nearest_clamp,
            Filtro::LinearClamp => &self.linear_clamp,
        };
        let bind = |g: &wgpu::Buffer| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: g.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
                ],
            })
        };
        let (bind_group, hand_bind_group, gui_bind_group) = (bind(&self.globals), bind(&self.hand_globals), bind(&self.gui_globals));
        let id = self.next_custom;
        self.next_custom += 1;
        self.custom.insert(id, CustomTex { texture, bind_group, hand_bind_group, gui_bind_group, size: (w, h) });
        id
    }

    pub fn texture_size(&self, id: u32) -> Option<(u32, u32)> {
        self.custom.get(&id).map(|t| t.size)
    }

    pub fn remove_texture(&mut self, id: u32) {
        if let Some(p) = &mut self.shaderpack {
            p.gb_invalidate();
        }
        if let Some(t) = self.custom.remove(&id) {
            t.texture.destroy();
        }
    }

    /// Projeta as lentes do quadro e roda o passe da lente sobre o quadro (`frame` ou o alvo fora da tela).
    fn aplicar_lentes(&mut self, enc: &mut wgpu::CommandEncoder, f: &Frame, frame: &Option<wgpu::SurfaceTexture>, target: &wgpu::TextureView) {
        let tex = match (frame, &self.offscreen) {
            (Some(fr), _) => &fr.texture,
            (None, Some(t)) => t,
            (None, None) => return,
        };
        let (w, h) = (self.config.width.max(1), self.config.height.max(1));
        let vp = self.view_proj(f.cam);
        let foco = 1.0 / (f.cam.fov_deg.to_radians() * 0.5).tan();
        let mut tela = [crate::lente::LenteTela::default(); crate::lente::MAX_LENTES];
        let mut n = 0;
        for l in f.lentes {
            let Some(t) = crate::lente::projetar(&vp, foco, w as f32, h as f32, l) else { continue };
            if n < tela.len() {
                tela[n] = t;
                n += 1;
            } else if let Some(fraca) = tela.iter_mut().min_by(|a, b| a.lente.forca.total_cmp(&b.lente.forca)).filter(|m| m.lente.forca < t.lente.forca) {
                *fraca = t;
            }
        }
        if n == 0 {
            return;
        }
        self.lente.apply(&self.device, &self.queue, enc, tex, target, w, h, &tela[..n]);
        if let Some(g) = &self.gpu {
            g.marca_enc(enc, "lente");
        }
    }

    /// Projeção x visão da câmera.
    fn view_proj(&self, cam: &Camera) -> Mat4 {
        self.view_proj_to(cam, cam.view_distance)
    }

    fn view_proj_to(&self, cam: &Camera, distance: f32) -> Mat4 {
        let aspect = self.config.width as f32 / self.config.height as f32;
        // farPlaneDistance * sqrt(2), como o EntityRenderer.
        let far = distance * std::f32::consts::SQRT_2;
        let proj = Mat4::perspective_rh(cam.fov_deg.to_radians(), aspect, 0.05, far);
        let view = cam.view.unwrap_or_else(|| Mat4::look_to_rh(cam.eye, cam.forward(), Vec3::Y));
        proj * view
    }

    /// Planos do frustum da câmera (os de `render`), para o `culling` do cliente.
    pub fn cam_planes(&self, cam: &Camera) -> [Vec4; 5] {
        frustum_planes(&self.view_proj(cam))
    }

    /// Desenha uma geometria do lote do quadro; o `base` leva os índices até os vértices dela.
    fn draw_mesh<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, g: &FrameGeom, geo: &GeoQuadro) {
        let (Some(v), Some(i)) = (geo.mesh_v.slice(&self.geo_buf.buf), geo.mesh_i.slice(&self.geo_buf.buf)) else {
            // Geometria com contagem mas sem dados no lote: desencontro entre as faixas e `g.count`.
            debug_assert!(g.count == 0, "geometria do lote sem região de malha");
            return;
        };
        pass.set_vertex_buffer(0, v);
        pass.set_index_buffer(i, wgpu::IndexFormat::Uint32);
        pass.draw_indexed(g.first..g.first + g.count, g.base, 0..1);
    }

    pub fn upload(&mut self, key: (i32, i32, i32), mesh: MeshData) {
        self.remove(key);
        let mut s = SectionGpu::default();
        for (n, g) in [&mesh.opaque, &mesh.cutout_mipped, &mesh.cutout, &mesh.translucent].into_iter().enumerate() {
            if !g.is_empty() {
                s.parts[n] = self.put_part(g);
                if let (Some(p), Some(f)) = (s.parts[n].as_mut(), mesh.faces.get(n).copied().flatten()) {
                    p.faces = Some(f);
                }
            }
        }
        if s.parts[3].is_some() {
            s.ordem = crate::translucent_sort::Ordenavel::new(&mesh.translucent).map(Box::new);
        }
        if s.parts.iter().any(Option::is_some) {
            self.sections.insert(key, s);
        }
    }

    fn put_part(&mut self, g: &Geometry) -> Option<Part> {
        let v = self.sec_vb.put(&self.device, &self.queue, bytemuck::cast_slice(&g.vertices))?;
        match self.sec_ib.put(&self.device, &self.queue, bytemuck::cast_slice(&g.indices)) {
            Some(i) => Some(Part { v, i, faces: None }),
            None => {
                self.sec_vb.release(v);
                None
            }
        }
    }

    fn free_section(&mut self, s: SectionGpu) {
        for p in s.parts.into_iter().flatten() {
            self.sec_vb.release(p.v);
            self.sec_ib.release(p.i);
        }
    }

    /// Reordena de trás para a frente os quads translúcidos das seções mais perto cujo olho da última ordem
    /// ficou a mais de um bloco (`RenderGlobal.setupTerrain` + `resortTransparency`), escrevendo os índices no
    /// mesmo pedaço do buffer.
    fn reordenar_translucidos(&mut self, eye: Vec3) {
        use crate::translucent_sort::RESORT_POR_QUADRO;
        let (mut r, mut velhas) = std::mem::take(&mut self.ordem_tmp);
        velhas.clear();
        let centro = |k: &(i32, i32, i32)| Vec3::new(k.0 as f32 * 16.0 + 8.0, k.1 as f32 * 16.0 + 8.0, k.2 as f32 * 16.0 + 8.0);
        velhas.extend(
            self.sections
                .iter()
                .filter(|(_, s)| s.ordem.as_ref().is_some_and(|o| o.velha(eye)))
                .map(|(k, _)| (*k, centro(k).distance_squared(eye))),
        );
        if velhas.len() > RESORT_POR_QUADRO {
            velhas.select_nth_unstable_by(RESORT_POR_QUADRO, |a, b| a.1.total_cmp(&b.1));
            velhas.truncate(RESORT_POR_QUADRO);
        }
        for (k, _) in &velhas {
            let Some(s) = self.sections.get_mut(k) else { continue };
            let (Some(o), Some(p)) = (s.ordem.as_mut(), s.parts[3].as_ref()) else { continue };
            let out = o.ordenar(eye, &mut r);
            debug_assert_eq!(out.len() as u32, p.i.len);
            self.queue.write_buffer(&self.sec_ib.buf, p.i.start as u64 * 4, bytemuck::cast_slice(out));
        }
        self.ordem_tmp = (r, velhas);
    }

    pub fn remove(&mut self, key: (i32, i32, i32)) {
        if let Some(s) = self.sections.remove(&key) {
            self.free_section(s);
        }
    }

    pub fn remove_column(&mut self, cx: i32, cz: i32) {
        let keys: Vec<_> = self.sections.keys().filter(|k| (k.0, k.2) == (cx, cz)).copied().collect();
        for k in keys {
            self.remove(k);
        }
    }

    pub fn clear(&mut self) {
        let keys: Vec<_> = self.sections.keys().copied().collect();
        for k in keys {
            self.remove(k);
        }
    }

    pub fn section_count(&self) -> usize {
        self.sections.len()
    }

    /// Terreno de longe do bloco `key` (substitui o anterior; geometria vazia só remove).
    /// Terreno de longe do bloco `key`: parte opaca e água (substitui o anterior; tudo vazio só remove).
    pub fn upload_far(&mut self, key: (i32, i32), opaque: &Geometry, water: &Geometry) {
        self.remove_far(key);
        if opaque.is_empty() && water.is_empty() {
            return;
        }
        let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for v in opaque.vertices.iter().chain(&water.vertices) {
            let p = Vec3::from(v.pos);
            min = min.min(p);
            max = max.max(p);
        }
        let parts = [opaque, water].map(|g| if g.is_empty() { None } else { self.put_part(g) });
        if parts.iter().any(Option::is_some) {
            self.far_tiles.insert(key, FarTile { parts, min, max });
        }
    }

    pub fn remove_far(&mut self, key: (i32, i32)) {
        if let Some(t) = self.far_tiles.remove(&key) {
            for p in t.parts.into_iter().flatten() {
                self.sec_vb.release(p.v);
                self.sec_ib.release(p.i);
            }
        }
    }

    pub fn clear_far(&mut self) {
        let keys: Vec<_> = self.far_tiles.keys().copied().collect();
        for k in keys {
            self.remove_far(k);
        }
    }

    pub fn far_count(&self) -> usize {
        self.far_tiles.len()
    }

    /// Quadriláteros do terreno de longe na GPU (opaco + água), para o `[stats]`.
    pub fn far_quads(&self) -> usize {
        self.far_tiles.values().flat_map(|t| t.parts.iter().flatten()).map(|p| p.i.len as usize / 6).sum()
    }

    fn gui_bind_group(&self, t: Tex) -> Option<&wgpu::BindGroup> {
        match t {
            Tex::Blocks => Some(&self.blocks_gui_bg),
            Tex::Ui => None,
            Tex::Custom(id) => self.custom.get(&id).map(|c| &c.gui_bind_group),
        }
    }

    fn hand_bind_group(&self, t: Tex) -> Option<&wgpu::BindGroup> {
        match t {
            Tex::Blocks => Some(&self.blocks_hand_bg),
            Tex::Ui => Some(&self.ui_hand_bg),
            Tex::Custom(id) => self.custom.get(&id).map(|c| &c.hand_bind_group),
        }
    }

    /// Textura do céu (sol, lua, nuvens, céu do End, chuva e neve), com repetição e sem filtro.
    pub fn set_sky_texture(&mut self, tex: SkyTex, w: u32, h: u32, rgba: &[u8]) {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ceu"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let view = texture.create_view(&Default::default());
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.globals.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.repeat) },
            ],
        });
        self.sky_bgs.insert(tex, bg);
        self.sky_views.insert(tex, view);
    }

    /// Maior lado de textura que a GPU aceita.
    pub fn max_texture_dim(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    /// Solta as texturas das camadas do céu do pacote (antes de carregar as do pacote novo).
    pub fn clear_custom_sky_textures(&mut self) {
        let custom = |t: &SkyTex| matches!(t, SkyTex::Custom(_));
        self.sky_bgs.retain(|t, _| !custom(t));
        self.sky_views.retain(|t, _| !custom(t));
    }

    fn sky_pipeline(&mut self, k: SkyKey) {
        if self.sky_pipes.contains_key(&k) {
            return;
        }
        let blend = sky_blend_state(k.blend);
        let layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkyVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4],
        };
        let p = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ceu"),
            layout: Some(&self.sky_layout),
            vertex: wgpu::VertexState { module: &self.shader, entry_point: Some("vs_skygeo"), compilation_options: Default::default(), buffers: &[layout] },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some("fs_skygeo"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: self.ui_format,
                    blend,
                    write_mask: if k.color_write { wgpu::ColorWrites::ALL } else { wgpu::ColorWrites::empty() },
                })],
            }),
            // Mesma convenção do terreno: frente anti-horária, como o OpenGL.
            primitive: wgpu::PrimitiveState { cull_mode: k.cull.then_some(wgpu::Face::Back), ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: k.depth_write,
                depth_compare: if k.depth_test { wgpu::CompareFunction::LessEqual } else { wgpu::CompareFunction::Always },
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        self.sky_pipes.insert(k, p);
    }

    /// O passe das animações de abate sobre o mundo já pronto (com a profundidade dele), antes da mão.
    fn aplicar_abate(&mut self, enc: &mut wgpu::CommandEncoder, lote: &crate::abate::AbateLote, vp: &Mat4, frame: &Option<wgpu::SurfaceTexture>, target: &wgpu::TextureView) {
        let (w, h) = (self.config.width.max(1), self.config.height.max(1));
        let quadro = match (self.can_copy, frame, &self.offscreen) {
            (true, Some(fr), _) => Some(&fr.texture),
            (true, None, Some(t)) => Some(t),
            _ => None,
        };
        let mut telas = std::mem::take(&mut self.abate_telas);
        telas.clear();
        telas.extend(lote.telas.iter().filter_map(|t| crate::abate::projetar(vp, t, w as f32, h as f32, crate::abate::MARGEM_TELA)));
        // Os campos usados no fecho são emprestados separados do `abate` (que é `&mut`).
        let (blocks, ui, custom) = (&self.blocks_bg, &self.ui_bg, &self.custom);
        let grupo0 = |t: Tex| match t {
            Tex::Blocks => Some(blocks),
            Tex::Ui => Some(ui),
            Tex::Custom(id) => custom.get(&(id & !DITHER)).map(|c| &c.bind_group),
        };
        self.abate.desenhar(&self.device, &self.queue, enc, lote, &telas, quadro, target, &self.depth, (w, h), grupo0);
        self.abate_telas = telas;
        if let Some(g) = &self.gpu {
            g.marca_enc(enc, "abate");
        }
    }

    fn bind_group(&self, t: Tex) -> Option<&wgpu::BindGroup> {
        match t {
            Tex::Blocks => Some(&self.blocks_bg),
            Tex::Ui => Some(&self.ui_bg),
            Tex::Custom(id) => self.custom.get(&(id & !DITHER)).map(|c| &c.bind_group),
        }
    }

    /// `RearView.render`: o mundo de `f` (sem mão nem GUI) numa textura `w`x`h` para o retrovisor. Troca o alvo, a
    /// profundidade e o tamanho (o `displayWidth/Height` que o Java troca) só durante o passe. Com shaderpack não
    /// desenha (os alvos dele são do tamanho da janela).
    pub fn render_mirror(&mut self, f: &Frame, w: u32, h: u32) -> Result<(), String> {
        if self.shaderpack.is_some() || w == 0 || h == 0 {
            self.rear.ready = false;
            return Ok(());
        }
        self.rear.ensure(&self.device, self.config.format, DEPTH, w, h);
        let color = self.rear.color.take();
        let (dt, dv) = self.rear.depth.take().unwrap();
        let saved_off = std::mem::replace(&mut self.offscreen, color);
        let saved_depth = (std::mem::replace(&mut self.depth_tex, dt), std::mem::replace(&mut self.depth, dv));
        let saved_size = (self.config.width, self.config.height);
        let saved_print = self.pedido_print.take();
        (self.config.width, self.config.height) = (w, h);
        self.mirror_pass = true;
        let r = self.render(f);
        self.mirror_pass = false;
        (self.config.width, self.config.height) = saved_size;
        self.pedido_print = saved_print;
        self.rear.color = std::mem::replace(&mut self.offscreen, saved_off);
        let dt = std::mem::replace(&mut self.depth_tex, saved_depth.0);
        let dv = std::mem::replace(&mut self.depth, saved_depth.1);
        self.rear.depth = Some((dt, dv));
        self.rear.ready = r.is_ok();
        r
    }

    /// Desenha um quadro. Só devolve erro quando não dá para continuar.
    pub fn render(&mut self, f: &Frame) -> Result<(), String> {
        self.cpu.comecar();
        if PACK_FALHOU.swap(false, std::sync::atomic::Ordering::Relaxed) && self.shaderpack.is_some() {
            let _ = self.set_shaderpack(None, 0, &[]);
            self.shaderpack_failed = true;
        }
        if f.crosshair {
            self.sync_crosshair(f.gui_scale);
        }
        let cam = f.cam;
        // O retrovisor usa a ordem do olho do jogador: reordenar para ele trocaria os índices duas vezes por quadro.
        if !self.mirror_pass {
            self.reordenar_translucidos(cam.eye);
        }
        let aspect = self.config.width as f32 / self.config.height as f32;
        let vp = match f.far {
            Some(ff) => self.view_proj_to(cam, cam.view_distance.max(ff.distance + 64.0)),
            None => self.view_proj(cam),
        };
        let sky = f.sky;
        let mut lightmap = [[0f32; 4]; 256];
        for (o, c) in lightmap.iter_mut().zip(sky.lightmap.iter()) {
            *o = [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0];
        }
        let g = Globals {
            view_proj: vp.to_cols_array_2d(),
            fog_color: [sky.fog_color[0], sky.fog_color[1], sky.fog_color[2], 1.0],
            fog: sky.fog_world,
            camera: [cam.eye.x, cam.eye.y, cam.eye.z, 0.0],
            screen: [self.config.width as f32, self.config.height as f32, f.gui_scale, 0.0],
            lightmap,
            lod: f.far.map_or([0.0; 4], |ff| [ff.center.0 as f32, ff.center.1 as f32, 1.0, 0.0]),
            near_mask: f.far.map_or([[0; 4]; 34], |ff| bytemuck::cast(ff.mask)),
            luz_pos: f.luz.map_or([0.0; 4], |l| [l.pos[0], l.pos[1], l.pos[2], l.raio]),
            luz_cor: f.luz.map_or([0.0; 4], |l| [l.cor[0], l.cor[1], l.cor[2], 0.0]),
        };
        self.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&g));
        if let Some(h) = f.hand {
            // Sem neblina e com a câmera na origem: a geometria já vem no espaço da câmera.
            let hg = Globals {
                view_proj: h.proj.to_cols_array_2d(),
                fog: [1.0e6, 2.0e6, 0.0, 0.0],
                camera: [0.0; 4],
                // A mão está no espaço da câmera: a luz do mundo não cabe nela.
                luz_pos: [0.0; 4],
                ..g
            };
            self.queue.write_buffer(&self.hand_globals, 0, bytemuck::bytes_of(&hg));
        }
        if let Some(gm) = f.gui_models {
            // Como a mão: sem neblina, a geometria já vem no espaço da tela.
            let gg = Globals { view_proj: gm.proj.to_cols_array_2d(), fog: [1.0e6, 2.0e6, 0.0, 0.0], camera: [0.0; 4], luz_pos: [0.0; 4], ..g };
            self.queue.write_buffer(&self.gui_globals, 0, bytemuck::bytes_of(&gg));
        }

        // Desenhos do céu: um slot de uniforme e um vértice-buffer por desenho.
        let rot_view = cam.sky_view();
        let all: Vec<(u8, &SkyDraw)> = f
            .sky_draws
            .iter()
            .map(|d| (0u8, d))
            .chain(f.weather_draws.iter().map(|d| (1u8, d)))
            .chain(f.late_draws.iter().map(|d| (2u8, d)))
            .filter(|(_, d)| d.repeat_prev || !d.verts.is_empty())
            .take(OBJ_SLOTS)
            .collect();
        let mut objs: Vec<ObjUniform> = Vec::with_capacity(all.len());
        for (_, d) in &all {
            let p = Mat4::perspective_rh(cam.fov_deg.to_radians(), aspect, 0.05, d.far(cam.view_distance));
            let fog = if !d.fog {
                [0.0, 1.0, 0.0, -1.0]
            } else if d.far_mul == 2.0 {
                sky.fog_sky
            } else {
                sky.fog_world
            };
            objs.push(ObjUniform {
                mvp: (p * rot_view * d.model).to_cols_array_2d(),
                model: d.model.to_cols_array_2d(),
                color: [1.0; 4],
                fog,
                flags: [d.alpha_test as u32 as f32, sky.fog_radial as u32 as f32, 0.0, 0.0],
                _pad: [0.0; 20],
            });
        }
        if !objs.is_empty() {
            self.queue.write_buffer(&self.obj_buf, 0, bytemuck::cast_slice(&objs));
        }
        let keys: Vec<SkyKey> = all
            .iter()
            .map(|(_, d)| SkyKey {
                blend: d.blend,
                depth_test: d.depth_test,
                depth_write: d.depth_write,
                color_write: d.color_write,
                cull: d.cull,
            })
            .collect();
        for k in &keys {
            self.sky_pipeline(*k);
        }
        // Vértices do céu num lote só; cada desenho guarda a faixa dele (a passada repetida usa a do anterior).
        self.sky_lote.clear();
        let mut sky_range: Vec<(u32, u32)> = Vec::with_capacity(all.len());
        for (_, d) in &all {
            let r = match (d.repeat_prev, sky_range.last()) {
                (true, Some(&prev)) => prev,
                (true, None) => (0, 0),
                (false, _) => {
                    let first = self.sky_lote.len() as u32;
                    self.sky_lote.extend_from_slice(&d.verts);
                    (first, d.verts.len() as u32)
                }
            };
            sky_range.push(r);
        }

        self.cpu.fim(crate::cpu_tempo::GLOBAIS);
        let espera = std::time::Instant::now();
        let frame = match &self.offscreen {
            Some(_) => None,
            None => match self.surface.get_current_texture() {
                Ok(fr) => Some(fr),
                Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                    { self.configuracoes += 1; self.surface.configure(&self.device, &self.config) };
                    return Ok(());
                }
                Err(wgpu::SurfaceError::Timeout) => return Ok(()),
                Err(e) => return Err(e.to_string()),
            },
        };
        self.espera_gpu = espera.elapsed();
        self.espera_tela = self.espera_gpu;
        let view = wgpu::TextureViewDescriptor { format: Some(self.ui_format), ..Default::default() };
        let target = match (&frame, &self.offscreen) {
            (Some(fr), _) => fr.texture.create_view(&view),
            (None, Some(t)) => t.create_view(&view),
            (None, None) => return Ok(()),
        };

        // A espera pela textura da tela não entra: é o `espera_gpu`.
        self.cpu.comecar();
        let planes = frustum_planes(&vp);
        let max_d2 = (cam.view_distance + 24.0).powi(2);
        let center = |k: &(i32, i32, i32)| Vec3::new(k.0 as f32 * 16.0 + 8.0, k.1 as f32 * 16.0 + 8.0, k.2 as f32 * 16.0 + 8.0);
        let keep = |k: &(i32, i32, i32)| {
            let c = center(k);
            let d = c - cam.eye;
            let near = match f.far {
                Some(ff) => ff.contains(k.0, k.2),
                None => d.x * d.x + d.z * d.z <= max_d2,
            };
            near && aabb_visible(&planes, c - Vec3::splat(8.0), c + Vec3::splat(8.0))
        };
        let mut visible: Vec<(&(i32, i32, i32), &SectionGpu)> = match f.visible {
            // Só as seções que a BFS alcançou, não todas as carregadas (milhares com a distância 10).
            Some(v) => v.keys().iter().filter_map(|k| self.sections.get_key_value(k)).filter(|(k, _)| keep(k)).collect(),
            None => self.sections.iter().filter(|(k, _)| keep(k)).collect(),
        };
        self.drawn_sections.set(visible.len());
        // Argumentos dos desenhos indiretos: SOLID, CUTOUT_MIPPED e CUTOUT de frente para trás (o teste de
        // profundidade corta o que fica atrás), TRANSLUCENT de trás para a frente.
        visible.sort_by(|a, b| center(a.0).distance_squared(cam.eye).total_cmp(&center(b.0).distance_squared(cam.eye)));
        // Até 4 faixas por camada opaca de cada seção (`Faces::faixas`): reservado de uma vez, sem crescer.
        let mut args: Vec<[u32; 5]> = Vec::with_capacity(visible.len() * 14);
        let mut layers = [(0u32, 0u32); 4];
        // Com shaderpack o vértice pode andar na GPU (folhas e plantas ao vento) e mostrar uma face de um grupo
        // pulado: as seções vão inteiras.
        let olho = self.shaderpack.is_none().then(|| cam.eye.to_array());
        for (n, layer) in layers.iter_mut().enumerate() {
            let first = args.len() as u32;
            if n < 3 {
                for p in visible.iter().filter_map(|(_, s)| s.parts[n].as_ref()) {
                    draw_args_olho(p, olho, &mut args);
                }
            } else {
                args.extend(visible.iter().rev().filter_map(|(_, s)| s.parts[n].as_ref()).map(draw_args));
            }
            *layer = (first, args.len() as u32 - first);
        }
        // Sombra do shaderpack: as seções no raio `shadowDistance` em volta do olho, sem o frustum da câmera.
        let mut shadow_layers = [(0u32, 0u32); 4];
        if let Some(dist) = self.shadowpack_distance() {
            let r2 = (dist + 16.0).powi(2);
            let near: Vec<&SectionGpu> = self
                .sections
                .iter()
                .filter(|(k, _)| {
                    let d = center(k) - cam.eye;
                    d.x * d.x + d.z * d.z <= r2.min(max_d2) && d.y.abs() <= dist + 16.0
                })
                .map(|(_, s)| s)
                .collect();
            for (n, layer) in shadow_layers.iter_mut().enumerate() {
                let first = args.len() as u32;
                args.extend(near.iter().filter_map(|s| s.parts[n].as_ref()).map(draw_args));
                *layer = (first, args.len() as u32 - first);
            }
        }
        // Terreno de longe: o opaco depois das camadas de perto, de frente para trás; a água antes da de perto, de
        // trás para a frente.
        let (mut far_layer, mut far_water) = ((0u32, 0u32), (0u32, 0u32));
        {
            if let Some(ff) = f.far {
                let reach = (ff.distance + 96.0).powi(2);
                let eye = cam.eye;
                let mut tiles: Vec<(f32, &FarTile)> = self
                    .far_tiles
                    .values()
                    .filter_map(|t| {
                        let c = (t.min + t.max) * 0.5;
                        let d = Vec3::new(c.x - eye.x, 0.0, c.z - eye.z).length_squared();
                        (d <= reach && aabb_visible(&planes, t.min, t.max)).then_some((d, t))
                    })
                    .collect();
                tiles.sort_by(|a, b| a.0.total_cmp(&b.0));
                let first = args.len() as u32;
                args.extend(tiles.iter().filter_map(|(_, t)| t.parts[0].as_ref()).map(draw_args));
                far_layer = (first, args.len() as u32 - first);
                let first = args.len() as u32;
                args.extend(tiles.iter().rev().filter_map(|(_, t)| t.parts[1].as_ref()).map(draw_args));
                far_water = (first, args.len() as u32 - first);
            }
        }
        self.indirect.upload(&self.device, &self.queue, bytemuck::cast_slice(&args));

        self.cpu.fim(crate::cpu_tempo::SECOES);
        // Geometria do quadro (entidades, textos, mão e GUI) num lote só: um upload por buffer, antes do desenho.
        let lote = &mut self.mesh_lote;
        lote.verts.clear();
        lote.indices.clear();
        let dynamic = lote.push_all(f.models);
        let glow = lote.push_all(f.additive);
        let overlay = lote.push_all(f.overlay);
        let labels = lote.push_all(f.labels);
        let overlay_far = f.overlay_far.min(overlay.len());
        let front = lote.push_all(f.models.get(f.front.clone()).unwrap_or_default());
        let hand = f.hand.map(|h| (lote.push_all(&h.models), lote.push_all(&h.overlays)));
        let gui = f.gui_models.map(|gm| lote.push_all(&gm.models)).unwrap_or_default();
        // Shaderpack com gbuffers: o mundo inteiro passa pelos programas do pack (`world_pack`), e as partículas
        // vão como malha comum.
        let pack_world = self.shaderpack.as_ref().is_some_and(|p| p.has_gbuffers());
        let particles = if pack_world { lote.push_all(&f.particles.to_items()) } else { Vec::new() };
        let ui_count = f.ui.indices.len() as u32;
        // Um envio só para céu, malhas, GUI e instâncias das partículas (as faixas valem só neste `render`).
        let geo = self.geo_buf.enviar(
            &self.device,
            &self.queue,
            [
                bytemuck::cast_slice(&self.sky_lote),
                bytemuck::cast_slice(&self.mesh_lote.verts),
                bytemuck::cast_slice(&self.mesh_lote.indices),
                bytemuck::cast_slice(&f.ui.vertices),
                bytemuck::cast_slice(&f.ui.indices),
                bytemuck::cast_slice(&f.particles.instances),
            ],
        );
        self.particles.upload(&self.queue, f.particles);

        self.cpu.fim(crate::cpu_tempo::LOTE);
        let mut enc = self.device.create_command_encoder(&Default::default());
        if !self.mirror_pass {
            if let Some(g) = &mut self.gpu {
                g.comecar(&self.device, &mut enc);
            }
            self.anim.enviar(&self.device, &self.queue, &mut enc, &self.blocks_tex);
            if let Some(g) = &self.gpu {
                g.marca_enc(&mut enc, "texturas animadas");
            }
        }
        self.cpu.fim(crate::cpu_tempo::CODIFICADOR);
        let pack_u = if pack_world {
            let lists = PackLists { layers: &layers, shadow_layers: &shadow_layers, args: &args, sky: &all, sky_range: &sky_range, dynamic: &dynamic, particles: &particles, geo: &geo };
            let u = self.world_pack(&mut enc, f, aspect, &target, &lists);
            if let Some(g) = &self.gpu {
                g.marca_enc(&mut enc, "mundo (shaderpack)");
            }
            Some(u)
        } else {
            None
        };
        if !pack_world {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mundo"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    // Com shaderpack o mundo vai para a cena, que o pack lê.
                    view: match &self.shaderpack {
                        Some(p) => p.scene_view(),
                        None => &target,
                    },
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: sky.fog_color[0] as f64, g: sky.fog_color[1] as f64, b: sky.fog_color[2] as f64, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            // Uma camada do terreno inteira: os buffers grandes e um desenho indireto (ou um draw_indexed por seção).
            let terrain = |pass: &mut wgpu::RenderPass, layer: usize| {
                let (first, count) = match layer {
                    0..=3 => layers[layer],
                    4 => far_layer,
                    _ => far_water,
                };
                if count == 0 {
                    return;
                }
                pass.set_vertex_buffer(0, self.sec_vb.buf.slice(..));
                pass.set_index_buffer(self.sec_ib.buf.slice(..), wgpu::IndexFormat::Uint32);
                if self.multi_draw {
                    pass.multi_draw_indexed_indirect(&self.indirect.buf, first as u64 * 20, count);
                } else {
                    for a in &args[first as usize..(first + count) as usize] {
                        pass.draw_indexed(a[2]..a[2] + a[0], a[3] as i32, 0..1);
                    }
                }
            };

            let sky_pass = |pass: &mut wgpu::RenderPass, which: u8| {
                for (n, (w, d)) in all.iter().enumerate() {
                    if *w != which {
                        continue;
                    }
                    let Some(bg) = self.sky_bgs.get(&d.tex) else { continue };
                    pass.set_pipeline(&self.sky_pipes[&keys[n]]);
                    pass.set_bind_group(0, bg, &[]);
                    pass.set_bind_group(1, &self.obj_bg, &[(n * std::mem::size_of::<ObjUniform>()) as u32]);
                    let (first, count) = sky_range[n];
                    if let Some(v) = geo.sky.slice(&self.geo_buf.buf) {
                        pass.set_vertex_buffer(0, v);
                        pass.draw(first..first + count, 0..1);
                    }
                }
            };
            sky_pass(&mut pass, 0);
            let gpu = self.gpu.as_ref();
            if let Some(g) = gpu {
                g.marca(&mut pass, "ceu");
            }

            pass.set_bind_group(0, &self.blocks_bg, &[]);
            pass.set_pipeline(&self.solid_blocks);
            terrain(&mut pass, 0);
            pass.set_pipeline(&self.cutout_blocks);
            terrain(&mut pass, 1);
            pass.set_pipeline(&self.cutout_nomip_blocks);
            terrain(&mut pass, 2);
            if far_layer.1 > 0 {
                pass.set_pipeline(&self.far_blocks);
                terrain(&mut pass, 4);
            }
            if let Some(g) = gpu {
                g.marca(&mut pass, "terreno");
            }
            pass.set_pipeline(&self.cutout);
            // Peças pontilhadas (bit `DITHER`): troca de pipeline só quando o tipo muda de um item para o outro.
            let mut pontilhado = false;
            for (tex, translucent, g) in &dynamic {
                if !translucent {
                    if let Some(bg) = self.bind_group(*tex) {
                        if is_dither(*tex) != pontilhado {
                            pontilhado = !pontilhado;
                            pass.set_pipeline(if pontilhado { &self.cutout_dither } else { &self.cutout });
                        }
                        pass.set_bind_group(0, bg, &[]);
                        self.draw_mesh(&mut pass, g, &geo);
                    }
                }
            }

            if let Some(g) = gpu {
                g.marca(&mut pass, "entidades");
            }

            // Partículas: depois das entidades e antes da água, camada a camada (como o EffectRenderer).
            if let Some(inst) = geo.particulas.slice(&self.geo_buf.buf) {
                for d in &f.particles.draws {
                    if let Some(bg) = self.bind_group(d.tex) {
                        self.particles.draw(&mut pass, d, bg, inst);
                    }
                }
            }
            if let Some(g) = gpu {
                g.marca(&mut pass, "particulas");
            }

            sky_pass(&mut pass, 1);
            if let Some(g) = gpu {
                g.marca(&mut pass, "chuva");
            }

            // Translúcidos de trás para a frente: a água de longe primeiro.
            if far_water.1 > 0 {
                pass.set_pipeline(&self.far_water_blocks);
                pass.set_bind_group(0, &self.blocks_bg, &[]);
                terrain(&mut pass, 5);
            }
            pass.set_pipeline(&self.translucent_blocks);
            pass.set_bind_group(0, &self.blocks_bg, &[]);
            terrain(&mut pass, 3);
            if let Some(g) = gpu {
                g.marca(&mut pass, "agua e vidro");
            }
            for (tex, translucent, g) in &dynamic {
                if *translucent {
                    // Camadas aditivas: o bit `ADDITIVE` (1 << 30) no id da textura personalizada.
                    let (add, tex) = match *tex {
                        Tex::Custom(id) if id & ADDITIVE != 0 => (true, Tex::Custom(id & !ADDITIVE)),
                        t => (false, t),
                    };
                    if let Some(bg) = self.bind_group(tex) {
                        pass.set_pipeline(if add {
                            &self.additive
                        } else if is_dither(tex) {
                            &self.translucent_dither
                        } else {
                            &self.translucent
                        });
                        pass.set_bind_group(0, bg, &[]);
                        self.draw_mesh(&mut pass, g, &geo);
                    }
                }
            }

            if let Some(g) = gpu {
                g.marca(&mut pass, "entidades translucidas");
            }
            sky_pass(&mut pass, 2);

            for (list, pipe) in [(&glow[..], &self.additive_alpha), (&overlay[..overlay_far], &self.label_nodepth)] {
                pass.set_pipeline(pipe);
                for (tex, _, g) in list {
                    if let Some(bg) = self.bind_group(*tex) {
                        pass.set_bind_group(0, bg, &[]);
                        self.draw_mesh(&mut pass, g, &geo);
                    }
                }
            }
            // A mesma geometria com LessEqual passa só onde o corpo é o mais próximo: os textos sem profundidade
            // atrás dele somem; os da frente do corpo vêm depois, por cima dele.
            if overlay_far > 0 {
                pass.set_pipeline(&self.cutout);
                for (tex, translucent, g) in &front {
                    if !translucent {
                        if let Some(bg) = self.bind_group(*tex) {
                            pass.set_bind_group(0, bg, &[]);
                            self.draw_mesh(&mut pass, g, &geo);
                        }
                    }
                }
            }
            pass.set_pipeline(&self.label_nodepth);
            for (tex, _, g) in &overlay[overlay_far..] {
                if let Some(bg) = self.bind_group(*tex) {
                    pass.set_bind_group(0, bg, &[]);
                    self.draw_mesh(&mut pass, g, &geo);
                }
            }
            // renderLivingLabel: o texto claro (com profundidade) por último, por cima do fundo.
            pass.set_pipeline(&self.translucent);
            for (tex, _, g) in &labels {
                if let Some(bg) = self.bind_group(*tex) {
                    pass.set_bind_group(0, bg, &[]);
                    self.draw_mesh(&mut pass, g, &geo);
                }
            }

            if f.crosshair && f.hand.is_none() {
                pass.set_bind_group(0, &self.ui_bg, &[]);
                pass.set_pipeline(&self.overlay);
                pass.set_vertex_buffer(0, self.crosshair.slice(..));
                pass.draw(0..6, 0..1);
            }
            if let Some(g) = gpu {
                g.marca(&mut pass, "nomes e brilho");
            }
        }
        self.cpu.fim(crate::cpu_tempo::MUNDO);
        // Shaderpack: deferred/composite/final sobre a cena; a mão e a GUI vêm por cima, como antes.
        if let Some(pack) = &mut self.shaderpack {
            let view = cam.view.unwrap_or_else(|| Mat4::look_to_rh(cam.eye, cam.forward(), Vec3::Y));
            // gbufferModelView do OptiFine: sem a translação do olho (o terreno vem relativo à câmera).
            let model_view = view * Mat4::from_translation(cam.eye);
            let far = cam.view_distance * std::f32::consts::SQRT_2;
            let projection = Mat4::perspective_rh_gl(cam.fov_deg.to_radians(), aspect, 0.05, far);
            let inputs = f.shader.copied().unwrap_or_default();
            match pack_u {
                // Os gbuffers e o deferred já rodaram em `world_pack`.
                Some(u) => pack.run_phase(&self.device, &self.queue, &mut enc, &self.depth, &target, &u, crate::shaderpack::post::Phase::Composite),
                None => {
                    let u = pack.frame_uniforms(model_view, projection, cam.eye, sky.fog_color, sky.fog_world, inputs);
                    pack.run(&self.device, &self.queue, &mut enc, &self.depth, &target, &u);
                }
            }
            if let Some(g) = &self.gpu {
                g.marca_enc(&mut enc, "shaderpack");
            }
        }
        // Com os gbuffers do pack, nomes, brilho e mira vão por cima do resultado (sem efeito do pack).
        if pack_world {
            self.pack_overlays(&mut enc, f, &target, &glow, &overlay, &labels, &geo);
        }
        if let Some(lote) = f.abate.filter(|l| !self.mirror_pass && !l.vazio()) {
            self.aplicar_abate(&mut enc, lote, &vp, &frame, &target);
        }
        // Buraco negro: o mundo (com o pack e os nomes) entortado em volta de cada lente; a mão e a GUI ficam retas.
        if !f.lentes.is_empty() && self.can_copy {
            self.aplicar_lentes(&mut enc, f, &frame, &target);
        }
        if let Some((geoms, overlays)) = &hand {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mão"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                // GlStateManager.clear(256): a mão não entra nos blocos.
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            for want in [false, true] {
                pass.set_pipeline(if want { &self.translucent } else { &self.cutout });
                for (tex, translucent, g) in geoms {
                    if *translucent == want {
                        if let Some(bg) = self.hand_bind_group(*tex) {
                            pass.set_bind_group(0, bg, &[]);
                            self.draw_mesh(&mut pass, g, &geo);
                        }
                    }
                }
            }
            pass.set_pipeline(&self.particle_nodepth);
            for (tex, _, g) in overlays {
                if let Some(bg) = self.hand_bind_group(*tex) {
                    pass.set_bind_group(0, bg, &[]);
                    self.draw_mesh(&mut pass, g, &geo);
                }
            }
            // A mira é da GUI: vem depois da mão.
            if f.crosshair {
                pass.set_bind_group(0, &self.ui_bg, &[]);
                pass.set_pipeline(&self.overlay);
                pass.set_vertex_buffer(0, self.crosshair.slice(..));
                pass.draw(0..6, 0..1);
            }
            drop(pass);
            if let Some(g) = &self.gpu {
                g.marca_enc(&mut enc, "mao");
            }
        }
        self.cpu.fim(crate::cpu_tempo::MAO);
        if ui_count > 0 {
            // O desfoque, o retrovisor e a GUI usam a vista do alvo do quadro (mesmo descritor): sem outra por quadro.
            // Blur.java (lzblur.json): o mundo desfocado antes da GUI, com o quadro copiado.
            if f.blur > 0.0 && self.can_copy {
                let tex = match (&frame, &self.offscreen) {
                    (Some(fr), _) => Some(&fr.texture),
                    (_, Some(t)) => Some(t),
                    _ => None,
                };
                if let Some(tex) = tex {
                    let (w, h) = (self.config.width.max(1), self.config.height.max(1));
                    self.blur.apply(&self.device, &self.queue, &mut enc, tex, &target, w, h, f.blur);
                    if let Some(g) = &self.gpu {
                        g.marca_enc(&mut enc, "desfoque");
                    }
                }
            }
            // RearView.draw: o retrovisor (HUD) por baixo do resto da GUI.
            if let Some(d) = &f.rear_view {
                let (w, h) = (self.config.width.max(1), self.config.height.max(1));
                self.rear.draw(&self.queue, &mut enc, &target, (w, h), d);
            }
            // `glass`: formas de vidro desenhadas no começo do mesmo passe (sem quebrar a GUI mais uma vez).
            let gui_pass = |enc: &mut wgpu::CommandEncoder, range: std::ops::Range<u32>, glass: Option<(&crate::glass::GlassFx, std::ops::Range<u32>)>| {
                // As fatias saem antes do passe: sem dados de GUI e sem vidro, não se abre um passe vazio.
                let bufs = geo.ui_v.slice(&self.geo_buf.buf).zip(geo.ui_i.slice(&self.geo_buf.buf));
                debug_assert!(range.is_empty() || bufs.is_some(), "lote da GUI sem região de vértices ou índices");
                if (range.is_empty() || bufs.is_none()) && glass.is_none() {
                    return;
                }
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("gui"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                if let Some((fx, r)) = glass {
                    fx.draw_in(&mut pass, r);
                    if range.is_empty() {
                        return;
                    }
                }
                pass.set_bind_group(0, &self.ui_bg, &[]);
                let Some((v, i)) = bufs else { return };
                pass.set_vertex_buffer(0, v);
                pass.set_index_buffer(i, wgpu::IndexFormat::Uint32);
                // A vinheta no meio do lote vai com a mistura dela.
                match f.ui.vignette.clone().filter(|v| v.start >= range.start && v.end <= range.end) {
                    Some(v) => {
                        pass.set_pipeline(&self.ui_pipeline);
                        pass.draw_indexed(range.start..v.start, 0, 0..1);
                        pass.set_pipeline(&self.ui_vignette);
                        pass.draw_indexed(v.clone(), 0, 0..1);
                        pass.set_pipeline(&self.ui_pipeline);
                        pass.draw_indexed(v.end..range.end, 0, 0..1);
                    }
                    None => {
                        pass.set_pipeline(&self.ui_pipeline);
                        pass.draw_indexed(range, 0, 0..1);
                    }
                }
            };
            // A GUI vai em pedaços: o vidro (cada camada copia e desfoca o quadro até ali) e os modelos 3D da GUI
            // entram no índice do lote em que foram pedidos.
            let glass_on = self.can_copy && !f.ui.glass.is_empty();
            let s = f.gui_scale;
            if glass_on {
                let shapes: Vec<crate::glass::GlassShape> = f
                    .ui
                    .glass
                    .iter()
                    .map(|g| {
                        let mut sh = g.shape;
                        sh.rect = sh.rect.map(|v| v * s);
                        sh.shape = [sh.shape[0] * s, sh.shape[1], sh.shape[2] * s, sh.shape[3]];
                        sh.lens = [sh.lens[0] * s, sh.lens[1] * s, sh.lens[2], sh.lens[3] * s];
                        sh.extra = [sh.extra[0], sh.extra[1], sh.extra[2] * s, sh.extra[3] * s];
                        sh
                    })
                    .collect();
                self.glass.upload(&self.device, &self.queue, &shapes);
            }
            let frame_tex = match (&frame, &self.offscreen) {
                (Some(fr), _) => Some(&fr.texture),
                (_, Some(t)) => Some(t),
                _ => None,
            };
            // (índice do lote, o que fazer): 0 = modelos da GUI, 1 = um grupo de vidro (início, fim, camada).
            let mut events: Vec<(u32, u8, u32, u32, u32)> = Vec::new();
            if let Some(gm) = f.gui_models {
                events.push((gm.at.min(ui_count), 0, 0, 0, 0));
            }
            if glass_on {
                // Todas as formas de uma camada num passe só, no ponto da primeira: cada quebra do passe da GUI
                // relê e regrava a tela inteira (com uma pílula por HUD eram ~35 passes, ~2 ms numa Iris Xe). As
                // formas de uma camada são contíguas (a camada só cresce).
                let g = &f.ui.glass;
                let mut i = 0;
                while i < g.len() {
                    let mut j = i + 1;
                    while j < g.len() && g[j].layer == g[i].layer {
                        j += 1;
                    }
                    events.push((g[i].at.min(ui_count), 1, i as u32, j as u32, g[i].layer));
                    i = j;
                }
            }
            events.sort_by_key(|e| (e.0, e.1));
            let mut drawn = 0u32;
            let mut captured: Option<u32> = None;
            let (w, h) = (self.config.width.max(1), self.config.height.max(1));
            // Vidro pendente: entra no começo do próximo passe da GUI.
            let mut pending: Option<std::ops::Range<u32>> = None;
            let shapes = &f.ui.glass;
            for (at, kind, a, b, layer) in events {
                gui_pass(&mut enc, drawn..at, pending.take().map(|r| (&self.glass, r)));
                drawn = at;
                if kind == 0 {
                    let gm = f.gui_models.unwrap();
                    let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("modelos da gui"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &target,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        })],
                        // GuiAchievement/GuiScreen limpam a profundidade antes; o modelo testa contra si mesmo.
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &self.depth,
                            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                    });
                    if let Some([x, y, w, h]) = gm.viewport {
                        let (sw, sh) = (self.config.width as f32, self.config.height as f32);
                        let (x0, y0) = (x.clamp(0.0, sw), y.clamp(0.0, sh));
                        let (x1, y1) = ((x + w).clamp(0.0, sw), (y + h).clamp(0.0, sh));
                        // A escala da GUI garante 320x240 de tela, então o viewport do Java cabe na janela;
                        // o recorte só evita o erro do wgpu numa janela minúscula.
                        if x1 > x0 && y1 > y0 {
                            pass.set_viewport(x0, y0, x1 - x0, y1 - y0, 0.0, 1.0);
                        }
                    }
                    for want in [false, true] {
                        pass.set_pipeline(if want { &self.translucent } else { &self.cutout });
                        for (tex, translucent, g) in &gui {
                            if *translucent == want {
                                if let Some(bg) = self.gui_bind_group(*tex) {
                                    pass.set_bind_group(0, bg, &[]);
                                    self.draw_mesh(&mut pass, g, &geo);
                                }
                            }
                        }
                    }
                    drop(pass);
                } else if let Some(tex) = frame_tex {
                    if captured != Some(layer) {
                        // Retângulo das formas da camada, com a margem do desfoque e da refração.
                        let m = 40.0;
                        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, 0.0f32, 0.0f32);
                        for g in &shapes[a as usize..b as usize] {
                            let r = g.shape.rect.map(|v| v * s);
                            x0 = x0.min(r[0] - m);
                            y0 = y0.min(r[1] - m);
                            x1 = x1.max(r[0] + r[2] + m);
                            y1 = y1.max(r[1] + r[3] + m);
                        }
                        let region = [x0.max(0.0) as u32, y0.max(0.0) as u32, x1.max(0.0).ceil() as u32, y1.max(0.0).ceil() as u32];
                        // A camada 0 só tem o que veio antes da GUI dos mods (o mundo e a HUD do jogo).
                        self.glass.capture(&self.device, &mut enc, tex, w, h, region, layer == 0);
                        captured = Some(layer);
                    }
                    pending = Some(a..b);
                }
            }
            gui_pass(&mut enc, drawn..ui_count, pending.take().map(|r| (&self.glass, r)));
            if let Some(g) = &self.gpu {
                g.marca_enc(&mut enc, "gui");
            }
        }
        if !self.mirror_pass {
            if let Some(g) = &mut self.gpu {
                g.fechar(&mut enc);
            }
        }
        self.cpu.fim(crate::cpu_tempo::GUI);
        let print = match (&self.offscreen, if self.mirror_pass { None } else { self.pedido_print.take() }) {
            (Some(tex), Some(path)) => {
                let (w, h) = (self.config.width.max(1), self.config.height.max(1));
                let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
                let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("print"),
                    size: (row * h) as u64,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                enc.copy_texture_to_buffer(
                    tex.as_image_copy(),
                    wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
                    wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                );
                Some((buf, path, w, h, row))
            }
            _ => None,
        };
        let idx = self.queue.submit([enc.finish()]);
        self.cpu.fim(crate::cpu_tempo::ENVIO);
        if !self.mirror_pass {
            if let Some(g) = &mut self.gpu {
                g.apos_envio();
            }
        }
        if let Some((buf, path, w, h, row)) = print {
            buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            let _ = self.device.poll(wgpu::Maintain::Wait);
            let data = buf.slice(..).get_mapped_range();
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h as usize {
                let start = y * row as usize;
                rgba.extend_from_slice(&data[start..start + w as usize * 4]);
            }
            drop(data);
            buf.unmap();
            // Grava ao lado e renomeia: quem espera o PNG nunca vê o arquivo pela metade.
            let tmp = path.with_extension("parcial");
            let r = image::save_buffer_with_format(&tmp, &rgba, w, h, image::ColorType::Rgba8, image::ImageFormat::Png).map_err(|e| e.to_string());
            if let Err(e) = r.and_then(|_| mc_world::replace::replace_file(&tmp, &path).map_err(|e| e.to_string())) {
                eprintln!("print {}: {e}", path.display());
            }
        }
        if self.mirror_pass {
            return Ok(());
        }
        match frame {
            Some(fr) => {
                self.info_tela.contar(self.espera_tela);
                fr.present()
            }
            None => {
                if self.desacoplado.is_some() {
                    self.apresentar_copia();
                }
                // Sem apresentar, nada segura a CPU: espera o envio de dois quadros atrás, como a fila do surface.
                self.inflight.push_back(idx);
                let espera = std::time::Instant::now();
                while self.inflight.len() > 2 {
                    if let Some(old) = self.inflight.pop_front() {
                        let _ = self.device.poll(wgpu::Maintain::WaitForSubmissionIndex(old));
                    }
                }
                self.espera_gpu += espera.elapsed();
            }
        }
        Ok(())
    }
}


/// Erro de validação do wgpu com shaderpack ligado (ver `set_shaderpack`).
static PACK_FALHOU: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Listas do quadro que o caminho do shaderpack desenha (montadas em `render`).
struct PackLists<'a, 'f> {
    layers: &'a [(u32, u32); 4],
    /// Camadas das seções do mapa de sombra (faixas em `args`).
    shadow_layers: &'a [(u32, u32); 4],
    args: &'a [[u32; 5]],
    sky: &'a [(u8, &'f SkyDraw)],
    /// (primeiro vértice, quantidade) de cada desenho de `sky` no lote do céu.
    sky_range: &'a [(u32, u32)],
    dynamic: &'a [(Tex, bool, FrameGeom)],
    particles: &'a [(Tex, bool, FrameGeom)],
    /// Onde a geometria dinâmica deste quadro está no `GeoBuf`.
    geo: &'a GeoQuadro,
}

/// Geometria de um desenho do caminho do shaderpack.
#[derive(Clone, Copy)]
enum PackGeo {
    /// Camada do terreno (desenho indireto das seções).
    Terrain(usize),
    /// Camada do terreno no mapa de sombra.
    ShadowTerrain(usize),
    Mesh(u32, i32, u32),
    Sky(u32, u32),
}

impl Renderer {
    /// Raio do mapa de sombra quando o pack tem passe de sombra e os gbuffers estão ativos.
    fn shadowpack_distance(&self) -> Option<f32> {
        self.shaderpack.as_ref().filter(|p| p.has_gbuffers() && p.has_shadow()).map(|p| p.shadow_distance())
    }

    /// Mundo pelos gbuffers do shaderpack (etapa 2): opacos, cópia da profundidade, deferred e translúcidos,
    /// tudo nos colortex. Devolve os uniforms do quadro para o composite.
    fn world_pack(&mut self, enc: &mut wgpu::CommandEncoder, f: &Frame, aspect: f32, target: &wgpu::TextureView, l: &PackLists) -> crate::shaderpack::uniforms::FrameUniforms {
        use crate::shaderpack::{Kind, PipeKey};
        let cam = f.cam;
        let sky = f.sky;
        let view = cam.view.unwrap_or_else(|| Mat4::look_to_rh(cam.eye, cam.forward(), Vec3::Y));
        let far = cam.view_distance * std::f32::consts::SQRT_2;
        let proj = Mat4::perspective_rh_gl(cam.fov_deg.to_radians(), aspect, 0.05, far);
        let rot_view = cam.sky_view();
        let inputs = f.shader.copied().unwrap_or_default();
        let device = &self.device;
        let queue = &self.queue;
        let pack = self.shaderpack.as_mut().expect("shaderpack");
        let u = pack.frame_uniforms(view * Mat4::from_translation(cam.eye), proj, cam.eye, sky.fog_color, sky.fog_world, inputs);
        pack.gb_begin(device, queue, &sky.lightmap, u);
        let shadow_on = pack.has_shadow();
        if shadow_on {
            pack.shadow_ensure(device);
        }
        let shadow_m = if shadow_on { pack.shadow_matrices(cam.eye) } else { None };

        let blocks_view = self.blocks_tex.create_view(&Default::default());
        let custom_views: HashMap<u32, wgpu::TextureView> = l
            .dynamic
            .iter()
            .chain(l.particles.iter())
            .filter_map(|(t, _, _)| match t {
                Tex::Custom(id) => Some(id & !(ADDITIVE | DITHER)),
                _ => None,
            })
            .filter_map(|id| self.custom.get(&id).map(|c| (id, c.texture.create_view(&Default::default()))))
            .collect();
        let main_of = |t: Tex| -> Option<(&wgpu::TextureView, bool, u64)> {
            match t {
                Tex::Blocks => Some((&blocks_view, true, 1)),
                Tex::Custom(id) => custom_views.get(&(id & !(ADDITIVE | DITHER))).map(|v| (v, false, 0x1_0000_0000 | (id & !(ADDITIVE | DITHER)) as u64)),
                Tex::Ui => None,
            }
        };
        let mut opaque: Vec<(crate::shaderpack::GbCmd, PackGeo)> = Vec::new();
        let mut translucent: Vec<(crate::shaderpack::GbCmd, PackGeo)> = Vec::new();
        let mut push = |list: &mut Vec<(crate::shaderpack::GbCmd, PackGeo)>, key: PipeKey, mv: Mat4, p: Mat4, main: Option<(&wgpu::TextureView, bool, u64)>, geo: PackGeo| {
            if !pack.gb_ensure(device, key) {
                return;
            }
            let m = main.map(|(v, atlas, _)| (v, atlas));
            let id = main.map_or(0, |m| m.2);
            if let Some(c) = pack.gb_cmd(device, queue, key, mv, p, m, id, &self.depth) {
                list.push((c, geo));
            }
        };
        // Céu: cada desenho com o próprio modelo e o alcance (`far_mul`) dele, sem a translação do olho.
        let sky_cmd = |which: u8, list: &mut Vec<_>, push: &mut dyn FnMut(&mut Vec<_>, PipeKey, Mat4, Mat4, Option<(&wgpu::TextureView, bool, u64)>, PackGeo)| {
            for (n, (w, d)) in l.sky.iter().enumerate() {
                if *w != which || !d.color_write {
                    continue;
                }
                let kind = match d.tex {
                    SkyTex::White => Kind::Sky,
                    SkyTex::Clouds => Kind::Clouds,
                    SkyTex::Rain | SkyTex::Snow => Kind::Weather,
                    _ => Kind::SkyTextured,
                };
                let blend = d.blend.base();
                let key = PipeKey { kind, blend, depth_test: d.depth_test, depth_write: d.depth_write };
                let p = Mat4::perspective_rh_gl(cam.fov_deg.to_radians(), aspect, 0.05, d.far(cam.view_distance));
                let main = self.sky_views.get(&d.tex).map(|v| (v, false, 0x2_0000_0000 | d.tex.key()));
                push(list, key, rot_view * d.model, p, main, PackGeo::Sky(l.sky_range[n].0, l.sky_range[n].1));
            }
        };
        // Mapa de sombra: terreno opaco, depois a água (o shadowtex1 fica sem ela).
        let mut shadow_opaque = Vec::new();
        let mut shadow_water = Vec::new();
        if let Some((smv, sp)) = shadow_m {
            for layer in 0..4 {
                if l.shadow_layers[layer].1 > 0 {
                    let list = if layer == 3 { &mut shadow_water } else { &mut shadow_opaque };
                    push(list, PipeKey::new(Kind::Shadow), smv, sp, main_of(Tex::Blocks), PackGeo::ShadowTerrain(layer));
                }
            }
        }
        sky_cmd(0, &mut opaque, &mut push);
        for (layer, kind) in [(0, Kind::Solid), (1, Kind::CutoutMip), (2, Kind::Cutout)] {
            if l.layers[layer].1 > 0 {
                push(&mut opaque, PipeKey::new(kind), view, proj, main_of(Tex::Blocks), PackGeo::Terrain(layer));
            }
        }
        for (tex, translucent, g) in l.dynamic {
            if !translucent {
                push(&mut opaque, PipeKey::new(Kind::Entities), view, proj, main_of(*tex), PackGeo::Mesh(g.first, g.base, g.count));
            }
        }
        for (tex, no_depth, g) in l.particles {
            let key = PipeKey { depth_test: !no_depth, ..PipeKey::new(Kind::Particles) };
            push(&mut opaque, key, view, proj, main_of(*tex), PackGeo::Mesh(g.first, g.base, g.count));
        }
        sky_cmd(1, &mut opaque, &mut push);
        if l.layers[3].1 > 0 {
            push(&mut translucent, PipeKey::new(Kind::Water), view, proj, main_of(Tex::Blocks), PackGeo::Terrain(3));
        }
        for (tex, is_translucent, g) in l.dynamic {
            if *is_translucent {
                let add = matches!(tex, Tex::Custom(id) if id & ADDITIVE != 0);
                let key = PipeKey { blend: if add { 3 } else { 1 }, ..PipeKey::new(Kind::EntitiesTranslucent) };
                push(&mut translucent, key, view, proj, main_of(*tex), PackGeo::Mesh(g.first, g.base, g.count));
            }
        }
        sky_cmd(2, &mut translucent, &mut push);
        drop(push);

        let pack = self.shaderpack.as_ref().expect("shaderpack");
        if !shadow_opaque.is_empty() || !shadow_water.is_empty() {
            if let Some(mut pass) = pack.shadow_pass(enc, true) {
                self.pack_draw(&mut pass, &shadow_opaque, l);
            }
            pack.shadow_copy_opaque(enc);
            if !shadow_water.is_empty() {
                if let Some(mut pass) = pack.shadow_pass(enc, false) {
                    self.pack_draw(&mut pass, &shadow_water, l);
                }
            }
        }
        // Limpeza: colortex com `Clear` (gcolor na cor da neblina) e a profundidade.
        pack.clear_buffers(enc, Some(sky.fog_color));
        enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("pack profundidade"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        // `prepare` antes de tudo (o OptiFine roda depois da limpeza, antes do céu).
        let pack = self.shaderpack.as_mut().expect("shaderpack");
        pack.run_phase(&self.device, &self.queue, enc, &self.depth, target, &u, crate::shaderpack::post::Phase::Prepare);
        self.pack_passes(enc, &opaque, l);
        let pack = self.shaderpack.as_mut().expect("shaderpack");
        pack.gb_copy_depth(&self.device, enc, &self.depth_tex);
        pack.run_phase(&self.device, &self.queue, enc, &self.depth, target, &u, crate::shaderpack::post::Phase::Deferred);
        self.pack_passes(enc, &translucent, l);
        u
    }

    /// Grava uma lista de desenhos num passe já aberto.
    fn pack_draw(&self, pass: &mut wgpu::RenderPass, cmds: &[(crate::shaderpack::GbCmd, PackGeo)], l: &PackLists) {
        let pack = self.shaderpack.as_ref().expect("shaderpack");
    for (c, geo) in cmds {
        let Some(pipe) = pack.gb_pipeline(c.key) else { continue };
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, &c.bg0, &c.offsets);
        let Some((bgf, bgv)) = pack.gb_groups_for(&self.device, c.key, c.main.as_ref().map(|(v, a)| (v, *a)), c.main_id, &self.depth) else { continue };
        pass.set_bind_group(1, &bgf, &[]);
        pass.set_bind_group(2, &bgv, &[]);
        match *geo {
            PackGeo::Terrain(_) | PackGeo::ShadowTerrain(_) => {
                let (first, count) = match *geo {
                    PackGeo::Terrain(layer) => l.layers[layer],
                    PackGeo::ShadowTerrain(layer) => l.shadow_layers[layer],
                    _ => unreachable!(),
                };
                pass.set_vertex_buffer(0, self.sec_vb.buf.slice(..));
                pass.set_index_buffer(self.sec_ib.buf.slice(..), wgpu::IndexFormat::Uint32);
                if self.multi_draw {
                    pass.multi_draw_indexed_indirect(&self.indirect.buf, first as u64 * 20, count);
                } else {
                    for a in &l.args[first as usize..(first + count) as usize] {
                        pass.draw_indexed(a[2]..a[2] + a[0], a[3] as i32, 0..1);
                    }
                }
            }
            PackGeo::Mesh(first, base, count) => {
                let (Some(v), Some(i)) = (l.geo.mesh_v.slice(&self.geo_buf.buf), l.geo.mesh_i.slice(&self.geo_buf.buf)) else {
                    debug_assert!(count == 0, "malha do pack sem região no lote");
                    return;
                };
                pass.set_vertex_buffer(0, v);
                pass.set_index_buffer(i, wgpu::IndexFormat::Uint32);
                pass.draw_indexed(first..first + count, base, 0..1);
            }
            PackGeo::Sky(first, count) => {
                let Some(v) = l.geo.sky.slice(&self.geo_buf.buf) else {
                    debug_assert!(count == 0, "céu do pack sem região no lote");
                    return;
                };
                pass.set_vertex_buffer(0, v);
                pass.draw(first..first + count, 0..1);
            }
        }
    }
    }

    /// Grava os desenhos, um passe por sequência com os mesmos buffers de saída.
    fn pack_passes(&self, enc: &mut wgpu::CommandEncoder, cmds: &[(crate::shaderpack::GbCmd, PackGeo)], l: &PackLists) {
        let pack = self.shaderpack.as_ref().expect("shaderpack");
        let mut i = 0;
        while i < cmds.len() {
            let targets = pack.gb_targets(cmds[i].0.key);
            let mut j = i + 1;
            while j < cmds.len() && pack.gb_targets(cmds[j].0.key) == targets {
                j += 1;
            }
            let atts = pack.gb_attachments(&targets);
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("pack gbuffers"),
                color_attachments: &atts,
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            self.pack_draw(&mut pass, &cmds[i..j], l);
            drop(pass);
            i = j;
        }
    }

    /// Nomes, brilho aditivo e mira por cima do resultado do pack (pipelines do jogo, na tela).
    fn pack_overlays(&self, enc: &mut wgpu::CommandEncoder, f: &Frame, target: &wgpu::TextureView, glow: &[(Tex, bool, FrameGeom)], overlay: &[(Tex, bool, FrameGeom)], labels: &[(Tex, bool, FrameGeom)], geo: &GeoQuadro) {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("pack sobreposições"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        for (list, pipe) in [(glow, &self.additive_alpha), (overlay, &self.label_nodepth), (labels, &self.translucent)] {
            pass.set_pipeline(pipe);
            for (tex, _, g) in list {
                if let Some(bg) = self.bind_group(*tex) {
                    pass.set_bind_group(0, bg, &[]);
                    self.draw_mesh(&mut pass, g, &geo);
                }
            }
        }
        if f.crosshair && f.hand.is_none() {
            pass.set_bind_group(0, &self.ui_bg, &[]);
            pass.set_pipeline(&self.overlay);
            pass.set_vertex_buffer(0, self.crosshair.slice(..));
            pass.draw(0..6, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{dispor_regioes, draw_args_olho, preencher_regioes, Part, Regiao, SHADER};

    /// As faixas viram desenhos na posição da parte dentro da arena (primeiro índice e vértice base).
    #[test]
    fn faixas_das_faces_caem_na_posicao_da_parte_na_arena() {
        use crate::arena::Slice;
        use mc_world::faces::Faces;
        // Cubo agrupado: 6 índices por grupo, planos de um bloco em (0, 0, 0).
        let faces = Faces { conta: [6, 6, 6, 6, 6, 6, 0], plano: [0.0, 1.0, 0.0, 1.0, 0.0, 1.0] };
        let p = Part { v: Slice { start: 1000, len: 24 }, i: Slice { start: 5000, len: 36 }, faces: Some(faces) };
        let mut out = Vec::new();
        // De cima, do sul e do leste: grupos 1, 3 e 5.
        draw_args_olho(&p, Some([5.0, 5.0, 5.0]), &mut out);
        assert_eq!(out, [[6, 1, 5006, 1000, 0], [6, 1, 5018, 1000, 0], [6, 1, 5030, 1000, 0]]);
        out.clear();
        // Sem olho (shaderpack) ou sem grupos: a parte inteira.
        draw_args_olho(&p, None, &mut out);
        let inteira = Part { faces: None, ..p };
        draw_args_olho(&inteira, Some([5.0, 5.0, 5.0]), &mut out);
        assert_eq!(out, [[36, 1, 5000, 1000, 0]; 2]);
    }

    #[test]
    fn regioes_alinhadas_em_sequencia_sem_sobrepor() {
        let (r, total) = dispor_regioes([10, 0, 32, 5, 17, 1]);
        assert_eq!(r[0], Regiao { ini: 0, len: 10 });
        assert_eq!(r[1], Regiao { ini: 16, len: 0 });
        assert_eq!(r[2], Regiao { ini: 16, len: 32 });
        assert_eq!(r[3], Regiao { ini: 48, len: 5 });
        assert_eq!(r[4], Regiao { ini: 64, len: 17 });
        assert_eq!(r[5], Regiao { ini: 96, len: 1 });
        assert_eq!(total, 112);
        for x in r {
            assert_eq!(x.ini % 16, 0);
        }
    }

    #[test]
    fn capacidade_geo_cresce_ao_dobro_ou_ao_total() {
        assert_eq!(super::capacidade_geo(100, 0), 100);
        assert_eq!(super::capacidade_geo(100, 100), 100);
        assert_eq!(super::capacidade_geo(100, 101), 200);
        assert_eq!(super::capacidade_geo(100, 200), 200);
        assert_eq!(super::capacidade_geo(100, 5000), 5000);
    }

    #[test]
    fn regioes_todas_vazias_somam_zero() {
        let (r, total) = dispor_regioes([0; 6]);
        assert_eq!(total, 0);
        assert!(r.iter().all(|x| x.len == 0 && x.ini == 0));
    }

    #[test]
    fn preencher_poe_cada_fonte_na_sua_faixa() {
        let a = [1u8; 10];
        let b: [u8; 0] = [];
        let c = [3u8; 32];
        let d = [4u8; 5];
        let e = [5u8; 17];
        let g = [6u8; 4];
        let fontes: [&[u8]; 6] = [&a, &b, &c, &d, &e, &g];
        let (r, total) = dispor_regioes(fontes.map(|s| s.len() as u64));
        let mut dst = vec![0xEEu8; total as usize];
        preencher_regioes(&mut dst, &r, &fontes);
        for (reg, src) in r.iter().zip(fontes) {
            assert_eq!(&dst[reg.ini as usize..(reg.ini + reg.len) as usize], src);
        }
        // O buraco de alinhamento não é tocado.
        assert_eq!(dst[10], 0xEE);
    }

    fn camera(yaw: f32, pitch: f32) -> super::Camera {
        super::Camera { eye: glam::Vec3::ZERO, yaw, pitch, fov_deg: 70.0, view_distance: 128.0, view: None, sky_view: None }
    }

    #[test]
    fn visao_do_ceu_e_a_do_olhar_fora_do_nadir() {
        // Fora dos polos, os giros do orientCamera são o mesmo look_to de antes: o céu de quem olha para a frente
        // não mudou.
        for (yaw, pitch) in [(0.0, 0.0), (37.0, 20.0), (-140.0, -65.0), (275.0, 80.0)] {
            let c = camera(yaw, pitch);
            let antes = glam::Mat4::look_to_rh(glam::Vec3::ZERO, c.forward(), glam::Vec3::Y);
            assert!(c.sky_view().abs_diff_eq(antes, 1e-5), "yaw {yaw} pitch {pitch}");
        }
    }

    #[test]
    fn visao_do_ceu_nao_pula_olhando_reto_para_baixo_ou_para_cima() {
        // O look_to com o Y para cima degenerava no nadir e no zênite (frente paralela ao Y): o céu trocava de
        // posição conforme o yaw. Agora a matriz é finita e gira junto com o yaw, de grau em grau.
        for pitch in [90.0f32, -90.0] {
            let mut anterior = camera(0.0, pitch).sky_view();
            for yaw in 1..=360 {
                let m = camera(yaw as f32, pitch).sky_view();
                assert!(m.is_finite(), "yaw {yaw} pitch {pitch}");
                // O sol (para cima no mundo) fica na frente ou atrás da câmera, nunca de lado.
                let cima = m.transform_vector3(glam::Vec3::Y);
                assert!((cima.z.abs() - 1.0).abs() < 1e-5, "yaw {yaw} pitch {pitch}: {cima:?}");
                // Um grau de yaw gira o céu um grau (0,0175 rad), sem salto.
                let leste = (m.transform_vector3(glam::Vec3::X) - anterior.transform_vector3(glam::Vec3::X)).length();
                assert!((leste - 1.0f32.to_radians()).abs() < 1e-3, "yaw {yaw} pitch {pitch}: {leste}");
                anterior = m;
            }
        }
    }

    /// Clip (x, y) de volta para pixels de tela.
    fn px(v: [f32; 4], w: f32, h: f32) -> (f32, f32) {
        ((v[0] + 1.0) / 2.0 * w, (1.0 - v[1]) / 2.0 * h)
    }

    #[test]
    fn mira_no_centro_da_gui_como_o_guiingame() {
        // 1280x720 na escala 2: tela de GUI 640x360, mira em (313, 173) com 16 px -> (626, 346) a (658, 378).
        let q = super::crosshair_vertices(1280, 720, 2.0);
        let (x0, y0) = px(q[0], 1280.0, 720.0);
        let (x1, y1) = px(q[2], 1280.0, 720.0);
        assert!((x0 - 626.0).abs() < 1e-3 && (y0 - 346.0).abs() < 1e-3, "{x0} {y0}");
        assert!((x1 - 658.0).abs() < 1e-3 && (y1 - 378.0).abs() < 1e-3, "{x1} {y1}");
        // Tela ímpar na escala 3 (1001x701 -> GUI 334x234 pelo teto): (160, 110) x 3.
        let q = super::crosshair_vertices(1001, 701, 3.0);
        let (x0, y0) = px(q[0], 1001.0, 701.0);
        assert!((x0 - 480.0).abs() < 1e-2 && (y0 - 330.0).abs() < 1e-2, "{x0} {y0}");
    }

    #[test]
    fn mira_le_o_canto_16x16_do_icons() {
        let q = super::crosshair_vertices(854, 480, 1.0);
        let (ou, ov) = crate::ui::ICONS;
        let (us, vs) = (crate::ui::UI_SIZE as f32, crate::ui::UI_H as f32);
        assert_eq!((q[0][2], q[0][3]), (ou as f32 / us, ov as f32 / vs));
        assert_eq!((q[2][2], q[2][3]), ((ou + 16) as f32 / us, (ov + 16) as f32 / vs));
        // Dois triângulos que cobrem o quadro: a, b, c e a, c, d.
        assert_eq!(q[0], q[3]);
        assert_eq!(q[2], q[4]);
    }

    #[test]
    fn formato_da_superficie_sem_vistas_nao_pede_view_formats() {
        use super::surface_formats;
        use wgpu::TextureFormat::*;
        // Vulkan: superfície sRGB e a vista sem sRGB.
        assert_eq!(surface_formats(&[Bgra8Unorm, Bgra8UnormSrgb], true), (Bgra8UnormSrgb, Bgra8Unorm));
        // GL sem SURFACE_VIEW_FORMATS: o mesmo formato sem sRGB nos dois (o `configure` não pede vistas).
        assert_eq!(surface_formats(&[Rgba8UnormSrgb, Rgba8Unorm], false), (Rgba8Unorm, Rgba8Unorm));
        // Só sRGB disponível: abre com a vista igual à superfície.
        assert_eq!(surface_formats(&[Rgba8UnormSrgb], false), (Rgba8UnormSrgb, Rgba8UnormSrgb));
        // Sem sRGB na lista com vistas: a vista é o próprio formato.
        assert_eq!(surface_formats(&[Bgra8Unorm], true), (Bgra8Unorm, Bgra8Unorm));
    }

    /// Corpo de uma função WGSL (do `fn nome(` até a primeira `}`).
    fn corpo(nome: &str) -> &'static str {
        let inicio = SHADER.find(&format!("fn {nome}(")).expect("função no shader");
        let resto = &SHADER[inicio..];
        &resto[..resto.find('}').unwrap() + 1]
    }

    /// A matriz do pontilhado é uma permutação de 0..15 (cada nível de cobertura acende um pixel a mais do bloco
    /// 4x4) e as duas versões pontilhadas descartam pelo limiar dela.
    #[test]
    fn pontilhado_usa_a_matriz_de_bayer_inteira() {
        let c = corpo("bayer4");
        let lista = &c[c.find("array<f32, 16>(").unwrap() + 15..];
        let mut v: Vec<u32> = lista[..lista.find(')').unwrap()].split(',').map(|n| n.trim().parse::<f32>().unwrap() as u32).collect();
        v.sort_unstable();
        assert_eq!(v, (0..16).collect::<Vec<u32>>());
        for f in ["fs_cutout_dither", "fs_translucent_dither"] {
            assert!(corpo(f).contains("i.color.a <= bayer4(i.clip.xy)"), "{f}");
        }
        use super::{is_dither, Tex, ADDITIVE, DITHER};
        assert!(is_dither(Tex::Custom(7 | DITHER)) && !is_dither(Tex::Custom(7)) && !is_dither(Tex::Blocks));
        assert_eq!(ADDITIVE & DITHER, 0);
    }

    #[test]
    fn limiares_de_recorte_como_o_alphafunc_do_java() {
        // Blocos: GREATER 0,5 (passa se alfa > 0,5). Entidades e mão: GREATER 0,1.
        assert!(corpo("fs_cutout_block").contains("c.a <= 0.5"));
        // SOLID não testa alfa.
        assert!(!corpo("fs_solid_block").contains("discard"));
        // CUTOUT: sem mipmap, mesmo limiar.
        assert!(corpo("fs_cutout_block_nomip").contains("textureSampleLevel") && corpo("fs_cutout_block_nomip").contains("c.a <= 0.5"));
        assert!(corpo("fs_cutout").contains("c.a < 0.1"));
    }
}
