//! Geometria do céu da 1.8.9: domo (`RenderGlobal.renderSky`/`generateSky`), estrelas
//! (`renderStars`), sol, lua, nascer/pôr do sol, céu do End e nuvens (rápidas e fancy).
//! Tudo em coordenadas relativas ao olho; cada `SkyDraw` leva a matriz do modelo.

use glam::{Mat4, Vec3};
use mc_world::jmath::{cos, sin, JRandom};

use crate::sky::PI;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SkyVertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SkyTex {
    White,
    Sun,
    Moon,
    Clouds,
    EndSky,
    Rain,
    Snow,
    /// Textura de uma camada do céu do pacote (`CustomSky` do OptiFine), pelo índice do carregamento.
    Custom(u8),
}

impl SkyTex {
    /// Número estável da textura (as camadas do pacote vêm depois das fixas).
    pub fn key(self) -> u64 {
        match self {
            SkyTex::White => 0,
            SkyTex::Sun => 1,
            SkyTex::Moon => 2,
            SkyTex::Clouds => 3,
            SkyTex::EndSky => 4,
            SkyTex::Rain => 5,
            SkyTex::Snow => 6,
            SkyTex::Custom(i) => 7 + i as u64,
        }
    }
}

/// `tryBlendFuncSeparate`: Alpha = (770, 771, 1, 0), Additive = (770, 1, 1, 0). As outras são os
/// `Blender.setupBlend` do OptiFine para as camadas do céu do pacote (`blendFunc` sem separar o alfa).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SkyBlend {
    Opaque,
    Alpha,
    Additive,
    /// `subtract`: (775, 0).
    Subtract,
    /// `multiply`: (774, 771).
    Multiply,
    /// `dodge`: (1, 1).
    Dodge,
    /// `burn`: (0, 769).
    Burn,
    /// `screen`: (1, 769).
    Screen,
    /// `overlay`: (774, 768).
    Overlay,
}

impl SkyBlend {
    /// O mais próximo entre os três dos pipelines de shaderpack (0 opaco, 1 alfa, 2 aditivo).
    pub fn base(self) -> u8 {
        match self {
            SkyBlend::Opaque => 0,
            SkyBlend::Alpha | SkyBlend::Multiply | SkyBlend::Burn | SkyBlend::Overlay => 1,
            SkyBlend::Additive | SkyBlend::Subtract | SkyBlend::Dodge | SkyBlend::Screen => 2,
        }
    }
}

/// Uma camada do céu do pacote já avaliada neste quadro (`CustomSkyLayer.render`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyLayer {
    pub tex: u8,
    /// `blend`; `replace` é `Opaque` com o teste de alfa (`enableAlpha` + `disableBlend`).
    pub blend: SkyBlend,
    pub replace: bool,
    /// Brilho de posição x clima x horário, de 0 a 1.
    pub brightness: f32,
    /// `rotate(360 * (dia + ângulo * speed), axis)` (identidade com `rotate=false`).
    pub rotation: Mat4,
}

/// Cor do `GlStateManager.color` de cada `Blender.setupBlend` com o brilho `b`.
fn layer_color(l: &SkyLayer) -> [f32; 4] {
    let b = l.brightness;
    match l.blend {
        SkyBlend::Multiply => [b, b, b, b],
        SkyBlend::Subtract | SkyBlend::Dodge | SkyBlend::Burn | SkyBlend::Screen | SkyBlend::Overlay => [b, b, b, 1.0],
        _ => [1.0, 1.0, 1.0, b],
    }
}

/// Faces do `CustomSkyLayer.render` (lado, giro extra sobre o `rotate(90, X) * rotate(-90, Z)`), na ordem do Java.
const LAYER_SIDES: [(u8, f32, Vec3); 6] = [(4, 0.0, Vec3::X), (1, 90.0, Vec3::X), (0, -90.0, Vec3::X), (5, 90.0, Vec3::Z), (2, 180.0, Vec3::Z), (3, 270.0, Vec3::Z)];

/// As seis faces de ±100 de uma camada (`renderSide`): a célula `lado % 3`, `lado / 3` da grade 3x2 da textura.
fn layer_draw(l: &SkyLayer, out: &mut SkyList) {
    let model = rot(-90.0, Vec3::Y) * l.rotation * rot(90.0, Vec3::X) * rot(-90.0, Vec3::Z);
    let blend = if l.replace { SkyBlend::Opaque } else { l.blend };
    let d = out.push(SkyTex::Custom(l.tex), blend, model);
    d.alpha_test = l.replace;
    let c = layer_color(l);
    for (side, deg, axis) in LAYER_SIDES {
        let m = rot(deg, axis);
        let (tx, ty) = ((side % 3) as f32 / 3.0, (side / 3) as f32 / 2.0);
        let p = |x: f32, z: f32| m.transform_point3(Vec3::new(x, -100.0, z)).to_array();
        let third = 1.0 / 3.0;
        d.quad([
            v(p(-100.0, -100.0), [tx, ty], c),
            v(p(-100.0, 100.0), [tx, ty + 0.5], c),
            v(p(100.0, 100.0), [tx + third, ty + 0.5], c),
            v(p(100.0, -100.0), [tx + third, ty], c),
        ]);
    }
}

#[derive(Clone, Debug)]
pub struct SkyDraw {
    pub tex: SkyTex,
    pub blend: SkyBlend,
    pub fog: bool,
    pub depth_test: bool,
    pub depth_write: bool,
    pub color_write: bool,
    pub alpha_test: bool,
    /// Descarta as faces de costas (`GL_CULL_FACE`, frente anti-horária). O `renderWorldPass` liga o cull antes
    /// do `renderSky`; nuvens e chuva desligam (`disableCull`).
    pub cull: bool,
    /// Multiplicador do plano distante da projeção (`farPlaneDistance * mul`): céu 2, nuvens 4, resto √2.
    pub far_mul: f32,
    /// Plano distante mínimo: o céu usa o `clipDistance` do OptiFine, que não fica abaixo de 173 (a quina do cubo
    /// de ±100 das camadas do pacote fica a √3 x 100).
    pub min_far: f32,
    pub model: Mat4,
    /// Lista de triângulos (os quadrados do Java já vêm divididos em dois).
    pub verts: Vec<SkyVertex>,
    /// Desenha os vértices do desenho anterior da lista (`verts` fica vazio): a segunda passada das nuvens fancy.
    pub repeat_prev: bool,
}

impl SkyDraw {
    fn new(tex: SkyTex, blend: SkyBlend, model: Mat4) -> Self {
        Self { tex, blend, fog: false, depth_test: false, depth_write: false, color_write: true, alpha_test: false, cull: false, far_mul: 2.0, min_far: 0.0, model, verts: Vec::new(), repeat_prev: false }
    }

    /// Plano distante da projeção deste desenho com a distância de renderização `view_distance` (em blocos).
    pub fn far(&self, view_distance: f32) -> f32 {
        (view_distance * self.far_mul).max(self.min_far)
    }

    /// Quadrado na ordem de vértices do Java (GL_QUADS).
    pub fn quad(&mut self, v: [SkyVertex; 4]) {
        self.verts.extend_from_slice(&[v[0], v[1], v[2], v[0], v[2], v[3]]);
    }
}

/// Desenhos do céu de um quadro, reaproveitados no quadro seguinte: `clear` guarda os `SkyDraw` e a memória dos
/// vértices de cada um, então depois dos primeiros quadros montar o céu, as nuvens e a chuva não aloca.
#[derive(Default)]
pub struct SkyList {
    draws: Vec<SkyDraw>,
    len: usize,
}

impl SkyList {
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Próximo desenho, com os valores de `SkyDraw::new` e sem vértices.
    pub fn push(&mut self, tex: SkyTex, blend: SkyBlend, model: Mat4) -> &mut SkyDraw {
        if self.len == self.draws.len() {
            self.draws.push(SkyDraw::new(tex, blend, model));
        } else {
            let d = &mut self.draws[self.len];
            let mut verts = std::mem::take(&mut d.verts);
            verts.clear();
            *d = SkyDraw { verts, ..SkyDraw::new(tex, blend, model) };
        }
        self.len += 1;
        &mut self.draws[self.len - 1]
    }

