//! Baiacu Balão: um baiacu amarelo que flutua como balão de gás, preso à mão direita do dono por uma cordinha
//! elástica, com o balanço e o atraso de um balão de verdade. Agachar: se assusta e infla cheio de espinhos;
//! pular: puxão para cima e volta quicando; clique direito: bolhas e uma volta completa em torno da mão;
//! clique esquerdo: "boing", infla e quica para longe do dono. Parado por 10 s, boia calmo soprando bolhinhas.

use crate::pets::base::{Base, Particula, ATUALIZA_A_CADA};
use crate::pets::motion;
use crate::pets::mundo::Mundo;
use crate::pets::rig::Rig;
use crate::pets::Especie;

/// A corda: comprimento em blocos, quanto cede quando puxada e os segmentos.
const ROPE: f64 = 1.95;
const GIVE: f64 = 0.6;
const SEGMENTS: usize = 5;
/// A corda elástica além do comprimento: puxão de volta (por tick²) e amortecimento (por tick).
const ROPE_K: f64 = 0.1;
const ROPE_C: f64 = 0.15;
/// Onde o dono segura: mão direita (esquerda, cima, frente dos pés), mais baixa agachado.
const HAND_LEFT: f64 = -0.35;
const HAND_UP: f64 = 1.0;
const HAND_FWD: f64 = 0.2;
const SNEAK_DROP: f64 = 0.3;
/// O balão: mola até o ponto dele, arrasto do ar, arrasto extra de movimento vertical rápido e quanto o ponto passa da corda.
const SPRING: f64 = 0.012;
const DRAG: f64 = 0.08;
const VERTICAL_DRAG: f64 = 0.5;
const LIFT: f64 = 0.3;
/// A deriva lenta do ponto (blocos), acordado e calmo, e os períodos (ticks).
const SWAY: f64 = 0.2;
const SWAY_CALM: f64 = 0.1;
const SWAY_X: f64 = 97.0;
const SWAY_Z: f64 = 131.0;
/// Inflado: a escala e a mola dela (por tick², por tick), que passa um pouco, como borracha.
const PUFF: f64 = 1.7;
const PUFF_K: f64 = 0.22;
const PUFF_C: f64 = 0.42;
/// O pulo do dono: o chute para cima do balão (blocos por tick).
const JUMP_KICK: f64 = 0.17;
/// O "boing": o empurrão para longe e para cima (blocos por tick) e os ticks inflado.
const BOING_PUSH: f64 = 0.42;
const BOING_UP: f64 = 0.12;
const BOING_TICKS: i64 = 34;
/// A volta em torno da mão: ticks, altura (graus acima da mão) e a mola mais dura que o mantém no círculo.
const LOOP_TICKS: i64 = 36;
const LOOP_ELEVATION: f64 = 48.0;
const LOOP_SPRING: f64 = 0.05;
const LOOP_DRAG: f64 = 0.22;
/// Ticks sem se mexer nem brincar até ficar calmo (olhos meio fechados, bolhas).
const CALM_AFTER: i64 = 200;
/// Maior inclinação do corpo ao longo da corda (graus) e os passos que evitam reenviar mudanças minúsculas.
const MAX_TILT: f64 = 40.0;
const ROLL_STEP: f64 = 2.0;
const SCALE_STEP: f64 = 0.01;
/// O meio da corda: mola e amortecimento (por tick) e o quanto pode arquear da reta (fração do comprimento).
const MID_K: f64 = 0.16;
const MID_C: f64 = 0.45;
const MAX_BOW: f64 = 0.5;
/// Uma mão a mais que isto (blocos) do quadro anterior foi teleportada: recomeça. Intervalo maior entre quadros (ticks) é cortado.
const SNAP: f64 = 6.0;
const MAX_STEP: i64 = 20;
/// Os emotes: assustado e feliz.
const SCARED_RGB: u32 = 0xFFD93D;
const HAPPY_RGB: u32 = 0xFF8FB1;
const TAU: f64 = std::f64::consts::PI * 2.0;

/// Um ponto com inércia (blocos, blocos por tick): mola amortecida até um alvo e corda elástica que o segura.
#[derive(Clone, Copy, Default)]
struct Spring {
    x: f64,
    y: f64,
    z: f64,
    vx: f64,
    vy: f64,
    vz: f64,
}

impl Spring {
    fn set(&mut self, x: f64, y: f64, z: f64) {
        *self = Spring { x, y, z, ..Spring::default() };
    }

    /// {dt} ticks até (gx, gy, gz): mola k (por tick²), arrasto c (por tick) e cy2 (por bloco) contra movimento vertical rápido.
    #[allow(clippy::too_many_arguments)]
    fn pull(&mut self, dt: f64, gx: f64, gy: f64, gz: f64, k: f64, c: f64, cy2: f64) {
        self.vx += (k * (gx - self.x) - c * self.vx) * dt;
        self.vy += (k * (gy - self.y) - c * self.vy - cy2 * self.vy.abs() * self.vy) * dt;
        self.vz += (k * (gz - self.z) - c * self.vz) * dt;
        self.x += self.vx * dt;
        self.y += self.vy * dt;
        self.z += self.vz * dt;
    }

    /// Como pull, com o amortecimento medido contra um alvo que anda a (gvx, gvy, gvz): sem atraso atrás de um alvo constante, balança quando ele acelera ou para.
    #[allow(clippy::too_many_arguments)]
    fn chase(&mut self, dt: f64, gx: f64, gy: f64, gz: f64, gvx: f64, gvy: f64, gvz: f64, k: f64, c: f64) {
        self.vx += (k * (gx - self.x) - c * (self.vx - gvx)) * dt;
        self.vy += (k * (gy - self.y) - c * (self.vy - gvy)) * dt;
        self.vz += (k * (gz - self.z) - c * (self.vz - gvz)) * dt;
        self.x += self.vx * dt;
        self.y += self.vy * dt;
        self.z += self.vz * dt;
    }

