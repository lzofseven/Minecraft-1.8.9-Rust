//! Geleia Prisma: um cubo de geleia translúcida com um cristal de ametista que gira por dentro. A casca troca de cor
//! como um prisma (uma a cada 3 s) e ela segue o dono quicando, com squash e stretch. Pular: ela pula junto;
//! agachar: vira panqueca e, ao soltar, dá um superpulo com cambalhota; parada, derrete devagar e borbulha.
//! Clique direito: fixa a próxima cor (outro clique volta ao arco-íris); clique esquerdo: divide-se em três minis.

use crate::pets::base::{Base, Particula, ATUALIZA_A_CADA};
use crate::pets::motion;
use crate::pets::mundo::Mundo;
use crate::pets::rig::Rig;
use crate::pets::Especie;
use std::f64::consts::PI;

// ================= ajustes (funções puras testadas abaixo) =================

/// O arco-íris da casca (vidro tingido), em ordem.
const COLOURS: [&str; 8] = ["red", "orange", "yellow", "lime", "cyan", "blue", "purple", "magenta"];
/// O vidro de cada cor (o mesmo que "bloco:minecraft:<cor>_stained_glass").
const GLASS: [&str; 8] = [
    "bloco:minecraft:red_stained_glass",
    "bloco:minecraft:orange_stained_glass",
    "bloco:minecraft:yellow_stained_glass",
    "bloco:minecraft:lime_stained_glass",
    "bloco:minecraft:cyan_stained_glass",
    "bloco:minecraft:blue_stained_glass",
    "bloco:minecraft:purple_stained_glass",
    "bloco:minecraft:magenta_stained_glass",
];
/// Versões vivas das mesmas cores, para as partículas e o ■ sobre ela.
const RGB: [u32; 8] = [0xFF4D4D, 0xFF9A2E, 0xFFE14A, 0x8CF04A, 0x3CE0E0, 0x5A78FF, 0xB455FF, 0xFF66E0];
const WHITE_GLASS: &str = "bloco:minecraft:white_stained_glass";
/// Um pulo andando: PREP ticks agachada, AIR no ar, depois 2 de aterrissagem achatada (o próximo agachar quando continua): CYCLE.
const PREP: i64 = 2;
const AIR: i64 = 8;
const CYCLE: i64 = 12;
/// Os quadros-chave do desenho: agachada e aterrissando em y 0,7 (xz 1,15), e 0,2 a mais de altura ao sair do chão (y 1,2, xz 0,9).
const SQUASH: f64 = 0.7;
const STRETCH: f64 = 0.2;
const HOP_HEIGHT: f64 = 0.6;
const JUMP_HEIGHT: f64 = 1.2;
const SUPER_HEIGHT: f64 = 2.0;
/// Ticks no ar do pulo com o dono e do superpulo.
const JUMP_AIR: i64 = 12;
const SUPER_AIR: i64 = 18;
/// Até onde um pulo vai (blocos).
const WALK_REACH: f64 = 4.5;
const JUMP_REACH: f64 = 4.5;
const SUPER_REACH: f64 = 2.5;
const PANCAKE: f64 = 0.25;
const MELTED: f64 = 0.45;
const COLOUR_EVERY: i64 = 60;
const MELT_AFTER: i64 = 160;
const MELT_TICKS: i64 = 100;
/// A mitose, em ticks desde o clique: agacha surpresa (SPLIT_AT), as três minis saltam até quem clicou (SPREAD), pulam em volta
/// (ORBIT: 3 s), saltam de volta (GATHER) e fazem "plop" num só.
const SPLIT_AT: i64 = 2;
const SPREAD: i64 = 12;
const ORBIT: i64 = 60;
const GATHER: i64 = 12;
/// Esperas (ticks): o pulo junto, o superpulo, o clique da cor, a mitose.
const JUMP_COOLDOWN: i64 = 20;
const SUPER_COOLDOWN: i64 = 60;
const COLOUR_COOLDOWN: i64 = 20;
const SPLIT_COOLDOWN: i64 = 200;

fn glass(colour: usize) -> &'static str {
    GLASS[colour % GLASS.len()]
}

fn next(colour: usize) -> usize {
    (colour + 1) % COLOURS.len()
}

fn rgb(colour: usize) -> u32 {
    RGB[colour % RGB.len()]
}

/// A escala xz que acompanha uma escala y (quase o mesmo volume): y 0,7 dá 1,15 e y 1,2 dá 0,9.
fn spread(sy: f64) -> f64 {
    (1.5 - 0.5 * sy).clamp(0.6, 1.6)
}

/// Um pulo `p` ticks depois de começar: [altura do arco 0..1, escala y]. `prep` ticks agachada (escala y SQUASH), `air` no ar
/// (esticada por `stretch` ao sair, um pouco menos ao cair, redonda no topo), depois a aterrissagem na escala y `land`.
fn hop(p: f64, prep: i64, air: i64, stretch: f64, land: f64) -> [f64; 2] {
    let (prep, air) = (prep as f64, air as f64);
    if p < 0.0 {
        return [0.0, 1.0];
    }
    if p < prep {
        return [0.0, SQUASH + (1.0 + stretch - SQUASH) * p / prep];
    }
    if p < prep + air {
        let u = (p - prep) / air;
        let out = (PI * u).cos().abs() * if u < 0.5 { 1.0 } else { 0.6 };
        return [motion::hump(p - prep, air), 1.0 + stretch * out];
    }
    [0.0, land]
}

/// O balanço depois de tocar o chão: escala y `since` ticks depois de aterrissar em 1 - depth (depth negativo estica primeiro: um "pop").
fn wobble(since: f64, depth: f64) -> f64 {
    if since < 0.0 {
        return 1.0;
    }
    1.0 - depth * (-since / 4.5).exp() * (2.0 * PI * since / 10.0).cos()
}

/// Quanto derreteu (0..1) depois de o dono ficar `idle` ticks parado: nada por 8 s, depois devagar em 5 s.
fn melt(idle: i64) -> f64 {
    motion::smooth((idle - MELT_AFTER) as f64 / MELT_TICKS as f64)
}

/// A cambalhota do superpulo, em graus, em `u` (0..1 do tempo no ar): só enquanto a caixa está redonda, para nunca esticar uma caixa girada.
fn flip(u: f64) -> f64 {
    if u <= 0.2 || u >= 0.85 {
        0.0
    } else {
        360.0 * motion::smooth((u - 0.2) / 0.65)
    }
}

/// Escala y do superpulo em `u`: esticada ao sair, redonda girando, esticada de novo ao cair.
fn super_stretch(u: f64) -> f64 {
    if u < 0.2 {
        return 1.5 - 2.5 * u;
    }
    if u <= 0.85 {
        return 1.0;
    }
    1.0 + ((u - 0.85) / 0.15).min(1.0) * 0.15
}