    pub fn as_slice(&self) -> &[SkyDraw] {
        &self.draws[..self.len]
    }

    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, SkyDraw> {
        self.draws[..self.len].iter_mut()
    }

    /// Fica só com os desenhos em que `keep` é verdadeiro, na mesma ordem; os outros voltam para a reserva.
    pub fn retain(&mut self, keep: impl Fn(&SkyDraw) -> bool) {
        let mut w = 0;
        for r in 0..self.len {
            if keep(&self.draws[r]) {
                self.draws.swap(w, r);
                w += 1;
            }
        }
        self.len = w;
    }
}

fn v(pos: [f32; 3], uv: [f32; 2], color: [f32; 4]) -> SkyVertex {
    SkyVertex { pos, uv, color }
}

fn rot(deg: f32, axis: Vec3) -> Mat4 {
    Mat4::from_axis_angle(axis, deg.to_radians())
}

/// `star_vertices`, calculado uma vez (o Java também monta as estrelas uma vez, no `starVBO`).
fn stars() -> &'static [[f32; 3]] {
    static S: std::sync::OnceLock<Vec<[f32; 3]>> = std::sync::OnceLock::new();
    S.get_or_init(star_vertices)
}

/// Vértices de `RenderGlobal.renderStars` (1500 tentativas, semente 10842).
pub fn star_vertices() -> Vec<[f32; 3]> {
    let mut rng = JRandom::new(10842);
    let mut out = Vec::new();
    for _ in 0..1500 {
        let mut d0 = (rng.next_float() * 2.0 - 1.0) as f64;
        let mut d1 = (rng.next_float() * 2.0 - 1.0) as f64;
        let mut d2 = (rng.next_float() * 2.0 - 1.0) as f64;
        let d3 = (0.15f32 + rng.next_float() * 0.1) as f64;
        let mut d4 = d0 * d0 + d1 * d1 + d2 * d2;
        if d4 < 1.0 && d4 > 0.01 {
            d4 = 1.0 / d4.sqrt();
            d0 *= d4;
            d1 *= d4;
            d2 *= d4;
            let (d5, d6, d7) = (d0 * 100.0, d1 * 100.0, d2 * 100.0);
            let d8 = d0.atan2(d2);
            let (d9, d10) = (d8.sin(), d8.cos());
            let d11 = (d0 * d0 + d2 * d2).sqrt().atan2(d1);
            let (d12, d13) = (d11.sin(), d11.cos());
            let d14 = rng.next_double() * std::f64::consts::PI * 2.0;
            let (d15, d16) = (d14.sin(), d14.cos());
            for j in 0..4i32 {
                let d18 = ((j & 2) - 1) as f64 * d3;
                let d19 = (((j + 1) & 2) - 1) as f64 * d3;
                let d21 = d18 * d16 - d19 * d15;
                let d22 = d19 * d16 + d18 * d15;
                let d23 = d21 * d12 + 0.0 * d13;
                let d24 = 0.0 * d12 - d21 * d13;
                let d25 = d24 * d9 - d22 * d10;
                let d26 = d22 * d9 + d24 * d10;
                out.push([(d5 + d25) as f32, (d6 + d23) as f32, (d7 + d26) as f32]);
            }
        }
    }
    out
}

/// Lado da grade do céu: o OptiFine troca os ±384 fixos do vanilla por `(renderDistance / 64 + 1) * 64 + 64`,
/// com `renderDistance` = chunks x 16 (divisão inteira), e refaz as listas quando a distância muda. Com 10 chunks
/// dá 256: o plano do horizonte acaba antes do plano distante (320) e a borda dele aparece, como no OptiFine.
pub fn sky_grid_half(render_distance_chunks: i32) -> i32 {
    (render_distance_chunks.max(0) * 16 / 64 + 1) * 64 + 64
}

/// `RenderGlobal.renderSky(builder, y, flip)` do OptiFine: quadrados 64x64 de -h a h + 64.
fn dome(y: f32, flip: bool, color: [f32; 4], half: i32, d: &mut SkyDraw) {
    let mut k = -half;
    while k <= half {
        let mut l = -half;
        while l <= half {
            let (mut f, mut f1) = (k as f32, (k + 64) as f32);
            if flip {
                f1 = k as f32;
                f = (k + 64) as f32;
            }
            let (l0, l1) = (l as f32, (l + 64) as f32);
            d.quad([v([f, y, l0], [0.0; 2], color), v([f1, y, l0], [0.0; 2], color), v([f1, y, l1], [0.0; 2], color), v([f, y, l1], [0.0; 2], color)]);
            l += 64;
        }
        k += 64;
    }
}

/// Tudo que o céu consulta, já calculado pelo `sky.rs`.
pub struct SkyFrame<'a> {
    pub dimension: i32,
    pub surface: bool,
    pub sky_colored: bool,
    pub sky_color: [f32; 3],
    pub angle: f32,
    pub rain: f32,
    pub star_brightness: f32,
    pub moon_phase: i32,
    pub sunrise: Option<[f32; 4]>,
    /// `eyeY - world.getHorizon()`.
    pub eye_above_horizon: f64,
    /// Distância de renderização em chunks (o tamanho da grade do céu, `sky_grid_half`).
    pub render_distance: i32,
    /// Camadas ativas do céu do pacote, em ordem, e se a dimensão tem alguma (`CustomSky.hasSkyLayers`:
    /// então não há estrelas).
    pub layers: &'a [SkyLayer],
    pub has_layers: bool,
    /// OptiFine `Config.isSkyEnabled` (domos de cima e de baixo), `isStarsEnabled` e `isSunMoonEnabled`
    /// (sol, lua e o leque do pôr do sol). O plano preto abaixo do horizonte não depende de nenhum.
    pub sky_on: bool,
    pub stars_on: bool,
    pub sun_moon_on: bool,
    /// "Céu completo" (`lz_interface.ceuCompleto`): com camadas do pacote ativas, a caixa delas fica inteira também
    /// abaixo do horizonte. Ver [`void_open`].
    pub full_sky: bool,
}

/// Com o "Céu completo" e alguma camada do pacote ativa neste quadro, o céu abaixo do horizonte fica aberto: sem a
/// caixa preta do vazio (o bloco `d0 < 0` do `renderSky`) e sem o plano escuro do horizonte (`glSkyList2`), que vêm
/// depois das camadas e cobririam a metade de baixo delas. O PolyPatcher (`playerVoidRendering`) e o Smooth Skies
/// 1.8.9 (`removeVoidBox`) já pulam a caixa preta; aqui o plano escuro também sai. Sem camada ativa (pacote sem céu,
/// ou um que só tem camadas de noite, de dia) não há o que mostrar embaixo e tudo fica como no OptiFine. Com
/// `ofSky` desligado o plano escuro já não existe; só a caixa preta sai.
pub fn void_open(f: &SkyFrame) -> bool {
    f.full_sky && !f.layers.is_empty()
}

/// `EntityRenderer.clipDistance` do OptiFine: `farPlaneDistance * 2`, nunca abaixo disto.
pub const SKY_MIN_CLIP: f32 = 173.0;

/// `RenderGlobal.renderSky(pt, pass)`: todas as chamadas de desenho do céu, em ordem, no fim de `out`. O OptiFine
/// só chama o `renderSky` (céu do pacote e do End inclusive) com `ofSky`, `ofSunMoon` ou `ofStars` ligado.
pub fn sky_draws(f: &SkyFrame, out: &mut SkyList) {
    if !(f.sky_on || f.sun_moon_on || f.stars_on) {
        return;
    }
    let first = out.len;
    sky_draws_inner(f, out);
    for d in &mut out.draws[first..out.len] {
        d.min_far = SKY_MIN_CLIP;
        // O `renderSky` roda com o cull ligado. Quase tudo nele já está de frente para o olho, mas o plano escuro
        // (`glSkyList2`, virado para cima) passa para ACIMA do olho quando ele está abaixo do horizonte
        // (`translate(0, -(d0 - 16), 0)` com d0 < 0) e aí mostra as costas: no OptiFine ele some e o céu do pacote
        // aparece inteiro; sem o cull ele cobria o alto do céu com o degradê da névoa.
        d.cull = true;
    }
}