    /// A corda saindo de (hx, hy, hz), que anda a (hvx, hvy, hvz): solta até length, elástica além (k por tick², c por tick),
    /// nunca maior que length + give. Só puxa (corda não empurra). Devolve quanto o ponto passou de length.
    #[allow(clippy::too_many_arguments)]
    fn tie(&mut self, h: [f64; 3], hv: [f64; 3], length: f64, give: f64, k: f64, c: f64) -> f64 {
        let (dx, dy, dz) = (self.x - h[0], self.y - h[1], self.z - h[2]);
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        if d <= length || d < 1e-9 {
            return 0.0;
        }
        let (nx, ny, nz) = (dx / d, dy / d, dz / d);
        let rel = (self.vx - hv[0]) * nx + (self.vy - hv[1]) * ny + (self.vz - hv[2]) * nz;
        let pull = -(k * (d - length) + c * rel);
        if pull < 0.0 {
            self.vx += pull * nx;
            self.vy += pull * ny;
            self.vz += pull * nz;
        }
        if d > length + give {
            let most = length + give;
            self.x = h[0] + nx * most;
            self.y = h[1] + ny * most;
            self.z = h[2] + nz * most;
            let out = (self.vx - hv[0]) * nx + (self.vy - hv[1]) * ny + (self.vz - hv[2]) * nz;
            if out > 0.0 {
                self.vx -= out * nx;
                self.vy -= out * ny;
                self.vz -= out * nz;
            }
        }
        d - length
    }
}

fn clamp_abs(v: f64, max: f64) -> f64 {
    v.max(-max).min(max)
}

/// {v} em passos de {step}: mudanças minúsculas não são reenviadas.
fn round_to(v: f64, step: f64) -> f64 {
    (v / step + 0.5).floor() * step
}

/// Quanto o meio de uma corda de comprimento length pende da reta quando as pontas estão a distance (0 quando esticada).
fn slack(distance: f64, length: f64) -> f64 {
    if length <= 0.0 || distance >= length {
        return 0.0;
    }
    let d = distance.max(0.0);
    0.43 * (length * length - d * d).sqrt()
}

/// O ponto t (0..1) da curva de A até B passando por M no meio: Bézier quadrática com controle 2M - (A + B) / 2.
fn curve(a: [f64; 3], m: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    let u = 1.0 - t;
    let mut out = [0.0; 3];
    for i in 0..3 {
        let c = 2.0 * m[i] - (a[i] + b[i]) / 2.0;
        out[i] = u * u * a[i] + 2.0 * u * t * c + t * t * b[i];
    }
    out
}

/// O yaw e o pitch que deitam uma caixa comprida em y ao longo de (dx, dy, dz). A caixa é igual dos dois lados: ela é virada para cima
/// (pitch 0..90) e, se isso a girasse mais de 90 graus do previous_yaw, do outro jeito (yaw + 180, pitch negativo): sem inversões entre quadros.
fn segment(dx: f64, dy: f64, dz: f64, previous_yaw: f64) -> [f64; 2] {
    let (mut dx, mut dy, mut dz) = (dx, dy, dz);
    if dy < 0.0 {
        dx = -dx;
        dy = -dy;
        dz = -dz;
    }
    if dx.hypot(dz) < 1e-4 {
        return [previous_yaw, 0.0];
    }
    let mut yaw = motion::yaw_to(dx, dz);
    let mut pitch = 90.0 + motion::pitch_to(dx, dy, dz);
    if motion::wrap(yaw - previous_yaw).abs() > 90.0 {
        yaw = motion::wrap(yaw + 180.0);
        pitch = -pitch;
    }
    [yaw, pitch]
}

/// A inclinação de um corpo virado para yaw, preso pelo fundo a uma corda ao longo de (dx, dy, dz) (da mão ao corpo): [pitch, roll] em graus, no máximo max.
fn tilt(yaw: f64, dx: f64, dy: f64, dz: f64, max: f64) -> [f64; 2] {
    let r = yaw.to_radians();
    let fwd = -dx * r.sin() + dz * r.cos();
    let left = dx * r.cos() + dz * r.sin();
    let up = dy.max(0.05);
    [clamp_abs(fwd.atan2(up).to_degrees(), max), clamp_abs(-left.atan2(up).to_degrees(), max)]
}

/// Um deslocamento do mundo visto de um osso que olha para yaw e pitch: [esquerda, cima, frente] (o inverso de motion::local).
fn to_local(yaw: f64, pitch: f64, dx: f64, dy: f64, dz: f64) -> [f64; 3] {
    let r = yaw.to_radians();
    let (c, s) = (r.cos(), r.sin());
    let left = dx * c + dz * s;
    let f = -dx * s + dz * c;
    let p = pitch.to_radians();
    let (cp, sp) = (p.cos(), p.sin());
    [left, dy * cp + f * sp, -dy * sp + f * cp]
}

/// Mantém o ponto a no máximo most blocos de c.
fn limit(p: &mut Spring, c: [f64; 3], most: f64) {
    let (dx, dy, dz) = (p.x - c[0], p.y - c[1], p.z - c[2]);
    let d = (dx * dx + dy * dy + dz * dz).sqrt();
    if d <= most || d < 1e-9 {
        return;
    }
    let k = most / d;
    p.x = c[0] + dx * k;
    p.y = c[1] + dy * k;
    p.z = c[2] + dz * k;
}

