//! Dragão Celeste: um dragão serpente de escamas turquesa e douradas que voa em espiral em volta do próprio lugar
//! (a cabeça faz uma hélice e o corpo, uma corrente rígida de nove segmentos, a segue ondulando e inclinando nas curvas).
//! Correndo para alcançar o dono, estica o corpo; com o dono parado por 10 s, se enrola nos pés dele e cochila.
//! Pular: um looping celeste em volta do dono. Agachar duas vezes: abraço de dragão. Olhar a pérola e agachar: ela
//! passeia diante dos olhos. Clique (direito ou esquerdo): ele para, vira a cabeça para o dono e sopra um anel de nuvem.

use crate::pets::base::{Base, Particula, ATUALIZA_A_CADA};
use crate::pets::motion;
use crate::pets::mundo::Mundo;
use crate::pets::rig::Rig;
use crate::pets::Especie;
use std::f64::consts::{PI, TAU};

// ================= o modelo (dragao_celeste.json, "escala" 0,6) =================

const SCALE: f64 = 0.6;
/// A corrente: a cabeça e nove segmentos de corpo, com este vão entre eles (blocos).
const SEGMENTS: usize = 10;
const GAP: f64 = 0.32;
/// Pontos locais da cabeça (esquerda, cima, frente; blocos): a pérola sob o queixo e a boca.
const PEARL_UP: f64 = -0.36 * SCALE;
const PEARL_FWD: f64 = 0.42 * SCALE;
const MOUTH_UP: f64 = -0.12 * SCALE;
const MOUTH_FWD: f64 = 0.74 * SCALE;
/// Altura do meio do corpo sobre o chão quando enrolado, e do osso da cabeça apoiada na cauda.
const COIL_BODY_UP: f64 = 0.1;
const COIL_HEAD_UP: f64 = 0.3;

// ================= voo =================

/// A hélice: graus por tick, raio e sua respiração, altura do meio sobre os pés e quanto sobe e desce (duas vezes por volta).
const HELIX_SPEED: f64 = 3.2;
const HELIX_RADIUS: f64 = 2.3;
const HELIX_WOBBLE: f64 = 0.3;
const HELIX_UP: f64 = 1.3;
const HELIX_RISE: f64 = 0.8;
/// A ondulação do corpo: amplitude para o lado e para cima (blocos), radianos por tick, radianos entre dois segmentos.
const WAVE_SIDE: f64 = 0.06;
const WAVE_UP: f64 = 0.05;
const WAVE_SPEED: f64 = 0.22;
const WAVE_STEP: f64 = 0.7;
/// Quanto a curvatura inclina o corpo, o máximo da inclinação e o ganho do looping (de barriga para fora).
const BANK: f64 = 0.85;
const MAX_BANK: f64 = 50.0;
const LOOP_BANK: f64 = 2.6;
/// O voo esticado ao correr para alcançar: altura sobre o lugar dele e o ritmo (blocos por tick) que começa e que termina.
const ESCORT_UP: f64 = 1.35;
const ESCORT_START: f64 = 0.26;
const ESCORT_END: f64 = 0.2;

// ================= descanso =================

/// Ticks parado antes de se enrolar; o deslizar para o anel (mais um atraso por segmento); o espreguiçar; um zZz a cada tanto.
const SLEEP_AFTER: i64 = 200;
const SETTLE_TICKS: i64 = 18;
const WAKE_TICKS: i64 = 24;
const ZZZ_EVERY: i64 = 160;
const SETTLE_STAGGER: f64 = 1.5;
/// O anel em volta dos pés: largo para livrar os pés, pequeno para os nove vãos fecharem o anel.
const COIL_RADIUS: f64 = 0.47;
/// Ticks de uma respiração enrolado e quanto o corpo incha.
const BREATH_TICKS: i64 = 50;
const BREATH: f64 = 0.04;
/// Enrolar nos pés do dono: ticks a mais por bloco a percorrer (até o teto), o passo dos primeiros ângulos tentados (graus),
/// as alturas em que o corpo precisa estar livre e o quanto o chão do anel pode diferir do chão do dono.
const SETTLE_PER_BLOCK: f64 = 5.0;
const SETTLE_MAX: i64 = 60;
const COIL_TURN: f64 = 30.0;
const COIL_CLEAR_LOW: f64 = 0.15;
const COIL_CLEAR_HIGH: f64 = 0.5;
const COIL_FLOOR_TOL: f64 = 0.55;
const PATH_STEP: f64 = 0.3;

// ================= reações =================

const JUMP_COOLDOWN: i64 = 120;
const HUG_COOLDOWN: i64 = 300;
const PEARL_COOLDOWN: i64 = 400;
const GREET_COOLDOWN: i64 = 60;
/// O looping: a ida, a volta; centro sobre os pés do dono, raio e inclinação do plano (nunca sobe na vertical).
const LOOP_IN: i64 = 6;
const LOOP_TICKS: i64 = 30;
const LOOP_UP: f64 = 1.9;
const LOOP_RADIUS: f64 = 1.6;
const LOOP_TILT: f64 = 30.0;
/// O abraço: ticks, raio, voltas, dos pés à cabeça (alturas sobre os pés).
const HUG_TICKS: i64 = 40;
const HUG_RADIUS: f64 = 0.9;
const HUG_TURNS: f64 = 1.5;
const HUG_FROM: f64 = 0.2;
const HUG_TO: f64 = 2.1;
/// A visita da pérola: ticks, a ida e a volta, e quão perto do centro da tela o dono precisa olhar (graus).
const PEARL_TICKS: i64 = 60;
const PEARL_OUT: i64 = 10;
const PEARL_BACK: i64 = 12;
const PEARL_ANGLE: f64 = 12.0;
/// O cumprimento: ticks e quando sai o anel de nuvem.
const GREET_TICKS: i64 = 30;
const GREET_BLOW: i64 = 8;
const PEARL_GLOW: u32 = 0x9FF5FF;
const CHERRY: u32 = 0xFFB7C5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Fly,
    Escort,
    Loop,
    Hug,
    Greet,
    Settle,
    Sleep,
    Wake,
}