fn sky_draws_inner(f: &SkyFrame, out: &mut SkyList) {
    if f.dimension == 1 {
        // renderSkyEnd: seis faces com a textura do End, cor 40/255.
        let c = [40.0 / 255.0, 40.0 / 255.0, 40.0 / 255.0, 1.0];
        for i in 0..6 {
            let m = match i {
                1 => rot(90.0, Vec3::X),
                2 => rot(-90.0, Vec3::X),
                3 => rot(180.0, Vec3::X),
                4 => rot(90.0, Vec3::Z),
                5 => rot(-90.0, Vec3::Z),
                _ => Mat4::IDENTITY,
            };
            out.push(SkyTex::EndSky, SkyBlend::Alpha, m).quad([
                v([-100.0, -100.0, -100.0], [0.0, 0.0], c),
                v([-100.0, -100.0, 100.0], [0.0, 16.0], c),
                v([100.0, -100.0, 100.0], [16.0, 16.0], c),
                v([100.0, -100.0, -100.0], [16.0, 0.0], c),
            ]);
        }
        return;
    }
    if !f.surface {
        return;
    }
    let [r, g, b] = f.sky_color;
    let half = sky_grid_half(f.render_distance);
    // Domo do céu, com neblina.
    if f.sky_on {
        let d = out.push(SkyTex::White, SkyBlend::Opaque, Mat4::IDENTITY);
        d.fog = true;
        dome(16.0, false, [r, g, b, 1.0], half, d);
    }

    // Nascer/pôr do sol: leque colorido.
    if let Some(a) = f.sunrise.filter(|_| f.sun_moon_on) {
        let sgn = if sin(f.angle * PI * 2.0) < 0.0 { 180.0 } else { 0.0 };
        let m = rot(90.0, Vec3::X) * rot(sgn, Vec3::Z) * rot(90.0, Vec3::Z);
        let d = out.push(SkyTex::White, SkyBlend::Alpha, m);
        let center = v([0.0, 100.0, 0.0], [0.0; 2], [a[0], a[1], a[2], a[3]]);
        let rim = |l: i32| {
            let f21 = l as f32 * PI * 2.0 / 16.0;
            let (f12, f13) = (sin(f21), cos(f21));
            v([f12 * 120.0, f13 * 120.0, -f13 * 40.0 * a[3]], [0.0; 2], [a[0], a[1], a[2], 0.0])
        };
        for l in 0..16 {
            d.verts.extend_from_slice(&[center, rim(l), rim(l + 1)]);
        }
    }

    // OptiFine: as camadas do céu do pacote entram aqui, depois do `rotate(-90, Y)` e antes do giro do sol.
    for l in f.layers {
        layer_draw(l, out);
    }

    // Sol, lua e estrelas (mesma rotação), aditivos.
    let m = rot(-90.0, Vec3::Y) * rot(f.angle * 360.0, Vec3::X);
    let a = 1.0 - f.rain;
    let s = 30.0;
    let w = [1.0, 1.0, 1.0, a];
    if f.sun_moon_on {
        out.push(SkyTex::Sun, SkyBlend::Additive, m).quad([v([-s, 100.0, -s], [0.0, 0.0], w), v([s, 100.0, -s], [1.0, 0.0], w), v([s, 100.0, s], [1.0, 1.0], w), v([-s, 100.0, s], [0.0, 1.0], w)]);
        let s = 20.0;
        let (k, i1) = (f.moon_phase % 4, f.moon_phase / 4 % 2);
        let (u0, v0) = (k as f32 / 4.0, i1 as f32 / 2.0);
        let (u1, v1) = ((k + 1) as f32 / 4.0, (i1 + 1) as f32 / 2.0);
        out.push(SkyTex::Moon, SkyBlend::Additive, m).quad([v([-s, -100.0, s], [u1, v1], w), v([s, -100.0, s], [u0, v1], w), v([s, -100.0, -s], [u0, v0], w), v([-s, -100.0, -s], [u1, v0], w)]);
    }
    let sb = f.star_brightness * a;
    if sb > 0.0 && f.stars_on && !f.has_layers {
        let c = [sb, sb, sb, sb];
        let st = out.push(SkyTex::White, SkyBlend::Additive, m);
        for q in stars().chunks(4) {
            st.quad([v(q[0], [0.0; 2], c), v(q[1], [0.0; 2], c), v(q[2], [0.0; 2], c), v(q[3], [0.0; 2], c)]);
        }
    }

    if void_open(f) {
        return;
    }
    // Abaixo do horizonte: plano preto e caixa escura quando o olho está abaixo de 63.
    let d0 = f.eye_above_horizon;
    let black = [0.0, 0.0, 0.0, 1.0];
    if d0 < 0.0 {
        let d = out.push(SkyTex::White, SkyBlend::Opaque, Mat4::from_translation(Vec3::new(0.0, 12.0, 0.0)));
        d.fog = true;
        dome(-16.0, true, black, half, d);
        let f19 = -((d0 + 65.0) as f32);
        let d = out.push(SkyTex::White, SkyBlend::Opaque, Mat4::IDENTITY);
        d.fog = true;
        let p = |x: f32, y: f32, z: f32| v([x, y, z], [0.0; 2], black);
        d.quad([p(-1.0, f19, 1.0), p(1.0, f19, 1.0), p(1.0, -1.0, 1.0), p(-1.0, -1.0, 1.0)]);
        d.quad([p(-1.0, -1.0, -1.0), p(1.0, -1.0, -1.0), p(1.0, f19, -1.0), p(-1.0, f19, -1.0)]);
        d.quad([p(1.0, -1.0, -1.0), p(1.0, -1.0, 1.0), p(1.0, f19, 1.0), p(1.0, f19, -1.0)]);
        d.quad([p(-1.0, f19, -1.0), p(-1.0, f19, 1.0), p(-1.0, -1.0, 1.0), p(-1.0, -1.0, -1.0)]);
        d.quad([p(-1.0, -1.0, -1.0), p(-1.0, -1.0, 1.0), p(1.0, -1.0, 1.0), p(1.0, -1.0, -1.0)]);
    }
    if f.sky_on {
        let c = if f.sky_colored { [r * 0.2 + 0.04, g * 0.2 + 0.04, b * 0.6 + 0.1, 1.0] } else { [r, g, b, 1.0] };
        let d = out.push(SkyTex::White, SkyBlend::Opaque, Mat4::from_translation(Vec3::new(0.0, -((d0 - 16.0) as f32), 0.0)));
        d.fog = true;
        dome(-16.0, true, c, half, d);
    }
}

/// Dados das nuvens (`renderClouds`).
pub struct CloudFrame {
    /// 1 = rápidas, 2 = fancy.
    pub mode: u8,
    pub color: [f32; 3],
    /// Altura do olho interpolada.
    pub eye_y: f32,
    pub cloud_height: f32,
    /// `cloudTickCounter + pt`.
    pub ticks: f64,
    /// Posição X/Z do olho interpolada.
    pub x: f64,
    pub z: f64,
}