pub struct Baiacu {
    body: usize,
    mouth: usize,
    tail: usize,
    fin_left: usize,
    fin_right: usize,
    eyes: [usize; 2],
    pupils: [usize; 2],
    spikes: Vec<usize>,
    seg_bones: [usize; SEGMENTS],
    seg_yaw: [f64; SEGMENTS],
    /// Lidos do modelo (blocos, na escala dele): um segmento, o fundo da barriga e o topo da coroa a partir do centro, olhos, pupilas, boca.
    seg_length: f64,
    bottom: f64,
    top: f64,
    eye_bottom: f64,
    eye_height: f64,
    eye_width: f64,
    eye_up: f64,
    eye_fwd: f64,
    pupil_centre: f64,
    pupil_height: f64,
    pupil_width: f64,
    mouth_up: f64,
    mouth_fwd: f64,
    /// O balão (o centro do corpo) e o meio da corda.
    ball: Spring,
    middle: Spring,
    /// A mão, onde a corda começa, e a velocidade dela (blocos por tick).
    hx: f64,
    hy: f64,
    hz: f64,
    hvx: f64,
    hvy: f64,
    hvz: f64,
    /// O ponto para onde o balão é puxado neste subpasso, e onde o meio da corda queria estar no último quadro.
    gx: f64,
    gy: f64,
    gz: f64,
    mid_x: f64,
    mid_y: f64,
    mid_z: f64,
    /// O inchaço (escala do corpo), a velocidade e a meta.
    puff: f64,
    puff_speed: f64,
    puff_goal: f64,
    /// O corpo: direção, inclinação ao longo da corda, achatamento (+ mais alto, - mais baixo) e as escalas da última pose.
    yaw: f64,
    pitch: f64,
    roll: f64,
    squash: f64,
    scale_xz: f64,
    scale_y: f64,
    /// As pupilas (blocos: esquerda, cima) e para onde olham; um evento segura o olhar até gaze_until.
    look_x: f64,
    look_y: f64,
    gaze_x: f64,
    gaze_y: f64,
    gaze_z: f64,
    /// Nadadeiras e cauda: fases (radianos) e balanços (graus).
    fin_phase: f64,
    tail_phase: f64,
    fin_swing: f64,
    tail_swing: f64,
    /// A volta em torno da mão parte deste ângulo (graus, como motion::orbit).
    loop_from: f64,
    /// No relógio do pet: último quadro, a volta, assustado até, o último gesto, a próxima piscada, as próximas bolhas e quando começaram.
    last_frame: i64,
    loop_at: i64,
    scared_until: i64,
    gaze_until: i64,
    action_at: i64,
    blink_at: i64,
    bubble_at: i64,
    blow_at: i64,
    /// Bolhas do sopro atual já soltas (3 = nenhuma no ar).
    bubbles: i64,
    sneak_scared: bool,
    puffed: bool,
    calm: bool,
    cheered: bool,
}

pub fn novo(b: &mut Base, rig: &mut Rig) -> Box<dyn Especie> {
    let caixa = |nome: &str| rig.model.parts[rig.part(nome)].clone();
    let (segment_box, belly, back, eye, pupil, lips) = (caixa("corda1"), caixa("barriga"), caixa("dorso"), caixa("olho_e"), caixa("pupila_e"), caixa("boca"));
    let seg_bones = [rig.bone("corda1"), rig.bone("corda2"), rig.bone("corda3"), rig.bone("corda4"), rig.bone("corda5")];
    let blink_at = 30 + b.sorteio.int(60) as i64;
    Box::new(Baiacu {
        body: rig.bone("corpo"),
        mouth: rig.part("boca"),
        tail: rig.part("cauda"),
        fin_left: rig.part("nadadeira_e"),
        fin_right: rig.part("nadadeira_d"),
        eyes: [rig.part("olho_e"), rig.part("olho_d")],
        pupils: [rig.part("pupila_e"), rig.part("pupila_d")],
        spikes: rig.group("espinho"),
        seg_bones,
        seg_yaw: [0.0; SEGMENTS],
        seg_length: segment_box.size[1],
        bottom: belly.size[1] / 2.0 - belly.centre[1],
        top: back.centre[1] + back.size[1] / 2.0,
        eye_bottom: eye.pivot[1],
        eye_height: eye.size[1],
        eye_width: eye.size[0],
        eye_up: eye.centre[1],
        eye_fwd: eye.centre[2],
        pupil_centre: pupil.centre[1],
        pupil_height: pupil.size[1],
        pupil_width: pupil.size[0],
        mouth_up: lips.centre[1],
        mouth_fwd: lips.centre[2] + lips.size[2] / 2.0,
        ball: Spring::default(),
        middle: Spring::default(),
        hx: 0.0,
        hy: 0.0,
        hz: 0.0,
        hvx: 0.0,
        hvy: 0.0,
        hvz: 0.0,
        gx: 0.0,
        gy: 0.0,
        gz: 0.0,
        mid_x: 0.0,
        mid_y: 0.0,
        mid_z: 0.0,
        puff: 1.0,
        puff_speed: 0.0,
        puff_goal: 1.0,
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        squash: 0.0,
        scale_xz: 1.0,
        scale_y: 1.0,
        look_x: 0.0,
        look_y: 0.0,
        gaze_x: 0.0,
        gaze_y: 0.0,
        gaze_z: 0.0,
        fin_phase: 0.0,
        tail_phase: 0.0,
        fin_swing: 17.0,
        tail_swing: 15.0,
        loop_from: 0.0,
        last_frame: -1,
        loop_at: -10_000,
        scared_until: -1,
        gaze_until: -1,
        action_at: 0,
        blink_at,
        bubble_at: 0,
        blow_at: -10_000,
        bubbles: 3,
        sneak_scared: false,
        puffed: false,
        calm: false,
        cheered: true,
    })
}

