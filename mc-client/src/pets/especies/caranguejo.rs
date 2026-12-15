//! Caranguejo Ermitão Neon: um ermitão que mora numa casinha-concha com janelas acesas e anda de lado (marcha em
//! tripé alternado), parado onde está até o dono se afastar. Agachar: recolhe tudo na concha e depois espia; pular:
//! dança das pinças; golpe: um soco da pinça grande; clique direito: luzes de festa; clique esquerdo: três belisquinhos
//! no ar (de novo logo em seguida, ele se esconde envergonhado). Parado muito tempo, cava e às vezes acha um tesouro.

use crate::pets::base::{Base, Particula, ATUALIZA_A_CADA};
use crate::pets::motion;
use crate::pets::mundo::Mundo;
use crate::pets::rig::Rig;
use crate::pets::Especie;
use std::f64::consts::PI;

// ================= ajustes =================

/// Seguindo: passo máximo por quadro e o da concha fechada (blocos), o degrau mais alto que sobe, a que distância do
/// lugar dele é posto de volta de uma vez.
const MAX_STEP: f64 = 0.7;
const SHELL_STEP: f64 = 0.12;
const STEP_UP: f64 = 1.05;
const SNAP: f64 = 9.0;
/// Uma queda mais funda que isto (blocos) é um barranco: não pula dele enquanto o dono fica em cima.
const DROP: f64 = 2.5;
/// Marcha: blocos andados por ciclo dos dois tripés, o máximo de um ciclo por quadro, a varrida e a levantada de uma perna (graus).
const CYCLE: f64 = 0.34;
const MAX_RATE: f64 = 0.23;
const SWEEP: f64 = 16.0;
const LIFT: f64 = 30.0;
/// O balanço do corpo a cada passo e o pulinho da concha que escorrega (blocos).
const BOB: f64 = 0.012;
const SHELL_HOP: f64 = 0.03;
/// Giro, graus por quadro: andando, encarando alguém num gesto e voltando para o dono depois de parar.
const TURN_WALK: f64 = 30.0;
const TURN_FACE: f64 = 35.0;
const TURN_STAND: f64 = 10.0;
/// Quantos graus o outro lado precisa ganhar para trocar o lado com que anda (sem ficar trocando).
const SIDE_HYSTERESIS: f64 = 40.0;
/// Os pedúnculos: inclinação para o que olham (graus, em degraus de LOOK_STEP) e alcance.
const LOOK_TILT: f64 = 18.0;
const LOOK_STEP: f64 = 3.0;
const LOOK_RANGE: f64 = 8.0;
/// Na concha: a folga sob a concha caída, quanto as pernas dobram antes de sumir e a pinça grande atravessada na porta (graus).
const GAP: f64 = 0.015;
const FOLD: f64 = 60.0;
const DOOR_RY: f64 = -80.0;
/// O pedúnculo que espia: a base (para cima, para trás) e a inclinação.
const PEEK_UP: f64 = -0.12;
const PEEK_BACK: f64 = -0.06;
const PEEK_TILT: f64 = 25.0;
/// Onde segura o tesouro: acima dos ombros e um pouco à frente (blocos).
const HOLD_UP: f64 = 0.17;
const HOLD_FWD: f64 = 0.05;
/// Luz das janelas: acesas e com a casa fechada.
const LIT: i32 = 15;
const DARK: i32 = 1;

/// Esperas (ticks).
const DANCE_COOLDOWN: i64 = 60;
const PINCH_COOLDOWN: i64 = 40;
const PARTY_COOLDOWN: i64 = 80;
const DIG_COOLDOWN: i64 = 600;
const JAB_COOLDOWN: i64 = 60;
const KNOCK_COOLDOWN: i64 = 40;
/// O dono fica parado isto até ele cavar; as luzes de festa duram isto.
const DIG_AFTER: i64 = 200;
const PARTY_TICKS: i64 = 80;
/// O mesmo clique de novo em até isto depois de um belisco o faz se esconder, envergonhado; e os esconderijos por tempo.
const SHY_WINDOW: i64 = 100;
const SHY_TICKS: i64 = 60;
const ARRIVE_TICKS: i64 = 8;
/// Linhas do tempo, em ticks desde o começo de cada gesto. Um estalo mantém a pinça fechada por SNAP_TICKS.
const PEEK_RISE: i64 = 14;
const PEEK_OUT: i64 = 30;
const PEEK_END: i64 = 38;
const DANCE_BEATS: [i64; 4] = [8, 14, 20, 26];
const DANCE_UP: i64 = 6;
const DANCE_DOWN: i64 = 28;
const DANCE_END: i64 = 40;
const PINCH_BEATS: [i64; 3] = [8, 14, 20];
const PINCH_END: i64 = 30;
const DIG_BOW: i64 = 6;
const DIG_SCOOP: i64 = 54;
const DIG_RISE: i64 = 8;
const DIG_TOSS: i64 = 92;
const DIG_STORED: i64 = 104;
const DIG_END: i64 = 108;
const DIG_EMPTY_END: i64 = 64;
const JAB_END: i64 = 8;
const SNAP_TICKS: i64 = 3;
/// Chance de um tesouro ao cavar.
const FIND_CHANCE: f64 = 0.45;
/// A cor da areia que voa ao cavar.
const AREIA: u32 = 0xDBD3A0;

/// Um tesouro que ele pode desenterrar: (o item desenhado, só a imagem; o peso e a cor do emote).
const TREASURES: [(&str, i32, u32); 6] = [
    ("item:minecraft:gold_nugget", 34, 0xFFD84A),
    ("item:minecraft:prismarine_crystals", 24, 0xA8F0E0),
    ("item:minecraft:prismarine_shard", 15, 0x5FC8B8),
    ("item:minecraft:amethyst_shard", 13, 0xC48CFF),
    ("item:minecraft:nautilus_shell", 10, 0xF0DCC8),
    ("item:minecraft:heart_of_the_sea", 4, 0x3FA9FF),
];
/// A festa: as janelas (passos opostos da lista) e a faixa neon; quantas notas sobem da chaminé.
const PARTY_WINDOWS: [&str; 4] = ["bloco:minecraft:pearlescent_froglight", "bloco:minecraft:verdant_froglight", "bloco:minecraft:sea_lantern", "bloco:minecraft:ochre_froglight"];
const PARTY_BAND: [&str; 5] = [
    "bloco:minecraft:magenta_concrete",
    "bloco:minecraft:light_blue_concrete",
    "bloco:minecraft:lime_concrete",
    "bloco:minecraft:yellow_concrete",
    "bloco:minecraft:pink_concrete",
];
const PARTY_NOTES: i64 = 4;
/// O clarão rápido das janelas quando um tesouro cai pela chaminé.
const FLASH_WINDOW: &str = "bloco:minecraft:pearlescent_froglight";

/// O que a animação lê do modelo (blocos, no referencial do osso: esquerda, cima, frente), para as poses acompanharem o
/// modelo se ele for retocado.
#[derive(Clone, Copy)]
struct Geom {
    root: usize,
    body: usize,
    band: usize,
    win_l: usize,
    win_r: usize,
    treasure: usize,
    shell: [usize; 7],
    arm: [usize; 2],
    finger: [usize; 2],
    stalk: [usize; 2],
    eye: [usize; 2],
    legs: [usize; 6],
    /// Por pinça: o ombro (pivô da palma), a dobradiça do dedo e a ponta da palma; por pedúnculo: a base.
    shoulder: [[f64; 3]; 2],
    hinge: [[f64; 3]; 2],
    tip: [[f64; 3]; 2],
    stalk_base: [[f64; 3]; 2],
    /// O comprimento do pedúnculo, o centro do olho acima da base, a queda da concha ao se esconder, um pedúnculo recolhido, o fundo da concha.
    stalk_len: f64,
    eye_up: f64,
    drop: f64,
    deep: f64,
    back: f64,
    /// Na concha: o movimento do corpo; o da pinça grande atravessada na porta; o repouso do tesouro (o buraco), onde é segurado, o topo da chaminé.
    body_hide: [f64; 3],
    door_shift: [f64; 3],
    treasure_rest: [f64; 3],
    hold: [f64; 3],
    chimney_top: [f64; 3],
}