/// Quanto um pulo anda até um ponto a `d` blocos (aterrissa um pouco antes), no máximo `max`.
fn hop_length(d: f64, max: f64) -> f64 {
    (d - 0.25).min(max).max(0.0)
}

/// A altura de um pulo andando: os saltos longos de alcance sobem mais.
fn hop_height(length: f64) -> f64 {
    (HOP_HEIGHT + (length - 1.5).max(0.0) * 0.12).min(1.0)
}

/// Ticks desde o clique em que as minis voltam, em que fazem plop num só, e em que tudo acaba (`orbit`: o tempo em volta de quem clicou).
fn gather_at(orbit: i64) -> i64 {
    SPLIT_AT + SPREAD + orbit
}

fn merge_at(orbit: i64) -> i64 {
    gather_at(orbit) + GATHER
}

fn split_end(orbit: i64) -> i64 {
    merge_at(orbit) + 2
}

/// Onde a mini `k` (0..2) pula em volta de quem clicou, `tau` ticks dentro da mitose: [ângulo visto do centro (graus), raio].
/// Aterrissam a 120 graus uma da outra; depois uma gira para um lado, outra para o outro e a terceira vai e volta.
fn mini_orbit(k: usize, tau: f64, radius: f64) -> [f64; 2] {
    let base = 120.0 * k as f64 + 30.0;
    let s = (tau - SPLIT_AT as f64 - SPREAD as f64).max(0.0);
    match k {
        0 => [base + 7.0 * s, radius],
        1 => [base - 7.0 * s, radius],
        _ => [base + 2.0 * s, radius * (1.0 + 0.4 * (s * 2.0 * PI / 16.0).sin())],
    }
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    lo.max(hi.min(v))
}

/// Poeira colorida na cor `colour` (o pó do `rgb`).
fn dust(b: &mut Base, colour: usize, x: f64, y: f64, z: f64, count: u32, spread: f64) {
    b.particle(Particula::Po, x, y, z, count, spread, spread * 0.7, spread, 0.0, rgb(colour));
}

// ================= o pet =================

#[derive(Clone, Copy, PartialEq, Eq)]
enum Salto {
    Nada,
    Andar,
    Junto,
    Super,
}

pub struct Geleia {
    body: usize,
    heart: usize,
    shell: usize,
    crystal: usize,
    eye_l: usize,
    eye_r: usize,
    glint_l: usize,
    glint_r: usize,
    mouth: usize,
    skin: [usize; 7],
    mini_glass: [usize; 3],
    mini_parts: Vec<usize>,
    mini_bones: [usize; 3],
    /// Do modelo: o centro e a altura da casca acima da base, meia altura do cristal em pé na ponta, a luz dele.
    centre_y: f64,
    shell_height: f64,
    core_half: f64,
    core_light: i32,
    // o corpo: a base (by = o chão + a altura do pulo), para onde olha e como está achatado
    bx: f64,
    by: f64,
    bz: f64,
    ground_y: f64,
    yaw: f64,
    pitch: f64,
    roll: f64,
    sy: f64,
    sxz: f64,
    turning: bool,
    // o pulo em andamento
    hop: Salto,
    hop_prep: i64,
    hop_air: i64,
    hop_at: i64,
    hop_landed: bool,
    from_x: f64,
    from_y: f64,
    from_z: f64,
    to_x: f64,
    to_y: f64,
    to_z: f64,
    arc: f64,
    hop_stretch: f64,
    hop_land: f64,
    landed_at: i64,
    hold_until: i64,
    jiggle_at: i64,
    land_depth: f64,
    // o cristal: uma mola atrás do centro da casca
    cx: f64,
    cy: f64,
    cz: f64,
    cvx: f64,
    cvy: f64,
    cvz: f64,
    spin: f64,
    core_at: i64,
    // cor e luz
    colour: usize,
    locked: bool,
    lit: bool,
    colour_at: i64,
    flash_until: i64,
    lit_until: i64,
    shell_look: &'static str,
    // a caminhada do dono (blocos por tick) para mirar onde o ponto vai estar; ticks da geleia descansando (derrete depois de um tempo)
    last_ax: f64,
    last_az: f64,
    ovx: f64,
    ovz: f64,
    last_at: i64,
    rest_ticks: i64,
    // panqueca, derretimento
    flat: bool,
    was_down: bool,
    flat_at: i64,
    melt_shown: f64,
    // rosto
    blink_at: i64,
    blink_until: i64,
    mouth_o_until: i64,
    happy_until: i64,
    // mitose (as minis escondidas esperam dentro da geleia: estacionadas)
    split_at: i64,
    parked_at: i64,
    split_orbit: i64,
    split_x: f64,
    split_y: f64,
    split_z: f64,
    split_open: bool,
    gathered: bool,
    merged: bool,
    mini_from: [[f64; 3]; 3],
    mini_at: [[f64; 3]; 3],
}

pub fn novo(b: &mut Base, rig: &mut Rig) -> Box<dyn Especie> {
    let (shell, crystal) = (rig.part("casca"), rig.part("nucleo"));
    let (eye_l, eye_r, glint_l, glint_r, mouth) = (rig.part("olho_e"), rig.part("olho_d"), rig.part("brilho_e"), rig.part("brilho_d"), rig.part("boca"));
    let skin = [shell, rig.part("reflexo"), eye_l, eye_r, glint_l, glint_r, mouth];
    let (box_centre, box_height, crystal_height, crystal_light) = {
        let (casca, cristal) = (&rig.model.parts[shell], &rig.model.parts[crystal]);
        (casca.centre[1], casca.size[1], cristal.size[1], cristal.light)
    };
    let colour = b.sorteio.int(COLOURS.len());
    let blink_at = 30 + b.sorteio.int(60) as i64;
    Box::new(Geleia {
        body: rig.bone("corpo"),
        heart: rig.bone("nucleo"),
        shell,
        crystal,
        eye_l,
        eye_r,
        glint_l,
        glint_r,
        mouth,
        skin,
        mini_glass: [rig.part("mini_1"), rig.part("mini_2"), rig.part("mini_3")],
        mini_parts: rig.group("mini"),
        mini_bones: [rig.bone("mini1"), rig.bone("mini2"), rig.bone("mini3")],
        centre_y: box_centre,
        shell_height: box_height,
        core_half: crystal_height * 3f64.sqrt() / 2.0,
        core_light: (crystal_light as i32).max(-1),
        bx: 0.0,
        by: 0.0,
        bz: 0.0,
        ground_y: 0.0,
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        sy: 1.0,
        sxz: 1.0,
        turning: false,
        hop: Salto::Nada,
        hop_prep: 0,
        hop_air: 0,
        hop_at: 0,
        hop_landed: false,
        from_x: 0.0,
        from_y: 0.0,
        from_z: 0.0,
        to_x: 0.0,
        to_y: 0.0,
        to_z: 0.0,
        arc: 0.0,
        hop_stretch: 0.0,
        hop_land: 1.0,
        landed_at: -1_000,
        hold_until: -1,
        jiggle_at: 200,
        land_depth: 0.0,
        cx: 0.0,
        cy: 0.0,
        cz: 0.0,
        cvx: 0.0,
        cvy: 0.0,
        cvz: 0.0,
        spin: 0.0,
        core_at: -1,
        colour,
        locked: false,
        lit: false,
        colour_at: COLOUR_EVERY,
        flash_until: -1,
        lit_until: -1,
        shell_look: "",
        last_ax: f64::NAN,
        last_az: 0.0,
        ovx: 0.0,
        ovz: 0.0,
        last_at: 0,
        rest_ticks: 0,
        flat: false,
        was_down: false,
        flat_at: 0,
        melt_shown: 0.0,
        blink_at,
        blink_until: -1,
        mouth_o_until: -1,
        happy_until: -1,
        split_at: -1_000,
        parked_at: 0,
        split_orbit: ORBIT,
        split_x: 0.0,
        split_y: 0.0,
        split_z: 0.0,
        split_open: false,
        gathered: false,
        merged: false,
        mini_from: [[0.0; 3]; 3],
        mini_at: [[0.0; 3]; 3],
    })
}