/// Onde o dono segura a corda.
fn hand(b: &Base) -> [f64; 3] {
    b.owner_point(HAND_LEFT, HAND_UP - if b.sneaking { SNEAK_DROP } else { 0.0 }, HAND_FWD)
}

impl Baiacu {
    /// Da mão ao centro do corpo com a corda justa.
    fn rest(&self) -> f64 {
        ROPE + self.bottom * self.puff
    }

    /// Altura do emote acima do centro do corpo.
    fn emote_up(&self) -> f64 {
        self.top * self.puff + 0.3
    }

    /// Assustado ou não, calmo ou não; o inchaço desce quando nada mais assusta.
    fn moods(&mut self, b: &mut Base, t: i64) {
        if self.sneak_scared && !b.sneaking {
            self.sneak_scared = false; // perdeu o levantar: nunca fica inflado à toa
        }
        let scared = self.sneak_scared || t < self.scared_until;
        self.puff_goal = if scared { PUFF } else { 1.0 };
        if self.puffed && !scared {
            self.puffed = false;
            if b.cool("desinfla", 10) {
                b.particle(Particula::Bolha, self.ball.x, self.ball.y, self.ball.z, 5, 0.25, 0.25, 0.25, 0.02, 0);
            }
        }
        let looping = t - self.loop_at < LOOP_TICKS + 4;
        self.calm = !scared && !looping && b.idle_ticks as i64 >= CALM_AFTER && b.age - self.action_at >= CALM_AFTER;
        if !self.cheered && t - self.loop_at >= LOOP_TICKS {
            self.cheered = true;
            let up = self.emote_up();
            b.emote("♥", HAPPY_RGB, 30, up);
        }
    }

    /// A física do quadro, um tick por vez: o inchaço, a mola até o ponto, a corda da mão (que andou em linha reta).
    fn simulate(&mut self, t: i64, dt: i64, h: [f64; 3]) {
        let (ox, oy, oz) = (self.hx, self.hy, self.hz);
        let dtf = dt as f64;
        self.hvx = (h[0] - ox) / dtf;
        self.hvy = (h[1] - oy) / dtf;
        self.hvz = (h[2] - oz) / dtf;
        for i in 1..=dt {
            let tick = t - dt + i;
            let f = i as f64 / dtf;
            let (px, py, pz) = (ox + (h[0] - ox) * f, oy + (h[1] - oy) * f, oz + (h[2] - oz) * f);
            self.puff_speed += PUFF_K * (self.puff_goal - self.puff) - PUFF_C * self.puff_speed;
            self.puff = (self.puff + self.puff_speed).clamp(0.6, 2.2);
            let length = self.rest();
            let looping = self.spot(tick, px, py, pz, length);
            let (k, c) = if looping { (LOOP_SPRING, LOOP_DRAG) } else { (SPRING, DRAG) };
            let (gx, gy, gz) = (self.gx, self.gy, self.gz);
            self.ball.pull(1.0, gx, gy, gz, k, c, VERTICAL_DRAG);
            let hv = [self.hvx, self.hvy, self.hvz];
            self.ball.tie([px, py, pz], hv, length, GIVE, ROPE_K, ROPE_C);
        }
        self.hx = h[0];
        self.hy = h[1];
        self.hz = h[2];
    }

    /// Para onde o balão é puxado (gx, gy, gz): além da corda acima da mão com uma deriva lenta, ou ao longo do círculo da volta (verdadeiro).
    fn spot(&mut self, tick: i64, px: f64, py: f64, pz: f64, length: f64) -> bool {
        let reach = length + LIFT;
        let k = tick - self.loop_at;
        if (0..LOOP_TICKS).contains(&k) {
            let around = self.loop_from + 360.0 * motion::smooth(k as f64 / LOOP_TICKS as f64);
            let up = LOOP_ELEVATION.to_radians();
            let o = motion::orbit(px, pz, reach * up.cos(), around);
            self.gx = o[0];
            self.gy = py + reach * up.sin();
            self.gz = o[1];
            return true;
        }
        let sway = if self.calm { SWAY_CALM } else { SWAY };
        let tf = tick as f64;
        self.gx = px + sway * (tf * TAU / SWAY_X).sin();
        self.gy = py + reach;
        self.gz = pz + sway * (tf * TAU / SWAY_Z + 1.3).sin();
        false
    }

    /// Um teto baixo (qualquer bloco não passável) mantém o balão embaixo dele, com uma batidinha leve.
    fn ceiling(&mut self, m: &Mundo) {
        let crown = self.top * self.puff;
        let head = self.ball.y + crown;
        if !m.carregado(self.ball.x, self.ball.z) || m.livre(self.ball.x, head, self.ball.z) {
            return;
        }
        self.ball.y = head.floor() - crown - 0.02;
        if self.ball.vy > 0.0 {
            self.ball.vy *= -0.3;
        }
    }

    /// As pupilas olham para o dono (a menos que um evento segure o olhar).
    fn pick_gaze(&mut self, b: &Base, t: i64) {
        if t < self.gaze_until {
            return;
        }
        let eye = b.dono.olho;
        self.gaze_x = eye[0];
        self.gaze_y = eye[1];
        self.gaze_z = eye[2];
    }

    fn gaze(&mut self, b: &Base, x: f64, y: f64, z: f64, ticks: i64) {
        self.gaze_x = x;
        self.gaze_y = y;
        self.gaze_z = z;
        self.gaze_until = b.age + ticks;
    }