/// `renderClouds`: os desenhos das nuvens no fim de `out`.
pub fn cloud_draws(c: &CloudFrame, out: &mut SkyList) {
    let [r, g, b] = c.color;
    let f3 = c.cloud_height - c.eye_y + 0.33;
    if c.mode != 2 {
        let f10 = 4.8828125E-4f32;
        let mut d0 = c.x + c.ticks * 0.029999999329447746;
        let mut d1 = c.z;
        let k = (d0 / 2048.0).floor() as i32;
        let l = (d1 / 2048.0).floor() as i32;
        d0 -= (k * 2048) as f64;
        d1 -= (l * 2048) as f64;
        let f8 = (d0 * 4.8828125E-4) as f32;
        let f9 = (d1 * 4.8828125E-4) as f32;
        let d = out.push(SkyTex::Clouds, SkyBlend::Alpha, Mat4::IDENTITY);
        d.fog = true;
        d.depth_test = true;
        d.depth_write = true;
        d.alpha_test = true;
        d.far_mul = 4.0;
        let col = [r, g, b, 0.8];
        let mut i1 = -256;
        while i1 < 256 {
            let mut j1 = -256;
            while j1 < 256 {
                let (a0, a1, b0, b1) = (i1 as f32, (i1 + 32) as f32, j1 as f32, (j1 + 32) as f32);
                d.quad([
                    v([a0, f3, b1], [a0 * f10 + f8, b1 * f10 + f9], col),
                    v([a1, f3, b1], [a1 * f10 + f8, b1 * f10 + f9], col),
                    v([a1, f3, b0], [a1 * f10 + f8, b0 * f10 + f9], col),
                    v([a0, f3, b0], [a0 * f10 + f8, b0 * f10 + f9], col),
                ]);
                j1 += 32;
            }
            i1 += 32;
        }
        return;
    }
    // Fancy: caixas de 12x4x12 blocos; duas passagens (profundidade e cor).
    let d0 = (c.x + c.ticks * 0.029999999329447746) / 12.0;
    let d2 = c.z / 12.0 + 0.33000001311302185;
    let i = (d0 / 2048.0).floor() as i32;
    let j = (d2 / 2048.0).floor() as i32;
    let d1 = d0 - (i * 2048) as f64;
    let d2 = d2 - (j * 2048) as f64;
    let (f4, f5, f6) = (r, g, b);
    let (f26, f27, f28) = (f4 * 0.9, f5 * 0.9, f6 * 0.9);
    let (f10, f11, f12) = (f4 * 0.7, f5 * 0.7, f6 * 0.7);
    let (f13, f14, f15) = (f4 * 0.8, f5 * 0.8, f6 * 0.8);
    let f16 = 0.00390625f32;
    let f17 = d1.floor() as f32 * f16;
    let f18 = d2.floor() as f32 * f16;
    let f19 = (d1 - d1.floor()) as f32;
    let f20 = (d2 - d2.floor()) as f32;
    let eps = 9.765625E-4f32;
    // Duas passadas com os mesmos vértices: só profundidade e depois cor (a segunda repete os da primeira).
    let first = out.push(SkyTex::Clouds, SkyBlend::Alpha, Mat4::IDENTITY);
    first.color_write = false;
    let verts = &mut first.verts;
    // As posições já levam a escala (12, 1, 12) do `GlStateManager.scale`.
    let mut q = |p: [[f32; 3]; 4], uv: [[f32; 2]; 4], col: [f32; 3]| {
        let c4 = [col[0], col[1], col[2], 0.8];
        let vs = [v([p[0][0] * 12.0, p[0][1], p[0][2] * 12.0], uv[0], c4), v([p[1][0] * 12.0, p[1][1], p[1][2] * 12.0], uv[1], c4), v([p[2][0] * 12.0, p[2][1], p[2][2] * 12.0], uv[2], c4), v([p[3][0] * 12.0, p[3][1], p[3][2] * 12.0], uv[3], c4)];
        verts.extend_from_slice(&[vs[0], vs[1], vs[2], vs[0], vs[2], vs[3]]);
    };
    for j1 in -3..=4i32 {
        for k1 in -3..=4i32 {
            let f22 = (j1 * 8) as f32;
            let f23 = (k1 * 8) as f32;
            let f24 = f22 - f19;
            let f25 = f23 - f20;
            let u = |x: f32| x * f16 + f17;
            let w = |z: f32| z * f16 + f18;
            if f3 > -5.0 {
                let y = f3;
                q(
                    [[f24, y, f25 + 8.0], [f24 + 8.0, y, f25 + 8.0], [f24 + 8.0, y, f25], [f24, y, f25]],
                    [[u(f22), w(f23 + 8.0)], [u(f22 + 8.0), w(f23 + 8.0)], [u(f22 + 8.0), w(f23)], [u(f22), w(f23)]],
                    [f10, f11, f12],
                );
            }
            if f3 <= 5.0 {
                let y = f3 + 4.0 - eps;
                q(
                    [[f24, y, f25 + 8.0], [f24 + 8.0, y, f25 + 8.0], [f24 + 8.0, y, f25], [f24, y, f25]],
                    [[u(f22), w(f23 + 8.0)], [u(f22 + 8.0), w(f23 + 8.0)], [u(f22 + 8.0), w(f23)], [u(f22), w(f23)]],
                    [f4, f5, f6],
                );
            }
            if j1 > -1 {
                for l1 in 0..8 {
                    let l = l1 as f32;
                    let x = f24 + l;
                    let uu = u(f22 + l + 0.5);
                    q(
                        [[x, f3, f25 + 8.0], [x, f3 + 4.0, f25 + 8.0], [x, f3 + 4.0, f25], [x, f3, f25]],
                        [[uu, w(f23 + 8.0)], [uu, w(f23 + 8.0)], [uu, w(f23)], [uu, w(f23)]],
                        [f26, f27, f28],
                    );
                }
            }
            if j1 <= 1 {
                for i2 in 0..8 {
                    let l = i2 as f32;
                    let x = f24 + l + 1.0 - eps;
                    let uu = u(f22 + l + 0.5);
                    q(
                        [[x, f3, f25 + 8.0], [x, f3 + 4.0, f25 + 8.0], [x, f3 + 4.0, f25], [x, f3, f25]],
                        [[uu, w(f23 + 8.0)], [uu, w(f23 + 8.0)], [uu, w(f23)], [uu, w(f23)]],
                        [f26, f27, f28],
                    );
                }
            }
            if k1 > -1 {
                for j2 in 0..8 {
                    let l = j2 as f32;
                    let z = f25 + l;
                    let ww = w(f23 + l + 0.5);
                    q(
                        [[f24, f3 + 4.0, z], [f24 + 8.0, f3 + 4.0, z], [f24 + 8.0, f3, z], [f24, f3, z]],
                        [[u(f22), ww], [u(f22 + 8.0), ww], [u(f22 + 8.0), ww], [u(f22), ww]],
                        [f13, f14, f15],
                    );
                }
            }
            if k1 <= 1 {
                for k2 in 0..8 {
                    let l = k2 as f32;
                    let z = f25 + l + 1.0 - eps;
                    let ww = w(f23 + l + 0.5);
                    q(
                        [[f24, f3 + 4.0, z], [f24 + 8.0, f3 + 4.0, z], [f24 + 8.0, f3, z], [f24, f3, z]],
                        [[u(f22), ww], [u(f22 + 8.0), ww], [u(f22 + 8.0), ww], [u(f22), ww]],
                        [f13, f14, f15],
                    );
                }
            }
        }
    }
    let second = out.push(SkyTex::Clouds, SkyBlend::Alpha, Mat4::IDENTITY);
    second.repeat_prev = true;
    let n = out.len;
    for d in &mut out.draws[n - 2..n] {
        d.fog = true;
        d.depth_test = true;
        d.depth_write = true;
        d.alpha_test = true;
        d.far_mul = 4.0;
    }
}

/// O que `EntityRenderer.renderRainSnow` pergunta ao mundo.
pub trait WeatherWorld {
    /// `World.getBiomeGenForCoords`: id do bioma da coluna.
    fn biome(&self, x: i32, z: i32) -> u8;
    /// `World.getPrecipitationHeight(pos).getY()`.
    fn precipitation_height(&self, x: i32, z: i32) -> i32;
    /// (céu, bloco) de `getCombinedLight(pos, 0)`.
    fn light(&self, x: i32, y: i32, z: i32) -> (u8, u8);
}