impl Geleia {
    // ================= a vida =================

    /// Parada no lugar: o balanço da última aterrissagem, respirar e balançar, um tremor de vez em quando, derreter depois de 8 s com o
    /// dono parado, olhando o dono. Devolve quanto derreteu.
    fn rest(&mut self, b: &mut Base, m: &Mundo, t: i64, mt: f64) -> f64 {
        self.melt_shown = mt;
        self.by = self.ground_y;
        let mut since = (t - self.landed_at) as f64;
        if mt <= 0.0 && since > 50.0 && t >= self.jiggle_at {
            // um tremor feliz, e o cristal cintila
            self.jiggle_at = t + 90 + b.sorteio.int(110) as i64;
            self.landed_at = t;
            self.land_depth = 0.1;
            since = 0.0;
            b.particle(Particula::Faisca, self.cx, self.cy + 0.05, self.cz, 1, 0.05, 0.05, 0.05, 0.005, 0);
        }
        let calm = since > 30.0 && mt <= 0.0;
        let tb = if calm { t - t.rem_euclid(4) } else { t } as f64;
        let w = wobble(since, self.land_depth);
        let breathe = (1.0 - mt) * motion::bob(tb, 0.022, 40.0);
        self.sy = (w + breathe) * (1.0 - mt) + MELTED * mt;
        self.sxz = spread(w + breathe) * (1.0 - mt) + 1.3 * mt;
        self.roll = (1.0 - mt) * (3.5 * (-since / 5.0).exp() * (since * 2.0 * PI / 12.0).sin() + 1.2 * (tb * 2.0 * PI / 70.0).sin());
        if mt < 0.5 {
            let want = motion::yaw_to(b.ox - self.bx, b.oz - self.bz);
            let off = motion::wrap(want - self.yaw).abs();
            if off > 30.0 {
                self.turning = true;
            }
            if self.turning {
                self.yaw = motion::turn_towards(self.yaw, want, 15.0);
                if motion::wrap(want - self.yaw).abs() < 4.0 {
                    self.turning = false;
                }
            }
        }
        if mt > 0.4 {
            let espera = 10 + b.sorteio.int(14) as i64;
            if b.cool("geleia.bolha", espera) {
                let top = self.by + self.shell_height * self.sy + 0.03;
                let (dx, dz) = (b.sorteio.f() - 0.5, b.sorteio.f() - 0.5);
                b.particle(Particula::Bolha, self.bx + dx * 0.45, top, self.bz + dz * 0.45, 1, 0.0, 0.0, 0.0, 0.0, 0);
            }
        }
        if t % 20 == 0 {
            self.ground_y = b.ground(m, self.bx, self.ground_y + 1.0, self.bz, self.ground_y);
        }
        mt
    }

    /// Achatada como panqueca enquanto o dono agacha: escorre atrás dele pelo chão, com o cristal à mostra.
    fn pancake(&mut self, b: &mut Base, m: &Mundo, t: i64) {
        let f = motion::smooth((t - self.flat_at.max(self.landed_at)) as f64 / 6.0);
        let g = self.goal(b, 0);
        let (dx, dz) = (g[0] - self.bx, g[1] - self.bz);
        let d = dx.hypot(dz);
        if d > 0.35 {
            let go = (d - 0.3).min((d * 0.12).max(0.15));
            self.bx += dx / d * go;
            self.bz += dz / d * go;
            self.ground_y = b.ground(m, self.bx, b.ay + 1.0, self.bz, self.ground_y);
            self.yaw = motion::turn_towards(self.yaw, motion::yaw_to(dx, dz), 20.0);
        }
        self.by = self.ground_y;
        let ripple = 0.04 * f * (-((t - self.flat_at) as f64) / 20.0).exp() * ((t * 2) as f64 * PI / 14.0).sin();
        self.sy = 1.0 - (1.0 - PANCAKE) * f;
        self.sxz = 1.0 + 0.5 * f + if ripple.abs() < 0.002 { 0.0 } else { ripple };
    }

    fn flatten(&mut self, b: &mut Base, t: i64) {
        if self.hop == Salto::Super {
            return;
        }
        self.flat = true;
        self.flat_at = t;
        if b.cool("geleia.splat", 16) {
            b.particle(Particula::Gosma, self.bx, self.by + 0.05, self.bz, 3, 0.3, 0.02, 0.3, 0.03, 0);
        }
    }

    fn unflatten(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        if !self.flat {
            return;
        }
        self.flat = false;
        if t - self.flat_at >= 4 && self.hop == Salto::Nada && b.cool("geleia.superpulo", SUPER_COOLDOWN) {
            self.super_jump(b, rig, m, t);
        } else {
            self.landed_at = t;
            self.land_depth = -0.22; // só volta ao normal com um pop
        }
    }

    fn super_jump(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        self.start_hop(b, m, t, Salto::Super, 0, SUPER_AIR, SUPER_HEIGHT, 0.5, 0.55, SUPER_REACH);
        self.light(rig, t + SUPER_AIR + 6);
        let y = self.by + self.centre_y;
        b.particle(Particula::Gosma, self.bx, self.by + 0.05, self.bz, 10, 0.3, 0.05, 0.3, 0.1, 0);
        b.particle(Particula::Faisca, self.bx, y, self.bz, 6, 0.25, 0.1, 0.25, 0.04, 0);
    }