    /// Põe cada osso e caixa a partir do estado (dt 0: de uma vez, para place).
    fn draw(&mut self, b: &mut Base, rig: &mut Rig, t: i64, dt: i64) {
        let rate = if dt <= 0 { 1.0 } else { 1.0 - 0.5f64.powf(dt as f64 / 2.0) };
        let want = self.facing(b, t);
        self.yaw = if dt <= 0 { want } else { motion::turn_towards(self.yaw, want, 7.0 * dt as f64) };
        let inc = tilt(self.yaw, self.ball.x - self.hx, self.ball.y - self.hy, self.ball.z - self.hz, MAX_TILT);
        self.pitch += (inc[0] - self.pitch) * rate;
        self.roll += (inc[1] - self.roll) * rate;
        self.squash += ((self.ball.vy * 1.4).max(-0.16).min(0.2) - self.squash) * rate;
        self.scale_y = round_to(self.puff * (1.0 + self.squash), SCALE_STEP);
        self.scale_xz = round_to(self.puff / (1.0 + self.squash).sqrt(), SCALE_STEP);
        let sent_roll = round_to(self.roll, ROLL_STEP);
        rig.pose(self.body, self.ball.x, self.ball.y, self.ball.z, self.yaw, self.pitch).roll(self.body, sent_roll).scale3(self.body, self.scale_xz, self.scale_y, self.scale_xz);
        self.face(b, rig, t, rate);
        self.fins(rig, t, dt, rate);
        self.string(b, rig, dt, sent_roll);
    }

    /// Para onde o corpo olha: para onde nada na volta, para quem um evento aponta, senão para onde o dono olha, com um balanço preguiçoso.
    fn facing(&self, b: &Base, t: i64) -> f64 {
        let k = t - self.loop_at;
        if (0..LOOP_TICKS).contains(&k) && self.ball.vx * self.ball.vx + self.ball.vz * self.ball.vz > 1e-4 {
            return motion::yaw_to(self.ball.vx, self.ball.vz);
        }
        let (dx, dz) = (self.gaze_x - self.ball.x, self.gaze_z - self.ball.z);
        if t < self.gaze_until && dx * dx + dz * dz > 0.01 {
            return motion::yaw_to(dx, dz);
        }
        let tf = t as f64;
        b.ayaw + 14.0 * (tf * TAU / 160.0).sin() + 6.0 * (tf * TAU / 57.0).sin()
    }

    /// Olhos (abertos, meio fechados calmo, apertados na volta, arregalados com pupilas minúsculas assustado, uma piscada de vez em quando), pupilas, boca e espinhos.
    fn face(&mut self, b: &mut Base, rig: &mut Rig, t: i64, rate: f64) {
        let scared = self.puff_goal > 1.0 || self.puff > 1.15;
        let happy = t - self.loop_at < LOOP_TICKS;
        let (mut eye_x, mut eye_y, mut size) = (1.0, 1.0, 1.0);
        if scared {
            eye_x = 1.08;
            eye_y = 1.22;
            size = 0.58;
        } else if happy {
            eye_y = 0.3;
        } else if self.calm {
            eye_y = 0.5;
            size = 0.85;
        }
        if !scared && !happy && t >= self.blink_at {
            eye_y = f64::min(eye_y, 0.12); // um quadro fechado: o cliente fecha e abre em 4 ticks
            let (base, extra) = if self.calm { (90, 120) } else { (50, 90) };
            self.blink_at = t + base + b.sorteio.int(extra) as i64;
        }
        // as pupilas seguem o olhar, dentro do que sobra do olho
        let eye = rig.world(self.body, 0.0, self.eye_up, self.eye_fwd);
        let seen = to_local(self.yaw, self.pitch, self.gaze_x - eye[0], self.gaze_y - eye[1], self.gaze_z - eye[2]);
        let across = seen[0].atan2(seen[2]).to_degrees();
        let up_down = seen[1].atan2(seen[0].hypot(seen[2])).to_degrees();
        let tall = size * f64::min(1.0, self.eye_height * eye_y * 0.9 / self.pupil_height);
        let room_x = f64::max(0.0, (self.eye_width * eye_x - self.pupil_width * size) / 2.0 * 0.85);
        let room_y = f64::max(0.0, (self.eye_height * eye_y - self.pupil_height * tall) / 2.0 * 0.85);
        let dart = rate.max(0.6);
        self.look_x += (room_x * clamp_abs(across / 55.0, 1.0) - self.look_x) * dart;
        self.look_y += (room_y * clamp_abs(up_down / 40.0, 1.0) - self.look_y) * dart;
        let centre = self.eye_bottom + self.eye_height * eye_y / 2.0;
        let now = self.eye_bottom + (self.pupil_centre - self.eye_bottom) * tall;
        let shift_x = round_to(clamp_abs(self.look_x, room_x), 0.004);
        let shift_y = round_to(clamp_abs(self.look_y, room_y) + centre - now, 0.004);
        for i in 0..2 {
            rig.stretch3(self.eyes[i], eye_x, eye_y, 1.0);
            rig.stretch3(self.pupils[i], size, tall, 1.0).shift(self.pupils[i], shift_x, shift_y, 0.0);
        }
        // a boca: "O" assustado, bicuda quando sopra bolhas, larga na volta, pequena calmo
        let (mut mx, mut my, mut mz) = (1.0, 1.0, 1.0);
        if scared {
            mx = 1.45;
            my = 1.75;
        } else if t - self.blow_at < 14 {
            mx = 0.6;
            my = 0.6;
            mz = 1.35;
        } else if happy {
            mx = 1.25;
            my = 0.7;
        } else if self.calm {
            mx = 0.8;
            my = 0.8;
        }
        rig.stretch3(self.mouth, mx, my, mz);
        // os espinhos saem da pele com o inchaço (e passam com ele)
        let grow = ((self.puff - 1.12) / 0.5).max(0.0).min(1.2);
        for &spike in &self.spikes {
            rig.hide(spike, grow < 0.04);
            if grow >= 0.04 {
                rig.stretch(spike, round_to(grow, 0.02));
            }
        }
    }

