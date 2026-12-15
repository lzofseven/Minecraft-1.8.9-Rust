//! Mirar e interagir com blocos (porte de MovingObjectPosition, PlayerControllerMP e Block.getPlayerRelativeBlockHardness).

use glam::DVec3;
use mc_world::blocks::BlockTable;
use mc_world::gen_tools::{BLOCK_HARDNESS, TOOL_HARVEST, TOOL_STRENGTH};
use mc_world::mesh::{atlas_uv, Geometry, Vertex};
use mc_world::World;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub pos: (i32, i32, i32),
    /// 0 baixo, 1 cima, 2 norte, 3 sul, 4 oeste, 5 leste (igual ao protocolo).
    pub face: u8,
    pub point: DVec3,
}

/// `EnumFacing` no índice do protocolo.
const BAIXO: u8 = 0;
const CIMA: u8 = 1;
const NORTE: u8 = 2;
const SUL: u8 = 3;
const OESTE: u8 = 4;
const LESTE: u8 = 5;
/// `World.rayTraceBlocks`: `int k1 = 200; while (k1-- >= 0)`.
const PASSOS: usize = 201;
/// Caixas que um bloco pode testar no raio: as 8 da escada no máximo.
const MAX_CAIXAS: usize = 8;

/// Ids do `BlockStairs`.
fn escada(id: u16) -> bool {
    matches!(id, 53 | 67 | 108 | 109 | 114 | 128 | 134 | 135 | 136 | 156 | 163 | 164 | 180)
}

/// `BlockStairs.field_150150_a`: os octantes vazios por `FACING.getHorizontalIndex()` (+4 na metade de cima).
const OCTANTES_VAZIOS: [[usize; 2]; 8] = [[4, 5], [5, 7], [6, 7], [4, 6], [0, 1], [1, 3], [2, 3], [0, 2]];

/// As caixas (relativas ao canto) que o `collisionRayTrace` do bloco testa: as bordas do
/// `setBlockBoundsBasedOnState` (a caixa de seleção gerada), menos onde o Java faz outra coisa: a escada testa os
/// 6 octantes cheios pela direção e pela metade (sem o formato de canto), a tocha põe as bordas pela direção no
/// próprio `collisionRayTrace` e o cacto, cuja seleção é recuada, traça o cubo inteiro.
fn caixas_do_raio(t: &BlockTable, w: &World, x: i32, y: i32, z: i32, st: u16, out: &mut [[f64; 6]; MAX_CAIXAS]) -> usize {
    let (id, meta) = (st >> 4, (st & 15) as usize);
    if escada(id) {
        // getStateFromMeta: FACING = getFront(5 - (meta & 3)) -> índice horizontal (sul 0, oeste 1, norte 2, leste 3).
        let horizontal = [3, 1, 0, 2][meta & 3] + if meta & 4 != 0 { 4 } else { 0 };
        let mut n = 0;
        for i in 0..8 {
            if OCTANTES_VAZIOS[horizontal].contains(&i) {
                continue;
            }
            let (x0, y0, z0) = (0.5 * (i % 2) as f64, 0.5 * (i / 4 % 2) as f64, 0.5 * (i / 2 % 2) as f64);
            out[n] = [x0, y0, z0, x0 + 0.5, y0 + 0.5, z0 + 0.5];
            n += 1;
        }
        return n;
    }
    out[0] = match id {
        // BlockTorch.collisionRayTrace (tocha e tocha de redstone): 1 leste, 2 oeste, 3 sul, 4 norte, resto em pé.
        50 | 75 | 76 => {
            let f = 0.15f32;
            let b: [f32; 6] = match meta {
                1 => [0.0, 0.2, 0.5 - f, f * 2.0, 0.8, 0.5 + f],
                2 => [1.0 - f * 2.0, 0.2, 0.5 - f, 1.0, 0.8, 0.5 + f],
                3 => [0.5 - f, 0.2, 0.0, 0.5 + f, 0.8, f * 2.0],
                4 => [0.5 - f, 0.2, 1.0 - f * 2.0, 0.5 + f, 0.8, 1.0],
                _ => {
                    let f = 0.1f32;
                    [0.5 - f, 0.0, 0.5 - f, 0.5 + f, 0.6, 0.5 + f]
                }
            };
            b.map(|v| v as f64)
        }
        81 => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        _ => match t.selection(st, &|dx, dy, dz| w.block(x + dx, y + dy, z + dz)) {
            Some(b) => b,
            None => return 0,
        },
    };
    1
}

/// `Vec3.getIntermediateWithXValue/Y/Z`: o ponto do segmento `a -> b` no plano `eixo = valor`, só dentro do
/// segmento (e nada se o segmento for quase paralelo ao plano).
fn intermediario(a: DVec3, b: DVec3, eixo: usize, valor: f64) -> Option<DVec3> {
    let d = b - a;
    if d[eixo] * d[eixo] < 1.0000000116860974E-7 {
        return None;
    }
    let f = (valor - a[eixo]) / d[eixo];
    (0.0..=1.0).contains(&f).then(|| DVec3::new(a.x + d.x * f, a.y + d.y * f, a.z + d.z * f))
}