    /// No ar do superpulo: um rastro de faíscas enquanto sobe.
    fn super_frame(&mut self, b: &mut Base, u: f64) {
        let y = self.by + self.centre_y;
        if u < 0.6 {
            b.particle(Particula::Faisca, self.bx, y, self.bz, 1, 0.12, 0.05, 0.12, 0.01, 0);
        }
    }

    // ================= pulos =================

    fn walk(&mut self, b: &Base, m: &Mundo, t: i64) {
        self.start_hop(b, m, t, Salto::Andar, PREP, AIR, HOP_HEIGHT, STRETCH, SQUASH, WALK_REACH);
    }

    /// Um pulo de onde a geleia está agora (mesmo no ar) até onde o ponto vai estar quando ela aterrissar, no máximo `reach` blocos.
    #[allow(clippy::too_many_arguments)]
    fn start_hop(&mut self, b: &Base, m: &Mundo, t: i64, kind: Salto, prep: i64, air: i64, height: f64, stretch: f64, land: f64, reach: f64) {
        let g = self.goal(b, prep + air);
        let (dx, dz) = (g[0] - self.bx, g[1] - self.bz);
        let d = dx.hypot(dz);
        let length = hop_length(d, reach);
        let k = if d > 1e-6 { length / d } else { 0.0 };
        self.from_x = self.bx;
        self.from_y = self.by;
        self.from_z = self.bz;
        self.to_x = self.bx + dx * k;
        self.to_z = self.bz + dz * k;
        self.to_y = if length < 0.05 { self.ground_y } else { b.ground(m, self.to_x, b.ay + 1.0, self.to_z, self.ground_y) };
        self.hop = kind;
        self.hop_at = t;
        self.hop_prep = prep;
        self.hop_air = air;
        self.hop_stretch = stretch;
        self.hop_land = land;
        self.hop_landed = false;
        self.arc = if kind == Salto::Andar { hop_height(length) } else { height };
    }

    /// O pulo tocou o chão (uma vez por pulo, mesmo quando o quadro da aterrissagem foi pulado).
    fn touch_down(&mut self, b: &mut Base) {
        if self.hop_landed {
            return;
        }
        self.hop_landed = true;
        self.landed_at = self.hop_at + self.hop_prep + self.hop_air;
        self.land_depth = 1.0 - self.hop_land;
        self.ground_y = self.to_y;
        let (x, y, z) = (self.to_x, self.to_y, self.to_z);
        match self.hop {
            Salto::Junto => b.particle(Particula::Gosma, x, y + 0.05, z, 4, 0.25, 0.02, 0.25, 0.05, 0),
            Salto::Super => {
                b.particle(Particula::Gosma, x, y + 0.05, z, 12, 0.4, 0.03, 0.4, 0.1, 0);
                let colour = self.colour;
                dust(b, colour, x, y + 0.2, z, 10, 0.45);
            }
            _ => {}
        }
    }

    /// Mais longe que `margin` de onde deveria aterrissar.
    fn far(&self, b: &Base, margin: f64) -> bool {
        let g = self.goal(b, CYCLE - 2);
        (g[0] - self.bx).hypot(g[1] - self.bz) > margin
    }

    /// O ponto, levado pela caminhada do dono ao longo de `ahead` ticks: [x, z].
    fn goal(&self, b: &Base, ahead: i64) -> [f64; 2] {
        let a = ahead as f64;
        [b.ax + self.ovx * a, b.az + self.ovz * a]
    }

    /// O chão sob (x, z) a partir de `from_y`, procurado mais fundo que o normal (um dono que chega de um pulo); `fallback` quando não há.
    fn floor_under(m: &Mundo, x: f64, from_y: f64, z: f64, fallback: f64) -> f64 {
        for i in 0..4 {
            let g = m.chao(x, from_y - 6.0 * i as f64, z, 6.0);
            if !g.is_nan() {
                return g;
            }
        }
        fallback
    }

    /// A caminhada do dono, suavizada (um teleporte não é caminhada).
    fn track_owner(&mut self, b: &Base, t: i64) {
        if !self.last_ax.is_nan() && t > self.last_at && t - self.last_at <= 20 {
            let dt = (t - self.last_at) as f64;
            let (mut vx, mut vz) = ((b.ax - self.last_ax) / dt, (b.az - self.last_az) / dt);
            if vx.hypot(vz) > 0.8 {
                vx = 0.0;
                vz = 0.0;
            }
            self.ovx = self.ovx * 0.4 + vx * 0.6;
            self.ovz = self.ovz * 0.4 + vz * 0.6;
        }
        self.last_ax = b.ax;
        self.last_az = b.az;
        self.last_at = t;
    }

    // ================= cor =================

    fn toggle_colour(&mut self, b: &mut Base, rig: &mut Rig) {
        let age = b.age;
        if self.locked {
            self.locked = false;
            self.colour_at = age + COLOUR_EVERY;
        } else {
            self.colour = next(self.colour);
            self.locked = true;
        }
        self.colours(rig, age);
        b.emote("■", rgb(self.colour), 30, 1.05);
        self.landed_at = age;
        self.land_depth = -0.2;
        self.happy_until = age + 14; // um boing feliz
        let (x, y, z, colour) = (self.bx, self.by + self.centre_y, self.bz, self.colour);
        dust(b, colour, x, y, z, 8, 0.35);
    }

    /// A casca mostra a cor (branca durante um flash); a luz do superpulo ou do plop volta ao normal.
    fn colours(&mut self, rig: &mut Rig, t: i64) {
        let look = if t < self.flash_until { WHITE_GLASS } else { glass(self.colour) };
        if look != self.shell_look {
            self.shell_look = look;
            rig.visual(self.shell, look);
        }
        if self.lit && t >= self.lit_until {
            self.lit = false;
            rig.light(self.shell, -1);
            rig.light(self.crystal, self.core_light);
        }
    }

    fn light(&mut self, rig: &mut Rig, until: i64) {
        self.lit = true;
        self.lit_until = until;
        rig.light(self.shell, 15);
        rig.light(self.crystal, 15);
    }

    // ================= mitose =================

    fn start_split(&mut self, b: &mut Base, rig: &mut Rig, x: f64, y: f64, z: f64) {
        let age = b.age;
        self.split_at = age;
        self.split_x = x;
        self.split_y = y;
        self.split_z = z;
        self.split_orbit = ORBIT;
        self.split_open = false;
        self.gathered = false;
        self.merged = false;
        self.flat = false;
        self.hop = Salto::Nada;
        let look = glass(self.colour);
        for i in self.mini_glass {
            rig.visual(i, look);
        }
        for &i in &self.mini_parts {
            rig.hide(i, true);
        }
        self.park_minis(rig, true, age);
        self.mouth_o_until = age + 10;
    }