    /// As nadadeiras abanam (rápido assustado ou na volta, devagar calmo); a cauda balança, mais larga quando se move.
    fn fins(&mut self, rig: &mut Rig, t: i64, dt: i64, rate: f64) {
        let scared = self.puff_goal > 1.0;
        let happy = t - self.loop_at < LOOP_TICKS;
        let period = if scared {
            5.0
        } else if happy {
            6.0
        } else if self.calm {
            26.0
        } else {
            10.0
        };
        let speed = self.ball.vx.hypot(self.ball.vz);
        let fin_goal = if scared {
            30.0
        } else if happy {
            26.0
        } else if self.calm {
            9.0
        } else {
            17.0
        };
        self.fin_swing += (fin_goal - self.fin_swing) * rate;
        let tail_goal = (if self.calm { 8.0 } else { 15.0 }) + f64::min(18.0, speed * 60.0) + if scared { 10.0 } else { 0.0 };
        self.tail_swing += (tail_goal - self.tail_swing) * rate;
        let dtf = dt as f64;
        self.fin_phase = (self.fin_phase + dtf * TAU / period) % TAU;
        self.tail_phase = (self.tail_phase + dtf * TAU / (if self.calm { 30.0 } else { 16.0 })) % TAU;
        let flap = round_to(self.fin_swing * self.fin_phase.sin(), 0.5);
        let wag = round_to(self.tail_swing * self.tail_phase.sin(), 0.5);
        rig.turn(self.fin_left, 0.0, -flap, 0.0).turn(self.fin_right, 0.0, flap, 0.0).turn(self.tail, 0.0, wag, 0.0);
    }

    /// A corda da mão ao nó sob a barriga: a curva pelo meio com mola, cortada nos cinco segmentos.
    fn string(&mut self, b: &Base, rig: &mut Rig, dt: i64, sent_roll: f64) {
        let down = self.bottom * self.scale_y;
        let r = sent_roll.to_radians();
        let knot = motion::local(self.yaw, self.pitch, down * r.sin(), -down * r.cos(), 0.0);
        let (bx, by, bz) = (self.ball.x + knot[0], self.ball.y + knot[1], self.ball.z + knot[2]);
        // onde o meio quer estar: a folga pende e, numa corda em pé, arqueia para o lado em que ela arrasta
        let (dx, dy, dz) = (bx - self.hx, by - self.hy, bz - self.hz);
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        let sl = slack(d, ROPE);
        let steep = if d < 1e-6 { 1.0 } else { dy.abs() / d };
        let mut m = motion::sag([self.hx, self.hy, self.hz], [bx, by, bz], 0.5, sl * (1.0 - steep));
        let (mut wx, mut wz) = (-self.ball.vx, -self.ball.vz);
        let mut w = wx.hypot(wz);
        if w < 0.02 {
            let a = b.ayaw.to_radians();
            wx = a.sin();
            wz = -a.cos();
            w = 1.0;
        } // atrás do dono
        m[0] += wx / w * sl * steep;
        m[2] += wz / w * sl * steep;
        if dt <= 0 {
            self.middle.set(m[0], m[1], m[2]);
        } else {
            // acompanha uma caminhada constante (corda reta) e só balança quando as pontas mudam de velocidade
            let dtf = dt as f64;
            let (gvx, gvy, gvz) = ((m[0] - self.mid_x) / dtf, (m[1] - self.mid_y) / dtf, (m[2] - self.mid_z) / dtf);
            for i in 0..dt {
                let i = i as f64;
                let (mx, my, mz) = (self.mid_x + gvx * i, self.mid_y + gvy * i, self.mid_z + gvz * i);
                self.middle.chase(1.0, mx, my, mz, gvx, gvy, gvz, MID_K, MID_C);
            }
        }
        self.mid_x = m[0];
        self.mid_y = m[1];
        self.mid_z = m[2];
        limit(&mut self.middle, [(self.hx + bx) / 2.0, (self.hy + by) / 2.0, (self.hz + bz) / 2.0], MAX_BOW * ROPE);
        let (mut px, mut py, mut pz) = (self.hx, self.hy, self.hz);
        let hand_p = [self.hx, self.hy, self.hz];
        let mid_p = [self.middle.x, self.middle.y, self.middle.z];
        for i in 0..SEGMENTS {
            let n = curve(hand_p, mid_p, [bx, by, bz], (i as f64 + 1.0) / SEGMENTS as f64);
            let (sx, sy, sz) = (n[0] - px, n[1] - py, n[2] - pz);
            let a = segment(sx, sy, sz, self.seg_yaw[i]);
            self.seg_yaw[i] = a[0];
            let length = (sx * sx + sy * sy + sz * sz).sqrt();
            rig.pose(self.seg_bones[i], (px + n[0]) / 2.0, (py + n[1]) / 2.0, (pz + n[2]) / 2.0, a[0], a[1]).scale3(
                self.seg_bones[i],
                1.0,
                round_to((length / self.seg_length).max(0.05), 0.02),
                1.0,
            );
            px = n[0];
            py = n[1];
            pz = n[2];
        }
    }