/// `AxisAlignedBB.calculateIntercept` (e o miolo do `Block.collisionRayTrace`): entre os 6 planos da caixa, o ponto
/// mais perto de `a` que cai dentro da face (bordas incluídas), na ordem de desempate do Java. Com `a` dentro da
/// caixa o Java acha a face de saída; quem quer saber se está dentro confere antes ([`dentro`]).
pub fn interceptar(a: DVec3, b: DVec3, min: DVec3, max: DVec3) -> Option<(DVec3, u8)> {
    let na_face = |v: DVec3, eixo: usize| (0..3).filter(|&e| e != eixo).all(|e| v[e] >= min[e] && v[e] <= max[e]);
    let planos = [(0, min.x, OESTE), (0, max.x, LESTE), (1, min.y, BAIXO), (1, max.y, CIMA), (2, min.z, NORTE), (2, max.z, SUL)];
    let mut melhor: Option<(DVec3, u8)> = None;
    for (eixo, valor, face) in planos {
        let Some(v) = intermediario(a, b, eixo, valor).filter(|v| na_face(*v, eixo)) else { continue };
        if melhor.is_none_or(|(m, _)| a.distance_squared(v) < a.distance_squared(m)) {
            melhor = Some((v, face));
        }
    }
    melhor
}

/// `AxisAlignedBB.isVecInside`: estritamente dentro.
pub fn dentro(v: DVec3, min: DVec3, max: DVec3) -> bool {
    v.cmpgt(min).all() && v.cmplt(max).all()
}

/// `Block.collisionRayTrace` do bloco em (x, y, z) para o segmento `a -> b` (a escada fica com o acerto mais longe do
/// fim, isto é, o mais perto de `a`).
fn colisao_do_raio(t: &BlockTable, w: &World, x: i32, y: i32, z: i32, st: u16, a: DVec3, b: DVec3) -> Option<Hit> {
    let mut caixas = [[0.0; 6]; MAX_CAIXAS];
    let n = caixas_do_raio(t, w, x, y, z, st, &mut caixas);
    let o = DVec3::new(x as f64, y as f64, z as f64);
    let (la, lb) = (a - o, b - o);
    let mut melhor: Option<(DVec3, u8)> = None;
    let mut longe = 0.0;
    for c in &caixas[..n] {
        if let Some((v, face)) = interceptar(la, lb, DVec3::new(c[0], c[1], c[2]), DVec3::new(c[3], c[4], c[5])) {
            let d = v.distance_squared(lb);
            if n == 1 || d > longe {
                melhor = Some((v, face));
                longe = d;
            }
        }
    }
    melhor.map(|(v, face)| Hit { pos: (x, y, z), face, point: v + o })
}

/// Resultado do `World.rayTraceBlocks(a, b, false, false, true)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Traco {
    pub acerto: Option<Hit>,
    /// O MISS do `returnLastUncollidableBlock`: a entrada no último bloco não colidível que o raio cruzou.
    pub vazio: Option<DVec3>,
}

/// `World.rayTraceBlocks(a, b, false, false, true)` linha a linha: começa no bloco de `a`, anda de bloco em bloco
/// até o de `b` e para no primeiro `collisionRayTrace` que acerta.
pub fn tracar(w: &World, t: &BlockTable, a: DVec3, b: DVec3) -> Traco {
    let nada = Traco { acerto: None, vazio: None };
    if a.is_nan() || b.is_nan() {
        return nada;
    }
    let floor = crate::mth::floor;
    let (i, j, k) = (floor(b.x), floor(b.y), floor(b.z));
    let (mut l, mut i1, mut j1) = (floor(a.x), floor(a.y), floor(a.z));
    let st = w.block(l, i1, j1);
    if t.collidable(st) {
        if let Some(h) = colisao_do_raio(t, w, l, i1, j1, st, a, b) {
            return Traco { acerto: Some(h), vazio: None };
        }
    }
    let mut vazio = None;
    let mut v = a;
    for _ in 0..PASSOS {
        if v.is_nan() {
            return nada;
        }
        if (l, i1, j1) == (i, j, k) {
            return Traco { acerto: None, vazio };
        }
        let plano = |fim: i32, atual: i32| match fim.cmp(&atual) {
            std::cmp::Ordering::Greater => Some(atual as f64 + 1.0),
            std::cmp::Ordering::Less => Some(atual as f64),
            std::cmp::Ordering::Equal => None,
        };
        let (px, py, pz) = (plano(i, l), plano(j, i1), plano(k, j1));
        let d = b - v;
        // `if (d3 == -0.0D) d3 = -1.0E-4D`: no Java, 0.0 == -0.0 também conta.
        let passo = |p: Option<f64>, atual: f64, delta: f64| match p {
            Some(p) => match (p - atual) / delta {
                f if f == 0.0 => -1.0E-4,
                f => f,
            },
            None => 999.0,
        };
        let (d3, d4, d5) = (passo(px, v.x, d.x), passo(py, v.y, d.y), passo(pz, v.z, d.z));
        let face;
        if d3 < d4 && d3 < d5 {
            face = if i > l { OESTE } else { LESTE };
            v = DVec3::new(px.unwrap_or(999.0), v.y + d.y * d3, v.z + d.z * d3);
        } else if d4 < d5 {
            face = if j > i1 { BAIXO } else { CIMA };
            v = DVec3::new(v.x + d.x * d4, py.unwrap_or(999.0), v.z + d.z * d4);
        } else {
            face = if k > j1 { NORTE } else { SUL };
            v = DVec3::new(v.x + d.x * d5, v.y + d.y * d5, pz.unwrap_or(999.0));
        }
        l = floor(v.x) - (face == LESTE) as i32;
        i1 = floor(v.y) - (face == CIMA) as i32;
        j1 = floor(v.z) - (face == SUL) as i32;
        let st = w.block(l, i1, j1);
        if t.collidable(st) {
            if let Some(h) = colisao_do_raio(t, w, l, i1, j1, st, v, b) {
                return Traco { acerto: Some(h), vazio: None };
            }
        } else {
            vazio = Some(v);
        }
    }
    Traco { acerto: None, vazio }
}