impl Geom {
    fn new(rig: &Rig) -> Self {
        let p = |n: &str| rig.part(n);
        let parts = &rig.model.parts;
        let base = p("concha_base");
        let chimney = p("chamine");
        let (band, win_l, win_r, treasure, body) = (p("faixa_neon"), p("janela_e"), p("janela_d"), p("tesouro"), p("corpo"));
        let shell = [base, p("concha_meio"), p("concha_topo"), band, chimney, win_l, win_r];
        let arm = [p("braco_e"), p("braco_d")];
        let finger = [p("garra_e"), p("garra_d")];
        let stalk = [p("pedunculo_e"), p("pedunculo_d")];
        let eye = [p("olho_e"), p("olho_d")];
        let legs = [p("perna_e1"), p("perna_e2"), p("perna_e3"), p("perna_d1"), p("perna_d2"), p("perna_d3")];
        let mut shoulder = [[0.0; 3]; 2];
        let mut hinge = [[0.0; 3]; 2];
        let mut tip = [[0.0; 3]; 2];
        let mut stalk_base = [[0.0; 3]; 2];
        for i in 0..2 {
            let a = &parts[arm[i]];
            shoulder[i] = a.pivot;
            hinge[i] = parts[finger[i]].pivot;
            tip[i] = [a.centre[0], a.centre[1] + a.size[1] / 2.0, a.centre[2] + a.size[2] / 2.0];
            stalk_base[i] = parts[stalk[i]].pivot;
        }
        let (st, ey, b, bd, ch, big) = (&parts[stalk[0]], &parts[eye[0]], &parts[base], &parts[body], &parts[chimney], &parts[arm[0]]);
        let stalk_len = st.size[1];
        let eye_up = ey.centre[1] - st.pivot[1];
        let deep = -(stalk_len + ey.size[1]);
        let bottom = b.centre[1] - b.size[1] / 2.0;
        let drop = GAP - bottom;
        let front = b.centre[2] + b.size[2] / 2.0;
        let back = b.centre[2] - b.size[2] / 2.0;
        let body_hide = [0.0, GAP + b.size[1] / 2.0 - bd.centre[1], b.centre[2] - bd.centre[2]];
        // A palma atravessada na porta, o centro dela diante da metade de baixo da abertura (a largura agora fica ao longo de z).
        let across = turned(&shoulder[0], &big.centre, 0.0, DOOR_RY);
        let door_shift = [-across[0], GAP + big.size[1] / 2.0 + 0.012 - across[1], front + big.size[0] / 2.0 - 0.012 - across[2]];
        let hold = [0.0, (shoulder[0][1] + shoulder[1][1]) / 2.0 + HOLD_UP, (shoulder[0][2] + shoulder[1][2]) / 2.0 + HOLD_FWD];
        Self {
            root: rig.bone("corpo"),
            body,
            band,
            win_l,
            win_r,
            treasure,
            shell,
            arm,
            finger,
            stalk,
            eye,
            legs,
            shoulder,
            hinge,
            tip,
            stalk_base,
            stalk_len,
            eye_up,
            drop,
            deep,
            back,
            body_hide,
            door_shift,
            treasure_rest: parts[treasure].centre,
            hold,
            chimney_top: [ch.centre[0], ch.centre[1] + ch.size[1] / 2.0, ch.centre[2]],
        }
    }
}

// ================= regras puras =================

/// Com que tripé uma perna anda: e1, e3 e d2 juntas (0); e2, d1 e d3 meio ciclo depois (1). As pernas 0..2 são e1..e3 (esquerda), 3..5 são d1..d3.
fn tripod(leg: usize) -> usize {
    if leg == 0 || leg == 2 || leg == 4 { 0 } else { 1 }
}

/// Uma perna num ponto da marcha: [varrida (+1 alcançando à frente .. -1 atrás), levantada (0 no chão .. 1 no alto)]; metade do ciclo no chão, metade no ar.
fn gait(phase: f64, leg: usize) -> [f64; 2] {
    let mut p = phase + 0.5 * tripod(leg) as f64;
    p -= p.floor();
    if p < 0.5 {
        return [1.0 - 4.0 * p, 0.0];
    }
    let u = (p - 0.5) / 0.5;
    [-1.0 + 2.0 * motion::smooth(u), (PI * u).sin()]
}

/// O giro de uma perna em torno do eixo da frente (graus). Um giro positivo leva todas as pontas para a esquerda do caranguejo, então a varrida é a
/// mesma dos dois lados: andando para a esquerda ("lateral" +1) os pés no chão vão da esquerda para a direita por baixo dele. A levantada ergue as
/// pontas da esquerda com giro positivo e as da direita com giro negativo.
fn leg_turn(phase: f64, leg: usize, lateral: f64, amp: f64) -> f64 {
    let s = gait(phase, leg);
    (lateral * s[0] * SWEEP + if leg < 3 { 1.0 } else { -1.0 } * s[1] * LIFT) * amp
}

/// Andando de lado: verdadeiro para o rumo 90° à direita do caminho (+90), falso para o da esquerda; mantém o lado atual a menos que o outro encare
/// "look" (o dono) melhor por SIDE_HYSTERESIS.
fn plus_side(move_yaw: f64, look: f64, plus_now: bool) -> bool {
    let plus_off = motion::wrap(move_yaw + 90.0 - look).abs();
    let minus_off = motion::wrap(move_yaw - 90.0 - look).abs();
    if plus_now { minus_off + SIDE_HYSTERESIS >= plus_off } else { plus_off + SIDE_HYSTERESIS < minus_off }
}

/// Para onde vai um ponto do referencial do osso girado em torno de um pivô como o Rig gira uma caixa (Y depois X, graus): [x, y, z].
fn turned(pivot: &[f64; 3], point: &[f64; 3], rx: f64, ry: f64) -> [f64; 3] {
    let (vx, vy, vz) = (point[0] - pivot[0], point[1] - pivot[1], point[2] - pivot[2]);
    let (sa, ca) = rx.to_radians().sin_cos();
    let (y1, z1) = (vy * ca - vz * sa, vy * sa + vz * ca);
    let (sb, cb) = ry.to_radians().sin_cos();
    [pivot[0] + vx * cb + z1 * sb, pivot[1] + y1, pivot[2] - vx * sb + z1 * cb]
}

/// Mantém um dedo na palma: com o giro da palma (mais a abertura do dedo) em torno da dobradiça, este deslocamento faz o dedo se mover igual à palma.
fn finger_shift(shoulder: &[f64; 3], hinge: &[f64; 3], rx: f64, ry: f64) -> [f64; 3] {
    let h = turned(shoulder, hinge, rx, ry);
    [h[0] - hinge[0], h[1] - hinge[1], h[2] - hinge[2]]
}

/// "up" blocos ao longo de um pedúnculo girado por (rx, rz) como o Rig gira (X depois Z): como o olho anda na ponta do pedúnculo.
fn along(rx: f64, rz: f64, up: f64) -> [f64; 3] {
    let (a, b) = (rx.to_radians(), rz.to_radians());
    [-up * b.sin(), up * b.cos() * a.cos(), up * b.cos() * a.sin()]
}

/// O estalo que está ligado em "e" (um estalo dura SNAP_TICKS).
fn beat_at(beats: &[i64], e: i64) -> Option<usize> {
    beats.iter().position(|&b| e >= b && e < b + SNAP_TICKS)
}

/// Qual pinça estala num tempo da dança: esquerda, direita, esquerda e depois as duas (2).
fn dance_side(beat: usize) -> i32 {
    if beat == DANCE_BEATS.len() - 1 { 2 } else { (beat % 2) as i32 }
}