    /// Bolhas: três estouros subindo da boca a cada poucos segundos calmo, e um rastro durante a volta em torno da mão.
    fn effects(&mut self, b: &mut Base, rig: &Rig, t: i64) {
        if self.calm && t >= self.bubble_at {
            self.blow_at = t;
            self.bubbles = 0;
            self.bubble_at = t + 50 + b.sorteio.int(50) as i64;
        }
        if self.bubbles < 3 && t - self.blow_at >= 4 + 4 * self.bubbles {
            // cada uma um pouco mais longe e mais alta: uma bolha subindo dos lábios
            let n = self.bubbles as f64;
            let m = rig.world(self.body, 0.0, self.mouth_up * self.scale_y + 0.1 * n, self.mouth_fwd * self.scale_xz + 0.06 + 0.08 * n);
            b.particle(Particula::Bolha, m[0], m[1], m[2], 1, 0.0, 0.0, 0.0, 0.0, 0);
            self.bubbles += 1;
        }
        let k = t - self.loop_at;
        if (0..LOOP_TICKS).contains(&k) && k % 4 < 2 {
            b.particle(Particula::Bolha, self.ball.x, self.ball.y - 0.1, self.ball.z, 1, 0.08, 0.08, 0.08, 0.0, 0);
        }
    }

    fn puff_up(&mut self, b: &mut Base) {
        if self.puffed {
            return;
        }
        self.puffed = true;
        let (x, y, z) = (self.ball.x, self.ball.y, self.ball.z);
        b.particle(Particula::Gota, x, y, z, 10, 0.3, 0.3, 0.3, 0.05, 0);
        b.particle(Particula::Bolha, x, y, z, 5, 0.3, 0.3, 0.3, 0.02, 0);
    }

    /// Boing: infla e quica para longe do dono (só o balão se move), a corda o traz de volta.
    fn boing(&mut self, b: &mut Base) {
        let (mut dx, mut dz) = (self.ball.x - b.ox, self.ball.z - b.oz);
        let mut d = dx.hypot(dz);
        if d < 1e-3 {
            let a = b.sorteio.f() * TAU;
            dx = a.cos();
            dz = a.sin();
            d = 1.0;
        }
        self.ball.vx += dx / d * BOING_PUSH;
        self.ball.vz += dz / d * BOING_PUSH;
        self.ball.vy += BOING_UP;
        self.scared_until = b.age + BOING_TICKS;
        self.squash = -0.15;
        let eye = b.dono.olho;
        self.gaze(b, eye[0], eye[1], eye[2], 40);
        self.puff_up(b);
        let up = self.emote_up();
        b.emote("!", SCARED_RGB, 24, up);
    }

    /// O clique do dono: uma nuvem de bolhas e uma volta completa em torno da mão, partindo de onde o balão está.
    fn turn_around(&mut self, b: &mut Base) {
        let (dx, dz) = (self.ball.x - self.hx, self.ball.z - self.hz);
        self.loop_from = if dx * dx + dz * dz > 0.0025 { motion::yaw_to(dx, dz) } else { b.ayaw + 90.0 };
        self.loop_at = b.age;
        self.cheered = false;
        b.particle(Particula::Bolha, self.ball.x, self.ball.y, self.ball.z, 10, 0.25, 0.25, 0.25, 0.03, 0);
    }
}

impl Especie for Baiacu {
    fn place(&mut self, b: &mut Base, rig: &mut Rig, _m: &Mundo) {
        let h = hand(b);
        self.hx = h[0];
        self.hy = h[1];
        self.hz = h[2];
        self.hvx = 0.0;
        self.hvy = 0.0;
        self.hvz = 0.0;
        let entrance = b.age == 0; // na primeira vez ele flutua para fora da mão
        let up = if entrance { 0.5 } else { self.rest() };
        self.ball.set(self.hx, self.hy + up, self.hz);
        if entrance {
            self.ball.vy = 0.1;
        }
        self.yaw = b.ayaw;
        self.pitch = 0.0;
        self.roll = 0.0;
        self.squash = 0.0;
        self.seg_yaw = [self.yaw; SEGMENTS];
        self.look_x = 0.0;
        self.look_y = 0.0;
        let eye = b.dono.olho;
        self.gaze_x = eye[0];
        self.gaze_y = eye[1];
        self.gaze_z = eye[2];
        let age = b.age;
        self.draw(b, rig, age, 0);
    }

    fn animate(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        let dt = if self.last_frame < 0 { ATUALIZA_A_CADA } else { (t - self.last_frame).clamp(1, MAX_STEP) };
        self.last_frame = t;
        let h = hand(b);
        let (jx, jy, jz) = (h[0] - self.hx, h[1] - self.hy, h[2] - self.hz);
        if jx * jx + jy * jy + jz * jz > SNAP * SNAP {
            self.place(b, rig, m);
            return;
        }
        self.moods(b, t);
        self.simulate(t, dt, h);
        self.ceiling(m);
        if t % 10 == 0 {
            self.pick_gaze(b, t);
        }
        self.draw(b, rig, t, dt);
        self.effects(b, rig, t);
    }

    fn on_arrive(&mut self, b: &mut Base, _rig: &mut Rig) {
        self.action_at = b.age;
        b.particle(Particula::Bolha, self.hx, self.hy + 0.4, self.hz, 6, 0.15, 0.15, 0.15, 0.02, 0);
    }

    /// O dono pulou: um puxão para cima (a corda estica) e ele volta quicando na mola.
    fn on_jump(&mut self, b: &mut Base, _rig: &mut Rig, _m: &Mundo) {
        if !b.cool("pulo", 40) {
            return;
        }
        self.action_at = b.age;
        self.ball.vy += JUMP_KICK;
        self.squash = 0.2;
    }

    /// Agachar o assusta (infla); levantar deixa desinflar (moods).
    fn on_sneak(&mut self, b: &mut Base, _rig: &mut Rig, down: bool) {
        self.action_at = b.age;
        if !down {
            self.sneak_scared = false;
            return;
        }
        if !b.cool("susto", 16) {
            return;
        }
        self.sneak_scared = true;
        self.puff_up(b);
    }