/// Parâmetros de um quadro de chuva/neve.
pub struct WeatherFrame<'a> {
    /// `world.getRainStrength(pt)`.
    pub strength: f32,
    pub fancy: bool,
    /// `rendererUpdateCount`.
    pub ticks: i32,
    pub pt: f32,
    /// `entity.posX/Y/Z` (posição do tick, sem interpolar).
    pub pos: [f64; 3],
    /// Posição interpolada dos pés (`lastTickPos + (pos - lastTickPos) * pt`).
    pub feet: [f64; 3],
    /// `EntityRenderer.lightmapColors` (céu * 16 + bloco), em gama.
    pub lightmap: &'a [[u8; 3]; 256],
}

/// `rainXCoords`/`rainYCoords` do construtor do `EntityRenderer` (32x32).
fn rain_coords() -> &'static [(f32, f32); 1024] {
    static T: std::sync::OnceLock<Box<[(f32, f32); 1024]>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut t = Box::new([(0f32, 0f32); 1024]);
        for i in 0..32usize {
            for j in 0..32usize {
                let f = (j as i32 - 16) as f32;
                let f1 = (i as i32 - 16) as f32;
                let f2 = ((f * f + f1 * f1) as f64).sqrt() as f32;
                t[i << 5 | j] = (-f1 / f2, f / f2);
            }
        }
        t
    })
}