    fn split(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        let tau = (t - self.split_at) as f64;
        // quem clicou é o dono: as minis o seguem enquanto ele está perto
        let (dx, dz) = (b.ox - self.bx, b.oz - self.bz);
        if dx * dx + dz * dz < 144.0 {
            self.split_x = b.ox;
            self.split_y = b.oy;
            self.split_z = b.oz;
        }
        if tau < SPLIT_AT as f64 {
            // agacha surpresa, depois estoura
            self.sy = 0.6;
            self.sxz = spread(self.sy);
            self.pitch = 0.0;
            self.roll = 0.0;
            self.face_frame(b, rig, t, 0.0, true);
            self.write_body(rig, 0.0);
            self.core_frame(rig, t, 0.0);
            return;
        }
        let g = self.goal(b, 0);
        let gy = b.ground(m, g[0], b.ay + 1.0, g[1], self.ground_y);
        let plop = merge_at(self.split_orbit) as f64;
        if !self.split_open {
            self.split_open = true;
            self.show_body(rig, false);
            for k in 0..3 {
                self.mini_from[k] = [self.bx, self.by, self.bz];
            }
            for &i in &self.mini_parts {
                rig.hide(i, false);
            }
            b.particle(Particula::Gosma, self.bx, self.by + 0.3, self.bz, 8, 0.25, 0.2, 0.25, 0.08, 0);
            let (x, y, z, colour) = (self.bx, self.by + self.centre_y, self.bz, self.colour);
            dust(b, colour, x, y, z, 8, 0.3);
        }
        // o corpo escondido guarda o lugar ao lado do dono, no alto para a sombra ir junto, e desce onde as três se encontram
        self.bx = g[0];
        self.bz = g[1];
        self.ground_y = gy;
        self.by = gy;
        if !self.merged {
            let y = if tau < plop - 2.0 { gy + 3.0 } else { gy };
            rig.pose(self.body, self.bx, y, self.bz, self.yaw, 0.0);
            if tau >= plop - 2.0 {
                self.core_frame(rig, t, 0.0); // o cristal também espera ali, escondido
            }
            let radius = 1.1;
            for k in 0..3 {
                self.mini(b, rig, m, k, tau, radius, gy);
            }
        }
        if tau >= plop && !self.merged {
            self.merge(b, rig, t);
        }
        if self.merged {
            self.sy = wobble((t - self.landed_at) as f64, self.land_depth);
            self.sxz = spread(self.sy);
            let surpresa = t < self.mouth_o_until;
            self.face_frame(b, rig, t, 0.0, surpresa);
            self.write_body(rig, 0.0);
            self.core_frame(rig, t, 0.0);
        }
    }

    /// Uma mini-geleia: sai até quem clicou num arco grande, pula em volta do seu jeito (olhando para a pessoa) e volta ao ponto noutro arco.
    #[allow(clippy::too_many_arguments)]
    fn mini(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, k: usize, tau: f64, radius: f64, gy: f64) {
        let spread_end = (SPLIT_AT + SPREAD) as f64;
        let gather = gather_at(self.split_orbit) as f64;
        let (x, y, z, msy);
        if tau < spread_end {
            let p = tau - SPLIT_AT as f64;
            let u = (p / SPREAD as f64).min(1.0);
            let a = mini_orbit(k, spread_end, radius);
            let end = motion::orbit(self.split_x, self.split_z, a[1], a[0]);
            let ey = b.ground(m, end[0], self.split_y + 1.0, end[1], self.split_y);
            let from = self.mini_from[k];
            x = from[0] + (end[0] - from[0]) * u;
            z = from[2] + (end[1] - from[2]) * u;
            y = from[1] + (ey - from[1]) * u + 0.9 * motion::hump(p, SPREAD as f64);
            msy = hop(p, 0, SPREAD, 0.2, 0.75)[1];
        } else if tau < gather {
            let a = mini_orbit(k, tau, radius);
            let at = motion::orbit(self.split_x, self.split_z, a[1], a[0]);
            let ph = (tau - spread_end + 2.0 * k as f64) % 8.0;
            let h = hop(ph, 1, 7, 0.15, 0.75);
            x = at[0];
            z = at[1];
            y = b.ground(m, x, self.split_y + 1.0, z, self.split_y) + 0.32 * h[0];
            msy = h[1];
        } else {
            if !self.gathered {
                self.gathered = true;
                self.mini_from = self.mini_at;
            }
            let p = tau - gather;
            let u = (p / GATHER as f64).min(1.0);
            let from = self.mini_from[k];
            x = from[0] + (self.bx - from[0]) * u;
            z = from[2] + (self.bz - from[2]) * u;
            y = from[1] + (gy - from[1]) * u + 0.9 * motion::hump(p, GATHER as f64);
            msy = hop(p, 0, GATHER, 0.2, 0.75)[1];
        }
        self.mini_at[k] = [x, y, z];
        let s = spread(msy);
        rig.pose(self.mini_bones[k], x, y, z, motion::yaw_to(self.split_x - x, self.split_z - z), 0.0);
        rig.scale3(self.mini_bones[k], s, msy, s);
    }

    /// Plop: as três são uma de novo, com um flash branco e a próxima cor do arco-íris (a cor fixada pelo dono fica).
    fn merge(&mut self, b: &mut Base, rig: &mut Rig, t: i64) {
        self.merged = true;
        for &i in &self.mini_parts {
            rig.hide(i, true);
        }
        self.show_body(rig, true);
        if !self.locked {
            self.colour = next(self.colour);
        }
        self.colour_at = t + COLOUR_EVERY;
        self.flash_until = t + 4;
        self.light(rig, t + 8);
        self.colours(rig, t);
        self.hop = Salto::Nada;
        self.landed_at = t;
        self.land_depth = -0.32;
        self.mouth_o_until = t + 8;
        let y = self.by + self.centre_y;
        b.particle(Particula::Gosma, self.bx, y, self.bz, 6, 0.3, 0.2, 0.3, 0.08, 0);
        let (x, z, colour) = (self.bx, self.bz, self.colour);
        dust(b, colour, x, y, z, 12, 0.4);
    }

    fn end_split(&mut self, b: &mut Base, rig: &mut Rig, t: i64) {
        if !self.merged {
            self.merge(b, rig, t);
        }
        self.split_at = -1_000;
        self.split_open = false;
        self.gathered = false;
        self.merged = false;
    }