    /// Clique direito: a volta em torno da mão. Clique esquerdo: o "boing" (no Java, o clique de outro jogador), com o dono no lugar dele.
    fn on_click(&mut self, b: &mut Base, _rig: &mut Rig, left: bool) {
        self.action_at = b.age;
        if !left {
            if b.cool("volta", 40) {
                self.turn_around(b);
            }
        } else if b.cool("boing", 60) {
            self.boing(b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pets::base::Sorteio;

    const REST: f64 = ROPE + 0.22;

    fn tick(b: &mut Spring, h: [f64; 3], hv: [f64; 3]) -> f64 {
        b.pull(1.0, h[0], h[1] + REST + LIFT, h[2], SPRING, DRAG, VERTICAL_DRAG);
        b.tie(h, hv, REST, GIVE, ROPE_K, ROPE_C)
    }

    #[test]
    fn parado_flutua_em_cima_da_mao_com_a_corda_esticada() {
        let mut b = Spring::default();
        b.set(0.0, REST, 0.0);
        for _ in 0..200 {
            tick(&mut b, [0.0; 3], [0.0; 3]);
        }
        let d = (b.x * b.x + b.y * b.y + b.z * b.z).sqrt();
        assert!(d >= REST && d <= REST + 0.06, "{d}");
        assert!(b.x.hypot(b.z) < 1e-6);
    }

    #[test]
    fn o_puxao_do_pulo_estica_a_corda_e_ele_volta() {
        let mut b = Spring::default();
        b.set(0.0, REST, 0.0);
        for _ in 0..200 {
            tick(&mut b, [0.0; 3], [0.0; 3]);
        }
        let (still, mut peak, mut longest) = (b.y, b.y, 0.0f64);
        b.vy += JUMP_KICK;
        for _ in 0..200 {
            longest = longest.max(tick(&mut b, [0.0; 3], [0.0; 3]));
            peak = peak.max(b.y);
        }
        assert!(peak - still > 0.15 && peak - still < 0.8, "{}", peak - still);
        assert!(longest > 0.05 && longest <= GIVE + 1e-9, "{longest}");
        assert!((b.y - still).abs() < 0.03);
    }

    #[test]
    fn a_corda_so_puxa_e_nunca_passa_da_folga() {
        let mut b = Spring::default();
        b.set(0.0, 1.0, 0.0);
        assert_eq!(b.tie([0.0; 3], [0.0; 3], 2.0, 0.5, 0.1, 0.15), 0.0);
        assert_eq!(b.y, 1.0);
        b.set(0.0, 2.1, 0.0);
        b.vy = -1.0; // já voltando rápido: corda não empurra para longe
        b.tie([0.0; 3], [0.0; 3], 2.0, 0.5, 0.1, 0.15);
        assert!((b.vy + 1.0).abs() < 1e-9);
        b.set(0.0, 3.0, 0.0);
        b.vy = 1.0;
        assert!((b.tie([0.0; 3], [0.0; 3], 2.0, 0.5, 0.1, 0.15) - 1.0).abs() < 1e-9);
        assert!((b.y - 2.5).abs() < 1e-9);
        assert!(b.vy <= 1e-9);
    }

    #[test]
    fn a_folga_so_pende_quando_as_pontas_se_aproximam() {
        let length = 2.0;
        assert_eq!(slack(2.0, length), 0.0);
        assert_eq!(slack(2.4, length), 0.0);
        assert!((slack(0.0, length) - 0.43 * length).abs() < 1e-9);
        let mut before = f64::MAX;
        let mut d = 0.0;
        while d < length {
            let s = slack(d, length);
            assert!(s > 0.0 && s < before, "{d}");
            before = s;
            d += 0.1;
        }
    }

    #[test]
    fn a_curva_vai_da_mao_pelo_meio_ate_o_no() {
        let (a, m, b) = ([0.0, 0.0, 0.0], [0.4, 1.0, -0.2], [0.0, 2.0, 0.0]);
        assert_eq!(curve(a, m, b, 0.0), a);
        let meio = curve(a, m, b, 0.5);
        for i in 0..3 {
            assert!((meio[i] - m[i]).abs() < 1e-9);
        }
        assert_eq!(curve(a, m, b, 1.0), b);
    }

    #[test]
    fn o_segmento_deita_na_corda_sem_inverter() {
        let mut sorteio = Sorteio::new(7);
        let mut previous = 0.0;
        for _ in 0..500 {
            let (dx, dy, dz) = (sorteio.gauss(), sorteio.gauss(), sorteio.gauss());
            let d = (dx * dx + dy * dy + dz * dz).sqrt();
            if dx.hypot(dz) < 0.01 {
                continue;
            }
            let a = segment(dx, dy, dz, previous);
            assert!(a[1].abs() <= 90.0 + 1e-9);
            assert!(motion::wrap(a[0] - previous).abs() <= 90.0 + 1e-9);
            let up = motion::local(a[0], a[1], 0.0, 1.0, 0.0);
            let along = (up[0] * dx + up[1] * dy + up[2] * dz) / d;
            assert!((along.abs() - 1.0).abs() < 1e-9);
            previous = a[0];
        }
        assert_eq!(segment(0.0, -1.0, 0.0, 33.0), [33.0, 0.0]);
    }

    #[test]
    fn o_olhar_e_o_inverso_do_giro_do_osso() {
        let mut sorteio = Sorteio::new(11);
        for _ in 0..200 {
            let (yaw, pitch) = (sorteio.f() * 360.0 - 180.0, sorteio.f() * 160.0 - 80.0);
            let (l, u, f) = (sorteio.gauss(), sorteio.gauss(), sorteio.gauss());
            let w = motion::local(yaw, pitch, l, u, f);
            let back = to_local(yaw, pitch, w[0], w[1], w[2]);
            assert!((back[0] - l).abs() < 1e-9 && (back[1] - u).abs() < 1e-9 && (back[2] - f).abs() < 1e-9);
        }
    }
}
