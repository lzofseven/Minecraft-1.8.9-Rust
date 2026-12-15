//! As texturas dos pets: um atlas próprio de quadros de 16 px, montado sob demanda. Os modelos vieram de um
//! servidor 1.21 (blocos e itens em display entities), então cada `visual` vira:
//! - a textura do próprio jogo 1.8.9 quando o bloco já existia (lã, argila tingida, vidro tingido, neve, ouro...),
//!   lida do jar/pacote em uso;
//! - uma textura feita no código para o que veio depois (concreto, froglights, shroomlight, musgo, ametista...) e
//!   para os itens desenhados em plano (leque de coral, chifre de coral);
//! - o desenho próprio do projeto para as cabeças (`throne_gold`, `throne_gem`).

use std::collections::HashMap;

/// Lado de um quadro e do atlas (16 x 16 quadros).
pub const LADO: usize = 16;
pub const TAM: usize = 256;
const POR_LINHA: usize = TAM / LADO;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forma {
    /// O cubo inteiro.
    Cubo,
    /// Um item desenhado em plano: o sprite em pé no meio da caixa, visto dos dois lados.
    Plano,
    /// A haste do fim: uma vara fina com uma base.
    Vara,
    /// Fogo: quatro lados e duas diagonais, animado.
    Fogo,
}

#[derive(Clone, Copy, Debug)]
pub struct Visual {
    /// Quadros das faces: cima, baixo, norte (-z), sul (+z), oeste (-x), leste (+x).
    pub tiles: [u16; 6],
    pub forma: Forma,
    pub translucido: bool,
    /// Quadros de animação em sequência a partir de `tiles` (1 = parado).
    pub quadros: u8,
}

pub type Leitor<'a> = &'a mut dyn FnMut(&str) -> Option<image::RgbaImage>;
type Quadro = [[u8; 4]; LADO * LADO];

pub struct Atlas {
    pub pixels: Vec<u8>,
    usados: usize,
    visuais: HashMap<String, Visual>,
    /// Muda quando entra um quadro novo (a textura da GPU precisa ser reenviada).
    pub revisao: u32,
}

// ------------------------------------------------------------------ cores
const CORES: [&str; 16] = ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black"];
const CONCRETO: [u32; 16] = [0xCFD5D6, 0xE06101, 0xA9309F, 0x2489C7, 0xF1AF15, 0x5EA918, 0xD5658F, 0x373A3E, 0x7D7D73, 0x157788, 0x64209C, 0x2D2F8F, 0x603C20, 0x495B24, 0x8E2121, 0x080A0F];
const LA: [u32; 16] = [0xE9ECEC, 0xF07613, 0xBD44B3, 0x3AAFD9, 0xF8C627, 0x70B919, 0xED8DAC, 0x3E4447, 0x8E8E86, 0x158991, 0x792AAC, 0x35399D, 0x724728, 0x546D1B, 0xA12722, 0x141519];
const ARGILA: [u32; 16] = [0xD1B2A1, 0xA15325, 0x95586C, 0x716C89, 0xBA8523, 0x677534, 0xA14E4E, 0x392A23, 0x876A61, 0x565B5B, 0x764656, 0x4A3B5B, 0x4D3323, 0x4C532A, 0x8F3D2E, 0x251610];
const VIDRO: [u32; 16] = [0xFFFFFF, 0xD87F33, 0xB24CD8, 0x6699D8, 0xE5E533, 0x7FCC19, 0xF27FA5, 0x4C4C4C, 0x999999, 0x4C7F99, 0x7F3FB2, 0x334CB2, 0x664C33, 0x667F33, 0x993333, 0x191919];

fn cor_de(nome: &str, sufixo: &str) -> Option<usize> {
    let c = nome.strip_suffix(sufixo)?;
    CORES.iter().position(|n| *n == c)
}

/// O nome da cor nas texturas da 1.8.9 (`light_gray` era `silver`).
fn cor_189(i: usize) -> &'static str {
    if CORES[i] == "light_gray" { "silver" } else { CORES[i] }
}

fn rgb(c: u32) -> [f32; 3] {
    [(c >> 16 & 255) as f32, (c >> 8 & 255) as f32, (c & 255) as f32]
}