    fn show_body(&mut self, rig: &mut Rig, show: bool) {
        for i in self.skin {
            rig.hide(i, !show);
        }
        rig.hide(self.crystal, !show);
    }

    /// As minis escondidas esperam dentro da geleia, postas de novo só quando ela foi longe delas (alguns teleportes de vez em quando,
    /// nunca a cada quadro).
    fn park_minis(&mut self, rig: &mut Rig, now: bool, t: i64) {
        self.parked_at = t;
        for osso in self.mini_bones {
            let (dx, dy, dz) = (rig.x(osso) - self.bx, rig.y(osso) - self.by, rig.z(osso) - self.bz);
            if now || dx * dx + dy * dy + dz * dz > 36.0 {
                rig.scale(osso, 1.0);
                rig.pose(osso, self.bx, self.by, self.bz, self.yaw, 0.0);
            }
        }
    }

    // ================= desenho =================

    /// Olhos (piscando, sonolentos ao derreter, arregalados na surpresa, apertados de alegria) e boca (uma linha, um "O" na surpresa, larga ao derreter).
    fn face_frame(&mut self, b: &mut Base, rig: &mut Rig, t: i64, mt: f64, surprised: bool) {
        let sleepy = mt > 0.5;
        let happy = !surprised && t < self.happy_until;
        if !sleepy && t >= self.blink_at {
            self.blink_until = t + 2;
            self.blink_at = t + if b.chance(0.25) { 6 } else { 50 + b.sorteio.int(80) as i64 };
        }
        let blink = t < self.blink_until;
        let eyes = if blink {
            0.12
        } else if surprised {
            1.15
        } else if happy {
            0.3
        } else {
            1.0 - 0.65 * mt
        };
        rig.stretch3(self.eye_l, 1.0, eyes, 1.0);
        rig.stretch3(self.eye_r, 1.0, eyes, 1.0);
        let glints = !blink && !sleepy && !happy;
        rig.hide(self.glint_l, !glints);
        rig.hide(self.glint_r, !glints);
        if surprised {
            rig.stretch3(self.mouth, 0.45, 2.6, 1.0);
        } else if happy {
            rig.stretch3(self.mouth, 1.5, 1.4, 1.0);
        } else {
            rig.stretch3(self.mouth, 1.0 + 0.25 * mt, 1.0 - 0.3 * mt, 1.0);
        }
    }

    /// O osso do corpo: pose, balanço e achatamento. `flip_deg` vira a pele inteira em torno do centro da casca (cada caixa gira em torno do
    /// próprio pivô e é deslocada por (B - pivô) - R (B - pivô), B o centro); a cambalhota só roda com o osso redondo, então nada é cisalhado.
    fn write_body(&mut self, rig: &mut Rig, flip_deg: f64) {
        rig.pose(self.body, self.bx, self.by, self.bz, self.yaw, self.pitch);
        rig.roll(self.body, self.roll);
        rig.scale3(self.body, self.sxz, self.sy, self.sxz);
        let a = flip_deg.to_radians();
        let (s, c) = a.sin_cos();
        for i in self.skin {
            let pv = rig.model.parts[i].pivot;
            let dy = self.centre_y - pv[1];
            let dz = -pv[2];
            rig.turn(i, flip_deg, 0.0, 0.0);
            rig.shift(i, 0.0, dy - (dy * c - dz * s), dz - (dy * s + dz * c));
        }
    }

    /// O cristal: um osso próprio no centro da casca, um pouco atrás do rosto, puxado por uma mola amortecida (atrasa nos pulos e balança
    /// quando a geleia aterrissa), mantido dentro da casca, girando devagar pelo yaw do osso, menor e afundado ao derreter, saindo da panqueca.
    fn core_frame(&mut self, rig: &mut Rig, t: i64, mt: f64) {
        let size = if self.flat { 0.55 } else { 1.0 - 0.3 * mt };
        let up = (self.centre_y * self.sy).max(self.core_half * size + 0.012);
        let back = motion::local(self.yaw, 0.0, 0.0, 0.0, -0.04 * self.sxz);
        let (tx, ty, tz) = (self.bx + back[0], self.by + up, self.bz + back[2]);
        let dt = if self.core_at < 0 { 99 } else { t - self.core_at };
        self.core_at = t;
        if dt > 4 {
            self.cx = tx;
            self.cy = ty;
            self.cz = tz;
            self.cvx = 0.0;
            self.cvy = 0.0;
            self.cvz = 0.0;
        } else {
            self.cvx = self.cvx * 0.55 + (tx - self.cx) * 0.45;
            self.cvy = self.cvy * 0.55 + (ty - self.cy) * 0.45;
            self.cvz = self.cvz * 0.55 + (tz - self.cz) * 0.45;
            self.cx += self.cvx;
            self.cy += self.cvy;
            self.cz += self.cvz;
            let lim = 0.06;
            let lim_y = 0.08 * self.sy;
            self.cx = tx + clamp(self.cx - tx, -lim, lim);
            self.cy = ty + clamp(self.cy - ty, -lim_y, lim_y);
            self.cz = tz + clamp(self.cz - tz, -lim, lim);
        }
        let rate = if self.hop == Salto::Super { 7.0 } else { 3.0 };
        self.spin = motion::wrap(self.spin + rate * (1.0 - mt) * dt.min(10) as f64);
        rig.pose(self.heart, self.cx, self.cy, self.cz, self.spin, 0.0);
        rig.scale(self.heart, size);
    }
}

impl Especie for Geleia {
    fn place(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo) {
        let age = b.age;
        self.bx = b.ax;
        self.bz = b.az;
        self.ground_y = Self::floor_under(m, self.bx, b.ay + 1.0, self.bz, b.ay);
        self.by = self.ground_y;
        self.yaw = motion::yaw_to(b.ox - self.bx, b.oz - self.bz);
        self.pitch = 0.0;
        self.roll = 0.0;
        self.sy = 1.0;
        self.sxz = 1.0;
        self.turning = false;
        self.hop = Salto::Nada;
        self.flat = false;
        self.hold_until = -1;
        self.melt_shown = 0.0;
        self.split_at = -1_000;
        self.split_open = false;
        self.gathered = false;
        self.merged = false;
        self.landed_at = age;
        self.land_depth = -0.25; // chega com um boing de leve
        for i in self.skin {
            rig.reset(i);
        }
        rig.reset(self.crystal);
        let look = glass(self.colour);
        for &i in &self.mini_parts {
            rig.reset(i);
            rig.hide(i, true);
        }
        for i in self.mini_glass {
            rig.visual(i, look);
        }
        self.park_minis(rig, true, age);
        self.lit = false;
        rig.light(self.shell, -1);
        rig.light(self.crystal, self.core_light);
        self.flash_until = -1;
        self.colours(rig, age);
        self.core_at = -1;
        self.write_body(rig, 0.0);
        self.core_frame(rig, age, 0.0);
    }