/// `EntityRenderer.renderRainSnow`: quadrados de chuva e neve ao redor do jogador. A geometria sai
/// relativa aos pés (o `setTranslation(-d0, -d1, -d2)` do Java); o chamador aplica o deslocamento da câmera.
/// Põe no fim de `out` no máximo dois desenhos (chuva e neve), nessa ordem, só os que têm vértices.
pub fn weather_draws(f: &WeatherFrame, world: &dyn WeatherWorld, out: &mut SkyList) {
    let strength = f.strength;
    if strength <= 0.0 {
        return;
    }
    let (i, j, k) = (f.pos[0].floor() as i32, f.pos[1].floor() as i32, f.pos[2].floor() as i32);
    let l = f.feet[1].floor() as i32;
    let i1 = if f.fancy { 10 } else { 5 };
    let f1 = f.ticks as f32 + f.pt;
    let coords = rain_coords();
    let mut rng = JRandom::new(0);
    let at = out.len;
    out.push(SkyTex::Rain, SkyBlend::Alpha, Mat4::IDENTITY);
    out.push(SkyTex::Snow, SkyBlend::Alpha, Mat4::IDENTITY);
    let [rain, snow] = &mut out.draws[at..at + 2] else { unreachable!() };
    for d in [&mut *rain, &mut *snow] {
        d.fog = true;
        d.depth_test = true;
        d.alpha_test = true;
        d.far_mul = std::f32::consts::SQRT_2;
    }
    let rel = |x: f64, y: f64, z: f64| [(x - f.feet[0]) as f32, (y - f.feet[1]) as f32, (z - f.feet[2]) as f32];
    let lm = |sky: u8, blk: u8| {
        let c = f.lightmap[(sky as usize & 15) * 16 + (blk as usize & 15)];
        [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0]
    };
    for k1 in (k - i1)..=(k + i1) {
        for l1 in (i - i1)..=(i + i1) {
            let i2 = ((k1 - k + 16) * 32 + l1 - i + 16) as usize;
            let (cx, cy) = coords[i2];
            // O índice central (0/0) é NaN no Java: o quadrado some na rasterização.
            if cx.is_nan() || cy.is_nan() {
                continue;
            }
            let (d3, d4) = (cx as f64 * 0.5, cy as f64 * 0.5);
            let biome = world.biome(l1, k1);
            if !crate::sky::biome_precipitates(biome) {
                continue;
            }
            let j2 = world.precipitation_height(l1, k1);
            let mut k2 = j - i1;
            let mut l2 = j + i1;
            if k2 < j2 {
                k2 = j2;
            }
            if l2 < j2 {
                l2 = j2;
            }
            let mut i3 = j2;
            if j2 < l {
                i3 = l;
            }
            if k2 == l2 {
                continue;
            }
            let seed = (l1.wrapping_mul(l1).wrapping_mul(3121).wrapping_add(l1.wrapping_mul(45238971)))
                ^ (k1.wrapping_mul(k1).wrapping_mul(418711).wrapping_add(k1.wrapping_mul(13761)));
            rng.set_seed(seed as i64);
            let t = crate::sky::float_temperature(biome, l1, k2, k1);
            let (x0, x1) = (l1 as f64 - d3 + 0.5, l1 as f64 + d3 + 0.5);
            let (z0, z1) = (k1 as f64 - d4 + 0.5, k1 as f64 + d4 + 0.5);
            let (yb, yt) = (k2 as f64, l2 as f64);
            let d6 = (l1 as f32 + 0.5) as f64 - f.pos[0];
            let d7 = (k1 as f32 + 0.5) as f64 - f.pos[2];
            let dist = ((d6 * d6 + d7 * d7).sqrt() as f32) / i1 as f32;
            let (sky, blk) = world.light(l1, i3, k1);
            if t >= 0.15 {
                let sum = f.ticks.wrapping_add(l1.wrapping_mul(l1).wrapping_mul(3121)).wrapping_add(l1.wrapping_mul(45238971)).wrapping_add(k1.wrapping_mul(k1).wrapping_mul(418711)).wrapping_add(k1.wrapping_mul(13761));
                let d5 = ((sum & 31) as f64 + f.pt as f64) / 32.0 * (3.0 + rng.next_double());
                let a = ((1.0 - dist * dist) * 0.5 + 0.5) * strength;
                let [r, g, b] = lm(sky, blk);
                let c = [r, g, b, a];
                rain.quad([
                    v(rel(x0, yb, z0), [0.0, (yb * 0.25 + d5) as f32], c),
                    v(rel(x1, yb, z1), [1.0, (yb * 0.25 + d5) as f32], c),
                    v(rel(x1, yt, z1), [1.0, (yt * 0.25 + d5) as f32], c),
                    v(rel(x0, yt, z0), [0.0, (yt * 0.25 + d5) as f32], c),
                ]);
            } else {
                let d8 = ((((f.ticks & 511) as f32) + f.pt) / 512.0) as f64;
                let d9 = rng.next_double() + f1 as f64 * 0.01 * (rng.next_gaussian() as f32) as f64;
                let d10 = rng.next_double() + (f1 * (rng.next_gaussian() as f32)) as f64 * 0.001;
                let a = ((1.0 - dist * dist) * 0.3 + 0.5) * strength;
                // `(getCombinedLight * 3 + 15728880) / 4`: clareia a luz da neve.
                let packed = ((sky as i32) << 20 | (blk as i32) << 4) * 3 + 15728880;
                let i4 = packed / 4;
                let (s4, b4) = (((i4 >> 16) & 0xFFFF) >> 4, (i4 & 0xFFFF) >> 4);
                let [r, g, b] = lm(s4 as u8, b4 as u8);
                let c = [r, g, b, a];
                let vv = |y: f64| (y * 0.25 + d8 + d10) as f32;
                snow.quad([
                    v(rel(x0, yb, z0), [d9 as f32, vv(yb)], c),
                    v(rel(x1, yb, z1), [(1.0 + d9) as f32, vv(yb)], c),
                    v(rel(x1, yt, z1), [(1.0 + d9) as f32, vv(yt)], c),
                    v(rel(x0, yt, z0), [d9 as f32, vv(yt)], c),
                ]);
            }
        }
    }
    // Sem chuva ou sem neve por perto: o desenho vazio sai da lista (os de antes de `at` ficam como estão).
    let mut w = at;
    for r in at..at + 2 {
        if !out.draws[r].verts.is_empty() {
            out.draws.swap(w, r);
            w += 1;
        }
    }
    out.len = w;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn soma(draws: &[SkyDraw]) -> (usize, f64) {
        let mut s = 0f64;
        let mut n = 0;
        for (i, d) in draws.iter().enumerate() {
            let k = (i + 1) as f64;
            // A passada repetida conta com os vértices do desenho anterior, como antes da lista.
            let verts = if d.repeat_prev { &draws[i - 1].verts } else { &d.verts };
            s += k * (d.tex.key() as f64 + 3.0 * d.blend as u8 as f64 + 5.0 * d.fog as u8 as f64 + 7.0 * d.color_write as u8 as f64 + 11.0 * d.depth_write as u8 as f64 + d.far_mul as f64);
            s += k * d.model.to_cols_array().iter().map(|v| *v as f64).sum::<f64>();
            for (j, v) in verts.iter().enumerate() {
                let w = 1.0 + (j % 7) as f64;
                s += w * (v.pos[0] as f64 + 2.0 * v.pos[1] as f64 + 3.0 * v.pos[2] as f64 + 5.0 * v.uv[0] as f64 + 7.0 * v.uv[1] as f64 + 11.0 * v.color[0] as f64 + 13.0 * v.color[1] as f64 + 17.0 * v.color[2] as f64 + 19.0 * v.color[3] as f64);
                n += 1;
            }
        }
        (n, s)
    }

    struct Mundo;
    impl WeatherWorld for Mundo {
        fn biome(&self, x: i32, _z: i32) -> u8 {
            if x % 3 == 0 { 12 } else { 1 }
        }
        fn precipitation_height(&self, x: i32, z: i32) -> i32 {
            60 + (x + z).rem_euclid(5)
        }
        fn light(&self, x: i32, _y: i32, z: i32) -> (u8, u8) {
            ((x.rem_euclid(16)) as u8, (z.rem_euclid(16)) as u8)
        }
    }

    /// Somas da geometria gerada antes da `SkyList` (um `Vec` novo por quadro): a lista tem que dar o mesmo.
    const ESPERADO: [(&str, usize, f64); 11] = [
        ("ceu dia", 2040, 1367331.0269881017),
        ("ceu noite", 6720, 1720377.0703707947),
        ("ceu por", 2088, 1384381.3106453973),
        ("ceu baixo", 3084, 1885007.7252004272),
        ("ceu end", 36, -5783.647032497369),
        ("nuvem rapidas", 1536, 1051819.0381779373),
        ("nuvem fancy", 16128, 38128638.18902022),
        ("nuvem fancy_dentro", 16896, 31939593.444711745),
        ("nuvem fancy_cima", 16128, 29151591.94013107),
        ("tempo chuva_rapida", 720, 459531.82889320375),
        ("tempo chuva_fancy", 2640, 1810680.144297697),
    ];

    /// Cada caso numa lista que já foi usada pelo caso anterior.
    fn casos(l: &mut SkyList) -> Vec<(String, usize, f64)> {
        let mut out = Vec::new();
        let base = SkyFrame { dimension: 0, surface: true, sky_colored: true, sky_color: [0.4, 0.6, 1.0], angle: 0.1, rain: 0.2, star_brightness: 0.0, moon_phase: 3, sunrise: None, eye_above_horizon: 5.0, render_distance: 16, layers: &[], has_layers: false, sky_on: true, stars_on: true, sun_moon_on: true, full_sky: false };
        let casos = [
            ("dia", SkyFrame { ..base }),
            ("noite", SkyFrame { angle: 0.5, star_brightness: 0.4, ..base }),
            ("por", SkyFrame { angle: 0.24, sunrise: Some([1.0, 0.5, 0.2, 0.8]), ..base }),
            ("baixo", SkyFrame { eye_above_horizon: -20.0, sky_colored: false, ..base }),
            ("end", SkyFrame { dimension: 1, ..base }),
        ];
        // A mesma lista em todos os casos: o que sobrou do caso anterior não pode vazar.
        for (nome, f) in casos {
            l.clear();
            sky_draws(&f, l);
            let (n, s) = soma(l.as_slice());
            out.push((format!("ceu {nome}"), n, s));
        }
        for (nome, mode, eye) in [("rapidas", 1u8, 70.0f32), ("fancy", 2, 70.0), ("fancy_dentro", 2, 129.0), ("fancy_cima", 2, 140.0)] {
            let c = CloudFrame { mode, color: [0.9, 0.8, 0.7], eye_y: eye, cloud_height: 128.0, ticks: 1234.5, x: 100.25, z: -37.5 };
            l.clear();
            cloud_draws(&c, l);
            let (n, s) = soma(l.as_slice());
            out.push((format!("nuvem {nome}"), n, s));
        }
        let lightmap: Vec<[u8; 3]> = (0..256).map(|i| [i as u8, (255 - i) as u8, (i * 3 % 256) as u8]).collect();
        for (nome, fancy) in [("chuva_rapida", false), ("chuva_fancy", true)] {
            let lm: &[[u8; 3]; 256] = lightmap.as_slice().try_into().unwrap();
            let f = WeatherFrame { strength: 0.7, fancy, ticks: 777, pt: 0.3, pos: [10.3, 64.0, -5.6], feet: [10.3, 64.0, -5.6], lightmap: lm };
            l.clear();
            weather_draws(&f, &Mundo, l);
            let (n, s) = soma(l.as_slice());
            out.push((format!("tempo {nome}"), n, s));
        }
        out
    }

    /// Triângulos de costas para o olho (na altura dos olhos sobre a origem do céu), na convenção do
    /// `GL_CULL_FACE` (frente anti-horária): os que o cull do `renderSky` tira.
    fn de_costas(d: &SkyDraw) -> usize {
        let eye = Vec3::new(0.0, 1.62, 0.0);
        d.verts.chunks(3).filter(|t| {
            let [a, b, c] = [0, 1, 2].map(|i| d.model.transform_point3(Vec3::from(t[i].pos)));
            (b - a).cross(c - a).dot(eye - a) <= 0.0
        }).count()
    }

    #[test]
    fn grade_do_ceu_pelo_tamanho_do_optifine() {
        // (renderDistance / 64 + 1) * 64 + 64, renderDistance = chunks * 16, divisão inteira.
        let casos = [(2, 128), (3, 128), (4, 192), (8, 256), (10, 256), (12, 320), (16, 384), (32, 640)];
        for (rd, h) in casos {
            assert_eq!(sky_grid_half(rd), h, "{rd} chunks");
        }
        // Com 10 chunks (o Lohan) o domo e o plano escuro vão de -256 a 320 e cabem no plano distante de 320
        // na direção do olhar só até a borda: a grade antiga (±384) passava dele.
        let f = SkyFrame { dimension: 0, surface: true, sky_colored: true, sky_color: [0.4, 0.6, 1.0], angle: 0.25, rain: 0.0, star_brightness: 0.0, moon_phase: 0, sunrise: None, eye_above_horizon: 30.0, render_distance: 10, layers: &[], has_layers: false, sky_on: true, stars_on: false, sun_moon_on: false, full_sky: false };
        let mut l = SkyList::default();
        sky_draws(&f, &mut l);
        for d in [&l.as_slice()[0], l.as_slice().last().unwrap()] {
            let xs = d.verts.iter().map(|v| v.pos[0]);
            let (min, max) = xs.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
            assert_eq!((min, max), (-256.0, 320.0));
            assert_eq!(d.verts.len(), 9 * 9 * 6);
        }
    }

    #[test]
    fn ceu_vanilla_continua_inteiro_com_o_cull() {
        // O cull do renderSky só pode tirar o plano escuro quando ele passa para cima do olho (e a caixa preta do
        // vazio, que já fica de costas no Java): domo, sol, lua, estrelas, leque do pôr do sol e o End ficam.
        let base = SkyFrame { dimension: 0, surface: true, sky_colored: true, sky_color: [0.4, 0.6, 1.0], angle: 0.1, rain: 0.0, star_brightness: 0.0, moon_phase: 3, sunrise: None, eye_above_horizon: 5.0, render_distance: 16, layers: &[], has_layers: false, sky_on: true, stars_on: true, sun_moon_on: true, full_sky: false };
        let casos = [
            SkyFrame { ..base },
            SkyFrame { angle: 0.5, star_brightness: 0.4, ..base },
            SkyFrame { angle: 0.24, sunrise: Some([1.0, 0.5, 0.2, 0.8]), ..base },
            SkyFrame { angle: 0.76, sunrise: Some([1.0, 0.5, 0.2, 0.8]), eye_above_horizon: -20.0, ..base },
            SkyFrame { dimension: 1, ..base },
        ];
        let mut l = SkyList::default();
        for f in casos {
            l.clear();
            sky_draws(&f, &mut l);
            let draws = l.as_slice();
            assert!(draws.iter().all(|d| d.cull));
            let n = if f.dimension == 0 && f.eye_above_horizon < 0.0 { draws.len() - 2 } else { draws.len() };
            // Acima do horizonte o plano escuro fica abaixo do olho e também é de frente.
            for (i, d) in draws[..n].iter().enumerate() {
                assert_eq!(de_costas(d), 0, "desenho {i} ({:?}) perderia faces com o cull", d.tex);
            }
        }
    }

    #[test]
    fn geometria_igual_a_de_antes_da_lista_reaproveitada() {
        let mut l = SkyList::default();
        // Duas voltas: na segunda a lista já vem cheia de desenhos e vértices de outros casos.
        for _ in 0..2 {
            let got = casos(&mut l);
            assert_eq!(got.len(), ESPERADO.len());
            for ((nome, n, s), (en, ec, es)) in got.iter().zip(ESPERADO) {
                assert_eq!((nome.as_str(), *n), (en, ec));
                assert!((s - es).abs() < 1e-6 * es.abs().max(1.0), "{nome}: {s} != {es}");
            }
        }
    }

    #[test]
    fn lista_nao_realoca_depois_do_primeiro_quadro() {
        let f = SkyFrame { dimension: 0, surface: true, sky_colored: true, sky_color: [0.4, 0.6, 1.0], angle: 0.5, rain: 0.0, star_brightness: 0.5, moon_phase: 0, sunrise: None, eye_above_horizon: -3.0, render_distance: 16, layers: &[], has_layers: false, sky_on: true, stars_on: true, sun_moon_on: true, full_sky: false };
        let c = CloudFrame { mode: 2, color: [1.0; 3], eye_y: 70.0, cloud_height: 128.0, ticks: 10.0, x: 0.0, z: 0.0 };
        let mut l = SkyList::default();
        let quadro = |l: &mut SkyList| {
            l.clear();
            sky_draws(&f, l);
            cloud_draws(&c, l);
            l.as_slice().iter().map(|d| (d.verts.as_ptr() as usize, d.verts.capacity())).collect::<Vec<_>>()
        };
        let primeiro = quadro(&mut l);
        assert_eq!(quadro(&mut l), primeiro);
    }

    fn layer(blend: SkyBlend, replace: bool, brightness: f32) -> SkyLayer {
        SkyLayer { tex: 2, blend, replace, brightness, rotation: Mat4::IDENTITY }
    }

    #[test]
    fn camada_do_pacote_e_um_cubo_com_a_grade_3x2() {
        let mut l = SkyList::default();
        layer_draw(&layer(SkyBlend::Additive, false, 0.5), &mut l);
        let d = &l.as_slice()[0];
        assert_eq!((d.tex, d.blend, d.alpha_test, d.fog), (SkyTex::Custom(2), SkyBlend::Additive, false, false));
        assert_eq!(d.verts.len(), 6 * 6);
        // Cada face fica numa célula de 1/3 x 1/2 e todos os vértices estão na casca do cubo de 100.
        for (f, q) in d.verts.chunks(6).enumerate() {
            let side = LAYER_SIDES[f].0;
            let (tx, ty) = ((side % 3) as f32 / 3.0, (side / 3) as f32 / 2.0);
            for v in q {
                assert!(v.uv[0] >= tx - 1e-6 && v.uv[0] <= tx + 1.0 / 3.0 + 1e-6 && v.uv[1] >= ty - 1e-6 && v.uv[1] <= ty + 0.5 + 1e-6, "face {side}: {:?}", v.uv);
                let p = Vec3::from(v.pos);
                assert!((p.abs().max_element() - 100.0).abs() < 1e-3, "{p:?}");
                // add: cor branca com o alfa = brilho.
                assert_eq!(v.color, [1.0, 1.0, 1.0, 0.5]);
            }
        }
        // As seis faces cobrem as seis direções (uma por eixo e sinal).
        let mut dirs: Vec<(usize, bool)> = d.verts.chunks(6).map(|q| {
            let c = q.iter().fold(Vec3::ZERO, |a, v| a + Vec3::from(v.pos)) / 6.0;
            let m = c.abs().max_element();
            let i = (0..3).find(|&i| (c[i].abs() - m).abs() < 1e-3).unwrap();
            (i, c[i] > 0.0)
        }).collect();
        dirs.sort();
        dirs.dedup();
        assert_eq!(dirs.len(), 6);
    }

    #[test]
    fn grade_do_skybox_na_orientacao_do_doc_do_optifine() {
        // doc/images/skybox.png do OptiFine: 0 baixo, 1 cima, 2 sul / 3 oeste, 4 norte, 5 leste; as laterais em
        // pé (topo da célula para cima) e o "N" no topo da célula de baixo e no pé da célula de cima.
        let mut l = SkyList::default();
        layer_draw(&layer(SkyBlend::Additive, false, 1.0), &mut l);
        let d = &l.as_slice()[0];
        let world = |v: &SkyVertex| d.model.transform_point3(Vec3::from(v.pos));
        let want = [(0u8, Vec3::NEG_Y), (1, Vec3::Y), (2, Vec3::Z), (3, Vec3::NEG_X), (4, Vec3::NEG_Z), (5, Vec3::X)];
        for (f, q) in d.verts.chunks(6).enumerate() {
            let side = LAYER_SIDES[f].0;
            let c = q.iter().map(world).fold(Vec3::ZERO, |a, p| a + p) / 6.0;
            let dir = want.iter().find(|w| w.0 == side).unwrap().1;
            assert!((c.normalize() - dir).length() < 1e-4, "lado {side}: {c:?}");
            let ty = (side / 3) as f32 / 2.0;
            // Média da borda de cima (v = ty) e da de baixo (v = ty + 0,5) da célula.
            let edge = |v0: f32| {
                let e: Vec<Vec3> = q.iter().filter(|v| (v.uv[1] - v0).abs() < 1e-6).map(world).collect();
                e.iter().fold(Vec3::ZERO, |a, p| a + *p) / e.len() as f32
            };
            let (top, bottom) = (edge(ty), edge(ty + 0.5));
            match side {
                2..=5 => assert!(top.y > bottom.y + 100.0, "lateral {side} de cabeça para baixo"),
                0 => assert!(top.z < bottom.z - 100.0, "o N do fundo aponta para o norte"),
                _ => assert!(bottom.z < top.z - 100.0, "o N do topo aponta para o norte"),
            }
        }
    }

    #[test]
    fn blends_do_optifine_como_o_blender() {
        let mut l = SkyList::default();
        layer_draw(&layer(SkyBlend::Opaque, true, 0.3), &mut l);
        layer_draw(&layer(SkyBlend::Multiply, false, 0.3), &mut l);
        layer_draw(&layer(SkyBlend::Screen, false, 0.3), &mut l);
        let d = l.as_slice();
        // replace: sem mistura, com o teste de alfa (some quando o brilho cai a 0,1 ou menos).
        assert_eq!((d[0].blend, d[0].alpha_test, d[0].verts[0].color), (SkyBlend::Opaque, true, [1.0, 1.0, 1.0, 0.3]));
        assert_eq!(d[1].verts[0].color, [0.3, 0.3, 0.3, 0.3]);
        assert_eq!(d[2].verts[0].color, [0.3, 0.3, 0.3, 1.0]);
    }

    #[test]
    fn chaves_do_optifine_nos_pontos_do_render_sky() {
        let base = SkyFrame { dimension: 0, surface: true, sky_colored: true, sky_color: [0.4, 0.6, 1.0], angle: 0.24, rain: 0.0, star_brightness: 0.5, moon_phase: 0, sunrise: Some([1.0, 0.5, 0.2, 0.8]), eye_above_horizon: -20.0, render_distance: 16, layers: &[], has_layers: false, sky_on: true, stars_on: true, sun_moon_on: true, full_sky: false };
        let tipos = |f: &SkyFrame| {
            let mut l = SkyList::default();
            sky_draws(f, &mut l);
            l.as_slice().iter().map(|d| (d.tex, d.blend)).collect::<Vec<_>>()
        };
        use SkyBlend::*;
        use SkyTex::*;
        let todos = tipos(&base);
        assert_eq!(todos, [(White, Opaque), (White, Alpha), (Sun, Additive), (Moon, Additive), (White, Additive), (White, Opaque), (White, Opaque), (White, Opaque)]);
        // ofSky:false (o do Lohan): sem os dois domos; o pôr do sol, o sol, a lua, as estrelas e o preto de baixo ficam.
        assert_eq!(tipos(&SkyFrame { sky_on: false, ..base }), [(White, Alpha), (Sun, Additive), (Moon, Additive), (White, Additive), (White, Opaque), (White, Opaque)]);
        // ofSunMoon:false leva o leque do pôr do sol junto; ofStars:false só as estrelas.
        assert_eq!(tipos(&SkyFrame { sun_moon_on: false, ..base }), [(White, Opaque), (White, Additive), (White, Opaque), (White, Opaque), (White, Opaque)]);
        assert_eq!(tipos(&SkyFrame { stars_on: false, ..base }).len(), todos.len() - 1);
        // As três desligadas: o OptiFine nem chama o renderSky (nem céu do pacote nem End).
        let nada = SkyFrame { sky_on: false, stars_on: false, sun_moon_on: false, ..base };
        assert!(tipos(&nada).is_empty());
        let ls = [layer(SkyBlend::Additive, false, 1.0)];
        assert!(tipos(&SkyFrame { layers: &ls, has_layers: true, ..nada }).is_empty());
        assert!(tipos(&SkyFrame { dimension: 1, ..nada }).is_empty());
    }

    #[test]
    fn ceu_nunca_corta_antes_de_173() {
        let f = SkyFrame { dimension: 0, surface: true, sky_colored: true, sky_color: [0.4, 0.6, 1.0], angle: 0.25, rain: 0.0, star_brightness: 0.0, moon_phase: 0, sunrise: None, eye_above_horizon: 5.0, render_distance: 16, layers: &[], has_layers: false, sky_on: true, stars_on: true, sun_moon_on: true, full_sky: false };
        let mut l = SkyList::default();
        sky_draws(&f, &mut l);
        // 4 chunks (64 blocos): 128 cortaria a quina do cubo (173); 16 chunks: 512.
        assert!(l.as_slice().iter().all(|d| d.far(64.0) == SKY_MIN_CLIP && d.far(256.0) == 512.0));
        // Nuvens e chuva seguem o próprio multiplicador.
        let c = CloudFrame { mode: 1, color: [1.0; 3], eye_y: 70.0, cloud_height: 128.0, ticks: 0.0, x: 0.0, z: 0.0 };
        let mut n = SkyList::default();
        cloud_draws(&c, &mut n);
        assert!(n.as_slice().iter().all(|d| d.far(64.0) == 64.0 * d.far_mul));
    }

    #[test]
    fn com_camadas_do_pacote_nao_ha_estrelas() {
        let base = SkyFrame { dimension: 0, surface: true, sky_colored: true, sky_color: [0.0; 3], angle: 0.5, rain: 0.0, star_brightness: 0.5, moon_phase: 0, sunrise: None, eye_above_horizon: 5.0, render_distance: 16, layers: &[], has_layers: false, sky_on: true, stars_on: true, sun_moon_on: true, full_sky: false };
        let stars = |f: &SkyFrame| {
            let mut l = SkyList::default();
            sky_draws(f, &mut l);
            l.as_slice().iter().filter(|d| d.tex == SkyTex::White && d.blend == SkyBlend::Additive).count()
        };
        assert_eq!(stars(&base), 1);
        // Com a dimensão tendo camadas (mesmo nenhuma ativa agora), o OptiFine pula o renderStars.
        assert_eq!(stars(&SkyFrame { has_layers: true, ..base }), 0);
        // A camada entra antes do sol.
        let ls = [layer(SkyBlend::Additive, false, 1.0)];
        let mut l = SkyList::default();
        sky_draws(&SkyFrame { layers: &ls, has_layers: true, ..base }, &mut l);
        let texs: Vec<SkyTex> = l.as_slice().iter().map(|d| d.tex).collect();
        let (c, s) = (texs.iter().position(|t| *t == SkyTex::Custom(2)).unwrap(), texs.iter().position(|t| *t == SkyTex::Sun).unwrap());
        assert!(c < s, "{texs:?}");
    }

    #[test]
    fn ceu_completo_so_tira_o_que_vem_depois_das_camadas() {
        let ls = [layer(SkyBlend::Opaque, true, 1.0)];
        let base = SkyFrame { dimension: 0, surface: true, sky_colored: true, sky_color: [0.4, 0.6, 1.0], angle: 0.1, rain: 0.0, star_brightness: 0.4, moon_phase: 3, sunrise: None, eye_above_horizon: 5.0, render_distance: 10, layers: &[], has_layers: false, sky_on: true, stars_on: true, sun_moon_on: true, full_sky: false };
        let dbg = |f: &SkyFrame| {
            let mut l = SkyList::default();
            sky_draws(f, &mut l);
            l.as_slice().iter().map(|d| format!("{d:?}")).collect::<Vec<_>>()
        };
        let frames = [
            SkyFrame { ..base },
            SkyFrame { angle: 0.5, ..base },
            SkyFrame { angle: 0.24, sunrise: Some([1.0, 0.5, 0.2, 0.8]), ..base },
            SkyFrame { eye_above_horizon: -20.0, ..base },
            SkyFrame { eye_above_horizon: -60.0, sky_colored: false, ..base },
            SkyFrame { dimension: 1, ..base },
        ];
        for f in frames {
            // Sem camadas: idêntico com a opção ligada ou desligada.
            assert_eq!(dbg(&SkyFrame { full_sky: true, ..f }), dbg(&f), "{:?}", f.eye_above_horizon);
            // Pacote com camadas, mas nenhuma ativa agora (ex. só de noite, ao meio-dia): também idêntico.
            assert_eq!(dbg(&SkyFrame { has_layers: true, full_sky: true, ..f }), dbg(&SkyFrame { has_layers: true, ..f }));
            let of = dbg(&SkyFrame { layers: &ls, has_layers: true, ..f });
            let full = dbg(&SkyFrame { layers: &ls, has_layers: true, full_sky: true, ..f });
            assert_eq!(full[..], of[..full.len()], "o começo do céu é o mesmo");
            // O que sai: só o vazio (abaixo de 63) e o plano escuro, nada no End.
            let tirados = of.len() - full.len();
            let esperado = if f.dimension == 1 { 0 } else if f.eye_above_horizon < 0.0 { 3 } else { 1 };
            assert_eq!(tirados, esperado, "{:?}", f.eye_above_horizon);
        }
    }

    #[test]
    fn retain_mantem_a_ordem_e_guarda_os_tirados() {
        let mut l = SkyList::default();
        for tex in [SkyTex::Sun, SkyTex::Moon, SkyTex::White, SkyTex::Clouds] {
            l.push(tex, SkyBlend::Additive, Mat4::IDENTITY).verts.push(v([0.0; 3], [0.0; 2], [1.0; 4]));
        }
        l.retain(|d| d.tex != SkyTex::Moon && d.tex != SkyTex::Clouds);
        assert_eq!(l.as_slice().iter().map(|d| d.tex).collect::<Vec<_>>(), vec![SkyTex::Sun, SkyTex::White]);
        // O desenho tirado volta limpo no próximo push.
        let d = l.push(SkyTex::Rain, SkyBlend::Alpha, Mat4::IDENTITY);
        assert!(d.verts.is_empty() && !d.repeat_prev && d.tex == SkyTex::Rain);
    }
}