/// Bloco que o raio de `from` na direção `dir` acerta até `reach` blocos ([`tracar`]).
pub fn raycast(w: &World, t: &BlockTable, from: DVec3, dir: DVec3, reach: f64) -> Option<Hit> {
    tracar(w, t, from, from + dir.normalize() * reach).acerto
}

/// Dureza (`Block.blockHardness`, gerada de `Block.registerBlocks`); negativa = inquebrável.
pub fn hardness(id: u16) -> f32 {
    BLOCK_HARDNESS.get(id as usize).map_or(0.0, |b| b.0)
}

/// `Item.getStrVsBlock` da ferramenta na mão (1.0 sem item ou sem efeito).
fn str_vs_block(held: Option<i16>, block: u16) -> f32 {
    let Some(item) = held.filter(|i| *i >= 256) else { return 1.0 };
    TOOL_STRENGTH
        .binary_search_by(|(i, b, _)| (*i, *b as u16).cmp(&(item as u16, block)))
        .map_or(1.0, |k| TOOL_STRENGTH[k].2)
}

/// `Block.canHarvestBlock`: material que dispensa ferramenta, ou `Item.canHarvestBlock` da mão.
fn can_harvest(held: Option<i16>, block: u16) -> bool {
    if BLOCK_HARDNESS.get(block as usize).is_some_and(|b| b.1) {
        return true;
    }
    held.filter(|i| *i >= 256)
        .is_some_and(|item| TOOL_HARVEST.binary_search(&(item as u16, block as u8)).is_ok())
}

/// Progresso de quebra por tick (`Block.getPlayerRelativeBlockHardness` com `EntityPlayer.getBreakSpeed`,
/// sem encantamento de eficiência nem efeitos de poção, que dependem do estado do jogador).
/// Modificadores do `EntityPlayer.getBreakSpeed` além do item: Eficiência, Pressa e Fadiga de Mineração (amplificador).
#[derive(Clone, Copy, Default)]
pub struct DigMods {
    pub efficiency: i32,
    pub haste: Option<i8>,
    pub fatigue: Option<i8>,
}

/// `ForgeHooks.blockStrength` com o `EntityPlayer.getBreakSpeed`; `in_water` = olhos na água sem Afinidade Aquática.
pub fn break_speed(block: u16, held: Option<i16>, on_ground: bool, in_water: bool, m: DigMods) -> f32 {
    let h = hardness(block);
    if h < 0.0 {
        return 0.0;
    }
    let mut speed = str_vs_block(held, block);
    if speed > 1.0 && m.efficiency > 0 && held.is_some() {
        speed += (m.efficiency * m.efficiency + 1) as f32;
    }
    if let Some(a) = m.haste {
        speed *= 1.0 + (a as f32 + 1.0) * 0.2;
    }
    if let Some(a) = m.fatigue {
        speed *= match a {
            0 => 0.3,
            1 => 0.09,
            2 => 0.0027,
            _ => 8.1e-4,
        };
    }
    if in_water {
        speed /= 5.0;
    }
    if !on_ground {
        speed /= 5.0;
    }
    if h == 0.0 {
        return 1.0; // divisão por zero no original = quebra instantânea
    }
    speed / h / if can_harvest(held, block) { 30.0 } else { 100.0 }
}

const FULL: [u8; 4] = [255, 255, 255, 0];

fn cuboid(geo: &mut Geometry, min: DVec3, max: DVec3, uv: impl Fn(usize, f32, f32) -> [f32; 2], color: [u8; 4]) {
    let (a, b) = (min.as_vec3(), max.as_vec3());
    let faces: [[[f32; 3]; 4]; 6] = [
        [[a.x, a.y, a.z], [b.x, a.y, a.z], [b.x, a.y, b.z], [a.x, a.y, b.z]],
        [[a.x, b.y, a.z], [b.x, b.y, a.z], [b.x, b.y, b.z], [a.x, b.y, b.z]],
        [[a.x, a.y, a.z], [b.x, a.y, a.z], [b.x, b.y, a.z], [a.x, b.y, a.z]],
        [[a.x, a.y, b.z], [b.x, a.y, b.z], [b.x, b.y, b.z], [a.x, b.y, b.z]],
        [[a.x, a.y, a.z], [a.x, a.y, b.z], [a.x, b.y, b.z], [a.x, b.y, a.z]],
        [[b.x, a.y, a.z], [b.x, a.y, b.z], [b.x, b.y, b.z], [b.x, b.y, a.z]],
    ];
    let corners = [(0.0, 16.0), (16.0, 16.0), (16.0, 0.0), (0.0, 0.0)];
    for (f, q) in faces.iter().enumerate() {
        let mut i = 0;
        geo.quad(q.map(|pos| {
            let (u, v) = corners[i];
            i += 1;
            Vertex { pos, uv: uv(f, u, v), color, light: FULL }
        }));
    }
}