    fn animate(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        // geleia não voa: com o dono no ar ela fica no chão onde está (a regra do lobo a leva até ele quando ele pousar)
        self.track_owner(b, t);
        if self.split_at >= 0 {
            if t - self.split_at < split_end(self.split_orbit) {
                self.split(b, rig, m, t);
                return;
            }
            self.end_split(b, rig, t);
        }
        if t - self.parked_at >= 40 {
            self.park_minis(rig, false, t);
        }
        let down = b.sneaking;
        if down != self.was_down {
            self.was_down = down;
            if down {
                self.flatten(b, t);
            } else {
                self.unflatten(b, rig, m, t);
            }
        }
        if !self.locked && t >= self.colour_at {
            self.colour = next(self.colour);
            self.colour_at = t + COLOUR_EVERY;
            let (x, y, z, colour) = (self.bx, self.by + self.centre_y, self.bz, self.colour);
            dust(b, colour, x, y, z, 2, 0.25);
        }
        self.colours(rig, t);

        // o dono anda de novo: uma geleia derretida se refaz antes de pular
        self.rest_ticks = if b.pet_walking || self.hop != Salto::Nada || self.flat { 0 } else { self.rest_ticks + ATUALIZA_A_CADA };
        let mt = melt(self.rest_ticks);
        if self.melt_shown > 0.15 && mt < self.melt_shown - 0.25 {
            self.landed_at = t;
            self.land_depth = -0.3;
            self.hold_until = t + 6;
            self.melt_shown = 0.0;
        }
        // o pulo em andamento aterrissa e acaba; a caminhada encadeia o próximo (o agachar dele é essa aterrissagem)
        if self.hop != Salto::Nada {
            let p = (t - self.hop_at) as f64;
            let fim = (self.hop_prep + self.hop_air) as f64;
            if p >= fim {
                self.touch_down(b);
            }
            if p >= fim + 2.0 {
                self.hop = Salto::Nada;
                if !self.flat && t >= self.hold_until && self.far(b, 0.6) {
                    self.walk(b, m, t);
                }
            }
        }
        if self.hop == Salto::Nada && !self.flat && t >= self.hold_until && self.far(b, 1.2) {
            self.walk(b, m, t);
        }

        let mut flip_deg = 0.0;
        let mut melted = 0.0;
        let mut surprised = t < self.mouth_o_until;
        self.pitch = 0.0;
        self.roll = 0.0;
        if self.hop != Salto::Nada {
            let p = (t - self.hop_at) as f64;
            let (prep, air) = (self.hop_prep as f64, self.hop_air as f64);
            let u = ((p - prep) / air).clamp(0.0, 1.0);
            let flying = p >= prep && p < prep + air;
            if p < prep {
                self.bx = self.from_x;
                self.by = self.from_y;
                self.bz = self.from_z;
                self.pitch = 4.0;
            } else if flying {
                self.bx = self.from_x + (self.to_x - self.from_x) * u;
                self.bz = self.from_z + (self.to_z - self.from_z) * u;
                self.by = self.from_y + (self.to_y - self.from_y) * u + self.arc * motion::hump(p - prep, air);
                if self.hop != Salto::Super {
                    self.pitch = -7.0 * (PI * u).cos();
                }
            } else {
                self.bx = self.to_x;
                self.by = self.to_y;
                self.bz = self.to_z;
            }
            if self.hop == Salto::Super && flying {
                self.sy = super_stretch(u);
                flip_deg = flip(u);
                self.super_frame(b, u);
                surprised = true;
            } else {
                self.sy = hop(p, self.hop_prep, self.hop_air, self.hop_stretch, self.hop_land)[1];
            }
            self.sxz = spread(self.sy);
            if (self.to_x - self.from_x).hypot(self.to_z - self.from_z) > 0.3 {
                self.yaw = motion::turn_towards(self.yaw, motion::yaw_to(self.to_x - self.from_x, self.to_z - self.from_z), 40.0);
            }
            self.melt_shown = 0.0;
        } else if self.flat {
            self.pancake(b, m, t);
            self.melt_shown = 0.0;
        } else {
            melted = self.rest(b, m, t, mt);
        }
        self.face_frame(b, rig, t, melted, surprised);
        self.write_body(rig, flip_deg);
        self.core_frame(rig, t, melted);
    }

    fn on_arrive(&mut self, b: &mut Base, _rig: &mut Rig) {
        b.particle(Particula::Gosma, self.bx, self.by + 0.2, self.bz, 5, 0.25, 0.1, 0.25, 0.05, 0);
        let (x, y, z, colour) = (self.bx, self.by + self.centre_y, self.bz, self.colour);
        dust(b, colour, x, y, z, 5, 0.3);
    }

    fn on_jump(&mut self, b: &mut Base, _rig: &mut Rig, m: &Mundo) {
        if self.split_at >= 0 || self.flat || self.hop == Salto::Super {
            return;
        }
        if !b.cool("geleia.pulo", JUMP_COOLDOWN) {
            return;
        }
        let t = b.age;
        self.start_hop(b, m, t, Salto::Junto, 0, JUMP_AIR, JUMP_HEIGHT, 0.25, 0.65, JUMP_REACH);
        b.particle(Particula::Gosma, self.bx, self.by + 0.05, self.bz, 6, 0.25, 0.02, 0.25, 0.05, 0);
    }