pub struct Dragao {
    bone_head: usize,
    bone_pearl: usize,
    seg_bones: [usize; SEGMENTS],
    part_jaw: usize,
    part_pearl: usize,
    part_tuft: usize,
    whiskers: [usize; 2],
    fins: [usize; 3],
    legs: [usize; 2],
    mode: Mode,
    chain: motion::Chain,
    /// Os pontos desenhados da cabeça e dos segmentos (a corrente mais a ondulação), o giro e o roll de cada um.
    px: [f64; SEGMENTS],
    py: [f64; SEGMENTS],
    pz: [f64; SEGMENTS],
    yaws: [f64; SEGMENTS],
    pitches: [f64; SEGMENTS],
    rolls: [f64; SEGMENTS],
    head_yaw: f64,
    head_pitch: f64,
    /// Quando o modo começou; o quadro anterior e este (idades).
    since: i64,
    prev_frame: i64,
    frame: i64,
    frame_gap: i64,
    /// Ticks descansando (sem seguir o dono): se enrola depois de SLEEP_AFTER.
    rest_ticks: i64,
    /// A cabeça (onde a corrente é levada) e o movimento do ponto de partida ao ponto do modo.
    hx: f64,
    hy: f64,
    hz: f64,
    last_hx: f64,
    last_hy: f64,
    last_hz: f64,
    from_x: f64,
    from_y: f64,
    from_z: f64,
    arc: f64,
    blend_at: i64,
    blend_ticks: i64,
    /// O ângulo da hélice (graus, visto do âncora).
    angle: f64,
    goal_wave: f64,
    goal_bank: f64,
    goal_max_bank: f64,
    goal_jaw: f64,
    goal_head_pitch: f64,
    wave: f64,
    bank: f64,
    max_bank: f64,
    jaw: f64,
    head_pitch_add: f64,
    look: f64,
    size: f64,
    breath: f64,
    placed: bool,
    arrived_at: i64,
    /// A cabeça olha para os olhos do dono até esta idade.
    look_owner: bool,
    look_until: i64,
    loop_x: f64,
    loop_y: f64,
    loop_z: f64,
    loop_yaw: f64,
    loop_radius: f64,
    hug_from: f64,
    hover_x: f64,
    hover_y: f64,
    hover_z: f64,
    /// O anel: centro, chão, primeiro ângulo; de onde cada segmento começou a deslizar.
    coil_x: f64,
    coil_y: f64,
    coil_z: f64,
    coil_from: f64,
    wake_yaw: f64,
    settle_ticks: i64,
    slither_x: [f64; SEGMENTS],
    slither_y: [f64; SEGMENTS],
    slither_z: [f64; SEGMENTS],
    /// A visita da pérola (idade em que começou) e o giro dela.
    pearl_at: i64,
    pearl_spin: f64,
    pearl_lit: bool,
}

pub fn novo(b: &mut Base, rig: &mut Rig) -> Box<dyn Especie> {
    let bone_head = rig.bone("cabeca");
    let mut seg_bones = [bone_head; SEGMENTS];
    for (i, osso) in seg_bones.iter_mut().enumerate().skip(1) {
        *osso = rig.bone(&format!("seg{i}"));
    }
    // O espaço que a hélice precisa sobre o lugar dele.
    b.body_radius = 0.8;
    b.body_lift = 0.5;
    b.body_height = 2.2;
    Box::new(Dragao {
        bone_head,
        bone_pearl: rig.bone("perola"),
        seg_bones,
        part_jaw: rig.part("mandibula"),
        part_pearl: rig.part("perola"),
        part_tuft: rig.part("tufo"),
        whiskers: [rig.part("bigode_e"), rig.part("bigode_d")],
        fins: [rig.part("barbatana1"), rig.part("barbatana2"), rig.part("barbatana3")],
        legs: [rig.part("patas1"), rig.part("patas2")],
        mode: Mode::Fly,
        chain: motion::Chain::new(SEGMENTS, GAP, true, 0.0, 0.0, 0.0, 0.0),
        px: [0.0; SEGMENTS],
        py: [0.0; SEGMENTS],
        pz: [0.0; SEGMENTS],
        yaws: [0.0; SEGMENTS],
        pitches: [0.0; SEGMENTS],
        rolls: [0.0; SEGMENTS],
        head_yaw: 0.0,
        head_pitch: 0.0,
        since: 0,
        prev_frame: -1,
        frame: -1,
        frame_gap: ATUALIZA_A_CADA,
        rest_ticks: 0,
        hx: 0.0,
        hy: 0.0,
        hz: 0.0,
        last_hx: 0.0,
        last_hy: 0.0,
        last_hz: 0.0,
        from_x: 0.0,
        from_y: 0.0,
        from_z: 0.0,
        arc: 0.0,
        blend_at: 0,
        blend_ticks: 0,
        angle: 0.0,
        goal_wave: 1.0,
        goal_bank: BANK,
        goal_max_bank: MAX_BANK,
        goal_jaw: 0.0,
        goal_head_pitch: 0.0,
        wave: 1.0,
        bank: BANK,
        max_bank: MAX_BANK,
        jaw: 0.0,
        head_pitch_add: 0.0,
        look: 0.0,
        size: 1.0,
        breath: 0.0,
        placed: false,
        arrived_at: 0,
        look_owner: false,
        look_until: 0,
        loop_x: 0.0,
        loop_y: 0.0,
        loop_z: 0.0,
        loop_yaw: 0.0,
        loop_radius: LOOP_RADIUS,
        hug_from: 0.0,
        hover_x: 0.0,
        hover_y: 0.0,
        hover_z: 0.0,
        coil_x: 0.0,
        coil_y: 0.0,
        coil_z: 0.0,
        coil_from: 0.0,
        wake_yaw: 0.0,
        settle_ticks: SETTLE_TICKS,
        slither_x: [0.0; SEGMENTS],
        slither_y: [0.0; SEGMENTS],
        slither_z: [0.0; SEGMENTS],
        pearl_at: -1_000_000,
        pearl_spin: 0.0,
        pearl_lit: false,
    })
}

// ================= funções puras (testadas) =================

/// Um ponto da hélice a `angle` graus, a partir da âncora: [dx, dy, dz]. O raio respira três vezes por volta, a altura sobe duas.
fn helix(angle: f64, radius: f64, wobble: f64, up: f64, rise: f64) -> [f64; 3] {
    let a = angle.to_radians();
    let o = motion::orbit(0.0, 0.0, radius + wobble * (3.0 * a).sin(), angle);
    [o[0], up + rise * (2.0 * a).sin(), o[1]]
}

/// Um ponto do looping a `phi` graus do centro: 0 é à frente (ao longo de `yaw`), 90 no alto, 180 atrás; o plano se inclina
/// `tilt` graus para a esquerda para o dragão nunca subir na vertical (o yaw sempre quer dizer algo). [dx, dy, dz].
fn loop_point(phi: f64, yaw: f64, radius: f64, tilt: f64) -> [f64; 3] {
    let p = phi.to_radians();
    let (c, s) = (p.cos() * radius, p.sin() * radius);
    let fwd = motion::local(yaw, 0.0, 0.0, 0.0, 1.0);
    let left = motion::local(yaw, 0.0, 1.0, 0.0, 0.0);
    let t = tilt.to_radians();
    let (up, side) = (t.cos(), t.sin());
    [c * fwd[0] + s * side * left[0], s * up, c * fwd[2] + s * side * left[2]]
}

/// Um ponto do abraço no progresso `k` (0..1): uma espiral apertada subindo de `from` a `to` blocos sobre os pés. [dx, dy, dz].
fn hug_point(k: f64, start_angle: f64, radius: f64, turns: f64, from: f64, to: f64) -> [f64; 3] {
    let o = motion::orbit(0.0, 0.0, radius, start_angle + 360.0 * turns * k);
    [o[0], from + (to - from) * motion::smooth(k), o[1]]
}

/// Graus entre dois vizinhos do anel (a corda `gap` num círculo de `radius`).
fn coil_step(radius: f64, gap: f64) -> f64 {
    (2.0 * (gap / 2.0 / radius).min(1.0).asin()).to_degrees()
}

/// Onde o segmento `i` fica no anel, a partir do centro: [dx, dz].
fn coil(i: usize, from_angle: f64, radius: f64, gap: f64) -> [f64; 2] {
    motion::orbit(0.0, 0.0, radius, from_angle + i as f64 * coil_step(radius, gap))
}

/// Se o caminho de (x0, y0, z0) a (x1, y1, z1) está aberto: todo ponto amostrado a cada PATH_STEP blocos está livre
/// (o dragão nunca atravessa parede ou pilar para chegar aos pés do dono).
fn path_open(open: &dyn Fn(f64, f64, f64) -> bool, x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64) -> bool {
    let (dx, dy, dz) = (x1 - x0, y1 - y0, z1 - z0);
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    let n = ((len / PATH_STEP).ceil() as i64).max(1);
    for i in 0..=n {
        let k = i as f64 / n as f64;
        if !open(x0 + dx * k, y0 + dy * k, z0 + dz * k) {
            return false;
        }
    }
    true
}