/// Contorno preto do bloco mirado (caixas de seleção), com linhas finas.
/// `color`/`width`: `mod_blockoverlay` do LzTweaks (o vanilla é preto 40% com `glLineWidth(2)`).
pub fn outline(w: &World, t: &BlockTable, hit: &Hit, white: [f32; 2], color: [u8; 4], width: f64, fill: Option<[u8; 4]>) -> Geometry {
    let mut geo = Geometry::default();
    let (x, y, z) = hit.pos;
    // getSelectedBoundingBox (o contorno não muda com o porte do raio).
    let caixa = t.selection(w.block(x, y, z), &|dx, dy, dz| w.block(x + dx, y + dy, z + dz));
    let o = DVec3::new(x as f64, y as f64, z as f64);
    let e = 0.002;
    if let Some(b) = caixa {
        let min = o + DVec3::new(b[0], b[1], b[2]) - e;
        let max = o + DVec3::new(b[3], b[4], b[5]) + e;
        // Features.worldBox: com "Preencher", as 6 faces na cor do preenchimento antes das linhas.
        if let Some(f) = fill.filter(|f| f[3] > 0) {
            cuboid(&mut geo, min, max, |_, _, _| white, f);
        }
        box_edges_w(&mut geo, min, max, white, color, LINE * width / 2.0);
    }
    geo
}

/// `Features.worldBox` (só a linha): as 12 arestas com a espessura `width` do `glLineWidth` (2 = a do contorno vanilla).
pub fn line_box(geo: &mut Geometry, min: DVec3, max: DVec3, white: [f32; 2], color: [u8; 4], width: f64) {
    box_edges_w(geo, min, max, white, color, LINE * width / 2.0);
}

/// `Features.worldLine`: um segmento com a espessura `width` do `glLineWidth`.
pub fn line_w(geo: &mut Geometry, a: DVec3, b: DVec3, white: [f32; 2], color: [u8; 4], width: f64) {
    let line = LINE * width / 2.0;
    let d = (b - a).normalize_or_zero();
    let side = if d.y.abs() < 0.99 { d.cross(DVec3::Y) } else { d.cross(DVec3::X) }.normalize() * line;
    let up = d.cross(side).normalize() * line;
    let v = |p: DVec3| Vertex { pos: p.as_vec3().to_array(), uv: white, color, light: FULL };
    for (s, u) in [(side, up), (up, -side), (-side, -up), (-up, side)] {
        geo.quad([v(a + s + u), v(b + s + u), v(b + s - u), v(a + s - u)]);
    }
}

/// Meia espessura das linhas desenhadas como caixas finas.
const LINE: f64 = 0.006;

/// `RenderGlobal.drawOutlinedBoundingBox`: as 12 arestas como caixas finas.
fn box_edges(geo: &mut Geometry, min: DVec3, max: DVec3, white: [f32; 2], color: [u8; 4]) {
    box_edges_w(geo, min, max, white, color, LINE);
}

fn box_edges_w(geo: &mut Geometry, min: DVec3, max: DVec3, white: [f32; 2], color: [u8; 4], line: f64) {
    for axis in 0..3 {
        for (s1, s2) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let (a1, a2) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut lo = min;
            let mut hi = max;
            let p1 = if s1 == 0 { min[a1] } else { max[a1] };
            let p2 = if s2 == 0 { min[a2] } else { max[a2] };
            lo[a1] = p1 - line;
            hi[a1] = p1 + line;
            lo[a2] = p2 - line;
            hi[a2] = p2 + line;
            cuboid(geo, lo, hi, |_, _, _| white, color);
        }
    }
}

/// Segmento como prisma fino (o `GL_LINE_STRIP` do vetor de olhar).
pub fn segment(geo: &mut Geometry, a: DVec3, b: DVec3, white: [f32; 2], color: [u8; 4]) {
    let d = (b - a).normalize_or_zero();
    let side = if d.y.abs() < 0.99 { d.cross(DVec3::Y) } else { d.cross(DVec3::X) }.normalize() * LINE;
    let up = d.cross(side).normalize() * LINE;
    let v = |p: DVec3| Vertex { pos: p.as_vec3().to_array(), uv: white, color, light: FULL };
    for (s, u) in [(side, up), (up, -side), (-side, -up), (-up, side)] {
        geo.quad([v(a + s + u), v(b + s + u), v(b + s - u), v(a + s - u)]);
    }
}

/// Afastamento da câmera em primeira pessoa no `orientCamera` (`translate(0, 0, -0.1)`).
const FIRST_PERSON_BACK: f32 = 0.1;
/// `renderWorldDirections`: (eixo, comprimento, cor) das três caixinhas, `AxisAlignedBB(0, 0, 0, ...)` com
/// lado de 1.0E-4 nos outros eixos.
const WORLD_DIRECTIONS: [(usize, f32, [u8; 4]); 3] = [(0, 0.005, [255, 0, 0, 255]), (2, 0.005, [0, 0, 255, 255]), (1, 0.0033, [0, 255, 0, 255])];
const WORLD_DIRECTIONS_SIDE: f32 = 1.0e-4;