    /// Direito: fixa a próxima cor (outro clique volta ao arco-íris). Esquerdo: a mitose, que no Java era o clique de outro jogador;
    /// em espera, só um cutucão que a faz tremer.
    fn on_click(&mut self, b: &mut Base, rig: &mut Rig, left: bool) {
        if self.split_at >= 0 {
            return;
        }
        if !left {
            if b.cool("geleia.cor", COLOUR_COOLDOWN) {
                self.toggle_colour(b, rig);
            }
            return;
        }
        if self.hop != Salto::Super && b.cool("geleia.mitose", SPLIT_COOLDOWN) {
            let (x, y, z) = (b.ox, b.oy, b.oz);
            self.start_split(b, rig, x, y, z);
            return;
        }
        if self.hop == Salto::Nada && !self.flat && b.cool("geleia.cutucada", 10) {
            self.landed_at = b.age;
            self.land_depth = 0.2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pets::modelo::Model;

    const E: f64 = 1e-9;

    #[test]
    fn pulo_andando_agacha_salta_esticada_e_aterrissa_achatada_em_doze_ticks() {
        assert_eq!(CYCLE, PREP + AIR + 2);
        let agacha = hop(0.0, PREP, AIR, STRETCH, SQUASH);
        assert!(agacha[0].abs() < E && (agacha[1] - 0.7).abs() < E);
        assert!((spread(agacha[1]) - 1.15).abs() < E);
        let sai = hop(PREP as f64, PREP, AIR, STRETCH, SQUASH);
        assert!((sai[1] - 1.2).abs() < E && (spread(sai[1]) - 0.9).abs() < E);
        let topo = hop(PREP as f64 + AIR as f64 / 2.0, PREP, AIR, STRETCH, SQUASH);
        assert!((topo[0] - 1.0).abs() < E && (topo[0] * HOP_HEIGHT - 0.6).abs() < E);
        assert!((topo[1] - 1.0).abs() < 1e-6, "redonda no topo");
        let pousa = hop((PREP + AIR) as f64, PREP, AIR, STRETCH, SQUASH);
        assert!(pousa[0].abs() < E && (pousa[1] - 0.7).abs() < E);
        let mut p = 0.0;
        while p <= CYCLE as f64 {
            let h = hop(p, PREP, AIR, STRETCH, SQUASH);
            assert!((0.0..=1.0).contains(&h[0]), "arco em 0..1 em {p}");
            assert!(h[1] >= 0.7 - E && h[1] <= 1.2 + E, "escala y fora do intervalo em {p}");
            let volume = h[1] * spread(h[1]) * spread(h[1]);
            assert!(volume > 0.85 && volume < 1.05, "o volume quase não muda em {p}: {volume}");
            p += 0.5;
        }
        assert_eq!(hop(-1.0, PREP, AIR, 0.2, 0.7), [0.0, 1.0], "antes do pulo, parada");
    }

    #[test]
    fn o_balanco_assenta_e_o_derretimento_espera_oito_segundos() {
        assert!((wobble(0.0, 0.3) - 0.7).abs() < E);
        assert!((wobble(0.0, -0.25) - 1.25).abs() < E, "profundidade negativa estica (boing)");
        assert!((wobble(60.0, 0.3) - 1.0).abs() < 1e-3);
        assert_eq!(wobble(-2.0, 0.3), 1.0);
        assert_eq!(melt(0), 0.0);
        assert_eq!(melt(MELT_AFTER), 0.0, "8 s parada sem derreter");
        assert!((melt(MELT_AFTER + MELT_TICKS / 2) - 0.5).abs() < E);
        assert_eq!(melt(MELT_AFTER + MELT_TICKS), 1.0);
        assert!(MELTED < 1.0 && MELTED > PANCAKE, "derretida achata, mas menos que a panqueca");
    }

    #[test]
    fn o_superpulo_so_gira_com_a_caixa_redonda() {
        assert_eq!(flip(0.0), 0.0);
        assert_eq!(flip(1.0), 0.0);
        assert!((flip((0.2 + 0.85) / 2.0) - 180.0).abs() < E, "meia cambalhota no meio");
        assert!(super_stretch(0.0) > 1.4, "sai esticada");
        let mut u = 0.0;
        while u <= 1.0 {
            if flip(u) != 0.0 {
                assert!((super_stretch(u) - 1.0).abs() < E, "girando, a caixa fica redonda em {u}");
            }
            u += 0.005;
        }
    }

    #[test]
    fn os_pulos_alcancam_o_dono_sem_passar_do_ponto() {
        assert_eq!(hop_length(0.1, WALK_REACH), 0.0, "já está no lugar: pula no lugar");
        assert!((hop_length(2.0, WALK_REACH) - 1.75).abs() < E, "para um pouco antes");
        assert_eq!(hop_length(30.0, WALK_REACH), WALK_REACH);
        assert!((hop_height(1.0) - 0.6).abs() < E);
        assert!(hop_height(WALK_REACH) > 0.6, "os saltos longos sobem mais");
        assert_eq!(hop_height(50.0), 1.0);
    }

    #[test]
    fn a_mitose_dura_tres_segundos_em_volta_e_as_minis_chegam_a_120_graus() {
        assert_eq!(ORBIT, 60);
        assert_eq!(gather_at(ORBIT) - SPLIT_AT - SPREAD, ORBIT);
        assert_eq!(merge_at(ORBIT), gather_at(ORBIT) + GATHER);
        assert!(split_end(ORBIT) < SPLIT_COOLDOWN, "acaba bem antes do próximo clique valer");
        let start = (SPLIT_AT + SPREAD) as f64;
        let (a, b, c) = (mini_orbit(0, start, 1.1), mini_orbit(1, start, 1.1), mini_orbit(2, start, 1.1));
        assert!((motion::wrap(b[0] - a[0]) - 120.0).abs() < E);
        assert!((motion::wrap(c[0] - b[0]) - 120.0).abs() < E);
        assert!((c[1] - 1.1).abs() < E);
        assert!(mini_orbit(0, start + 10.0, 1.1)[0] > a[0], "uma gira para um lado");
        assert!(mini_orbit(1, start + 10.0, 1.1)[0] < b[0], "outra para o outro");
        let respira = (0..16).any(|s| (mini_orbit(2, start + s as f64, 1.1)[1] - 1.1).abs() > 0.2);
        assert!(respira, "a terceira vai e volta");
    }

    #[test]
    fn o_arco_iris_percorre_os_vidros_e_o_modelo_assenta_na_base() {
        assert_eq!(COLOURS.len(), RGB.len());
        assert_eq!(COLOURS.len(), GLASS.len());
        for (i, nome) in COLOURS.iter().enumerate() {
            assert_eq!(GLASS[i], format!("bloco:minecraft:{nome}_stained_glass"));
        }
        assert_eq!(next(COLOURS.len() - 1), 0, "depois do magenta, volta ao vermelho");
        assert_eq!(glass(0), "bloco:minecraft:red_stained_glass");
        let model = Model::parse(include_str!("../modelos/geleia_prisma.json")).unwrap();
        let casca = &model.parts[model.part("casca")];
        assert!((casca.centre[1] - casca.size[1] / 2.0).abs() < E, "a origem do corpo fica na base: achatar nunca afunda");
        let cristal = &model.parts[model.part("nucleo")];
        let meia = cristal.size[1] * 3f64.sqrt() / 2.0;
        assert!(casca.centre[1] - meia > 0.0 && casca.centre[1] + meia < casca.size[1], "o cristal em pé cabe na casca parada");
        let achatada = (casca.centre[1] * SQUASH).max(meia + 0.012);
        assert!(achatada + meia < casca.size[1] * SQUASH, "e cabe na casca achatada");
        assert_eq!(model.group("mini").len(), 9, "3 mini-geleias com 2 olhos cada");
    }
}