/// O tesouro de um sorteio em [0, 1), pelo peso.
fn treasure_index(roll: f64) -> usize {
    let total: i32 = TREASURES.iter().map(|t| t.1).sum();
    let mut at = roll.min(0.999999).max(0.0) * total as f64;
    for (i, t) in TREASURES.iter().enumerate() {
        at -= t.1 as f64;
        if at < 0.0 {
            return i;
        }
    }
    TREASURES.len() - 1
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// O arredondamento do Java (meio para cima).
fn round_half_up(v: f64) -> f64 {
    (v + 0.5).floor()
}

fn settle(now: f64, want: f64) -> f64 {
    if (want - now).abs() < 0.3 { want } else { motion::ease(now, want, 0.4) }
}

fn notch(degrees: f64) -> f64 {
    round_half_up(degrees / LOOK_STEP) * LOOK_STEP
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    None,
    Hide,
    Peek,
    Dance,
    Pinch,
    Dig,
    Jab,
}

pub struct Caranguejo {
    g: Geom,
    window_look: String,
    band_look: String,
    // ---- onde ele está ----
    x: f64,
    y: f64,
    z: f64,
    yaw: f64,
    floor: f64,
    fall_speed: f64,
    phase: f64,
    walk_amp: f64,
    lateral: f64,
    plus: bool,
    arrived: bool,
    turning_back: bool,
    stuck: i32,
    /// Ticks que ele ficou descansando no lugar (cava depois de DIG_AFTER).
    rest_ticks: i64,
    // ---- a pose deste quadro (refeita por pose(), enviada por write()) ----
    shell_dy: f64,
    shell_rz: f64,
    body_dy: f64,
    body_dz: f64,
    leg_dy: f64,
    leg_dz: f64,
    pitch_now: f64,
    twist: f64,
    lift: f64,
    lunge: f64,
    bob: f64,
    legs_hidden: bool,
    treasure_shown: bool,
    leg_rz: [f64; 6],
    open: [f64; 2],
    grow: [f64; 2],
    blink: [f64; 2],
    arm_turn: [[f64; 2]; 2],
    arm_shift: [[f64; 3]; 2],
    tilt: [[f64; 2]; 2],
    stalk_shift: [[f64; 3]; 2],
    claw_hidden: [bool; 2],
    eye_hidden: [bool; 2],
    treasure_shift: [f64; 3],
    treasure_spin: f64,
    treasure_scale: f64,
    win_light: [i32; 2],
    /// O visual pedido e o já enviado de cada janela e da faixa (None: o do modelo).
    win_want: [Option<&'static str>; 2],
    win_shown: [Option<&'static str>; 2],
    band_want: Option<&'static str>,
    band_shown: Option<&'static str>,
    // ---- gestos ----
    act: Act,
    act_at: i64,
    prev_e: i64,
    hide_until: i64,
    /// Na concha: do esconder até a espiada tirá-lo de lá.
    hidden: bool,
    found: bool,
    peek_side: usize,
    face_yaw: Option<f64>,
    last_pincher: bool,
    last_pinch_at: i64,
    party_at: i64,
    party_prev: i64,
    knock_at: i64,
    flash_at: i64,
    // ---- vida pequena: olhos, fumaça, inquietações ----
    look_at: [bool; 2],
    look_dir: [[f64; 2]; 2],
    tilt_now: [[f64; 2]; 2],
    grow_now: [f64; 2],
    retarget_at: [i64; 2],
    blink_at: [i64; 2],
    blink_frame: [i64; 2],
    smoke_at: i64,
    fidget_at: i64,
    fidget_from: i64,
    fidget: usize,
    fidget_part: usize,
}

pub fn novo(b: &mut Base, rig: &mut Rig) -> Box<dyn Especie> {
    let g = Geom::new(rig);
    let window_look = rig.model.parts[g.win_l].visual.clone();
    let band_look = rig.model.parts[g.band].visual.clone();
    let mut retarget_at = [0i64; 2];
    let mut blink_at = [0i64; 2];
    for i in 0..2 {
        retarget_at[i] = 6 + b.sorteio.int(30) as i64;
        blink_at[i] = 40 + b.sorteio.int(80) as i64;
    }
    let smoke_at = 60 + b.sorteio.int(80) as i64;
    let fidget_at = 80 + b.sorteio.int(100) as i64;
    rig.hide(g.treasure, true);
    Box::new(Caranguejo {
        g,
        window_look,
        band_look,
        x: 0.0,
        y: 0.0,
        z: 0.0,
        yaw: 0.0,
        floor: 0.0,
        fall_speed: 0.0,
        phase: 0.0,
        walk_amp: 0.0,
        lateral: 0.0,
        plus: true,
        arrived: false,
        turning_back: false,
        stuck: 0,
        rest_ticks: 0,
        shell_dy: 0.0,
        shell_rz: 0.0,
        body_dy: 0.0,
        body_dz: 0.0,
        leg_dy: 0.0,
        leg_dz: 0.0,
        pitch_now: 0.0,
        twist: 0.0,
        lift: 0.0,
        lunge: 0.0,
        bob: 0.0,
        legs_hidden: false,
        treasure_shown: false,
        leg_rz: [0.0; 6],
        open: [0.0; 2],
        grow: [1.0; 2],
        blink: [1.0; 2],
        arm_turn: [[0.0; 2]; 2],
        arm_shift: [[0.0; 3]; 2],
        tilt: [[0.0; 2]; 2],
        stalk_shift: [[0.0; 3]; 2],
        claw_hidden: [false; 2],
        eye_hidden: [false; 2],
        treasure_shift: [0.0; 3],
        treasure_spin: 0.0,
        treasure_scale: 1.0,
        win_light: [LIT; 2],
        win_want: [None; 2],
        win_shown: [None; 2],
        band_want: None,
        band_shown: None,
        act: Act::None,
        act_at: 0,
        prev_e: -1,
        hide_until: 0,
        hidden: false,
        found: false,
        peek_side: 0,
        face_yaw: None,
        last_pincher: false,
        last_pinch_at: -10_000,
        party_at: -10_000,
        party_prev: -1,
        knock_at: -10_000,
        flash_at: -10_000,
        look_at: [false; 2],
        look_dir: [[0.0; 2]; 2],
        tilt_now: [[0.0; 2]; 2],
        grow_now: [1.0; 2],
        retarget_at,
        blink_at,
        blink_frame: [-1; 2],
        smoke_at,
        fidget_at,
        fidget_from: -10_000,
        fidget: 0,
        fidget_part: 0,
    })
}

impl Caranguejo {
    // ================= gestos =================

    fn start(&mut self, a: Act, age: i64) {
        self.act = a;
        self.act_at = age;
        self.prev_e = -1;
        self.face_yaw = None;
        self.found = false;
    }

    /// Termina o gesto: fora da concha, o tesouro guardado, ninguém para encarar.
    fn stop(&mut self) {
        self.act = Act::None;
        self.hidden = false;
        self.treasure_shown = false;
        self.face_yaw = None;
        self.prev_e = -1;
        self.found = false;
    }

    /// Para dentro da concha até "until" (e enquanto o dono agacha); já dentro, só o tempo cresce.
    fn hide(&mut self, age: i64, until: i64) {
        if self.act == Act::Hide {
            self.hide_until = self.hide_until.max(until);
            return;
        }
        let inside = self.hidden; // voltando de uma espiada: nada fora para dobrar
        self.stop();
        self.start(Act::Hide, age);
        if inside {
            self.act_at = age - 2;
        }
        self.hidden = true;
        self.hide_until = until;
        self.party_at = -10_000;
    }

    fn peek(&mut self, b: &mut Base) {
        self.start(Act::Peek, b.age);
        self.hidden = true;
        self.peek_side = b.sorteio.int(2);
    }

    /// Os dois olhos no dono por um tempo.
    fn stare(&mut self, age: i64, ticks: i64) {
        self.look_at = [true; 2];
        self.retarget_at = [age + ticks; 2];
    }

    /// O relógio do gesto acabou de passar de "at" (uma vez).
    fn hit(&self, e: i64, at: i64) -> bool {
        self.prev_e < at && e >= at
    }

    fn partying(&self, t: i64) -> bool {
        t >= self.party_at && t - self.party_at < PARTY_TICKS
    }

    /// O yaw que olha para o dono.
    fn look_yaw(&self, b: &Base) -> f64 {
        motion::yaw_to(b.ox - self.x, b.oz - self.z)
    }

    // ================= todo quadro =================

    /// Anda de lado até o lugar dele no chão (passos de no máximo um bloco, contornando o que bloqueia) e mantém a marcha no compasso da distância andada.
    fn follow(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        let (dx, dz) = (b.ax - self.x, b.az - self.z);
        let far = dx.hypot(dz);
        self.stuck = if (b.ay - self.y).abs() > 3.5 && far < 3.0 { self.stuck + 1 } else { 0 };
        if far > SNAP || self.stuck > 20 {
            self.place(b, rig, m);
            return;
        }
        // um gesto que o prende no lugar cede quando o dono vai embora
        match self.act {
            Act::Dance | Act::Pinch => {
                if far > 3.2 {
                    self.stop();
                }
            }
            Act::Dig => {
                if far > 1.6 || b.pet_walking {
                    self.stop();
                }
            }
            Act::Peek if far > 3.0 && t - self.act_at < PEEK_OUT => {
                self.act_at = t - PEEK_OUT;
                self.prev_e = PEEK_OUT - 1;
            }
            _ => {}
        }
        let pinned = matches!(self.act, Act::Peek | Act::Dance | Act::Pinch | Act::Dig);
        let (mut mx, mut mz) = (0.0, 0.0);
        if !pinned && !(self.act == Act::Hide && far < 1.0) {
            let st = motion::step(dx, dz, if self.act == Act::Hide { SHELL_STEP } else { MAX_STEP });
            if st[0] != 0.0 || st[1] != 0.0 {
                let (px, pz) = (self.x, self.z);
                if !self.step_to(b, m, px + st[0], pz + st[1]) && !self.step_to(b, m, px + st[0], pz) {
                    self.step_to(b, m, px, pz + st[1]);
                }
                mx = self.x - px;
                mz = self.z - pz;
            }
        }
        if t % 10 == 0 && mx == 0.0 && mz == 0.0 {
            let under = m.chao(self.x, self.y + 1.25, self.z, 6.0);
            if !under.is_nan() {
                self.floor = under;
            }
        }
        if self.floor > self.y {
            self.y = self.floor;
            self.fall_speed = 0.0;
        } else if self.floor < self.y {
            self.fall_speed = (self.fall_speed + 0.09).min(0.8);
            self.y = self.floor.max(self.y - self.fall_speed);
        } else {
            self.fall_speed = 0.0;
        }

        let dist = mx.hypot(mz);
        let before = self.yaw;
        let look = self.look_yaw(b);
        if dist > 0.012 {
            let heading = motion::yaw_to(mx, mz);
            self.plus = plus_side(heading, look, self.plus);
            self.yaw = motion::turn_towards(self.yaw, heading + if self.plus { 90.0 } else { -90.0 }, TURN_WALK);
            let r = self.yaw.to_radians();
            self.lateral = motion::ease(self.lateral, (mx * r.cos() + mz * r.sin()) / dist, 0.6);
            self.phase += MAX_RATE.min(dist / CYCLE);
            self.walk_amp = motion::approach(self.walk_amp, 1.0, 0.35);
            self.turning_back = false;
        } else {
            self.walk_amp = if self.walk_amp < 0.05 { 0.0 } else { self.walk_amp * 0.5 };
            if let Some(f) = self.face_yaw {
                self.yaw = motion::turn_towards(self.yaw, f, TURN_FACE);
            } else if self.act == Act::None {
                let off = motion::wrap(look - self.yaw).abs();
                if off > 60.0 {
                    self.turning_back = true;
                }
                if self.turning_back {
                    self.yaw = motion::turn_towards(self.yaw, look, TURN_STAND);
                    if off < 6.0 {
                        self.turning_back = false;
                    }
                }
            }
            // girando no lugar: passinhos, sem varrida
            if !self.hidden && motion::wrap(self.yaw - before).abs() > 2.0 {
                self.phase += 0.15;
                self.walk_amp = self.walk_amp.max(0.6);
                self.lateral = motion::ease(self.lateral, 0.0, 0.5);
            }
        }
        if self.phase > 1000.0 {
            self.phase -= 1000.0;
        }
    }

    /// Anda até (nx, nz) quando o chão ali está no máximo um degrau acima; falso quando bloqueia (parede, queda funda, chunk não carregado) ou quando
    /// pularia de um barranco com o dono ainda lá em cima.
    fn step_to(&mut self, b: &Base, m: &Mundo, nx: f64, nz: f64) -> bool {
        let under = m.chao(nx, self.y + 1.25, nz, 6.0);
        if under.is_nan() || under - self.y > STEP_UP {
            return false;
        }
        if under < self.y - DROP && under < b.ay - DROP {
            return false;
        }
        self.x = nx;
        self.z = nz;
        self.floor = under;
        true
    }

    /// Os relógios dos gestos (e as partículas), depois a vida pequena: notas da festa, fumaça da chaminé, olhos, inquietações, cavar.
    fn update(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        let e = t - self.act_at;
        match self.act {
            Act::Peek => {
                if self.hit(e, PEEK_OUT) {
                    self.hidden = false;
                }
                if e >= PEEK_END {
                    self.stop();
                }
            }
            Act::Dance => {
                self.face_yaw = Some(self.look_yaw(b));
                for k in 0..DANCE_BEATS.len() {
                    if self.hit(e, DANCE_BEATS[k]) {
                        let side = dance_side(k);
                        if side != 1 {
                            self.crit(b, rig, 0);
                        }
                        if side != 0 {
                            self.crit(b, rig, 1);
                        }
                    }
                }
                if e >= DANCE_END {
                    self.stop();
                }
            }
            Act::Pinch => {
                self.face_yaw = Some(motion::yaw_to(b.ox - self.x, b.oz - self.z));
                for k in 0..PINCH_BEATS.len() {
                    if self.hit(e, PINCH_BEATS[k]) {
                        self.crit(b, rig, 0);
                        self.crit(b, rig, 1);
                    }
                }
                if e >= PINCH_END {
                    self.stop();
                }
            }
            Act::Dig => self.dig(b, rig, t, e),
            Act::Jab => {
                if e >= JAB_END {
                    self.stop();
                }
            }
            _ => {}
        }
        self.prev_e = t - self.act_at; // o gesto pode ter mudado: guarda o relógio do atual

        if self.partying(t) {
            let pe = t - self.party_at;
            for k in 0..PARTY_NOTES {
                if self.party_prev < k * 20 && pe >= k * 20 {
                    let top = self.chimney_world(rig);
                    b.particle(Particula::Nota, top[0], top[1] + 0.12, top[2], 1, 0.0, 0.0, 0.0, 0.0, 0);
                }
            }
            self.party_prev = pe;
        }
        if t >= self.smoke_at {
            self.smoke_at = t + 90 + b.sorteio.int(120) as i64;
            let top = self.chimney_world(rig);
            let tipo = if self.water(m, &top) { Particula::Bolha } else { Particula::Fumaca };
            b.particle(tipo, top[0], top[1] + 0.04, top[2], 1, 0.01, 0.01, 0.01, 0.01, 0);
        }
        let to_owner = (b.ox - self.x).hypot(b.oy - self.y).hypot(b.oz - self.z);
        for i in 0..2 {
            if self.look_at[i] && to_owner > LOOK_RANGE + 2.0 {
                self.look_at[i] = false;
                self.retarget_at[i] = t;
            }
            if t >= self.retarget_at[i] {
                self.retarget(b, i, t, to_owner);
            }
            if t >= self.blink_at[i] {
                self.blink_frame[i] = t;
                self.blink_at[i] = t + 50 + b.sorteio.int(110) as i64;
                if i == 0 && b.chance(0.6) {
                    self.blink_frame[1] = t;
                    self.blink_at[1] = self.blink_at[1].max(t + 30);
                }
            }
        }
        if self.act == Act::None && !self.hidden && self.walk_amp == 0.0 && t >= self.fidget_at {
            self.fidget = b.sorteio.int(3);
            self.fidget_part = b.sorteio.int(6);
            self.fidget_from = t;
            self.fidget_at = t + 70 + b.sorteio.int(110) as i64;
        }
        if self.act == Act::None
            && !self.hidden
            && self.walk_amp == 0.0
            && self.rest_ticks >= DIG_AFTER
            && b.on_ground
            && !self.partying(t)
            && b.cool("caranguejo.cava", DIG_COOLDOWN)
        {
            self.start(Act::Dig, b.age);
        }
    }

    /// O cavar: abaixa e raspa, a areia voando para trás da concha; às vezes um tesouro sobe, segurado entre as pinças e jogado pela chaminé.
    fn dig(&mut self, b: &mut Base, rig: &mut Rig, t: i64, e: i64) {
        let g = self.g;
        if e < DIG_SCOOP {
            let mut k = DIG_BOW;
            while k < DIG_SCOOP {
                if self.hit(e, k) {
                    let hole = rig.world(g.root, 0.0, 0.03, g.tip[0][2] + 0.03);
                    let behind = rig.world(g.root, 0.0, 0.26, g.back - 0.06);
                    b.particle(Particula::Po, hole[0], hole[1], hole[2], 3, 0.05, 0.02, 0.05, 0.05, AREIA);
                    b.particle(Particula::Po, behind[0], behind[1], behind[2], 5, 0.1, 0.08, 0.1, 0.12, AREIA);
                }
                k += 8;
            }
            return;
        }
        if self.hit(e, DIG_SCOOP) {
            self.found = b.chance(FIND_CHANCE);
            if self.found {
                let tr = TREASURES[treasure_index(b.sorteio.f())];
                rig.visual(g.treasure, tr.0);
                self.treasure_shown = true;
                b.emote("!", tr.2, 30, 0.7);
            } else {
                b.emote("?", 0x9FB4C8, 24, 0.62);
            }
        }
        if !self.found {
            if e >= DIG_EMPTY_END {
                self.stop();
            }
            return;
        }
        if e < DIG_TOSS {
            self.face_yaw = Some(self.look_yaw(b));
        }
        let mut k = DIG_SCOOP + DIG_RISE;
        while k < DIG_TOSS {
            if self.hit(e, k) {
                let p = self.treasure_world(rig);
                b.particle(Particula::Feliz, p[0], p[1], p[2], 2, 0.08, 0.08, 0.08, 0.02, 0);
            }
            k += 8;
        }
        if self.hit(e, DIG_STORED) {
            self.treasure_shown = false;
            self.flash_at = t;
            let top = self.chimney_world(rig);
            b.particle(Particula::Fumaca, top[0], top[1] + 0.05, top[2], 4, 0.03, 0.03, 0.03, 0.02, 0);
        }
        if e >= DIG_END {
            self.stop();
        }
    }

    /// O alvo de um olho: o dono, quando está perto (e às vezes de passagem), senão um lugar em volta.
    fn retarget(&mut self, b: &mut Base, i: usize, t: i64, to_owner: f64) {
        if to_owner <= LOOK_RANGE && !b.chance(0.2) {
            self.look_at[i] = true;
        } else {
            // ninguém por perto (ou só curioso): algum lugar em volta
            self.look_at[i] = false;
            let a = b.sorteio.f() * 2.0 * PI;
            self.look_dir[i] = [a.cos(), a.sin()];
        }
        self.retarget_at[i] = t + 30 + b.sorteio.int(70) as i64;
    }

    // ================= a pose =================

    fn pose(&mut self, b: &Base, rig: &Rig, t: i64) {
        self.rest();
        for i in 0..6 {
            self.leg_rz[i] = if self.walk_amp == 0.0 { 0.0 } else { leg_turn(self.phase, i, self.lateral, self.walk_amp) };
        }
        self.bob = if self.walk_amp == 0.0 { 0.0 } else { self.walk_amp * BOB * (0.5 - 0.5 * (4.0 * PI * self.phase).cos()) };
        self.eyes(b, rig, t);
        let e = t - self.act_at;
        match self.act {
            Act::Hide => self.in_shell(e >= 2),
            Act::Peek => self.peek_pose(e),
            Act::Dance => self.dance_pose(e),
            Act::Pinch => self.pinch_pose(e),
            Act::Dig => self.dig_pose(e),
            Act::Jab => self.jab_pose(e),
            Act::None => self.fidget_pose(t),
        }
        if self.act == Act::None && self.partying(t) {
            self.shell_rz += if ((t - self.party_at) / 10) % 2 == 0 { 2.5 } else { -2.5 };
        }
        if t - self.knock_at < 10 {
            let k = (t - self.knock_at) as f64 / 10.0;
            self.shell_rz += 5.0 * (k * 3.0 * PI).sin() * (1.0 - k);
        }
        self.windows(t);
    }

    fn rest(&mut self) {
        self.shell_dy = 0.0;
        self.shell_rz = 0.0;
        self.body_dy = 0.0;
        self.body_dz = 0.0;
        self.leg_dy = 0.0;
        self.leg_dz = 0.0;
        self.pitch_now = 0.0;
        self.twist = 0.0;
        self.lift = 0.0;
        self.lunge = 0.0;
        self.bob = 0.0;
        self.legs_hidden = false;
        self.leg_rz = [0.0; 6];
        for i in 0..2 {
            self.arm_turn[i] = [0.0; 2];
            self.arm_shift[i] = [0.0; 3];
            self.open[i] = 0.0;
            self.claw_hidden[i] = false;
            self.tilt[i] = [0.0; 2];
            self.stalk_shift[i] = [0.0; 3];
            self.grow[i] = 1.0;
            self.blink[i] = 1.0;
            self.eye_hidden[i] = false;
        }
    }

    /// Os pedúnculos: inclinados com a caminhada, senão para quem (ou onde) cada um olha, suavizados; uma piscada é um quadro de olho achatado.
    fn eyes(&mut self, b: &Base, rig: &Rig, t: i64) {
        for i in 0..2 {
            let (want_rx, want_rz, mut want_grow) = (0.0, 0.0, 1.0);
            let (mut rx, mut rz) = (want_rx, want_rz);
            if self.walk_amp > 0.3 {
                rx = notch(-6.0 * self.walk_amp);
                rz = notch(-self.lateral * 12.0 * self.walk_amp);
            } else if self.look_at[i] {
                let l = self.look_tilt(b, rig, i);
                rx = l[0];
                rz = l[1];
                want_grow = l[2];
            } else {
                rx = notch(LOOK_TILT * self.look_dir[i][1]);
                rz = notch(-LOOK_TILT * self.look_dir[i][0]);
            }
            self.tilt_now[i][0] = settle(self.tilt_now[i][0], rx);
            self.tilt_now[i][1] = settle(self.tilt_now[i][1], rz);
            self.grow_now[i] = if (want_grow - self.grow_now[i]).abs() < 0.004 { want_grow } else { motion::ease(self.grow_now[i], want_grow, 0.4) };
            self.tilt[i] = self.tilt_now[i];
            self.grow[i] = self.grow_now[i];
            self.blink[i] = if t == self.blink_frame[i] { 0.15 } else { 1.0 };
        }
    }

    /// {rx, rz, crescimento} de um pedúnculo olhando para o dono: inclina para ele e fica mais alto (menos inclinado, um pouco mais comprido) para quem está acima.
    fn look_tilt(&self, b: &Base, rig: &Rig, i: usize) -> [f64; 3] {
        let g = &self.g;
        let sb = g.stalk_base[i];
        let top = rig.world(g.root, sb[0], sb[1] + g.stalk_len, sb[2]);
        let at = b.dono.olho;
        let (dx, dy, dz) = (at[0] - top[0], at[1] - top[1], at[2] - top[2]);
        let (s, c) = rig.yaw(g.root).to_radians().sin_cos();
        let (left, fwd) = (dx * c + dz * s, -dx * s + dz * c);
        let flat = left.hypot(fwd);
        if flat < 0.2 {
            return [0.0, 0.0, 1.075];
        }
        let up = dy.atan2(flat);
        let lean = LOOK_TILT * up.cos();
        [notch(lean * fwd / flat), notch(-lean * left / flat), 1.0 + round_half_up(up.sin().max(0.0) * 4.0) * 0.025]
    }

    /// Na concha: a casa caída no chão, o corpo dentro, a pinça grande atravessada na porta; "full" quando o quadro de dobrar já foi desenhado.
    fn in_shell(&mut self, full: bool) {
        let g = self.g;
        self.shell_dy = g.drop;
        self.body_dy = g.body_hide[1];
        self.body_dz = g.body_hide[2];
        self.leg_dy = self.body_dy;
        self.leg_dz = self.body_dz;
        for i in 0..6 {
            self.leg_rz[i] = if i < 3 { FOLD } else { -FOLD };
        }
        self.legs_hidden = full;
        for i in 0..2 {
            self.tilt[i] = [0.0; 2];
            self.grow[i] = 1.0;
            self.blink[i] = 1.0;
            self.stalk_shift[i] = [0.0, g.deep, g.body_hide[2]];
            self.eye_hidden[i] = full;
        }
        self.arm_turn[0] = [0.0, DOOR_RY];
        self.arm_shift[0] = g.door_shift;
        self.open[0] = 0.0;
        self.arm_turn[1] = [0.0, 0.0];
        self.arm_shift[1] = [0.0, -0.03, g.body_hide[2] - 0.02];
        self.open[1] = 0.0;
        self.claw_hidden[1] = full;
        self.bob = if self.walk_amp == 0.0 { 0.0 } else { self.walk_amp * SHELL_HOP * (self.phase * 2.0 * PI).sin().abs() };
    }

    /// Um olho sai devagar e olha para os lados, depois tudo sai da concha de uma vez.
    fn peek_pose(&mut self, e: i64) {
        let g = self.g;
        if e < PEEK_OUT {
            self.in_shell(true);
            let s = self.peek_side;
            self.eye_hidden[s] = false;
            let r = motion::smooth(e as f64 / PEEK_RISE as f64);
            self.stalk_shift[s][1] = lerp(g.deep, PEEK_UP, r);
            self.stalk_shift[s][2] = lerp(g.body_hide[2], PEEK_BACK, r);
            self.tilt[s][0] = PEEK_TILT * r;
            self.tilt[s][1] = if e > PEEK_RISE { 24.0 * ((e - PEEK_RISE) as f64 / 16.0 * 2.0 * PI).sin() } else { 0.0 };
            return;
        }
        let u = motion::smooth((e - PEEK_OUT) as f64 / 6.0);
        let k = 1.0 - u;
        self.shell_dy = g.drop * k;
        self.body_dy = g.body_hide[1] * k;
        self.body_dz = g.body_hide[2] * k;
        self.leg_dy = self.body_dy;
        self.leg_dz = self.body_dz;
        for i in 0..6 {
            self.leg_rz[i] = (if i < 3 { FOLD } else { -FOLD }) * k + self.leg_rz[i] * u;
        }
        for i in 0..2 {
            let peeker = i == self.peek_side;
            self.stalk_shift[i][1] = (if peeker { PEEK_UP } else { g.deep }) * k;
            self.stalk_shift[i][2] = (if peeker { PEEK_BACK } else { g.body_hide[2] }) * k;
            self.tilt[i][0] = (if peeker { PEEK_TILT } else { 0.0 }) * k + self.tilt[i][0] * u;
            self.tilt[i][1] *= u;
        }
        self.arm_turn[0][1] = DOOR_RY * k;
        for j in 0..3 {
            self.arm_shift[0][j] = g.door_shift[j] * k;
        }
        self.arm_shift[1][1] = -0.03 * k;
        self.arm_shift[1][2] = (g.body_hide[2] - 0.02) * k;
    }

    /// As duas pinças para cima em V, um giro para a pinça que estala; o último tempo estala as duas com um pulinho.
    fn dance_pose(&mut self, e: i64) {
        let k = if e < DANCE_DOWN { motion::smooth(e as f64 / DANCE_UP as f64) } else { 1.0 - motion::smooth((e - DANCE_DOWN) as f64 / (DANCE_END - DANCE_DOWN) as f64) };
        let side = match beat_at(&DANCE_BEATS, e) {
            Some(beat) => dance_side(beat),
            None => -1,
        };
        for i in 0..2 {
            let snap = side == i as i32 || side == 2;
            self.arm_turn[i][0] = (if snap { -84.0 } else { -72.0 }) * k;
            self.arm_turn[i][1] = (if i == 0 { 22.0 } else { -22.0 }) * k;
            self.open[i] = if snap { 0.0 } else { -35.0 * k };
        }
        self.twist = if side == 0 { -8.0 * k } else if side == 1 { 8.0 * k } else { 0.0 };
        self.lift = 0.05 * motion::hump((e - DANCE_BEATS[DANCE_BEATS.len() - 1]) as f64, 6.0);
    }

    /// Pinças para a frente e abertas, três beliscões no ar com uma estocada pequena cada.
    fn pinch_pose(&mut self, e: i64) {
        let k = if e < PINCH_END - 8 { motion::smooth(e as f64 / 6.0) } else { 1.0 - motion::smooth((e - (PINCH_END - 8)) as f64 / 8.0) };
        let snap = beat_at(&PINCH_BEATS, e).is_some();
        for i in 0..2 {
            self.arm_turn[i][0] = -30.0 * k;
            self.arm_turn[i][1] = (if i == 0 { -8.0 } else { 8.0 }) * k;
            self.open[i] = if snap { 0.0 } else { -45.0 * k };
        }
        self.lunge = if snap { 0.05 } else { 0.0 };
    }

    /// Abaixando e raspando com as pinças em revezamento (olhos no buraco); com um tesouro: sobe entre as pinças, um giro lento e um pulo pela chaminé.
    fn dig_pose(&mut self, e: i64) {
        let g = self.g;
        if e < DIG_SCOOP || !self.found {
            let bow = if e < DIG_SCOOP { motion::smooth(e as f64 / DIG_BOW as f64) } else { 1.0 - motion::smooth((e - DIG_SCOOP) as f64 / 8.0) };
            self.pitch_now = 14.0 * bow;
            for i in 0..2 {
                let down = if e < DIG_BOW || e >= DIG_SCOOP { 0.0 } else { (((e - DIG_BOW) as f64 + i as f64 * 8.0) / 16.0 * 2.0 * PI).sin() };
                self.arm_turn[i][0] = (7.0 + 23.0 * down) * bow;
                self.arm_turn[i][1] = (if i == 0 { -6.0 } else { 6.0 }) * bow;
                self.open[i] = -25.0 * (-down).max(0.0) * bow;
                self.tilt[i][0] = 20.0 * bow;
                self.tilt[i][1] = 0.0;
            }
            return;
        }
        let rise = motion::smooth((e - DIG_SCOOP) as f64 / DIG_RISE as f64);
        let back = if e < DIG_TOSS { 0.0 } else { motion::smooth((e - DIG_TOSS) as f64 / (DIG_STORED - DIG_TOSS) as f64) };
        let hold = rise * (1.0 - back);
        self.pitch_now = lerp(14.0, -6.0, rise) * (1.0 - back);
        for i in 0..2 {
            self.arm_turn[i][0] = -68.0 * hold;
            self.arm_turn[i][1] = (if i == 0 { -30.0 } else { 30.0 }) * hold;
            self.open[i] = -18.0 * hold;
            // os dois olhos se inclinam para admirar (um pouco vesgos)
            self.tilt[i][0] = 16.0 * hold;
            self.tilt[i][1] = (if i == 0 { 6.0 } else { -6.0 }) * hold;
        }
        let (ax0, mut ay0, az0, scale);
        if e < DIG_TOSS {
            ax0 = lerp(g.treasure_rest[0], g.hold[0], rise);
            ay0 = lerp(g.treasure_rest[1], g.hold[1], rise);
            az0 = lerp(g.treasure_rest[2], g.hold[2], rise);
            scale = 1.0;
            let shown = e - (DIG_SCOOP + DIG_RISE);
            if shown > 0 {
                ay0 += 0.012 * (shown as f64 / 10.0 * 2.0 * PI).sin();
            }
        } else {
            let u = ((e - DIG_TOSS) as f64 / (DIG_STORED - DIG_TOSS) as f64).min(1.0);
            ax0 = lerp(g.hold[0], g.chimney_top[0], u);
            ay0 = lerp(g.hold[1], g.chimney_top[1] + 0.03, u) + 0.22 * (PI * u).sin();
            az0 = lerp(g.hold[2], g.chimney_top[2], u);
            scale = 1.0 - 0.6 * u;
        }
        self.treasure_shift = [ax0 - g.treasure_rest[0], ay0 - g.treasure_rest[1], az0 - g.treasure_rest[2]];
        self.treasure_spin = ((e - DIG_SCOOP) * 9) as f64 % 360.0;
        self.treasure_scale = scale;
    }

    /// Um soco rápido da pinça grande quando o dono bate.
    fn jab_pose(&mut self, e: i64) {
        let k = motion::hump(e as f64, JAB_END as f64);
        self.arm_turn[0][0] = -12.0 * k;
        self.arm_turn[0][1] = -6.0 * k;
        self.arm_shift[0][2] = 0.035 * k;
        self.open[0] = if e < 3 { -30.0 } else { 0.0 };
    }

    /// Parado por aí: um estalo de pinça, uma batidinha de perna ou um sacudir da concha de vez em quando.
    fn fidget_pose(&mut self, t: i64) {
        let f = t - self.fidget_from;
        if !(0..6).contains(&f) {
            return;
        }
        match self.fidget {
            0 => self.open[self.fidget_part % 2] = -30.0,
            1 => self.leg_rz[self.fidget_part] += (if self.fidget_part < 3 { 1.0 } else { -1.0 }) * 24.0 * motion::hump(f as f64, 6.0),
            _ => self.shell_rz = if f < 3 { 4.0 } else { -4.0 },
        }
    }

    /// As janelas: escuras na concha (acendem uma depois da outra quando ele sai), cores de festa, o clarão de um tesouro guardado.
    fn windows(&mut self, t: i64) {
        let party = self.partying(t) && !self.hidden;
        let flash = t - self.flash_at < 8;
        for i in 0..2 {
            let off = self.act == Act::Hide || (self.act == Act::Peek && t - self.act_at < PEEK_OUT + if i == 0 { 0 } else { 4 });
            if party {
                let passo = (t - self.party_at) / 10 + if i == 0 { 0 } else { 2 };
                self.win_want[i] = Some(PARTY_WINDOWS[passo as usize % PARTY_WINDOWS.len()]);
                self.win_light[i] = LIT;
            } else if flash {
                self.win_want[i] = Some(FLASH_WINDOW);
                self.win_light[i] = LIT;
            } else {
                self.win_want[i] = None;
                self.win_light[i] = if off { DARK } else { LIT };
            }
        }
        self.band_want = if party { Some(PARTY_BAND[((t - self.party_at) / 10) as usize % PARTY_BAND.len()]) } else { None };
    }

    /// Manda a pose ao rig. Um dedo anda na palma: o giro da palma mais a abertura dele, em torno da dobradiça deslocada.
    fn write(&mut self, rig: &mut Rig) {
        let g = self.g;
        for p in g.shell {
            rig.turn(p, 0.0, 0.0, self.shell_rz).shift(p, 0.0, self.shell_dy, 0.0);
        }
        rig.shift(g.body, 0.0, self.body_dy, self.body_dz);
        for i in 0..2 {
            let (rx, ry) = (self.arm_turn[i][0], self.arm_turn[i][1]);
            let s = self.arm_shift[i];
            rig.turn(g.arm[i], rx, ry, 0.0).shift(g.arm[i], s[0], s[1], s[2]).hide(g.arm[i], self.claw_hidden[i]);
            let fs = finger_shift(&g.shoulder[i], &g.hinge[i], rx, ry);
            rig.turn(g.finger[i], rx + self.open[i], ry, 0.0).shift(g.finger[i], fs[0] + s[0], fs[1] + s[1], fs[2] + s[2]).hide(g.finger[i], self.claw_hidden[i]);
            // o olho anda na ponta do pedúnculo (mesmo pivô e giro), erguido pelo crescimento dele e achatado em torno do próprio centro na piscada
            let (trx, trz) = (self.tilt[i][0], self.tilt[i][1]);
            let ss = self.stalk_shift[i];
            rig.turn(g.stalk[i], trx, 0.0, trz).shift(g.stalk[i], ss[0], ss[1], ss[2]).stretch3(g.stalk[i], 1.0, self.grow[i], 1.0).hide(g.stalk[i], self.eye_hidden[i]);
            let ride = along(trx, trz, (1.0 - self.blink[i]) * g.eye_up + (self.grow[i] - 1.0) * g.stalk_len);
            rig.turn(g.eye[i], trx, 0.0, trz).shift(g.eye[i], ss[0] + ride[0], ss[1] + ride[1], ss[2] + ride[2]).stretch3(g.eye[i], 1.0, self.blink[i], 1.0).hide(g.eye[i], self.eye_hidden[i]);
        }
        for i in 0..6 {
            rig.turn(g.legs[i], 0.0, 0.0, self.leg_rz[i]).shift(g.legs[i], 0.0, self.leg_dy, self.leg_dz).hide(g.legs[i], self.legs_hidden);
        }
        rig.hide(g.treasure, !self.treasure_shown);
        if self.treasure_shown {
            let ts = self.treasure_shift;
            rig.turn(g.treasure, 0.0, self.treasure_spin, 0.0).shift(g.treasure, ts[0], ts[1], ts[2]).stretch(g.treasure, self.treasure_scale);
        }
        for i in 0..2 {
            let part = if i == 0 { g.win_l } else { g.win_r };
            if self.win_want[i] != self.win_shown[i] {
                let look: &str = match self.win_want[i] {
                    Some(s) => s,
                    None => &self.window_look,
                };
                rig.visual(part, look);
                self.win_shown[i] = self.win_want[i];
            }
            rig.light(part, self.win_light[i]);
        }
        if self.band_want != self.band_shown {
            let look: &str = match self.band_want {
                Some(s) => s,
                None => &self.band_look,
            };
            rig.visual(g.band, look);
            self.band_shown = self.band_want;
        }
        let f = motion::local(self.yaw, 0.0, 0.0, 0.0, self.lunge);
        rig.pose(g.root, self.x + f[0], self.y + self.bob + self.lift, self.z + f[2], self.yaw + self.twist, self.pitch_now);
    }

    // ================= lugares no mundo =================

    fn claw_tip(&self, rig: &Rig, side: usize) -> [f64; 3] {
        let g = &self.g;
        let p = turned(&g.shoulder[side], &g.tip[side], self.arm_turn[side][0], self.arm_turn[side][1]);
        let s = self.arm_shift[side];
        rig.world(g.root, p[0] + s[0], p[1] + s[1], p[2] + s[2])
    }

    fn crit(&self, b: &mut Base, rig: &Rig, side: usize) {
        let p = self.claw_tip(rig, side);
        b.particle(Particula::Critico, p[0], p[1], p[2], 3, 0.04, 0.04, 0.04, 0.1, 0);
    }

    fn chimney_world(&self, rig: &Rig) -> [f64; 3] {
        let c = self.g.chimney_top;
        rig.world(self.g.root, c[0], c[1] + self.shell_dy, c[2])
    }

    fn treasure_world(&self, rig: &Rig) -> [f64; 3] {
        let (r, s) = (self.g.treasure_rest, self.treasure_shift);
        rig.world(self.g.root, r[0] + s[0], r[1] + s[1], r[2] + s[2])
    }

    fn water(&self, m: &Mundo, p: &[f64; 3]) -> bool {
        m.carregado(p[0], p[2]) && m.liquido(p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32)
    }
}

impl Especie for Caranguejo {
    fn place(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo) {
        self.x = b.ax;
        self.z = b.az;
        self.floor = b.ground(m, self.x, b.ay + 1.2, self.z, f64::NAN);
        // o lugar dele fica sobre um barranco ou o vazio (o dono num pilar ou beirada): começa nos pés do dono
        if self.floor.is_nan() || (self.floor - b.ay).abs() > DROP {
            self.x = b.ax;
            self.z = b.az;
            self.floor = f64::NAN;
        }
        if self.floor.is_nan() {
            self.floor = b.ground(m, self.x, b.ay + 1.2, self.z, b.ay);
        }
        self.y = self.floor;
        self.yaw = motion::yaw_to(b.ox - self.x, b.oz - self.z);
        self.fall_speed = 0.0;
        self.walk_amp = 0.0;
        self.lateral = 0.0;
        self.stuck = 0;
        self.turning_back = false;
        self.stop();
        self.party_at = -10_000;
        if !self.arrived {
            // chega fechado na concha (nenhum quadro de pernas dobrando), depois espia
            self.act = Act::Hide;
            self.act_at = b.age - 2;
            self.prev_e = 2;
            self.hidden = true;
            self.hide_until = b.age + ARRIVE_TICKS;
        } else if b.cool("caranguejo.puf", 40) {
            b.particle(Particula::Nuvem, self.x, self.y + 0.2, self.z, 6, 0.15, 0.15, 0.15, 0.02, 0);
        }
        self.pose(b, rig, b.age);
        self.write(rig);
    }

    fn animate(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        self.rest_ticks = if b.pet_walking || self.walk_amp > 0.0 { 0 } else { self.rest_ticks + ATUALIZA_A_CADA };
        if b.sneaking {
            if self.act != Act::Hide {
                self.hide(b.age, t);
            }
        } else if self.act == Act::Hide && t >= self.hide_until {
            self.peek(b);
        }
        self.follow(b, rig, m, t);
        self.update(b, rig, m, t);
        self.pose(b, rig, t);
        self.write(rig);
    }

    fn on_arrive(&mut self, b: &mut Base, _rig: &mut Rig) {
        self.arrived = true;
        b.particle(Particula::Nuvem, self.x, self.y + 0.15, self.z, 5, 0.12, 0.12, 0.12, 0.01, 0);
    }

    fn on_jump(&mut self, b: &mut Base, _rig: &mut Rig, _m: &Mundo) {
        if self.hidden || matches!(self.act, Act::Hide | Act::Peek) {
            return;
        }
        if !b.cool("caranguejo.danca", DANCE_COOLDOWN) {
            return;
        }
        self.stop();
        self.start(Act::Dance, b.age);
        self.stare(b.age, DANCE_END);
    }

    fn on_sneak(&mut self, b: &mut Base, _rig: &mut Rig, down: bool) {
        if down {
            self.hide(b.age, b.age);
        }
    }

    fn on_swing(&mut self, b: &mut Base, _rig: &mut Rig) {
        if self.act != Act::None || self.hidden || self.walk_amp > 0.3 {
            return;
        }
        if b.cool("caranguejo.soco", JAB_COOLDOWN) {
            self.start(Act::Jab, b.age);
        }
    }

    fn on_click(&mut self, b: &mut Base, _rig: &mut Rig, left: bool) {
        if self.hidden || matches!(self.act, Act::Hide | Act::Peek) {
            // toc toc: a casa balança, ninguém sai
            if !b.cool("caranguejo.toc", KNOCK_COOLDOWN) {
                return;
            }
            self.knock_at = b.age;
            b.emote("?", 0xFFD27A, 24, 0.62);
            return;
        }
        if !left {
            if b.cool("caranguejo.festa", PARTY_COOLDOWN) {
                self.party_at = b.age;
                self.party_prev = -1;
            }
            return;
        }
        // o clique esquerdo faz a reação de "outro jogador", adaptada para o dono
        if !b.cool("caranguejo.belisca", PINCH_COOLDOWN) {
            return;
        }
        if self.last_pincher && b.age - self.last_pinch_at <= SHY_WINDOW {
            // o mesmo de novo: atenção demais, ele se esconde
            self.last_pincher = false;
            self.hide(b.age, b.age + SHY_TICKS);
            b.emote("…", 0xFF9EC4, 30, 0.6);
            return;
        }
        self.last_pincher = true;
        self.last_pinch_at = b.age;
        self.stop();
        self.start(Act::Pinch, b.age);
        self.stare(b.age, 60);
        b.emote("!", 0xFF5F6D, 28, 0.66);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pets::modelo_de;

    const E: f64 = 1e-9;

    #[test]
    fn os_dois_tripes_se_revezam_e_cada_perna_passa_metade_do_ciclo_no_chao() {
        let tripes: Vec<usize> = (0..6).map(tripod).collect();
        assert_eq!(tripes, vec![0, 1, 0, 1, 0, 1], "e1, e3 e d2 juntas; e2, d1 e d3 juntas");
        let amostras = 200;
        let mut no_chao = 0;
        for k in 0..amostras {
            let fase = k as f64 / amostras as f64;
            let (a, b) = (gait(fase, 0)[1], gait(fase, 1)[1]);
            assert!((a * b).abs() < E, "os dois tripés nunca estão no ar juntos");
            assert!((0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&b));
            for perna in 0..6 {
                assert_eq!(gait(fase, perna), gait(fase, tripod(perna)), "o tripé anda junto");
            }
            if a == 0.0 {
                no_chao += 1;
            }
        }
        assert!((no_chao as i32 - amostras / 2).abs() <= 1, "metade do ciclo no chão, metade no ar");
        let (x, y) = (gait(0.3, 0), gait(1.3, 0));
        assert!((x[0] - y[0]).abs() < 1e-9 && (x[1] - y[1]).abs() < 1e-9, "o ciclo se repete");
    }

    #[test]
    fn pes_no_chao_varrem_contra_o_caminho_e_pes_no_ar_sobem() {
        // andando para a esquerda (+1): um pé no chão vai de alcançar a esquerda (+SWEEP) a empurrado para a direita (-SWEEP)
        assert!((leg_turn(0.0, 0, 1.0, 1.0) - SWEEP).abs() < E);
        assert!(leg_turn(0.49, 0, 1.0, 1.0) < -0.9 * SWEEP, "o pé no chão fica para trás do caminho");
        assert!((leg_turn(0.0, 0, -1.0, 1.0) + SWEEP).abs() < E, "andando para a direita, o contrário");
        // meio do balanço: sem varrida, só levantada; as pontas da esquerda sobem com giro positivo, as da direita com giro negativo
        assert!((leg_turn(0.75, 0, 1.0, 1.0) - LIFT).abs() < 1e-6);
        assert!((leg_turn(0.75, 4, 1.0, 1.0) + LIFT).abs() < 1e-6);
        assert!(leg_turn(0.3, 2, 0.7, 0.0).abs() < E, "parado, as pernas descansam");
    }

    #[test]
    fn anda_de_lado_encarando_o_dono_sem_ficar_trocando() {
        // andando para o sul (yaw 0) com o dono a oeste (yaw 90): encara o oeste, 90° à direita do caminho
        assert!(plus_side(0.0, 90.0, false));
        assert!(!plus_side(0.0, -90.0, true), "dono a leste: encara o leste");
        // o dono quase de frente: mantém o lado que já usa
        assert!(plus_side(0.0, -10.0, true));
        assert!(!plus_side(0.0, 10.0, false));
        let mut walk = -180.0;
        while walk < 180.0 {
            let mut look = -180.0;
            while look < 180.0 {
                for agora in [true, false] {
                    let plus = plus_side(walk, look, agora);
                    let escolhido = motion::wrap(walk + if plus { 90.0 } else { -90.0 } - look).abs();
                    let outro = motion::wrap(walk + if plus { -90.0 } else { 90.0 } - look).abs();
                    assert!(escolhido <= outro + SIDE_HYSTERESIS, "o lado escolhido nunca fica muito pior que o outro");
                }
                look += 20.0;
            }
            walk += 15.0;
        }
    }

    #[test]
    fn giro_acompanha_o_rig_o_dedo_vai_com_a_palma_e_o_olho_com_o_pedunculo() {
        let (origem, frente) = ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let perto = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 1e-9);
        assert!(perto(turned(&origem, &frente, 0.0, 0.0), frente));
        assert!(perto(turned(&origem, &frente, -90.0, 0.0), [0.0, 1.0, 0.0]), "rx negativo levanta a pinça");
        assert!(perto(turned(&origem, &frente, 0.0, -90.0), [-1.0, 0.0, 0.0]), "ry negativo gira a pinça esquerda para dentro");
        // a dobradiça no ombro não precisa de deslocamento; sem giro, nenhum
        let ombro = [0.17, 0.12, 0.125];
        assert!(perto(finger_shift(&ombro, &ombro, -68.0, -30.0), [0.0; 3]));
        assert!(perto(finger_shift(&ombro, &[0.2, 0.15, 0.17], 0.0, 0.0), [0.0; 3]));
        // o dedo girado em torno da dobradiça mais o deslocamento cai onde a palma gira o mesmo ponto
        let dobradica = [0.2, 0.15, 0.17];
        let ponto = [0.2, 0.17, 0.23];
        let (rx, ry) = (-68.0, -30.0);
        let palma = turned(&ombro, &ponto, rx, ry);
        let fs = finger_shift(&ombro, &dobradica, rx, ry);
        let dedo = turned(&dobradica, &ponto, rx, ry);
        assert!(perto([dedo[0] + fs[0], dedo[1] + fs[1], dedo[2] + fs[2]], palma));
        // o olho anda na ponta do pedúnculo
        assert!(perto(along(0.0, 0.0, 0.5), [0.0, 0.5, 0.0]));
        assert!((along(18.0, -12.0, 1.0).iter().map(|v| v * v).sum::<f64>() - 1.0).abs() < 1e-9, "comprimento preservado");
    }

    #[test]
    fn estalos_lados_e_tesouros() {
        assert_eq!(DANCE_BEATS.len(), 4, "dança com quatro estalos");
        assert_eq!(PINCH_BEATS.len(), 3, "três belisquinhos");
        assert_eq!(beat_at(&DANCE_BEATS, 8), Some(0));
        assert_eq!(beat_at(&DANCE_BEATS, 10), Some(0));
        assert_eq!(beat_at(&DANCE_BEATS, 11), None);
        let lados: Vec<i32> = (0..DANCE_BEATS.len()).map(dance_side).collect();
        assert_eq!(lados, vec![0, 1, 0, 2], "esquerda, direita, esquerda e as duas");
        let mut vistos = [false; TREASURES.len()];
        for k in 0..1000 {
            vistos[treasure_index(k as f64 / 1000.0)] = true;
        }
        assert!(vistos.iter().all(|v| *v), "todo tesouro pode aparecer");
        assert_eq!(treasure_index(0.0), 0);
        assert_eq!(treasure_index(1.0), TREASURES.len() - 1);
        let raro = TREASURES.iter().map(|t| t.1).min().unwrap();
        assert_eq!(raro, TREASURES[TREASURES.len() - 1].1, "o coração do mar é o mais raro");
    }

    #[test]
    fn o_modelo_tem_toda_peca_e_a_concha_fecha_sobre_o_corpo() {
        let rig = Rig::new(modelo_de("caranguejo_neon"));
        let g = Geom::new(&rig);
        let partes = &rig.model.parts;
        let pivo = partes[g.shell[0]].pivot;
        for p in g.shell {
            assert_eq!(partes[p].pivot, pivo, "{}: a casa gira inteira", partes[p].name);
        }
        for i in 0..2 {
            assert_eq!(partes[g.stalk[i]].pivot, partes[g.eye[i]].pivot, "o olho gira com o pedúnculo");
        }
        // a concha caída fica logo acima do chão, com o corpo dentro
        let (base, corpo) = (&partes[g.shell[0]], &partes[g.body]);
        assert!((base.centre[1] - base.size[1] / 2.0 + g.drop - GAP).abs() < E);
        for a in 0..3 {
            let desloca = if a == 1 { g.drop } else { 0.0 };
            let baixo = corpo.centre[a] + g.body_hide[a] - corpo.size[a] / 2.0;
            let alto = corpo.centre[a] + g.body_hide[a] + corpo.size[a] / 2.0;
            assert!(baixo > base.centre[a] + desloca - base.size[a] / 2.0 && alto < base.centre[a] + desloca + base.size[a] / 2.0, "o corpo cabe na concha (eixo {a})");
        }
        // os seis pés tocam o chão em repouso
        for perna in g.legs {
            let p = &partes[perna];
            assert!((p.centre[1] - p.rot[2].to_radians().sin().abs() * p.size[0] / 2.0).abs() < 0.03, "{} chega ao chão", p.name);
        }
    }
}