/// `EntityRenderer.renderWorldDirections` (F3 aberto): os eixos X vermelho, Z azul e Y verde no ponto dos olhos,
/// 0,1 à frente da câmera, alinhados ao mundo. Vértices no espaço da câmera da passada da mão (que usa a mesma
/// projeção do Java nessa hora). `orient` são os giros do `orientCamera`; `px` é o tamanho de um pixel nessa
/// distância: as caixas de 1.0E-4 com `glLineWidth(1)` viram traços de um pixel.
pub fn world_directions(geo: &mut Geometry, orient: glam::Mat4, px: f32, white: [f32; 2]) {
    use glam::Vec3;
    let m = glam::Mat4::from_translation(Vec3::new(0.0, 0.0, -FIRST_PERSON_BACK)) * orient;
    let half = (px + WORLD_DIRECTIONS_SIDE) / 2.0;
    for (axis, len, color) in WORLD_DIRECTIONS {
        // Linha central da caixa, do canto (0, 0, 0) até o comprimento no eixo dela.
        let mut a = Vec3::splat(WORLD_DIRECTIONS_SIDE / 2.0);
        a[axis] = 0.0;
        let mut b = a;
        b[axis] = len;
        let (a, b) = (m.transform_point3(a), m.transform_point3(b));
        let d = (b - a).normalize_or_zero();
        let side = d.cross(Vec3::Z).try_normalize().unwrap_or(Vec3::X) * half;
        let up = d.cross(side).normalize_or_zero() * half;
        let v = |p: Vec3| Vertex { pos: p.to_array(), uv: white, color, light: FULL };
        for (s, u) in [(side, up), (up, -side), (-side, -up), (-up, side)] {
            geo.quad([v(a + s + u), v(b + s + u), v(b + s - u), v(a + s - u)]);
        }
    }
}

/// `RenderManager.renderDebugBoundingBox` (F3+B): caixa branca; nos vivos, a faixa vermelha na altura dos
/// olhos e o olhar em azul com 2 blocos. `pos` são os pés, `look` o `getLook(partial)`.
pub fn debug_box(geo: &mut Geometry, pos: DVec3, width: f64, height: f64, living: Option<(f64, DVec3)>, white: [f32; 2]) {
    let f = width / 2.0;
    box_edges(geo, pos - DVec3::new(f, 0.0, f), pos + DVec3::new(f, height, f), white, [255, 255, 255, 255]);
    if let Some((eye, look)) = living {
        let y = pos.y + eye;
        box_edges(geo, DVec3::new(pos.x - f, y - 0.01, pos.z - f), DVec3::new(pos.x + f, y + 0.01, pos.z + f), white, [255, 0, 0, 255]);
        let from = DVec3::new(pos.x, y, pos.z);
        segment(geo, from, from + look * 2.0, white, [0, 0, 255, 255]);
    }
}

/// Pedaços da linha do anzol (`RenderFish`: 17 vértices num `GL_LINE_STRIP`).
pub const FISHING_LINE_SEGMENTS: usize = 16;

/// `RenderFish`: a linha do anzol em 16 pedaços da ponta da vara (`rod`) até a boia (`hook`, já com +0,25),
/// caindo em `(f² + f) / 2`; `dy` é o ajuste de altura do pescador (olhos na 1ª pessoa, agachado na 3ª).
/// O Java desenha com `glLineWidth(1)`: um pixel de tela a qualquer distância. Aqui cada vértice vira um par
/// afastado meio pixel para cada lado, perpendicular à linha e ao olhar (`eye`); `px` é o tamanho de um pixel a
/// um bloco da câmera (`2 tan(fov / 2) / altura`).
pub fn fishing_line(geo: &mut Geometry, rod: DVec3, hook: DVec3, dy: f64, white: [f32; 2], eye: DVec3, px: f64) {
    // Os deltas passam por float no Java.
    let d = DVec3::new((rod.x - hook.x) as f32 as f64, (rod.y - hook.y) as f32 as f64 + dy, (rod.z - hook.z) as f32 as f64);
    let mut p = [DVec3::ZERO; FISHING_LINE_SEGMENTS + 1];
    for (l, v) in p.iter_mut().enumerate() {
        let f = (l as f32 / FISHING_LINE_SEGMENTS as f32) as f64;
        *v = DVec3::new(hook.x + d.x * f, hook.y + d.y * (f * f + f) * 0.5, hook.z + d.z * f);
    }
    let side = |i: usize| {
        let tangent = p[(i + 1).min(FISHING_LINE_SEGMENTS)] - p[i.saturating_sub(1)];
        let view = p[i] - eye;
        tangent.cross(view).normalize_or_zero() * (view.length() * px * 0.5)
    };
    let v = |q: DVec3| Vertex { pos: q.as_vec3().to_array(), uv: white, color: [0, 0, 0, 255], light: FULL };
    let mut prev = side(0);
    for i in 0..FISHING_LINE_SEGMENTS {
        let next = side(i + 1);
        geo.quad([v(p[i] + prev), v(p[i + 1] + next), v(p[i + 1] - next), v(p[i] - prev)]);
        prev = next;
    }
}