/// Se o anel de centro (cx, cz) no chão de nível `y`, com o primeiro segmento no ângulo `from`, cabe no aberto: cada segmento
/// tem espaço para o corpo (livre a COIL_CLEAR_LOW e COIL_CLEAR_HIGH sobre o chão) e um chão embaixo a até COIL_FLOOR_TOL de `y`.
#[allow(clippy::too_many_arguments)]
fn coil_fits(open: &dyn Fn(f64, f64, f64) -> bool, floor: &dyn Fn(f64, f64) -> f64, cx: f64, y: f64, cz: f64, from: f64, radius: f64, gap: f64) -> bool {
    for i in 0..SEGMENTS {
        let d = coil(i, from, radius, gap);
        let (x, z) = (cx + d[0], cz + d[1]);
        let g = floor(x, z);
        if g.is_nan() || (g - y).abs() > COIL_FLOOR_TOL {
            return false;
        }
        if !open(x, y + COIL_CLEAR_LOW, z) || !open(x, y + COIL_CLEAR_HIGH, z) {
            return false;
        }
    }
    true
}

/// Ticks que o deslizar leva para cobrir `distance` blocos: o corpo nunca estala pelo vão.
fn settle_ticks_for(distance: f64) -> i64 {
    (SETTLE_TICKS + (distance * SETTLE_PER_BLOCK).round() as i64).min(SETTLE_MAX).max(SETTLE_TICKS)
}

/// O roll (graus, no sentido do Rig: positivo levanta o lado esquerdo) que vira um osso olhando para (yaw, pitch) para o "cima" dele
/// se inclinar para (ux, uy, uz). Com o cima do mundo mais um pouco da curvatura do corpo, o dragão inclina nas curvas e, no looping,
/// mantém a barriga para fora.
fn roll_for(yaw: f64, pitch: f64, ux: f64, uy: f64, uz: f64) -> f64 {
    let left = motion::local(yaw, pitch, 1.0, 0.0, 0.0);
    let up = motion::local(yaw, pitch, 0.0, 1.0, 0.0);
    let l = ux * left[0] + uy * left[1] + uz * left[2];
    let u = ux * up[0] + uy * up[1] + uz * up[2];
    if l.abs() < 1e-9 && u.abs() < 1e-9 {
        return 0.0;
    }
    (-l).atan2(u).to_degrees()
}

/// A ondulação do segmento `i` no tick `t`: [para o lado, para cima] em blocos (nada na cabeça, cheia a partir do terceiro segmento).
fn ripple(i: usize, t: f64, amount: f64) -> [f64; 2] {
    let env = (i as f64 / 3.0).min(1.0) * amount;
    let ph = t * WAVE_SPEED - i as f64 * WAVE_STEP;
    [ph.sin() * WAVE_SIDE * env, (ph * 0.8).cos() * WAVE_UP * env]
}

/// `value` andando uma fração `rate` até `goal`, parando nele quando perto (pose parada não manda nada).
fn toward(value: f64, goal: f64, rate: f64) -> f64 {
    let d = goal - value;
    if d.abs() < 0.02 { goal } else { value + d * rate }
}

fn toward_angle(value: f64, goal: f64, rate: f64) -> f64 {
    let d = motion::wrap(goal - value);
    if d.abs() < 0.1 { motion::wrap(goal) } else { motion::wrap(value + d * rate) }
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    lo.max(v.min(hi))
}