fn px(c: [f32; 3], a: f32) -> [u8; 4] {
    [c[0].clamp(0.0, 255.0) as u8, c[1].clamp(0.0, 255.0) as u8, c[2].clamp(0.0, 255.0) as u8, a.clamp(0.0, 255.0) as u8]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn vezes(c: [f32; 3], k: f32) -> [f32; 3] {
    [c[0] * k, c[1] * k, c[2] * k]
}

/// Ruído fixo em [0, 1) por pixel e semente.
fn ruido(x: i32, y: i32, semente: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ semente.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

fn semente_de(nome: &str) -> u32 {
    nome.bytes().fold(0x811C_9DC5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

fn pinta(f: impl Fn(i32, i32) -> [u8; 4]) -> Quadro {
    let mut q = [[0u8; 4]; LADO * LADO];
    for y in 0..LADO {
        for x in 0..LADO {
            q[y * LADO + x] = f(x as i32, y as i32);
        }
    }
    q
}

/// Cor chapada com um grão leve (`grao` = variação máxima, 0..1).
fn chapado(cor: u32, grao: f32, semente: u32) -> Quadro {
    let c = rgb(cor);
    pinta(|x, y| px(vezes(c, 1.0 + (ruido(x, y, semente) - 0.5) * 2.0 * grao), 255.0))
}

/// Manchas de até três tons (blocos de `celula` px).
fn manchado(tons: [u32; 3], celula: i32, semente: u32) -> Quadro {
    pinta(|x, y| {
        let r = ruido(x / celula, y / celula, semente);
        let c = rgb(tons[if r < 0.5 { 0 } else if r < 0.8 { 1 } else { 2 }]);
        px(vezes(c, 0.96 + ruido(x, y, semente ^ 7) * 0.08), 255.0)
    })
}

/// Froglight e afins: miolo claro, borda na cor.
fn luminoso(miolo: u32, borda: u32, semente: u32) -> Quadro {
    let (m, b) = (rgb(miolo), rgb(borda));
    pinta(|x, y| {
        let d = ((x as f32 - 7.5).abs().max((y as f32 - 7.5).abs()) / 7.5).powi(3);
        px(vezes(mix(m, b, d), 0.97 + ruido(x, y, semente) * 0.06), 255.0)
    })
}

fn tronco_lado(cor: u32, semente: u32) -> Quadro {
    let c = rgb(cor);
    pinta(|x, y| px(vezes(c, 0.9 + ruido(x, y / 5, semente) * 0.14 + ruido(x, y, semente ^ 3) * 0.04), 255.0))
}

fn tronco_topo(cor: u32, semente: u32) -> Quadro {
    let c = rgb(cor);
    pinta(|x, y| {
        let d = (x as f32 - 7.5).abs().max((y as f32 - 7.5).abs()) as i32;
        px(vezes(c, if d % 2 == 0 { 1.04 } else { 0.86 } + ruido(x, y, semente) * 0.04), 255.0)
    })
}

/// O que não existia na 1.8.9, feito no código. `None` quando o nome não é um desses.
fn gerado(nome: &str) -> Option<Quadro> {
    let s = semente_de(nome);
    if let Some(i) = cor_de(nome, "_concrete") {
        return Some(chapado(CONCRETO[i], 0.025, s));
    }
    Some(match nome {
        "amethyst_block" => manchado([0x8561BF, 0xA678F1, 0x6F4FAB], 3, s),
        "moss_block" => manchado([0x596D2D, 0x6B7F33, 0x4A5C26], 2, s),
        "raw_gold_block" => manchado([0xDDA92E, 0xF5CF4E, 0xB8801E], 3, s),
        "shroomlight" => manchado([0xF09246, 0xFBAA6C, 0xE0772F], 2, s),
        "ochre_froglight" => luminoso(0xFBF6D0, 0xE3B45B, s),
        "verdant_froglight" => luminoso(0xECF7E8, 0x7FBF82, s),
        "pearlescent_froglight" => luminoso(0xF8F0F2, 0xC79ACB, s),
        "magma_block" => {
            let (escuro, brasa, claro) = (rgb(0x4F1F14), rgb(0xE0611B), rgb(0xFFC043));
            pinta(|x, y| {
                let v = (ruido(x / 3, y / 3, s) + ruido(x / 2, (y + 1) / 2, s ^ 11)) * 0.5;
                let veio = 1.0 - ((v - 0.5).abs() * 9.0).min(1.0);
                px(mix(mix(escuro, brasa, veio * 1.4), claro, (veio - 0.75) * 4.0), 255.0)
            })
        }
        "oxidized_cut_copper" => {
            let (base, friso) = (rgb(0x4FAB90), rgb(0x3B8D75));
            pinta(|x, y| px(vezes(if x % 8 == 0 || y % 8 == 0 { friso } else { base }, 0.95 + ruido(x, y, s) * 0.1), 255.0))
        }
        "end_rod" => chapado(0xEFE9DA, 0.03, s),
        "bubble_coral_fan" | "horn_coral" => {
            let (clara, escura) = if nome == "horn_coral" { (rgb(0xF2D43C), rgb(0xC9A01E)) } else { (rgb(0xE25BD0), rgb(0xA3248F)) };
            pinta(|x, y| {
                // Hastes que saem do pé (embaixo, no meio) e abrem para cima.
                let (dx, alto) = (x as f32 - 7.5, 15.5 - y as f32);
                let abre = (dx / (alto * 0.55 + 0.6)).abs();
                let haste = ((dx / (alto * 0.16 + 0.45)).round() as i32).rem_euclid(2) == 0;
                let dentro = abre <= 1.0 && alto <= 15.0 - ruido(x, 0, s) * 3.0;
                if dentro && (haste || alto < 3.0) { px(mix(escura, clara, alto / 15.0 + ruido(x, y, s) * 0.2), 255.0) } else { [0; 4] }
            })
        }
        _ => return None,
    })
}

/// A chama azul (fogo das almas): um quadro da animação.
fn chama(quadro: u32) -> Quadro {
    let (fora, meio, dentro) = (rgb(0x1E9DB8), rgb(0x6FE8F0), rgb(0xE8FFFF));
    pinta(|x, y| {
        let alto = 15.0 - y as f32;
        let lingua = 9.0 + 5.0 * ruido(x / 2, quadro as i32, 77) + 2.0 * ruido(x, quadro as i32 * 3 + 1, 78);
        let lado = 1.0 - (x as f32 - 7.5).abs() / 8.5;
        let topo = lingua * (0.35 + 0.65 * lado);
        if alto > topo {
            return [0; 4];
        }
        let t = alto / topo.max(1.0);
        let cor = if t < 0.3 { mix(dentro, meio, t / 0.3) } else { mix(meio, fora, (t - 0.3) / 0.7) };
        px(cor, 235.0)
    })
}

/// As cabeças desenhadas do projeto (PNG de skin 64x64; só a cabeça é usada).
fn cabeca_png(id: &str) -> Option<&'static [u8]> {
    Some(match id {
        "throne_gold" => include_bytes!("modelos/cabecas/throne_gold.png"),
        "throne_gem" => include_bytes!("modelos/cabecas/throne_gem.png"),
        "tank_dark" => include_bytes!("modelos/cabecas/tank_dark.png"),
        "tank_steel" => include_bytes!("modelos/cabecas/tank_steel.png"),
        "f1_carbon" => include_bytes!("modelos/cabecas/f1_carbon.png"),
        "f1_cyan" => include_bytes!("modelos/cabecas/f1_cyan.png"),
        "f1_tyre" => include_bytes!("modelos/cabecas/f1_tyre.png"),
        "f1_rim" => include_bytes!("modelos/cabecas/f1_rim.png"),
        "heli_metal" => include_bytes!("modelos/cabecas/heli_metal.png"),
        "heli_light_red" => include_bytes!("modelos/cabecas/heli_light_red.png"),
        "heli_lamp" => include_bytes!("modelos/cabecas/heli_lamp.png"),
        _ => return None,
    })
}

/// O cone de um alto-falante visto de frente: aro escuro, cone em degradê e a calota no meio.
fn alto_falante() -> Quadro {
    pinta(|x, y| {
        let d = ((x as f32 - 7.5).powi(2) + (y as f32 - 7.5).powi(2)).sqrt();
        let cinza = if d > 7.6 {
            22.0
        } else if d > 6.4 {
            38.0
        } else if d > 2.4 {
            // O cone: mais claro perto do aro, com as nervuras em anéis.
            58.0 + (d - 2.4) * 9.0 + if (d as i32) % 2 == 0 { 8.0 } else { 0.0 }
        } else {
            30.0 + (2.4 - d) * 14.0
        };
        px([cinza, cinza, cinza + 4.0], 255.0)
    })
}

fn padrao_ausente() -> Quadro {
    pinta(|x, y| if (x / 8 + y / 8) % 2 == 0 { [255, 0, 220, 255] } else { [20, 20, 20, 255] })
}

/// Um quadro de 16 px de uma textura do jogo (primeiro quadro de uma tira animada; pacotes maiores são reduzidos).
fn do_jogo(img: &image::RgbaImage, recorte: Option<(u32, u32, u32)>) -> Quadro {
    let (x0, y0, lado) = recorte.unwrap_or((0, 0, img.width().min(img.height()).max(1)));
    pinta(|x, y| {
        let sx = (x0 + (x as u32 * lado) / LADO as u32).min(img.width().saturating_sub(1));
        let sy = (y0 + (y as u32 * lado) / LADO as u32).min(img.height().saturating_sub(1));
        img.get_pixel(sx, sy).0
    })
}

fn com_alfa(mut q: Quadro, alfa: u8) -> Quadro {
    for p in q.iter_mut() {
        p[3] = p[3].min(alfa).max(if p[3] > 0 { 96 } else { 0 });
    }
    q
}

impl Default for Atlas {
    fn default() -> Self {
        Self::new()
    }
}

impl Atlas {
    pub fn new() -> Self {
        Self { pixels: vec![0; TAM * TAM * 4], usados: 0, visuais: HashMap::new(), revisao: 0 }
    }

    fn poe(&mut self, q: &Quadro) -> u16 {
        // Atlas cheio: reaproveita o último quadro (nunca acontece com os modelos embutidos; há folga de sobra).
        let i = self.usados.min(POR_LINHA * POR_LINHA - 1);
        self.usados = (self.usados + 1).min(POR_LINHA * POR_LINHA);
        let (tx, ty) = (i % POR_LINHA * LADO, i / POR_LINHA * LADO);
        for y in 0..LADO {
            for x in 0..LADO {
                let o = ((ty + y) * TAM + tx + x) * 4;
                self.pixels[o..o + 4].copy_from_slice(&q[y * LADO + x]);
            }
        }
        self.revisao = self.revisao.wrapping_add(1);
        i as u16
    }

    /// O retângulo de textura de um quadro: [u0, v0, u1, v1], um nada para dentro (sem vazar o vizinho).
    pub fn uv(tile: u16) -> [f32; 4] {
        let (tx, ty) = ((tile as usize % POR_LINHA) as f32, (tile as usize / POR_LINHA) as f32);
        let (passo, folga) = (LADO as f32 / TAM as f32, 0.02 / TAM as f32);
        [tx * passo + folga, ty * passo + folga, (tx + 1.0) * passo - folga, (ty + 1.0) * passo - folga]
    }

    /// O visual de um nome do modelo (`bloco:...`, `item:...` ou o id de uma cabeça), montado na primeira vez.
    pub fn visual(&mut self, nome: &str, jar: Leitor) -> Visual {
        if let Some(v) = self.visuais.get(nome) {
            return *v;
        }
        let v = self.monta(nome, jar);
        self.visuais.insert(nome.to_string(), v);
        v
    }

    fn todos(&mut self, q: &Quadro, forma: Forma, translucido: bool) -> Visual {
        let t = self.poe(q);
        Visual { tiles: [t; 6], forma, translucido, quadros: 1 }
    }

    fn monta(&mut self, nome: &str, jar: Leitor) -> Visual {
        let (item, resto) = match nome.strip_prefix("item:") {
            Some(r) => (true, r),
            None => (false, nome.strip_prefix("bloco:").unwrap_or(nome)),
        };
        let resto = resto.strip_prefix("minecraft:").unwrap_or(resto);
        let (id, props) = resto.split_once('[').map_or((resto, ""), |(a, b)| (a, b));
        // Cabeças desenhadas do projeto: as seis faces da cabeça de uma skin (a frente olha para -z).
        if let Some(png) = cabeca_png(id) {
            return match image::load_from_memory_with_format(png, image::ImageFormat::Png) {
                Ok(img) => {
                    let img = img.to_rgba8();
                    // Cima, baixo, frente (-z), costas (+z), esquerda da cabeça (-x), direita (+x).
                    let tiles = [(8, 0), (16, 0), (8, 8), (24, 8), (16, 8), (0, 8)].map(|(x, y)| self.poe(&do_jogo(&img, Some((x, y, 8)))));
                    Visual { tiles, forma: Forma::Cubo, translucido: false, quadros: 1 }
                }
                Err(_) => self.todos(&padrao_ausente(), Forma::Cubo, false),
            };
        }
        if id == "caixa_alto_falante" {
            return self.todos(&alto_falante(), Forma::Cubo, false);
        }
        if id == "soul_fire" {
            let primeiro = self.poe(&chama(0));
            for q in 1..4 {
                self.poe(&chama(q));
            }
            return Visual { tiles: [primeiro; 6], forma: Forma::Fogo, translucido: true, quadros: 4 };
        }
        if item && matches!(id, "bubble_coral_fan" | "horn_coral") {
            return self.todos(&gerado(id).unwrap(), Forma::Plano, false);
        }
        if item && id == "gold_nugget" {
            let q = jar("items/gold_nugget").map_or_else(|| chapado(0xF5CF4E, 0.05, 1), |i| do_jogo(&i, None));
            return self.todos(&q, Forma::Plano, false);
        }
        if id == "end_rod" {
            return self.todos(&gerado(id).unwrap(), Forma::Vara, false);
        }
        // Blocos com topo diferente do lado.
        if let Some(madeira) = id.strip_prefix("stripped_").and_then(|r| r.strip_suffix("_log")) {
            let cor = match madeira {
                "birch" => 0xC4B07A,
                "dark_oak" => 0x60492F,
                "jungle" => 0xAB8454,
                "spruce" => 0x735A34,
                _ => 0xB8945F,
            };
            let (lado, topo) = (self.poe(&tronco_lado(cor, semente_de(id))), self.poe(&tronco_topo(cor, semente_de(id))));
            // O eixo do tronco: as pontas (anéis) ficam nas duas faces do eixo.
            let tiles = if props.starts_with("axis=x") {
                [lado, lado, lado, lado, topo, topo]
            } else if props.starts_with("axis=z") {
                [lado, lado, topo, topo, lado, lado]
            } else {
                [topo, topo, lado, lado, lado, lado]
            };
            return Visual { tiles, forma: Forma::Cubo, translucido: false, quadros: 1 };
        }
        if id == "quartz_pillar" {
            let lado = jar("blocks/quartz_block_lines").map_or_else(|| tronco_lado(0xEBE6E0, 5), |i| do_jogo(&i, None));
            let topo = jar("blocks/quartz_block_lines_top").map_or_else(|| chapado(0xEBE6E0, 0.02, 6), |i| do_jogo(&i, None));
            let (lado, topo) = (self.poe(&lado), self.poe(&topo));
            return Visual { tiles: [topo, topo, lado, lado, lado, lado], forma: Forma::Cubo, translucido: false, quadros: 1 };
        }
        // Vidro tingido: a textura do jogo, translúcida.
        if let Some(i) = cor_de(id, "_stained_glass") {
            let q = jar(&format!("blocks/glass_{}", cor_189(i))).map_or_else(
                || {
                    let c = rgb(VIDRO[i]);
                    pinta(|x, y| px(c, if x == 0 || y == 0 || x == 15 || y == 15 { 200.0 } else { 110.0 }))
                },
                |img| do_jogo(&img, None),
            );
            return self.todos(&com_alfa(q, 200), Forma::Cubo, true);
        }
        // O resto: a textura do jogo quando o bloco existe na 1.8.9; senão a feita no código.
        let do_jar: Option<(String, u32)> = if let Some(i) = cor_de(id, "_wool") {
            Some((format!("blocks/wool_colored_{}", cor_189(i)), LA[i]))
        } else if let Some(i) = cor_de(id, "_terracotta") {
            Some((format!("blocks/hardened_clay_stained_{}", cor_189(i)), ARGILA[i]))
        } else {
            match id {
                "snow_block" => Some(("blocks/snow".into(), 0xF9FEFE)),
                "gold_block" => Some(("blocks/gold_block".into(), 0xF6D03D)),
                "iron_block" => Some(("blocks/iron_block".into(), 0xDCDCDC)),
                "lapis_block" => Some(("blocks/lapis_block".into(), 0x1F438C)),
                "bricks" => Some(("blocks/brick".into(), 0x966153)),
                "end_stone" => Some(("blocks/end_stone".into(), 0xDBDE9E)),
                "mossy_cobblestone" => Some(("blocks/cobblestone_mossy".into(), 0x6E765E)),
                "sea_lantern" => Some(("blocks/sea_lantern".into(), 0xACC7BE)),
                "smooth_sandstone" => Some(("blocks/sandstone_top".into(), 0xDFD6AA)),
                _ => None,
            }
        };
        let q = match do_jar {
            Some((caminho, reserva)) => jar(&caminho).map_or_else(|| chapado(reserva, 0.05, semente_de(id)), |img| do_jogo(&img, None)),
            None => gerado(id).unwrap_or_else(padrao_ausente),
        };
        self.todos(&q, Forma::Cubo, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sem_jar(_: &str) -> Option<image::RgbaImage> {
        None
    }

    /// Todo visual dos doze modelos embutidos resolve sem cair no padrão de "ausente", mesmo sem o jar.
    #[test]
    fn todo_visual_dos_modelos_resolve() {
        let ausente = padrao_ausente();
        let mut atlas = Atlas::new();
        for (id, json) in crate::pets::MODELOS {
            let m = crate::pets::modelo::Model::parse(json).unwrap_or_else(|e| panic!("{id}: {e}"));
            for p in &m.parts {
                let v = atlas.visual(&p.visual, &mut sem_jar);
                let (tx, ty) = (v.tiles[0] as usize % POR_LINHA * LADO, v.tiles[0] as usize / POR_LINHA * LADO);
                let o = (ty * TAM + tx) * 4;
                let primeiro: [u8; 4] = atlas.pixels[o..o + 4].try_into().unwrap();
                assert!(primeiro != ausente[0] || p.visual.contains("coral"), "{id}/{}: visual sem textura: {}", p.name, p.visual);
            }
        }
        assert!(atlas.usados < POR_LINHA * POR_LINHA, "atlas cheio: {}", atlas.usados);
    }

    #[test]
    fn mesmo_visual_nao_ocupa_dois_quadros() {
        let mut atlas = Atlas::new();
        let a = atlas.visual("bloco:minecraft:white_concrete", &mut sem_jar);
        let usados = atlas.usados;
        let b = atlas.visual("bloco:minecraft:white_concrete", &mut sem_jar);
        assert_eq!(a.tiles, b.tiles);
        assert_eq!(atlas.usados, usados);
    }

    #[test]
    fn vidro_e_translucido_e_tronco_tem_eixo() {
        let mut atlas = Atlas::new();
        assert!(atlas.visual("bloco:minecraft:light_blue_stained_glass", &mut sem_jar).translucido);
        let t = atlas.visual("bloco:minecraft:stripped_spruce_log[axis=x]", &mut sem_jar);
        assert_eq!(t.tiles[4], t.tiles[5]);
        assert_ne!(t.tiles[0], t.tiles[4]);
        assert_eq!(atlas.visual("bloco:minecraft:soul_fire", &mut sem_jar).quadros, 4);
    }

    #[test]
    fn uv_fica_dentro_do_quadro() {
        let [u0, v0, u1, v1] = Atlas::uv(17);
        let passo = LADO as f32 / TAM as f32;
        assert!(u0 > passo && u1 < 2.0 * passo && v0 > passo && v1 < 2.0 * passo);
    }
}