/// `Vec3.rotatePitch` e `Vec3.rotateYaw` com o seno/cosseno de tabela do `MathHelper`.
pub fn rotate_pitch(v: DVec3, a: f32) -> DVec3 {
    let (c, s) = (crate::mth::cos(a) as f64, crate::mth::sin(a) as f64);
    DVec3::new(v.x, v.y * c + v.z * s, v.z * c - v.y * s)
}

pub fn rotate_yaw(v: DVec3, a: f32) -> DVec3 {
    let (c, s) = (crate::mth::cos(a) as f64, crate::mth::sin(a) as f64);
    DVec3::new(v.x * c + v.z * s, v.y, v.z * c - v.x * s)
}

/// `Entity.getVectorForRotation`.
pub fn look_vector(pitch: f32, yaw: f32) -> DVec3 {
    // Entity.getVectorForRotation com o MathHelper.sin/cos (tabela de 65536 senos).
    let (sin, cos) = (crate::mth::sin, crate::mth::cos);
    let f = cos(-yaw * 0.017453292 - std::f32::consts::PI);
    let f1 = sin(-yaw * 0.017453292 - std::f32::consts::PI);
    let f2 = -cos(-pitch * 0.017453292);
    let f3 = sin(-pitch * 0.017453292);
    DVec3::new((f1 * f2) as f64, f3 as f64, (f * f2) as f64)
}