fn lerp(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

fn sq(v: f64) -> f64 {
    v * v
}

/// A forma curta do pedido de partícula: um só espalhamento nos três eixos, sem cor.
fn particula(b: &mut Base, tipo: Particula, x: f64, y: f64, z: f64, quantos: u32, espalha: f64, velocidade: f64) {
    b.particle(tipo, x, y, z, quantos, espalha, espalha, espalha, velocidade, 0);
}

// ================= vida =================

impl Dragao {
    fn busy(&self) -> bool {
        matches!(self.mode, Mode::Loop | Mode::Hug | Mode::Greet)
    }

    fn resting(&self) -> bool {
        matches!(self.mode, Mode::Settle | Mode::Sleep)
    }

    /// O que um quadro pede quando o modo não diz outra coisa: ondulando, inclinando nas curvas, boca fechada.
    fn defaults(&mut self) {
        self.goal_wave = 1.0;
        self.goal_bank = BANK;
        self.goal_max_bank = MAX_BANK;
        self.goal_jaw = 0.0;
        self.goal_head_pitch = 0.0;
    }

    fn helix_point(&self, b: &Base) -> [f64; 3] {
        let d = helix(self.angle, HELIX_RADIUS, HELIX_WOBBLE, HELIX_UP, HELIX_RISE);
        [b.ax + d[0], b.ay + d[1], b.az + d[2]]
    }

    // ================= modos =================

    /// De volta à hélice de onde a cabeça estiver: a hélice retoma no ângulo da própria cabeça em volta da âncora, então a volta é curta.
    fn start_fly(&mut self, b: &Base, t: i64, ticks: i64) {
        self.mode = Mode::Fly;
        self.since = t;
        self.angle = motion::yaw_to(self.hx - b.ax, self.hz - b.az);
        self.blend(t, ticks, 0.0);
    }

    /// A hélice em volta do próprio lugar; correr para alcançar vira o voo esticado, o dono parado muito tempo enrola no chão.
    fn fly(&mut self, b: &mut Base, m: &Mundo, t: i64) {
        self.angle = motion::wrap(self.angle + HELIX_SPEED * self.frame_gap as f64);
        let h = self.helix_point(b);
        self.move_to(t, h[0], h[1], h[2]);
        self.chain.lead(self.hx, self.hy, self.hz);
        if b.chance(0.25) {
            let i = SEGMENTS - 1;
            particula(b, Particula::Faisca, self.px[i], self.py[i], self.pz[i], 1, 0.05, 0.005);
        }
        if self.blending(t) {
            return;
        }
        if b.pet_speed >= ESCORT_START {
            self.start_escort(t);
        } else if self.rest_ticks >= SLEEP_AFTER && i64::from(b.idle_ticks) >= SLEEP_AFTER && b.on_ground {
            self.start_settle(b, m, t);
        }
    }

    fn start_escort(&mut self, t: i64) {
        self.mode = Mode::Escort;
        self.since = t;
        self.blend(t, 12, 0.2);
    }

    /// Esticado sobre o lugar enquanto corre para alcançar o dono, um rastro de vento atrás.
    fn escort(&mut self, b: &mut Base, t: i64) {
        self.move_to(t, b.ax, b.ay + ESCORT_UP + motion::bob(t as f64, 0.12, 40.0), b.az);
        self.chain.lead(self.hx, self.hy, self.hz);
        self.goal_wave = 0.45;
        let tail = SEGMENTS - 1;
        particula(b, Particula::Nuvem, self.px[tail], self.py[tail], self.pz[tail], 1, 0.04, 0.005);
        if b.chance(0.3) {
            particula(b, Particula::Nuvem, self.px[5], self.py[5], self.pz[5], 1, 0.1, 0.0);
        }
        if b.pet_speed < ESCORT_END {
            self.start_fly(b, t, 14);
        }
    }

    fn start_loop(&mut self, b: &Base, t: i64) {
        self.mode = Mode::Loop;
        self.since = t;
        self.loop_yaw = b.oyaw;
        self.loop_radius = LOOP_RADIUS;
        self.loop_x = b.ox;
        self.loop_y = b.oy + LOOP_UP;
        self.loop_z = b.oz;
        self.blend(t, LOOP_IN, 0.0);
    }

    /// O looping celeste em volta do dono: a ida, uma volta de barriga para fora com rastro de nuvem e estrelas, e de volta à hélice.
    fn looping(&mut self, b: &mut Base, m: &Mundo, t: i64) {
        let s = t - self.since;
        if s >= LOOP_IN + LOOP_TICKS {
            self.start_fly(b, t, 12);
            self.fly(b, m, t);
            return;
        }
        let phi = if s < LOOP_IN { 0.0 } else { 360.0 * (s - LOOP_IN) as f64 / LOOP_TICKS as f64 };
        let d = loop_point(phi, self.loop_yaw, self.loop_radius, LOOP_TILT);
        self.move_to(t, self.loop_x + d[0], self.loop_y + d[1], self.loop_z + d[2]);
        self.chain.lead(self.hx, self.hy, self.hz);
        if s < LOOP_IN {
            return;
        }
        self.goal_bank = LOOP_BANK;
        self.goal_max_bank = 180.0;
        self.goal_wave = 0.3;
        particula(b, Particula::Nuvem, self.hx, self.hy, self.hz, 2, 0.08, 0.01);
        particula(b, Particula::Faisca, self.px[3], self.py[3], self.pz[3], 1, 0.06, 0.01);
        particula(b, Particula::Faisca, self.px[7], self.py[7], self.pz[7], 1, 0.08, 0.01);
    }

    fn start_hug(&mut self, b: &Base, rig: &mut Rig, t: i64) {
        self.breath = 0.0;
        self.restore_pearl(rig);
        self.mode = Mode::Hug;
        self.since = t;
        self.hug_from = motion::yaw_to(self.hx - b.ox, self.hz - b.oz);
        self.blend(t, 6, 0.0);
    }

    /// O abraço de dragão: uma espiral apertada dos pés à cabeça (o corpo envolve o dono enquanto a cabeça sobe) e depois solta
    /// numa rajada de folhas de cerejeira.
    fn hugging(&mut self, b: &mut Base, m: &Mundo, t: i64) {
        let s = t - self.since;
        if s >= HUG_TICKS {
            let (cx, cy, cz) = (b.ox, b.oy + 1.2, b.oz);
            b.particle(Particula::Po, cx, cy, cz, 28, 0.6, 0.6, 0.6, 0.02, CHERRY);
            particula(b, Particula::Nuvem, cx, cy, cz, 10, 0.5, 0.02);
            b.emote("♥", 0xFF8FB1, 30, 0.55);
            self.start_fly(b, t, 16);
            self.fly(b, m, t);
            return;
        }
        let d = hug_point(s as f64 / HUG_TICKS as f64, self.hug_from, HUG_RADIUS, HUG_TURNS, HUG_FROM, HUG_TO);
        self.move_to(t, b.ox + d[0], b.oy + d[1], b.oz + d[2]);
        self.chain.lead(self.hx, self.hy, self.hz);
        self.goal_max_bank = 40.0;
        self.goal_wave = 0.2;
        if b.chance(0.4) {
            b.particle(Particula::Po, self.hx, self.hy, self.hz, 1, 0.1, 0.1, 0.1, 0.01, CHERRY);
        }
    }

    fn start_greet(&mut self, t: i64) {
        self.mode = Mode::Greet;
        self.since = t;
        self.hover_x = self.hx;
        self.hover_y = self.hy;
        self.hover_z = self.hz;
        self.blend(t, 4, 0.0);
        self.look_owner = true;
        self.look_until = t + GREET_TICKS;
    }

    /// Para no ar, vira a cabeça para o dono, sopra um anel de nuvem e o cumprimenta.
    fn greet(&mut self, b: &mut Base, m: &Mundo, t: i64) {
        let s = t - self.since;
        if s >= GREET_TICKS {
            self.look_owner = false;
            self.start_fly(b, t, 12);
            self.fly(b, m, t);
            return;
        }
        self.move_to(t, self.hover_x, self.hover_y + motion::bob(s as f64, 0.08, 24.0), self.hover_z);
        self.chain.lead(self.hx, self.hy, self.hz);
        self.goal_jaw = if s >= GREET_BLOW - 2 && s < GREET_BLOW + 10 { 30.0 } else { 0.0 };
        if !self.at(t, GREET_BLOW) {
            return;
        }
        let eye = b.dono.olho;
        let boca = self.head_point(0.0, MOUTH_UP, MOUTH_FWD);
        cloud_ring(b, boca[0], boca[1], boca[2], eye[0] - boca[0], eye[1] - boca[1], eye[2] - boca[2]);
        b.emote("✦", 0x46E6E0, 30, 0.55);
    }

    fn start_settle(&mut self, b: &Base, m: &Mundo, t: i64) {
        self.mode = Mode::Settle;
        self.since = t;
        for i in 0..SEGMENTS {
            self.slither_x[i] = self.chain.x[i];
            self.slither_y[i] = self.chain.y[i];
            self.slither_z[i] = self.chain.z[i];
        }
        if !self.coil_at_feet(b, m) {
            self.coil_x = b.ax;
            self.coil_z = b.az;
            self.coil_y = b.ground(m, b.ax, b.ay + 0.5, b.az, b.ay);
            self.coil_from = b.ayaw + 40.0;
        }
        let (dx, dz) = (self.coil_x - self.hx, self.coil_z - self.hz);
        self.settle_ticks = settle_ticks_for((dx * dx + dz * dz).sqrt());
    }

    /// Tenta se enrolar nos pés do dono (parado no chão): escolhe o primeiro ângulo do anel que cabe nos blocos em volta e cujo
    /// caminho de cada segmento está aberto. Falso (nada é gravado) quando nenhum serve; o dragão então se enrola onde descansa.
    fn coil_at_feet(&mut self, b: &Base, m: &Mundo) -> bool {
        if !b.on_ground || b.dono.voando {
            return false;
        }
        let g = m.chao(b.ox, b.oy + 0.5, b.oz, 6.0);
        if g.is_nan() || (g - b.oy).abs() > COIL_FLOOR_TOL {
            return false;
        }
        let floor = |x: f64, z: f64| m.chao(x, g + 0.6, z, 6.0);
        let open = |x: f64, y: f64, z: f64| m.livre(x, y, z);
        let mut turn = 0.0;
        while turn < 360.0 {
            let from = b.oyaw + 40.0 + turn;
            turn += COIL_TURN;
            if !coil_fits(&open, &floor, b.ox, g, b.oz, from, COIL_RADIUS, GAP) {
                continue;
            }
            if !self.way_open(&open, b.ox, g, b.oz, from) {
                continue;
            }
            self.coil_x = b.ox;
            self.coil_y = g;
            self.coil_z = b.oz;
            self.coil_from = from;
            return true;
        }
        false
    }

    /// Todo segmento do dragão tem um caminho reto aberto (um pouco acima do chão) até o seu ponto do anel.
    fn way_open(&self, open: &dyn Fn(f64, f64, f64) -> bool, cx: f64, y: f64, cz: f64, from: f64) -> bool {
        for i in 0..SEGMENTS {
            let d = coil(i, from, COIL_RADIUS, GAP);
            if !path_open(open, self.chain.x[i], self.chain.y[i], self.chain.z[i], cx + d[0], y + COIL_CLEAR_LOW, cz + d[1]) {
                return false;
            }
        }
        true
    }

    /// Onde o segmento `i` descansa no anel (a cabeça sobre a ponta da cauda).
    fn coil_point(&self, i: usize) -> [f64; 3] {
        let d = coil(i, self.coil_from, COIL_RADIUS, GAP);
        [self.coil_x + d[0], self.coil_y + if i == 0 { COIL_HEAD_UP } else { COIL_BODY_UP }, self.coil_z + d[1]]
    }

    /// Desliza para o anel, a cabeça primeiro e cada segmento um instante depois do anterior, em arco sobre o chão.
    fn settle(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        if self.owner_moved(b) {
            self.start_wake(b, rig, t);
            self.stretch(b, m, t);
            return;
        }
        let s = t - self.since;
        self.blend_ticks = 0;
        for i in 0..SEGMENTS {
            let k = motion::smooth((s as f64 - i as f64 * SETTLE_STAGGER) / self.settle_ticks as f64);
            let c = self.coil_point(i);
            self.chain.x[i] = lerp(self.slither_x[i], c[0], k);
            self.chain.y[i] = lerp(self.slither_y[i], c[1], k) + 0.25 * (PI * k).sin();
            self.chain.z[i] = lerp(self.slither_z[i], c[2], k);
        }
        self.hx = self.chain.x[0];
        self.hy = self.chain.y[0];
        self.hz = self.chain.z[0];
        self.goal_wave = 0.0;
        self.goal_bank = 0.0;
        self.goal_head_pitch = 14.0;
        if s as f64 >= self.settle_ticks as f64 + (SEGMENTS - 1) as f64 * SETTLE_STAGGER {
            self.mode = Mode::Sleep;
            self.since = t;
            b.emote("zZz", 0x9DB7FF, 40, 0.5);
        }
    }

    /// Enrolado nos pés do dono (ou no chão onde descansa, se eles estão bloqueados), respirando, a pérola brilhando devagar;
    /// qualquer passo do dono o acorda.
    fn sleep(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        if self.owner_moved(b) {
            self.start_wake(b, rig, t);
            self.stretch(b, m, t);
            return;
        }
        self.blend_ticks = 0;
        for i in 0..SEGMENTS {
            let c = self.coil_point(i);
            self.chain.x[i] = c[0];
            self.chain.y[i] = c[1];
            self.chain.z[i] = c[2];
        }
        self.hx = self.chain.x[0];
        self.hy = self.chain.y[0];
        self.hz = self.chain.z[0];
        self.goal_wave = 0.0;
        self.goal_bank = 0.0;
        self.goal_head_pitch = 14.0;
        self.breath = 0.5 - 0.5 * (TAU * (t - self.since) as f64 / BREATH_TICKS as f64).cos();
        rig.light(self.part_pearl, 9 + (6.0 * self.breath).round() as i32);
        self.pearl_lit = true;
        if b.cool("zzz", ZZZ_EVERY) {
            b.emote("zZz", 0x9DB7FF, 40, 0.5);
        }
    }

    /// O dono se mexeu (passo, corrida, pulo ou queda) ou o dragão tem de segui-lo de novo: hora de acordar.
    fn owner_moved(&self, b: &Base) -> bool {
        b.pet_walking || b.owner_speed > 0.03 || b.sprinting || !b.on_ground
    }

    fn start_wake(&mut self, b: &mut Base, rig: &mut Rig, t: i64) {
        self.mode = Mode::Wake;
        self.since = t;
        self.breath = 0.0;
        self.restore_pearl(rig);
        self.wake_yaw = motion::yaw_to(self.hx - self.coil_x, self.hz - self.coil_z);
        self.rest_ticks = 0;
        self.blend(t, 12, 0.0);
        particula(b, Particula::Nuvem, self.hx, self.hy, self.hz, 6, 0.2, 0.01);
    }

    /// O espreguiçar: a cabeça sobe do anel com um bocejo (o corpo se desenrola atrás) e decola de volta à hélice.
    fn stretch(&mut self, b: &mut Base, m: &Mundo, t: i64) {
        let s = t - self.since;
        if s >= WAKE_TICKS {
            self.start_fly(b, t, 18);
            self.fly(b, m, t);
            return;
        }
        let up = motion::local(self.wake_yaw, 0.0, 0.0, 0.75, 0.25);
        self.move_to(t, self.from_x + up[0], self.from_y + up[1], self.from_z + up[2]);
        self.chain.lead(self.hx, self.hy, self.hz);
        self.goal_wave = motion::smooth(s as f64 / WAKE_TICKS as f64);
        self.goal_bank = 0.0;
        self.goal_head_pitch = if s < 16 { -30.0 } else { 0.0 };
        self.goal_jaw = if (4..16).contains(&s) { 38.0 * motion::hump((s - 4) as f64, 12.0) } else { 0.0 };
    }

    // ================= a pérola =================

    fn pearl_out(&self, b: &Base) -> bool {
        b.age - self.pearl_at < PEARL_TICKS
    }

    /// Sob o queixo, girando devagar; na visita, flutua girando diante dos olhos do dono, brilhando, e volta.
    fn pearl(&mut self, b: &mut Base, rig: &mut Rig, t: i64) {
        let chin = self.head_point(0.0, PEARL_UP, PEARL_FWD);
        let s = t - self.pearl_at;
        let gap = self.frame_gap as f64;
        if s < 0 || s >= PEARL_TICKS {
            self.pearl_spin += 3.0 * gap;
            rig.pose(self.bone_pearl, chin[0], chin[1], chin[2], self.pearl_spin, 0.0).scale(self.bone_pearl, self.size);
            if s >= PEARL_TICKS && s < PEARL_TICKS + self.frame_gap {
                self.restore_pearl(rig);
            }
            return;
        }
        let eye = b.dono.olho;
        let ahead = motion::local(b.oyaw, 0.0, 0.0, 0.0, 1.1);
        let (fx, fy, fz) = (eye[0] + ahead[0], eye[1] - 0.2 + motion::bob(s as f64, 0.06, 30.0), eye[2] + ahead[2]);
        let k = motion::smooth(s as f64 / PEARL_OUT as f64) * (1.0 - motion::smooth((s - (PEARL_TICKS - PEARL_BACK)) as f64 / PEARL_BACK as f64));
        self.pearl_spin += 18.0 * gap;
        rig.pose(self.bone_pearl, lerp(chin[0], fx, k), lerp(chin[1], fy, k), lerp(chin[2], fz, k), self.pearl_spin, 0.0).scale(self.bone_pearl, 1.0 + 0.25 * k);
        rig.light(self.part_pearl, 15);
        rig.glow(self.part_pearl, Some(PEARL_GLOW));
        self.pearl_lit = true;
        if b.chance(0.35) {
            particula(b, Particula::Faisca, rig.x(self.bone_pearl), rig.y(self.bone_pearl), rig.z(self.bone_pearl), 1, 0.08, 0.005);
        }
    }

    fn restore_pearl(&mut self, rig: &mut Rig) {
        if !self.pearl_lit {
            return;
        }
        self.pearl_lit = false;
        let luz = i32::from(rig.model.parts[self.part_pearl].light);
        rig.light(self.part_pearl, luz);
        rig.glow(self.part_pearl, None);
    }

    // ================= desenho =================

    fn blend(&mut self, t: i64, ticks: i64, arc_height: f64) {
        self.from_x = self.hx;
        self.from_y = self.hy;
        self.from_z = self.hz;
        self.blend_at = t;
        self.blend_ticks = ticks;
        self.arc = arc_height;
    }

    fn blending(&self, t: i64) -> bool {
        self.blend_ticks > 0 && t - self.blend_at < self.blend_ticks
    }

    /// Põe a cabeça no ponto do modo, suavizando do ponto de partida enquanto o blend dura (em arco de `arc` para cima).
    fn move_to(&mut self, t: i64, tx: f64, ty: f64, tz: f64) {
        if !self.blending(t) {
            self.hx = tx;
            self.hy = ty;
            self.hz = tz;
            return;
        }
        let k = ((t - self.blend_at) as f64 / self.blend_ticks as f64).max(0.0);
        let s = motion::smooth(k);
        self.hx = self.from_x + (tx - self.from_x) * s;
        self.hy = self.from_y + (ty - self.from_y) * s + self.arc * (PI * k).sin();
        self.hz = self.from_z + (tz - self.from_z) * s;
    }

    /// Este quadro cruzou `mark` ticks do modo (uma vez, qualquer que seja a taxa de quadros).
    fn at(&self, t: i64, mark: i64) -> bool {
        self.prev_frame - self.since < mark && t - self.since >= mark
    }

    /// Um ponto local da cabeça (esquerda, cima, frente) no mundo, com o roll e o tamanho dela: a pérola, a boca.
    fn head_point(&self, left: f64, up: f64, fwd: f64) -> [f64; 3] {
        let r = self.rolls[0].to_radians();
        let (s, c) = r.sin_cos();
        let (l, u) = (left * self.size, up * self.size);
        let d = motion::local(self.head_yaw, self.head_pitch, l * c - u * s, l * s + u * c, fwd * self.size);
        [self.px[0] + d[0], self.py[0] + d[1], self.pz[0] + d[2]]
    }

    /// Para onde a cabeça olha, ou nada: os olhos do dono; solta quando acaba.
    fn look_target(&mut self, b: &Base) -> Option<[f64; 3]> {
        if b.age >= self.look_until {
            self.look_owner = false;
            return None;
        }
        if self.look_owner { Some(b.dono.olho) } else { None }
    }

    /// Escreve o quadro: a corrente mais a ondulação, cada segmento virado ao longo do corpo e inclinado pela curvatura, a cabeça
    /// (olhando em volta), e depois mandíbula, bigodes, barbatanas, patas, tufo da cauda e pérola.
    fn pose(&mut self, b: &mut Base, rig: &mut Rig, t: i64, gap: i64) {
        self.wave = toward(self.wave, self.goal_wave, 0.2);
        self.bank = toward(self.bank, self.goal_bank, 0.25);
        self.max_bank = toward(self.max_bank, self.goal_max_bank, 0.3);
        let tf = t as f64;
        for i in 0..SEGMENTS {
            let w = ripple(i, tf, self.wave);
            let side = motion::local(self.chain.yaw(i), 0.0, w[0], 0.0, 0.0);
            self.px[i] = self.chain.x[i] + side[0];
            self.py[i] = self.chain.y[i] + w[1];
            self.pz[i] = self.chain.z[i] + side[2];
        }
        for i in 0..SEGMENTS {
            let (from, to) = if i == 0 { (1, 0) } else { (i, i - 1) };
            let (dx, dy, dz) = (self.px[to] - self.px[from], self.py[to] - self.py[from], self.pz[to] - self.pz[from]);
            self.yaws[i] = motion::yaw_to(dx, dz);
            self.pitches[i] = motion::pitch_to(dx, dy, dz);
            let j = i.clamp(1, SEGMENTS - 2);
            let k = self.bank / (GAP * GAP);
            let cx = (self.px[j - 1] + self.px[j + 1] - 2.0 * self.px[j]) * k;
            let cy = (self.py[j - 1] + self.py[j + 1] - 2.0 * self.py[j]) * k;
            let cz = (self.pz[j - 1] + self.pz[j + 1] - 2.0 * self.pz[j]) * k;
            let want = clamp(roll_for(self.yaws[i], self.pitches[i], cx, 1.0 + cy, cz), -self.max_bank, self.max_bank);
            self.rolls[i] = toward_angle(self.rolls[i], want, 0.5);
        }
        let target = self.look_target(b);
        self.look = toward(self.look, if target.is_some() { 1.0 } else { 0.0 }, 0.35);
        let mut hy0 = self.yaws[0];
        let mut hp0 = self.pitches[0];
        self.head_pitch_add = toward(self.head_pitch_add, self.goal_head_pitch, 0.3);
        if let Some(tg) = target {
            let (dx, dy, dz) = (tg[0] - self.px[0], tg[1] - self.py[0], tg[2] - self.pz[0]);
            let ly = hy0 + clamp(motion::wrap(motion::yaw_to(dx, dz) - hy0), -110.0, 110.0);
            let lp = clamp(motion::pitch_to(dx, dy, dz), -60.0, 60.0);
            hy0 = motion::wrap(hy0 + motion::wrap(ly - hy0) * self.look);
            hp0 = lerp(hp0, lp, self.look);
        }
        self.head_yaw = hy0;
        self.head_pitch = clamp(hp0 + self.head_pitch_add, -85.0, 85.0);
        let swell = 1.0 + BREATH * self.breath;
        rig.pose(self.bone_head, self.px[0], self.py[0], self.pz[0], self.head_yaw, self.head_pitch)
            .roll(self.bone_head, self.rolls[0] * (1.0 - 0.6 * self.look))
            .scale(self.bone_head, self.size);
        for i in 1..SEGMENTS {
            rig.pose(self.seg_bones[i], self.px[i], self.py[i], self.pz[i], self.yaws[i], self.pitches[i])
                .roll(self.seg_bones[i], self.rolls[i])
                .scale(self.seg_bones[i], self.size * swell);
        }

        self.jaw = toward(self.jaw, self.goal_jaw, 0.45);
        rig.turn(self.part_jaw, self.jaw, 0.0, 0.0);
        let speed = (sq(self.hx - self.last_hx) + sq(self.hy - self.last_hy) + sq(self.hz - self.last_hz)).sqrt() / gap.max(1) as f64;
        let trail = clamp(speed * 45.0, 0.0, 20.0);
        let sway = 9.0 * (tf * 0.21).sin();
        let lift = 6.0 * (tf * 0.17).sin();
        rig.turn(self.whiskers[0], lift, sway + trail, 0.0).turn(self.whiskers[1], lift, -(tf * 0.21 + 0.6).sin() * 9.0 - trail, 0.0);
        let coiled = matches!(self.mode, Mode::Sleep | Mode::Settle);
        for k in 0..self.fins.len() {
            rig.turn(self.fins[k], 0.0, 0.0, if coiled { 0.0 } else { 7.0 * (tf * 0.2 - k as f64).sin() });
        }
        for k in 0..self.legs.len() {
            rig.turn(self.legs[k], if coiled { 0.0 } else { 22.0 * (tf * 0.3 + k as f64 * PI).sin() }, 0.0, 0.0);
        }
        rig.turn(self.part_tuft, 0.0, if coiled { 6.0 * (tf * 0.05).sin() } else { 18.0 * (tf * 0.25).sin() }, 0.0);
        self.pearl(b, rig, t);
    }
}

/// Um anel de baforadas de nuvem soprado de (x, y, z) ao longo de (dx, dy, dz). O motor não tem partícula direcional (contagem 0),
/// então cada baforada nasce no anel de raio 0,12 e se espalha sozinha.
fn cloud_ring(b: &mut Base, x: f64, y: f64, z: f64, dx: f64, dy: f64, dz: f64) {
    let d = (dx * dx + dy * dy + dz * dz).sqrt();
    if d < 1e-6 {
        return;
    }
    let (dx, dy, dz) = (dx / d, dy / d, dz / d);
    // Dois eixos atravessando o sopro: a = d x cima (ou x quando sopra reto para cima/baixo), b = a x d.
    let (mut ax1, ay1, mut az1) = (-dz, 0.0, dx);
    let mut la = ax1.hypot(az1);
    if la < 1e-3 {
        ax1 = 1.0;
        az1 = 0.0;
        la = 1.0;
    }
    ax1 /= la;
    az1 /= la;
    let bx = ay1 * dz - az1 * dy;
    let by = az1 * dx - ax1 * dz;
    let bz = ax1 * dy - ay1 * dx;
    let n = 16;
    for k in 0..n {
        let th = k as f64 * TAU / n as f64;
        let (s, c) = th.sin_cos();
        let (rx, ry, rz) = (ax1 * c + bx * s, ay1 * c + by * s, az1 * c + bz * s);
        particula(b, Particula::Nuvem, x + rx * 0.12, y + ry * 0.12, z + rz * 0.12, 1, 0.0, 0.09);
    }
}

impl Especie for Dragao {
    fn place(&mut self, b: &mut Base, rig: &mut Rig, _m: &Mundo) {
        self.angle = motion::wrap(b.ayaw + 120.0);
        let h = self.helix_point(b);
        self.hx = h[0];
        self.hy = h[1];
        self.hz = h[2];
        self.last_hx = h[0];
        self.last_hy = h[1];
        self.last_hz = h[2];
        self.chain.reset(self.hx, self.hy, self.hz, self.angle + 90.0);
        self.rolls = [0.0; SEGMENTS];
        self.mode = Mode::Fly;
        self.since = b.age;
        self.blend_ticks = 0;
        self.look_owner = false;
        self.pearl_at = -1_000_000;
        self.restore_pearl(rig);
        self.wave = 1.0;
        self.bank = BANK;
        self.max_bank = MAX_BANK;
        self.jaw = 0.0;
        self.head_pitch_add = 0.0;
        self.look = 0.0;
        self.breath = 0.0;
        if !self.placed {
            self.placed = true;
            self.arrived_at = b.age;
            self.size = 0.2;
        } else {
            self.size = 1.0;
        }
        self.defaults();
        let t = b.age;
        self.pose(b, rig, t, ATUALIZA_A_CADA);
    }

    fn on_arrive(&mut self, b: &mut Base, _rig: &mut Rig) {
        particula(b, Particula::Nuvem, self.hx, self.hy, self.hz, 18, 0.35, 0.02);
        particula(b, Particula::Faisca, self.hx, self.hy, self.hz, 8, 0.3, 0.03);
    }

    fn animate(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        self.prev_frame = self.frame;
        self.frame = t;
        self.frame_gap = if self.prev_frame < 0 { ATUALIZA_A_CADA } else { (t - self.prev_frame).clamp(1, 20) };
        self.rest_ticks = if b.pet_walking || self.mode == Mode::Escort { 0 } else { self.rest_ticks + self.frame_gap };
        self.last_hx = self.hx;
        self.last_hy = self.hy;
        self.last_hz = self.hz;
        self.defaults();
        match self.mode {
            Mode::Fly => self.fly(b, m, t),
            Mode::Escort => self.escort(b, t),
            Mode::Loop => self.looping(b, m, t),
            Mode::Hug => self.hugging(b, m, t),
            Mode::Greet => self.greet(b, m, t),
            Mode::Settle => self.settle(b, rig, m, t),
            Mode::Sleep => self.sleep(b, rig, m, t),
            Mode::Wake => self.stretch(b, m, t),
        }
        let desde = b.age - self.arrived_at;
        self.size = if desde < 10 { 0.2 + 0.8 * motion::smooth(desde as f64 / 10.0) } else { 1.0 };
        let gap = self.frame_gap;
        self.pose(b, rig, t, gap);
    }

    fn on_jump(&mut self, b: &mut Base, rig: &mut Rig, _m: &Mundo) {
        let t = b.age + 1;
        if self.resting() {
            self.start_wake(b, rig, t);
            return;
        }
        if self.busy() || self.mode == Mode::Wake {
            return;
        }
        if b.cool("looping", JUMP_COOLDOWN) {
            self.start_loop(b, t);
        }
    }

    fn on_sneak(&mut self, b: &mut Base, rig: &mut Rig, down: bool) {
        if !down {
            return;
        }
        let t = b.age + 1;
        if b.double_sneak() {
            if self.busy() || !b.cool("abraco", HUG_COOLDOWN) {
                return;
            }
            self.start_hug(b, rig, t);
            return;
        }
        if self.pearl_out(b) || self.resting() || self.mode == Mode::Wake {
            return;
        }
        let (px, py, pz) = (rig.x(self.bone_pearl), rig.y(self.bone_pearl), rig.z(self.bone_pearl));
        if b.owner_looks_at(px, py, pz, PEARL_ANGLE) && b.cool("perola", PEARL_COOLDOWN) {
            self.pearl_at = t;
        }
    }

    /// Os dois cliques fazem o cumprimento (o do Java: parar, olhar para quem clicou, soprar o anel); o dono é o único que clica.
    fn on_click(&mut self, b: &mut Base, rig: &mut Rig, _left: bool) {
        if self.busy() || self.mode == Mode::Wake {
            return;
        }
        if !b.cool("cumprimento", GREET_COOLDOWN) {
            return;
        }
        let t = b.age + 1;
        if self.resting() {
            self.start_wake(b, rig, t);
            return;
        }
        self.start_greet(t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helice_respira_no_raio_e_sobe_duas_vezes_por_volta() {
        let (mut tops, mut last, mut before) = (0, f64::NAN, f64::NAN);
        for i in 0..=720 {
            let a = i as f64 * 0.5;
            let p = helix(a, HELIX_RADIUS, HELIX_WOBBLE, HELIX_UP, HELIX_RISE);
            let flat = p[0].hypot(p[2]);
            assert!(flat >= HELIX_RADIUS - HELIX_WOBBLE - 1e-9 && flat <= HELIX_RADIUS + HELIX_WOBBLE + 1e-9, "raio {flat}");
            assert!(p[1] >= HELIX_UP - HELIX_RISE - 1e-9 && p[1] <= HELIX_UP + HELIX_RISE + 1e-9);
            assert!(motion::wrap(motion::yaw_to(p[0], p[2]) - a).abs() < 1e-6, "o ângulo é o yaw visto da âncora");
            if !before.is_nan() && last > before && last > p[1] {
                tops += 1;
            }
            before = last;
            last = p[1];
        }
        assert_eq!(tops, 2);
        let (u, v) = (helix(37.0, HELIX_RADIUS, HELIX_WOBBLE, HELIX_UP, HELIX_RISE), helix(397.0, HELIX_RADIUS, HELIX_WOBBLE, HELIX_UP, HELIX_RISE));
        assert!((0..3).all(|k| (u[k] - v[k]).abs() < 1e-9), "uma volta fecha em si");
        let arco = (HELIX_SPEED * ATUALIZA_A_CADA as f64).to_radians() * (HELIX_RADIUS + HELIX_WOBBLE);
        assert!(arco < GAP, "por quadro a cabeça anda menos que um segmento: {arco}");
    }

    #[test]
    fn looping_fecha_o_circulo_e_nunca_sobe_na_vertical() {
        for yaw in [0.0, 90.0, -135.0, 200.0] {
            let (r, tilt) = (LOOP_RADIUS, LOOP_TILT);
            let ahead = motion::local(yaw, 0.0, 0.0, 0.0, r);
            let start = loop_point(0.0, yaw, r, tilt);
            assert!((start[0] - ahead[0]).abs() < 1e-9 && start[1].abs() < 1e-9 && (start[2] - ahead[2]).abs() < 1e-9);
            let fim = loop_point(360.0, yaw, r, tilt);
            assert!((0..3).all(|k| (start[k] - fim[k]).abs() < 1e-9), "fecha onde começou");
            let top = loop_point(90.0, yaw, r, tilt);
            assert!((top[1] - r * tilt.to_radians().cos()).abs() < 1e-9);
            for i in (0..360).step_by(3) {
                let (a, c) = (loop_point(i as f64, yaw, r, tilt), loop_point(i as f64 + 1.0, yaw, r, tilt));
                assert!(((a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt() - r).abs() < 1e-9, "círculo de raio {r}");
                let pitch = motion::pitch_to(c[0] - a[0], c[1] - a[1], c[2] - a[2]);
                assert!(pitch.abs() <= 90.0 - tilt + 0.6, "o plano inclinado nunca sobe na vertical: {pitch}");
            }
        }
    }

    #[test]
    fn abraco_sobe_dos_pes_a_cabeca_junto_do_dono() {
        let (from, to, r) = (HUG_FROM, HUG_TO, HUG_RADIUS);
        let ini = hug_point(0.0, 40.0, r, HUG_TURNS, from, to);
        let fim = hug_point(1.0, 40.0, r, HUG_TURNS, from, to);
        assert!((ini[1] - from).abs() < 1e-9 && (fim[1] - to).abs() < 1e-9);
        let o = motion::orbit(0.0, 0.0, r, 40.0);
        assert!((o[0] - ini[0]).abs() < 1e-9 && (o[1] - ini[2]).abs() < 1e-9);
        let mut ultimo = -1.0;
        for i in 0..=40 {
            let p = hug_point(i as f64 / 40.0, 40.0, r, HUG_TURNS, from, to);
            assert!((p[0].hypot(p[2]) - r).abs() < 1e-9, "bem junto do dono");
            assert!(p[1] >= ultimo, "só sobe");
            ultimo = p[1];
        }
    }

    #[test]
    fn roll_vira_o_dorso_para_o_cima_pedido() {
        assert!(roll_for(57.0, 0.0, 0.0, 1.0, 0.0).abs() < 1e-9, "em linha reta, sem inclinação");
        assert!(roll_for(0.0, 0.0, 1.0, 1.0, 0.0) < 0.0, "dorso para a esquerda abaixa o lado esquerdo (roll negativo)");
        // No alto do looping o ganho vence o "para cima" do mundo: de cabeça para baixo.
        let curva = 1.0 / LOOP_RADIUS * LOOP_BANK;
        assert!(curva > 1.0);
        assert!((roll_for(180.0, 0.0, 0.0, 1.0 - curva, 0.0).abs() - 180.0).abs() < 1e-9);
        assert!(roll_for(10.0, 20.0, 0.0, 0.0, 0.0).abs() < 1e-9, "sem 'cima' pedido, sem roll");
    }

    #[test]
    fn anel_cabe_so_em_chao_livre_e_o_caminho_nao_atravessa_parede() {
        let (r, gap) = (COIL_RADIUS, GAP);
        let ar = |_x: f64, _y: f64, _z: f64| true;
        let plano = |_x: f64, _z: f64| 64.0;
        assert!(coil_fits(&ar, &plano, 10.0, 64.0, 20.0, 25.0, r, gap), "chão plano e livre cabe");
        let parede = |x: f64, _y: f64, _z: f64| x < 10.2;
        assert!(!coil_fits(&parede, &plano, 10.0, 64.0, 20.0, 25.0, r, gap), "parede dentro do anel");
        let buraco = |x: f64, _z: f64| if x > 10.3 { 62.0 } else { 64.0 };
        assert!(!coil_fits(&ar, &buraco, 10.0, 64.0, 20.0, 25.0, r, gap), "sem chão sob parte do anel");
        let nada = |_x: f64, _z: f64| f64::NAN;
        assert!(!coil_fits(&ar, &nada, 10.0, 64.0, 20.0, 25.0, r, gap), "sem chão nenhum");
        let degrau = |x: f64, _z: f64| if x > 10.0 { 64.5 } else { 64.0 };
        assert!(coil_fits(&ar, &degrau, 10.0, 64.0, 20.0, 25.0, r, gap), "meio bloco de degrau cabe");
        let teto = |_x: f64, y: f64, _z: f64| y < 64.4;
        assert!(!coil_fits(&teto, &plano, 10.0, 64.0, 20.0, 25.0, r, gap), "teto baixo");
        assert!(path_open(&ar, 0.0, 66.0, 0.0, 3.0, 64.2, 1.0));
        let fina = |x: f64, _y: f64, _z: f64| !(1.4..=1.8).contains(&x);
        assert!(!path_open(&fina, 0.0, 66.0, 0.0, 3.0, 64.2, 0.0), "parede no meio do caminho");
        assert!(path_open(&fina, 0.0, 66.0, 0.0, 1.0, 64.2, 0.0), "a parede fica depois do destino");
        assert!(path_open(&ar, 2.0, 64.0, 2.0, 2.0, 64.0, 2.0), "origem igual ao destino");
        let tudo_bloqueado = |_x: f64, _y: f64, _z: f64| false;
        assert!(!path_open(&tudo_bloqueado, 0.0, 66.0, 0.0, 0.0, 66.0, 0.0));
    }

    #[test]
    fn deslizar_demora_mais_de_longe_com_teto_e_a_onda_deixa_a_cabeca_quieta() {
        assert_eq!(settle_ticks_for(0.0), SETTLE_TICKS);
        assert!(settle_ticks_for(3.0) > settle_ticks_for(1.0));
        assert_eq!(settle_ticks_for(100.0), SETTLE_MAX);
        for t in (0..200).step_by(7) {
            assert_eq!(ripple(0, t as f64, 1.0), [0.0, 0.0], "a cabeça segue a trajetória exata");
            for i in 1..SEGMENTS {
                let w = ripple(i, t as f64, 1.0);
                assert!(w[0].abs() <= WAVE_SIDE * (i as f64 / 3.0).min(1.0) + 1e-9 && w[1].abs() <= WAVE_UP + 1e-9);
                assert_eq!(ripple(i, t as f64, 0.0), [0.0, 0.0], "dormindo, sem ondulação");
            }
        }
        assert_ne!(ripple(5, 10.0, 1.0)[0], ripple(6, 10.0, 1.0)[0], "a onda corre pelo corpo");
        assert!((coil_step(COIL_RADIUS, GAP) - 2.0 * (GAP / 2.0 / COIL_RADIUS).asin().to_degrees()).abs() < 1e-9);
    }
}