/// Rachaduras sobre o bloco sendo quebrado (estágio 0..9).
pub fn cracks(t: &BlockTable, pos: (i32, i32, i32), stage: usize) -> Geometry {
    let mut geo = Geometry::default();
    let o = DVec3::new(pos.0 as f64, pos.1 as f64, pos.2 as f64);
    let tex = t.destroy[stage.min(9)];
    cuboid(&mut geo, o - 0.003, o + 1.003, |_, u, v| atlas_uv(tex, u, v), [255, 255, 255, 255]);
    geo
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RenderFish: 16 pedaços da vara à boia, cada vértice a meio pixel de cada lado (1 pixel de largura a qualquer
    /// distância), na curva `(f² + f) / 2`.
    #[test]
    fn linha_do_anzol_tem_um_pixel() {
        let mut geo = Geometry::default();
        let (rod, hook, eye) = (DVec3::new(0.0, 65.0, 0.0), DVec3::new(0.0, 64.25, 10.0), DVec3::new(1.0, 65.6, -1.0));
        let px = 0.001;
        fishing_line(&mut geo, rod, hook, 0.0, [0.0; 2], eye, px);
        assert_eq!(geo.vertices.len(), FISHING_LINE_SEGMENTS * 4);
        let v = |i: usize| DVec3::from(geo.vertices[i].pos.map(|c| c as f64));
        // Primeiro quad: na boia (f = 0) e no fim do último quad, na vara (f = 1).
        let start = (v(0) + v(3)) / 2.0;
        let end = (v(FISHING_LINE_SEGMENTS * 4 - 3) + v(FISHING_LINE_SEGMENTS * 4 - 2)) / 2.0;
        assert!(start.distance(hook) < 1e-4 && end.distance(rod) < 1e-4, "{start:?} {end:?}");
        for q in 0..FISHING_LINE_SEGMENTS {
            let (a, b) = (v(q * 4), v(q * 4 + 3));
            let mid = (a + b) / 2.0;
            let want = mid.distance(eye) * px;
            assert!((a.distance(b) - want).abs() < want * 0.01, "quad {q}: {} != {want}", a.distance(b));
        }
        // Meio da linha: f = 0,5 cai 3/8 do desnível.
        let mid = (v(8 * 4) + v(8 * 4 + 3)) / 2.0;
        assert!((mid.y - (64.25 + 0.75 * 0.375)).abs() < 1e-4, "{mid:?}");
    }
    use mc_world::{ChunkData, Section};

    #[test]
    fn eixos_do_f3_a_um_decimo_a_frente_e_alinhados_ao_mundo() {
        // Olhando para o sul (yaw 0, pitch 0): o orientCamera gira 180 em Y, então o +X do mundo vai para a esquerda.
        let orient = glam::Mat4::from_rotation_y(180f32.to_radians());
        let px = 0.0002;
        let mut g = Geometry::default();
        world_directions(&mut g, orient, px, [0.0; 2]);
        assert_eq!(g.vertices.len(), 3 * 4 * 4);
        let por_cor = |c: [u8; 4]| g.vertices.iter().filter(|v| v.color == c).map(|v| glam::Vec3::from(v.pos)).collect::<Vec<_>>();
        let (x, z, y) = (por_cor([255, 0, 0, 255]), por_cor([0, 0, 255, 255]), por_cor([0, 255, 0, 255]));
        let tol = px + WORLD_DIRECTIONS_SIDE;
        // Vermelho: de 0 a -0,005 em x da câmera; azul: o +Z do mundo vira -Z, de -0,1 a -0,105; verde: sobe 0,0033.
        assert!(x.iter().all(|p| p.x <= tol && p.x >= -0.005 - tol && (p.z + 0.1).abs() <= tol), "{x:?}");
        assert!(z.iter().all(|p| p.z <= -0.1 + tol && p.z >= -0.105 - tol && p.x.abs() <= tol), "{z:?}");
        assert!(y.iter().all(|p| p.y >= -tol && p.y <= 0.0033 + tol && (p.z + 0.1).abs() <= tol), "{y:?}");
        // Espessura de cerca de um pixel (não some nem vira um borrão).
        let largura = x.iter().map(|p| p.y).fold(f32::MIN, f32::max) - x.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        assert!(largura > px * 0.5 && largura < px * 3.0, "{largura}");
    }

    fn world_with_block(x: i32, y: i32, z: i32, state: u16) -> World {
        let mut w = World::new(true);
        w.apply(ChunkData { x: 0, z: 0, full: true, mask: 1, sections: vec![(0, Box::new(Section::empty(true)))], biomes: None });
        w.set_block(x, y, z, state);
        w
    }

    #[test]
    fn ray_hits_front_face_of_stone() {
        let t = BlockTable::new();
        let w = world_with_block(5, 4, 8, 1 << 4);
        let hit = raycast(&w, &t, DVec3::new(5.5, 4.5, 5.0), DVec3::new(0.0, 0.0, 1.0), 4.5).unwrap();
        assert_eq!(hit.pos, (5, 4, 8));
        assert_eq!(hit.face, 2, "entra pela face norte");
        assert!((hit.point.z - 8.0).abs() < 1e-9);
        assert!(raycast(&w, &t, DVec3::new(5.5, 4.5, 5.0), DVec3::new(0.0, 0.0, -1.0), 4.5).is_none());
        assert!(raycast(&w, &t, DVec3::new(5.5, 4.5, 2.0), DVec3::new(0.0, 0.0, 1.0), 4.5).is_none(), "fora do alcance");
    }

    #[test]
    fn ray_from_above_hits_slab_top() {
        let t = BlockTable::new();
        let w = world_with_block(3, 2, 3, 44 << 4);
        let hit = raycast(&w, &t, DVec3::new(3.5, 5.0, 3.5), DVec3::new(0.0, -1.0, 0.0), 4.5).unwrap();
        assert_eq!((hit.pos, hit.face), ((3, 2, 3), 1));
        assert!((hit.point.y - 2.5).abs() < 1e-9);
    }

    #[test]
    fn escada_deixa_o_raio_passar_pelo_octante_vazio() {
        let t = BlockTable::new();
        // Escada de pedregulho meta 0 (FACING leste, metade de baixo): vazios os octantes 4 e 6 (oeste, em cima).
        let w = world_with_block(5, 4, 5, 67 << 4);
        let a = DVec3::new(3.0, 4.75, 5.25);
        let hit = tracar(&w, &t, a, a + DVec3::new(4.0, 0.0, 0.0)).acerto.unwrap();
        assert_eq!((hit.pos, hit.face), ((5, 4, 5), 4), "acerta o degrau por oeste no meio do bloco");
        assert!((hit.point.x - 5.5).abs() < 1e-9, "{:?}", hit.point);
        // Embaixo (metade cheia) acerta logo na borda do bloco.
        let a = DVec3::new(3.0, 4.25, 5.25);
        let hit = tracar(&w, &t, a, a + DVec3::new(4.0, 0.0, 0.0)).acerto.unwrap();
        assert!((hit.point.x - 5.0).abs() < 1e-9, "{:?}", hit.point);
    }

    #[test]
    fn tocha_de_parede_so_acerta_a_caixa_dela() {
        let t = BlockTable::new();
        // Tocha meta 1 (presa na parede oeste, virada para leste): x de 0 a 0,3.
        let w = world_with_block(5, 4, 5, 50 << 4 | 1);
        let por = |x: f64| tracar(&w, &t, DVec3::new(x, 7.0, 5.5), DVec3::new(x, 2.0, 5.5)).acerto;
        assert_eq!(por(5.2).map(|h| (h.pos, h.face)), Some(((5, 4, 5), 1)));
        assert!(por(5.5).is_none(), "fora da caixa da tocha");
        // Em pé (meta 5): 0,4..0,6 e 0,6 de altura.
        let w = world_with_block(5, 4, 5, 50 << 4 | 5);
        let hit = tracar(&w, &t, DVec3::new(5.5, 7.0, 5.5), DVec3::new(5.5, 2.0, 5.5)).acerto.unwrap();
        assert!((hit.point.y - (4.0 + 0.6f32 as f64)).abs() < 1e-6, "{:?}", hit.point);
    }

    #[test]
    fn cacto_traca_o_cubo_inteiro() {
        let t = BlockTable::new();
        let w = world_with_block(5, 4, 5, 81 << 4);
        let hit = tracar(&w, &t, DVec3::new(5.03, 7.0, 5.5), DVec3::new(5.03, 2.0, 5.5)).acerto;
        assert_eq!(hit.map(|h| h.face), Some(1), "a seleção recuada não vale para o raio");
    }

    #[test]
    fn raio_no_ar_devolve_a_entrada_do_ultimo_bloco() {
        let t = BlockTable::new();
        let w = world_with_block(0, 0, 0, 0);
        for (x0, esperado) in [(0.5, 5.0), (0.7, 5.0), (0.2, 4.0)] {
            let a = DVec3::new(x0, 10.5, 0.5);
            let r = tracar(&w, &t, a, a + DVec3::new(4.5, 0.0, 0.0));
            assert!(r.acerto.is_none());
            assert_eq!(r.vazio.map(|v| v.x), Some(esperado), "de {x0}");
        }
        // Mesmo bloco no começo e no fim: nenhum passo, nenhum MISS (objectMouseOver nulo).
        let a = DVec3::new(0.1, 10.5, 0.5);
        assert_eq!(tracar(&w, &t, a, a + DVec3::new(0.5, 0.0, 0.0)), Traco { acerto: None, vazio: None });
    }

    #[test]
    fn olho_dentro_do_bloco_acerta_a_face_de_saida() {
        let t = BlockTable::new();
        let w = world_with_block(5, 4, 8, 1 << 4);
        let hit = tracar(&w, &t, DVec3::new(5.5, 4.5, 8.5), DVec3::new(5.5, 4.5, 12.0)).acerto.unwrap();
        assert_eq!((hit.pos, hit.face), ((5, 4, 8), 3));
        assert!((hit.point.z - 9.0).abs() < 1e-9);
    }

    #[test]
    fn interceptar_e_dentro_como_o_axisalignedbb() {
        let (min, max) = (DVec3::ZERO, DVec3::ONE);
        // Borda da face conta (isVecInYZ inclusivo); dentro é estrito.
        let (p, face) = interceptar(DVec3::new(-1.0, 1.0, 0.5), DVec3::new(2.0, 1.0, 0.5), min, max).unwrap();
        assert_eq!((p.x, face), (0.0, 4));
        assert!(!dentro(DVec3::new(0.0, 0.5, 0.5), min, max));
        assert!(dentro(DVec3::splat(0.5), min, max));
        // Segmento curto que não chega na caixa.
        assert!(interceptar(DVec3::new(-1.0, 0.5, 0.5), DVec3::new(-0.5, 0.5, 0.5), min, max).is_none());
    }

    #[test]
    fn olhar_pela_tabela_de_senos_do_java() {
        // getVectorForRotation(0, 0) olha para o sul (+z); pitch 90 para baixo.
        let v = look_vector(0.0, 0.0);
        assert!(v.x.abs() < 1e-6 && (v.z - 1.0).abs() < 1e-6, "{v:?}");
        assert!((look_vector(90.0, 0.0).y + 1.0).abs() < 1e-6);
        // A tabela de 65536 senos não é o seno exato: o x de yaw 37,3 difere do f64 na 5ª casa.
        let v = look_vector(0.0, 37.3);
        let exato = -(37.3f64.to_radians()).sin();
        assert!((v.x - exato).abs() > 1e-7 && (v.x - exato).abs() < 1e-3, "{} vs {exato}", v.x);
    }

    #[test]
    fn break_times_match_vanilla() {
        // Pedra com picareta de madeira: 2/1.5/30 por tick -> 23 ticks (1,15 s).
        let s = break_speed(1 << 4 >> 4, Some(270), true, false, DigMods::default());
        assert!(((1.0 / s).ceil() - 23.0).abs() < 1e-6, "{}", 1.0 / s);
        // Pedra na mão: 1/1.5/100 -> 150 ticks (7,5 s).
        assert!(((1.0 / break_speed(1, None, true, false, DigMods::default())) - 150.0).abs() < 1e-3);
        assert_eq!(break_speed(31, None, true, false, DigMods::default()), 1.0);
        assert_eq!(break_speed(7, Some(278), true, false, DigMods::default()), 0.0);
        // Pedra: dureza 1,5 sem ferramenta adequada (/100) e com picareta de diamante (força 8, /30).
        assert_eq!(hardness(1), 1.5);
        assert!((break_speed(1, Some(278), true, false, DigMods::default()) - 8.0 / 1.5 / 30.0).abs() < 1e-6);
        // Terra com pá de ferro (6) e obsidiana sem picareta de diamante (/100); no ar e na água, 1/5.
        assert!((break_speed(3, Some(256), true, false, DigMods::default()) - 6.0 / 0.5 / 30.0).abs() < 1e-6);
        assert!((break_speed(49, Some(257), true, false, DigMods::default()) - 6.0 / 50.0 / 100.0).abs() < 1e-6);
        assert!((break_speed(49, Some(278), true, false, DigMods::default()) - 8.0 / 50.0 / 30.0).abs() < 1e-6);
        assert!((break_speed(3, None, false, true, DigMods::default()) - 1.0 / 25.0 / 0.5 / 30.0).abs() < 1e-6);
        // Teia: espada (15) e tesoura (15) colhem; mão não.
        assert!((break_speed(30, Some(267), true, false, DigMods::default()) - 15.0 / 4.0 / 30.0).abs() < 1e-6);
        assert!((break_speed(30, None, true, false, DigMods::default()) - 1.0 / 4.0 / 100.0).abs() < 1e-6);
        // Lã com tesoura: força 5.
        assert!((break_speed(35, Some(359), true, false, DigMods::default()) - 5.0 / 0.8 / 30.0).abs() < 1e-6);
    }
}
