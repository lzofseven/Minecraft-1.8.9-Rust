//! Pinguim Patinador: um pinguim rechonchudo de cachecol turquesa e dourado. Anda gingando; quando precisa
//! correr atrás do dono, desliza de barriga; parado por um tempo, patina em oval com uma pirueta a cada volta.
//! Pular: uma barrigada na neve; agachar: ele faz uma reverência; golpe no ar: às vezes ele imita com uma
//! continência; clique: ele ajeita o cachecol e faz pose.

use crate::pets::base::{Base, Particula, ATUALIZA_A_CADA};
use crate::pets::motion;
use crate::pets::mundo::Mundo;
use crate::pets::rig::Rig;
use crate::pets::Especie;

const WADDLE_ROLL: f64 = 8.0;
const WADDLE_STEP: f64 = 72.0;
const STRIDE: f64 = 0.55;
const FOOT_LIFT: f64 = 0.03;
const FOOT_STEP: f64 = 0.035;
const TILT_BELLY: f64 = 80.0;
const TILT_BOW: f64 = 24.0;
const TILT_SKATE: f64 = 8.0;
const LIE_NECK_UP: f64 = 0.053;
const LIE_NECK_FWD: f64 = 0.175;
const HALF: f64 = 0.17;
const WALK: f64 = 0.25;
const CATCH_UP: f64 = 0.34;
const SLIDE: f64 = 0.42;
const SKATE: f64 = 0.32;
const RUN_PACE: f64 = 0.26;
const JUMP_COOLDOWN: i64 = 40;
const POSE_COOLDOWN: i64 = 30;
const SKATE_AFTER: i64 = 200;
const SKATE_FOR: i64 = 360;
const SKATE_REST: i64 = 240;
const OVAL_ALONG: f64 = 2.1;
const OVAL_ACROSS: f64 = 1.5;
const OVAL_SPEED: f64 = 3.0;
const SPIN_TICKS: i64 = 12;
const FLOP_AIR: f64 = 10.0;
const FLOP_LIE: f64 = 14.0;
const FLOP_UP: f64 = 8.0;
const FLOP_TICKS: f64 = FLOP_AIR + FLOP_LIE + FLOP_UP;
const POSE_TICKS: f64 = 34.0;
const COPY_TICKS: f64 = 12.0;
const TURQUOISE: u32 = 0x46E6E0;
const GOLD: u32 = 0xFFD27A;
const HEART: u32 = 0xFF6FAE;

/// Quadros-chave (tick, rx, ry, rz) da nadadeira direita na pose e na continência.
const POSE_ARM: [[f64; 4]; 12] = [
    [0.0, 0.0, 0.0, 0.0],
    [2.0, -45.0, 15.0, 0.0],
    [4.0, -90.0, 35.0, 0.0],
    [6.0, -100.0, 40.0, 0.0],
    [8.0, -90.0, 40.0, 0.0],
    [10.0, -104.0, 40.0, 0.0],
    [12.0, -60.0, 20.0, 0.0],
    [14.0, -20.0, 0.0, -40.0],
    [16.0, 0.0, 0.0, -70.0],
    [28.0, 0.0, 0.0, -70.0],
    [32.0, 0.0, 0.0, -30.0],
    [34.0, 0.0, 0.0, 0.0],
];
const SALUTE_ARM: [[f64; 4]; 7] = [[0.0, 0.0, 0.0, 0.0], [2.0, 0.0, 0.0, -80.0], [4.0, 0.0, 0.0, -110.0], [6.0, 0.0, 0.0, -80.0], [8.0, 0.0, 0.0, -110.0], [10.0, 0.0, 0.0, -45.0], [12.0, 0.0, 0.0, 0.0]];

/// O yaw, pitch e roll de um osso para um corpo virado para `heading`, tombado `tilt` para a frente e `bank` de lado.
fn orient(heading: f64, tilt: f64, bank: f64) -> [f64; 3] {
    let ((sp, cp), (sb, cb)) = (tilt.to_radians().sin_cos(), bank.to_radians().sin_cos());
    let pitch = (cb * sp).clamp(-1.0, 1.0).asin().to_degrees();
    let (a, roll) = ((sb * sp).atan2(cp).to_degrees(), sb.atan2(cb * cp).to_degrees());
    [motion::wrap(heading - a), pitch, roll]
}

/// Um ponto do corpo (esquerda, cima, frente) levado ao mundo com o tombo e a inclinação.
fn turned(heading: f64, tilt: f64, bank: f64, left: f64, up: f64, fwd: f64) -> [f64; 3] {
    let (sp, cp) = tilt.to_radians().sin_cos();
    let (u, f) = (up * cp - fwd * sp, up * sp + fwd * cp);
    let (sb, cb) = bank.to_radians().sin_cos();
    motion::local(heading, 0.0, left * cb - u * sb, left * sb + u * cb, f)
}

/// Quanto o corpo tombado precisa subir para a barriga (ou as costas) não entrar no chão.
fn tilt_sink(tilt: f64, front: f64, back: f64, bottom: f64) -> f64 {
    let (sp, cp) = tilt.to_radians().sin_cos();
    (front * sp - bottom * cp).max(back * sp - bottom * cp).max(0.0)
}

fn sink(tilt: f64, bank: f64, front: f64, back: f64, bottom: f64, half: f64) -> f64 {
    let b = bank.to_radians();
    tilt_sink(tilt, front, back, bottom) * b.cos() + half * b.sin().abs()
}

/// A ginga: [roll, sobe pé esquerdo, avança pé esquerdo, sobe pé direito, avança pé direito].
fn waddle(phase: f64, lift: f64, step: f64) -> [f64; 5] {
    let (s, c) = phase.to_radians().sin_cos();
    [WADDLE_ROLL * s, lift * s.max(0.0), -step * c, lift * (-s).max(0.0), step * c]
}

/// As pontas do cachecol: [costas x, costas z, frente x, frente z].
fn scarf(speed: f64, phase: f64, walk: f64, t: i64, lie: f64) -> [f64; 4] {
    let r = phase.to_radians();
    let s = r.sin() * walk;
    let flutter = if speed > 0.15 { (t as f64 * 1.3).sin() * ((speed - 0.15) * 8.0).min(1.0) } else { 0.0 };
    let (mut back_x, mut back_z) = ((speed * 230.0).min(70.0) + 7.0 * (2.0 * r).sin() * walk + 10.0 * flutter, 6.0 * s + 8.0 * flutter);
    let k = motion::smooth(lie);
    back_x = back_x * (1.0 - k) + (18.0 + 12.0 * flutter) * k;
    back_z = back_z * (1.0 - k) + 12.0 * flutter * k;
    [back_x, back_z, -(speed * 30.0).min(10.0), -7.0 * s]
}

/// Um ponto do oval de patinação em volta de (cx, cz): [x, z, yaw de quem anda por ele].
fn oval(cx: f64, cz: f64, yaw: f64, along: f64, across: f64, angle: f64) -> [f64; 3] {
    let (s, c) = angle.to_radians().sin_cos();
    let (p, v) = (motion::local(yaw, 0.0, s * across, 0.0, c * along), motion::local(yaw, 0.0, c * across, 0.0, -s * along));
    [cx + p[0], cz + p[2], motion::yaw_to(v[0], v[2])]
}

/// O ângulo do oval mais perto de um ponto a (dx, dz) do centro.
fn oval_angle(dx: f64, dz: f64, yaw: f64, along: f64, across: f64) -> f64 {
    let (s, c) = yaw.to_radians().sin_cos();
    let (left, fwd) = (dx * c + dz * s, -dx * s + dz * c);
    (left / across).atan2(fwd / along).to_degrees()
}

fn bank_for(turn: f64, gain: f64, max: f64) -> f64 {
    (turn * gain).clamp(-max, max)
}

/// O valor de uma tabela de quadros-chave (tick, valores...) no tempo `tau`.
fn keyframe(keys: &[[f64; 4]], tau: f64) -> [f64; 3] {
    let vals = |k: &[f64; 4]| [k[1], k[2], k[3]];
    if tau <= keys[0][0] {
        return vals(&keys[0]);
    }
    for w in keys.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if tau > b[0] {
            continue;
        }
        let k = (tau - a[0]) / (b[0] - a[0]);
        return std::array::from_fn(|j| a[j + 1] + (b[j + 1] - a[j + 1]) * k);
    }
    vals(&keys[keys.len() - 1])
}

fn mix(arm: &mut [f64; 3], x: f64, y: f64, z: f64, k: f64) {
    arm[0] += (x - arm[0]) * k;
    arm[1] += (y - arm[1]) * k;
    arm[2] += (z - arm[2]) * k;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modo {
    Andando,
    Deslizando,
    Patinando,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ato {
    Nenhum,
    Barrigada,
    Pose,
    Imita,
}

pub struct Pinguim {
    body: usize,
    head: usize,
    flip_l: usize,
    flip_r: usize,
    foot_l: usize,
    foot_r: usize,
    end_front: usize,
    end_back: usize,
    tail: usize,
    ball: usize,
    eye_l: usize,
    eye_r: usize,
    neck_y: f64,
    neck_z: f64,
    front: f64,
    back: f64,
    bottom: f64,
    px: f64,
    pz: f64,
    ground_y: f64,
    hop: f64,
    heading: f64,
    last_heading: f64,
    tilt: f64,
    bank: f64,
    wiggle: f64,
    lie: f64,
    bow: f64,
    walk: f64,
    phase: f64,
    speed: f64,
    plant: f64,
    last_dx: f64,
    last_dz: f64,
    modo: Modo,
    modo_at: i64,
    hop_at: i64,
    slide_hop_at: i64,
    last_frame: i64,
    hop_ticks: i64,
    hop_height: f64,
    slide_hop_landed: bool,
    head_yaw: f64,
    head_pitch: f64,
    head_bank: f64,
    look_yaw: f64,
    look_pitch: f64,
    gaze_off: f64,
    nod: f64,
    head_tilt: f64,
    looking: bool,
    head_lock: bool,
    ato: Ato,
    ato_at: i64,
    done1: bool,
    done2: bool,
    last_a: Option<(f64, f64, i64)>,
    ovx: f64,
    ovz: f64,
    rest_ticks: i64,
    skate_from: i64,
    spin_at: i64,
    oval_at: f64,
    oval_yaw: f64,
    lap_from: f64,
    spin_from: f64,
    blink_at: i64,
    happy_until: i64,
    gesture_at: i64,
    gesture_from: i64,
    gesture: usize,
    gaze: f64,
    arm_l: [f64; 3],
    arm_r: [f64; 3],
    foot_l_lift: f64,
    foot_l_fwd: f64,
    foot_l_turn: f64,
    foot_r_lift: f64,
    foot_r_fwd: f64,
    foot_r_turn: f64,
    tail_turn: f64,
    eyes: f64,
    back_x: f64,
    back_z: f64,
    front_x: f64,
    front_z: f64,
    front_hidden: bool,
    scarf_held: bool,
}

pub fn novo(b: &mut Base, rig: &mut Rig) -> Box<dyn Especie> {
    let parte = |nome: &str| &rig.model.parts[rig.part(nome)];
    let (top, hips, belly) = (parte("corpo"), parte("quadril"), parte("barriga"));
    Box::new(Pinguim {
        body: rig.bone("corpo"),
        head: rig.bone("cabeca"),
        flip_l: rig.part("nadadeira_e"),
        flip_r: rig.part("nadadeira_d"),
        foot_l: rig.part("pe_e"),
        foot_r: rig.part("pe_d"),
        end_front: rig.part("ponta_cachecol"),
        end_back: rig.part("ponta_costas"),
        tail: rig.part("cauda"),
        ball: rig.part("bola"),
        eye_l: rig.part("olho_e"),
        eye_r: rig.part("olho_d"),
        neck_y: top.centre[1] + top.size[1] / 2.0 - 0.01,
        neck_z: top.centre[2],
        front: belly.centre[2] + belly.size[2] / 2.0,
        back: hips.centre[2] - hips.size[2] / 2.0,
        bottom: hips.centre[1] - hips.size[1] / 2.0,
        px: 0.0,
        pz: 0.0,
        ground_y: 0.0,
        hop: 0.0,
        heading: 0.0,
        last_heading: 0.0,
        tilt: 0.0,
        bank: 0.0,
        wiggle: 0.0,
        lie: 0.0,
        bow: 0.0,
        walk: 0.0,
        phase: 0.0,
        speed: 0.0,
        plant: 0.0,
        last_dx: 0.0,
        last_dz: 0.0,
        modo: Modo::Andando,
        modo_at: 0,
        hop_at: -1_000,
        slide_hop_at: -1_000,
        last_frame: -1,
        hop_ticks: 1,
        hop_height: 0.0,
        slide_hop_landed: true,
        head_yaw: 0.0,
        head_pitch: 0.0,
        head_bank: 0.0,
        look_yaw: 0.0,
        look_pitch: 0.0,
        gaze_off: 0.0,
        nod: 0.0,
        head_tilt: 0.0,
        looking: false,
        head_lock: false,
        ato: Ato::Nenhum,
        ato_at: 0,
        done1: false,
        done2: false,
        last_a: None,
        ovx: 0.0,
        ovz: 0.0,
        rest_ticks: 0,
        skate_from: -1,
        spin_at: -1_000,
        oval_at: 0.0,
        oval_yaw: 0.0,
        lap_from: 0.0,
        spin_from: 0.0,
        blink_at: 30 + b.sorteio.int(60) as i64,
        happy_until: -1,
        gesture_at: 120,
        gesture_from: -1_000,
        gesture: 0,
        gaze: 0.0,
        arm_l: [0.0; 3],
        arm_r: [0.0; 3],
        foot_l_lift: 0.0,
        foot_l_fwd: 0.0,
        foot_l_turn: 0.0,
        foot_r_lift: 0.0,
        foot_r_fwd: 0.0,
        foot_r_turn: 0.0,
        tail_turn: 0.0,
        eyes: 1.0,
        back_x: 0.0,
        back_z: 0.0,
        front_x: 0.0,
        front_z: 0.0,
        front_hidden: false,
        scarf_held: false,
    })
}

impl Pinguim {
    fn rest(&mut self) {
        self.arm_l = [0.0; 3];
        self.arm_r = [0.0; 3];
        self.foot_l_lift = 0.0;
        self.foot_l_fwd = 0.0;
        self.foot_l_turn = 0.0;
        self.foot_r_lift = 0.0;
        self.foot_r_fwd = 0.0;
        self.foot_r_turn = 0.0;
        self.tail_turn = 0.0;
        self.eyes = 1.0;
        self.back_x = 0.0;
        self.back_z = 0.0;
        self.front_x = 0.0;
        self.front_z = 0.0;
        self.front_hidden = false;
        self.scarf_held = false;
        self.looking = false;
        self.head_lock = false;
        self.gaze_off = 0.0;
        self.nod = 0.0;
        self.head_tilt = 0.0;
        self.wiggle = 0.0;
        self.plant = 0.0;
    }

    fn bounce(&mut self, t: i64, ticks: i64, height: f64) {
        self.hop_at = t;
        self.hop_ticks = ticks;
        self.hop_height = height;
    }

    fn hop_now(&self, t: i64) -> f64 {
        self.hop_height * motion::hump((t - self.hop_at) as f64, self.hop_ticks as f64)
    }

    fn neve(&self, b: &mut Base, x: f64, y: f64, z: f64, quantos: u32, lado: f64, alto: f64, vel: f64) {
        b.particle(Particula::Neve, x, y, z, quantos, lado, alto, lado, vel, 0);
    }

    fn splash(&self, b: &mut Base, size: f64) {
        let y = self.ground_y + 0.08;
        self.neve(b, self.px, y, self.pz, (12.0 * size).round() as u32, 0.3 * size, 0.05, 0.1);
        self.neve(b, self.px, y + 0.1, self.pz, (10.0 * size).round() as u32, 0.3 * size, 0.12, 0.04);
    }

    fn sparkle(&self, b: &mut Base, rig: &Rig) {
        let (x, y, z) = (rig.x(self.head), rig.y(self.head) - 0.02, rig.z(self.head));
        b.particle(Particula::Po, x, y, z, 5, 0.28, 0.12, 0.28, 0.0, TURQUOISE);
        b.particle(Particula::Po, x, y, z, 5, 0.28, 0.12, 0.28, 0.0, GOLD);
        b.particle(Particula::Faisca, x, y + 0.2, z, 2, 0.2, 0.1, 0.2, 0.01, 0);
    }

    fn step_to(&mut self, m: &Mundo, nx: f64, nz: f64) -> bool {
        let g = m.chao(nx, self.ground_y + 1.6, nz, 6.0);
        if g.is_nan() || g > self.ground_y + 1.25 {
            return false;
        }
        self.px = nx;
        self.pz = nz;
        self.ground_y = g;
        true
    }

    /// Anda até (gx, gz) em no máximo `max`; devolve o quanto andou.
    fn move_towards(&mut self, m: &Mundo, gx: f64, gz: f64, max: f64, dead: f64) -> f64 {
        let (dx, dz) = (gx - self.px, gz - self.pz);
        let d = dx.hypot(dz);
        if d < dead || d < 1e-6 {
            return 0.0;
        }
        let go = d.min(max).min(((d - dead * 0.5) * 0.55).max(0.03));
        let (nx, nz, ox, oz) = (self.px + dx / d * go, self.pz + dz / d * go, self.px, self.pz);
        if !self.step_to(m, nx, nz) && !self.step_to(m, nx, oz) && !self.step_to(m, ox, nz) {
            return 0.0;
        }
        self.last_dx = self.px - ox;
        self.last_dz = self.pz - oz;
        self.last_dx.hypot(self.last_dz)
    }

    /// Para onde ir: o ponto de parada, adiantado para onde a âncora está indo.
    fn goal(&self, b: &Base, slide: bool) -> [f64; 2] {
        let lead = if slide { 4.0 } else { 2.0 };
        [b.ax + self.ovx * lead, b.az + self.ovz * lead]
    }

    fn track_owner(&mut self, b: &Base, t: i64) {
        if let Some((lx, lz, lt)) = self.last_a.filter(|a| t > a.2 && t - a.2 <= 20) {
            let (mut vx, mut vz) = ((b.ax - lx) / (t - lt) as f64, (b.az - lz) / (t - lt) as f64);
            if vx.hypot(vz) > 0.8 {
                vx = 0.0;
                vz = 0.0;
            }
            self.ovx = self.ovx * 0.4 + vx * 0.6;
            self.ovz = self.ovz * 0.4 + vz * 0.6;
        }
        self.last_a = Some((b.ax, b.az, t));
    }

    fn look_at_owner(&mut self, b: &Base, rig: &Rig) {
        let eye = b.dono.olho;
        let (hx, hy, hz) = (rig.x(self.head), rig.y(self.head) + 0.12, rig.z(self.head));
        let (dx, dz) = (eye[0] - hx, eye[2] - hz);
        if dx * dx + dz * dz < 100.0 {
            self.look_yaw = motion::yaw_to(dx, dz);
            self.look_pitch = motion::pitch_to(dx, eye[1] - hy, dz).clamp(-35.0, 30.0);
            self.looking = true;
        }
    }

    fn facing(&self, b: &Base) -> f64 {
        if (b.ox - self.px).hypot(b.oz - self.pz) > 0.3 { motion::yaw_to(b.ox - self.px, b.oz - self.pz) } else { b.ayaw }
    }

    fn gait(&mut self, moved: f64, dt: f64) {
        self.speed = moved / dt;
        self.walk = motion::approach(self.walk, if moved > 0.005 { 1.0 } else { 0.0 }, 0.17 * dt);
        if moved > 0.005 {
            self.phase = (self.phase + (WADDLE_STEP * dt / 2.0).min(moved / STRIDE * 360.0)) % 360.0;
        } else if self.walk == 0.0 {
            self.phase = 0.0;
        }
        if self.walk == 0.0 {
            return;
        }
        let w = waddle(self.phase, FOOT_LIFT, FOOT_STEP);
        let (s, walk) = (self.phase.to_radians().sin(), self.walk);
        self.foot_l_lift = w[1] * walk;
        self.foot_l_fwd = w[2] * walk;
        self.foot_r_lift = w[3] * walk;
        self.foot_r_fwd = w[4] * walk;
        self.foot_l_turn = -18.0 * s.max(0.0) * walk;
        self.foot_r_turn = -18.0 * (-s).max(0.0) * walk;
        self.arm_l[0] = 6.0 * s * walk;
        self.arm_r[0] = -6.0 * s * walk;
        self.arm_l[2] = (16.0 + 6.0 * s) * walk;
        self.arm_r[2] = -(16.0 - 6.0 * s) * walk;
        self.tail_turn = 16.0 * s * walk;
    }

    /// De barriga: nadadeiras abertas remando, pés para trás batendo.
    fn lying(&mut self, t: i64, k: f64) {
        let (kick, row) = (14.0 * (t as f64 * 1.1).sin(), -30.0 * motion::hump((t % 26) as f64, 6.0));
        mix(&mut self.arm_l, 0.0, 0.0, 72.0 + row, k);
        mix(&mut self.arm_r, 0.0, 0.0, -72.0 - row, k);
        self.foot_l_turn += (90.0 + kick - self.foot_l_turn) * k;
        self.foot_r_turn += (90.0 - kick - self.foot_r_turn) * k;
        self.foot_l_lift *= 1.0 - k;
        self.foot_l_fwd *= 1.0 - k;
        self.foot_r_lift *= 1.0 - k;
        self.foot_r_fwd *= 1.0 - k;
        self.tail_turn *= 1.0 - k;
        self.front_hidden = k > 0.6;
    }

    fn idle(&mut self, b: &mut Base, rig: &Rig, t: i64) {
        self.look_at_owner(b, rig);
        if t >= self.gesture_at {
            self.gesture = b.sorteio.int(3);
            self.gesture_from = t;
            self.gesture_at = t + 70 + b.sorteio.int(90) as i64;
            self.gaze = if b.chance(0.5) { 1.0 } else { -1.0 } * (30.0 + b.sorteio.int(25) as f64);
        }
        let g = (t - self.gesture_from) as f64;
        if self.gesture == 0 && g < 8.0 {
            // Bate as nadadeiras.
            let f = 45.0 * (g * std::f64::consts::PI / 4.0).sin().abs();
            self.arm_l[2] = f;
            self.arm_r[2] = -f;
        } else if self.gesture == 1 && g < 26.0 {
            // Olha para o lado.
            self.looking = false;
            self.gaze_off = self.gaze;
        } else if self.gesture == 2 && g < 8.0 {
            self.hop = self.hop.max(0.16 * motion::hump(g, 8.0));
        }
    }

    fn walk_frame(&mut self, b: &mut Base, rig: &Rig, m: &Mundo, t: i64, dt: f64) {
        let g = self.goal(b, false);
        let far = (g[0] - self.px).hypot(g[1] - self.pz);
        let moved = self.move_towards(m, g[0], g[1], if far > 3.5 { CATCH_UP } else { WALK } * dt, 0.3);
        self.gait(moved, dt);
        self.lie = motion::approach(self.lie, 0.0, 0.17 * dt);
        self.bow = motion::approach(self.bow, if b.sneaking { 1.0 } else { 0.0 }, 0.25 * dt);
        let para = if moved > 0.01 { motion::yaw_to(self.last_dx, self.last_dz) } else { self.facing(b) };
        self.heading = motion::turn_towards(self.heading, para, if moved > 0.01 { 15.0 } else { 6.0 } * dt);
        let (l, bw) = (motion::smooth(self.lie), motion::smooth(self.bow) * if moved > 0.01 { 0.6 } else { 1.0 });
        self.tilt = TILT_BELLY * l + (1.0 - l) * (self.walk * if far > 3.5 { 7.0 } else { 3.0 } + TILT_BOW * bw);
        self.bank = (1.0 - l) * self.walk * WADDLE_ROLL * self.phase.to_radians().sin();
        self.hop = self.hop_now(t) + self.walk * 0.012 * self.phase.to_radians().sin().abs();
        if bw > 0.0 {
            // A reverência: nadadeiras para trás, a cabeça acena, os pés ficam no chão.
            let (al, ar) = (self.arm_l[0] + 55.0, self.arm_r[0] + 55.0);
            mix(&mut self.arm_l, al, 0.0, 10.0, bw);
            mix(&mut self.arm_r, ar, 0.0, -10.0, bw);
            self.nod = 26.0 * bw;
            self.plant = bw;
        }
        if l > 0.0 {
            self.lying(t, l);
        }
        if moved <= 0.01 && self.walk == 0.0 && bw == 0.0 && l == 0.0 {
            self.idle(b, rig, t);
        }
    }

    fn slide_frame(&mut self, b: &mut Base, m: &Mundo, t: i64, dt: f64) {
        let g = self.goal(b, true);
        let moved = self.move_towards(m, g[0], g[1], SLIDE * dt, 0.15);
        self.speed = moved / dt;
        self.walk = 0.0;
        self.phase = 0.0;
        self.bow = 0.0;
        self.lie = motion::approach(self.lie, 1.0, 0.17 * dt);
        if moved > 0.02 {
            self.heading = motion::turn_towards(self.heading, motion::yaw_to(self.last_dx, self.last_dz), 9.0 * dt);
        }
        let (l, turn) = (motion::smooth(self.lie), motion::wrap(self.heading - self.last_heading) * 2.0 / dt);
        self.bank = motion::approach(self.bank, bank_for(turn, 2.4, 22.0) * l, 3.0 * dt);
        self.tilt = TILT_BELLY * l;
        // O pulinho de barriga (o dono pulou enquanto ele deslizava), com neve na aterrissagem.
        if !self.slide_hop_landed && t - self.slide_hop_at >= 8 {
            self.slide_hop_landed = true;
            if t - self.slide_hop_at < 20 {
                self.splash(b, 0.6);
            }
        }
        self.hop = self.hop_now(t) + 0.28 * motion::hump((t - self.slide_hop_at) as f64, 8.0);
        self.lying(t, l);
        if moved > 0.04 {
            let atras = motion::local(self.heading, 0.0, 0.0, 0.0, -0.42);
            self.neve(b, self.px + atras[0], self.ground_y + 0.06, self.pz + atras[2], 1, 0.08, 0.02, 0.01);
        }
    }

    fn skate_frame(&mut self, b: &mut Base, rig: &Rig, m: &Mundo, t: i64, dt: f64) {
        self.oval_at += OVAL_SPEED * dt;
        let o = oval(b.ax, b.az, self.oval_yaw, OVAL_ALONG, OVAL_ACROSS, self.oval_at);
        let moved = self.move_towards(m, o[0], o[1], SKATE * dt, 0.05);
        self.speed = moved / dt;
        self.walk = 0.0;
        self.phase = 0.0;
        self.bow = 0.0;
        self.lie = motion::approach(self.lie, 0.0, 0.17 * dt);
        if self.oval_at - self.lap_from >= 360.0 {
            // Uma pirueta a cada volta.
            self.lap_from += 360.0;
            self.spin_at = t;
            self.spin_from = self.heading;
        }
        let spinning = t - self.spin_at < SPIN_TICKS;
        if spinning {
            self.heading = motion::wrap(self.spin_from + 360.0 * (t - self.spin_at) as f64 / SPIN_TICKS as f64);
            self.head_lock = true;
        } else {
            self.heading = motion::turn_towards(self.heading, if moved > 0.02 { motion::yaw_to(self.last_dx, self.last_dz) } else { o[2] }, 10.0 * dt);
        }
        let turn = if spinning { 0.0 } else { motion::wrap(self.heading - self.last_heading) * 2.0 / dt };
        self.bank = motion::approach(self.bank, bank_for(turn, 2.2, 16.0), 3.0 * dt);
        let l = motion::smooth(self.lie);
        self.tilt = TILT_BELLY * l + (1.0 - l) * TILT_SKATE;
        self.hop = self.hop_now(t);
        // Empurra com um pé de cada vez.
        let c = (t - self.modo_at).rem_euclid(20) as f64;
        let push = motion::hump(c % 10.0, 10.0);
        if c < 10.0 {
            self.foot_l_fwd = -0.05 * push;
            self.foot_l_lift = 0.015 * push;
            self.foot_l_turn = 10.0 * push;
            self.wiggle = -5.0 * push;
        } else {
            self.foot_r_fwd = -0.05 * push;
            self.foot_r_lift = 0.015 * push;
            self.foot_r_turn = 10.0 * push;
            self.wiggle = 5.0 * push;
        }
        let (open, wave) = (if spinning { 8.0 } else { 55.0 }, 6.0 * (t as f64 * 0.3).sin());
        self.arm_l[2] = open + wave;
        self.arm_r[2] = -open - wave;
        if !spinning {
            self.arm_l[0] = -10.0;
            self.arm_r[0] = -10.0;
        }
        if l > 0.0 {
            self.lying(t, l);
        }
        if moved > 0.03 && t % 4 == 0 {
            self.neve(b, self.px, self.ground_y + 0.05, self.pz, 1, 0.1, 0.01, 0.005);
        }
        if spinning && t - self.spin_at >= SPIN_TICKS - 2 {
            self.sparkle(b, rig);
        }
    }

    fn locomotion(&mut self, b: &mut Base, rig: &Rig, m: &Mundo, t: i64, dt: f64) {
        // Desliza de barriga quando precisa correr (a âncora corre) ou ficou para trás.
        let far = (b.ax - self.px).hypot(b.az - self.pz);
        let sprint = b.pet_speed >= RUN_PACE;
        let slide = if self.modo == Modo::Deslizando { sprint || t - self.modo_at < 12 || far > 4.5 } else { sprint || far > 7.0 };
        // Patina em oval depois de um tempo parado (em turnos, com descanso).
        let skate = !slide && {
            if self.rest_ticks < SKATE_AFTER || b.sneaking || !b.on_ground {
                self.skate_from = -1;
                false
            } else {
                if self.skate_from < 0 {
                    self.skate_from = t;
                }
                (t - self.skate_from) % (SKATE_FOR + SKATE_REST) < SKATE_FOR
            }
        };
        let want = if slide { Modo::Deslizando } else if skate { Modo::Patinando } else { Modo::Andando };
        if want != self.modo {
            let was = self.modo;
            self.modo = want;
            self.modo_at = t;
            if want == Modo::Deslizando {
                // O mergulho: um pulinho para a frente até a barriga.
                self.bounce(t, 6, 0.2);
            } else if was == Modo::Deslizando {
                self.bounce(t, 8, 0.3);
                self.neve(b, self.px, self.ground_y + 0.15, self.pz, 5, 0.2, 0.05, 0.02);
            }
            if want == Modo::Patinando {
                self.oval_yaw = b.ayaw;
                self.oval_at = oval_angle(self.px - b.ax, self.pz - b.az, self.oval_yaw, OVAL_ALONG, OVAL_ACROSS);
                self.lap_from = self.oval_at;
                self.spin_at = -1_000;
            }
        }
        match self.modo {
            Modo::Deslizando => self.slide_frame(b, m, t, dt),
            Modo::Patinando => self.skate_frame(b, rig, m, t, dt),
            Modo::Andando => self.walk_frame(b, rig, m, t, dt),
        }
    }

    fn start(&mut self, b: &Base, ato: Ato) {
        self.ato = ato;
        self.ato_at = b.age;
        self.done1 = false;
        self.done2 = false;
    }

    /// Um ato em andamento; falso quando acabou (volta a locomoção normal).
    fn action(&mut self, b: &mut Base, rig: &Rig, m: &Mundo, t: i64, dt: f64) -> bool {
        if self.ato != Ato::Barrigada && (b.ax - self.px).hypot(b.az - self.pz) > 5.5 {
            return false;
        }
        let tau = (t - self.ato_at) as f64;
        match self.ato {
            Ato::Nenhum => false,
            Ato::Barrigada => {
                if tau >= FLOP_TICKS {
                    return false;
                }
                let g = self.goal(b, false);
                let moved = self.move_towards(m, g[0], g[1], if tau < FLOP_AIR { WALK } else { WALK * 0.5 } * dt, 0.3);
                self.speed = moved / dt;
                self.walk = 0.0;
                self.phase = 0.0;
                self.bow = 0.0;
                if moved > 0.01 {
                    self.heading = motion::turn_towards(self.heading, motion::yaw_to(self.last_dx, self.last_dz), 8.0 * dt);
                }
                if tau < FLOP_AIR {
                    self.lie = motion::smooth(tau / FLOP_AIR);
                } else if tau < FLOP_AIR + FLOP_LIE {
                    self.lie = 1.0;
                    if !self.done1 {
                        self.done1 = true;
                        self.splash(b, 1.0);
                    }
                    self.eyes = 0.3;
                } else {
                    self.lie = 1.0 - motion::smooth((tau - FLOP_AIR - FLOP_LIE) / FLOP_UP);
                }
                let l = motion::smooth(self.lie);
                self.tilt = TILT_BELLY * l;
                self.bank = 0.0;
                self.hop = 0.42 * motion::hump(tau, FLOP_AIR) + 0.14 * motion::hump(tau - FLOP_AIR - FLOP_LIE, FLOP_UP);
                self.lying(t, l);
                // Nadadeiras abertas no ar.
                let spread = 20.0 * motion::hump(tau, FLOP_AIR);
                self.arm_l[2] += spread;
                self.arm_r[2] -= spread;
                true
            }
            Ato::Pose => {
                if tau >= POSE_TICKS {
                    return false;
                }
                self.speed = 0.0;
                self.walk = 0.0;
                self.phase = 0.0;
                self.bow = 0.0;
                self.lie = motion::approach(self.lie, 0.0, 0.25 * dt);
                if tau < 8.0 {
                    self.heading = motion::turn_towards(self.heading, motion::yaw_to(b.ox - self.px, b.oz - self.pz), 20.0 * dt);
                }
                self.arm_r = keyframe(&POSE_ARM, tau);
                let ta = motion::smooth((tau - 13.0) / 3.0) * (1.0 - motion::smooth((tau - 28.0) / 6.0));
                self.arm_l[2] = 70.0 * ta;
                self.tilt = -9.0 * ta;
                self.bank = 0.0;
                self.hop = 0.1 * motion::hump(tau - 12.0, 6.0);
                self.head_tilt = 13.0 * ta;
                if tau < 12.0 {
                    // Olha para o cachecol.
                    self.nod = 24.0;
                } else {
                    self.look_at_owner(b, rig);
                }
                // O puxão tira a ponta da frente do peito e a de trás balança.
                self.scarf_held = true;
                self.front_x = -50.0 * motion::hump(tau - 6.0, 8.0);
                self.front_z = 10.0 * motion::hump(tau - 6.0, 8.0);
                self.back_x = 25.0 * motion::hump(tau - 7.0, 10.0);
                if ta > 0.3 {
                    self.eyes = 0.28;
                }
                if !self.done2 && tau >= 12.0 {
                    self.done2 = true;
                    b.emote("♥", HEART, 30, 0.95);
                    self.happy_until = b.age + 20;
                    self.sparkle(b, rig);
                }
                true
            }
            Ato::Imita => {
                if tau >= COPY_TICKS {
                    return false;
                }
                self.speed = 0.0;
                self.walk = 0.0;
                self.phase = 0.0;
                self.arm_r = keyframe(&SALUTE_ARM, tau);
                self.tilt = 0.0;
                self.bank = 0.0;
                self.hop = 0.0;
                self.look_at_owner(b, rig);
                true
            }
        }
    }

    fn head_frame(&mut self, dt: f64) {
        let rel = if self.looking { motion::wrap(self.look_yaw - self.heading) } else { self.gaze_off }.clamp(-75.0, 75.0);
        let want = self.heading + self.wiggle + rel;
        self.head_yaw = if self.head_lock { motion::wrap(want) } else { motion::turn_towards(self.head_yaw, want, 20.0 * dt) };
        let l = motion::smooth(self.lie);
        let pitch = if self.looking { self.look_pitch } else { 0.0 } + self.tilt * (1.0 - l) * 0.8 + self.nod + 4.0 * l;
        self.head_pitch = motion::approach(self.head_pitch, pitch.clamp(-60.0, 75.0), 12.0 * dt);
        self.head_bank = self.bank * if l > 0.5 { 0.7 } else { 0.55 } + self.head_tilt;
    }

    fn write(&self, rig: &mut Rig) {
        let l = motion::smooth(self.lie);
        let y = self.ground_y + sink(self.tilt, self.bank, self.front, self.back, self.bottom, HALF) + self.hop + 0.004;
        let yaw = self.heading + self.wiggle;
        let o = orient(yaw, self.tilt, self.bank);
        rig.pose(self.body, self.px, y, self.pz, o[0], o[1]).roll(self.body, o[2]);
        let n = turned(yaw, self.tilt, self.bank, 0.0, self.neck_y + LIE_NECK_UP * l, self.neck_z + LIE_NECK_FWD * l);
        let h = orient(self.head_yaw, self.head_pitch, self.head_bank);
        rig.pose(self.head, self.px + n[0], y + n[1], self.pz + n[2], h[0], h[1]).roll(self.head, h[2]);
    }

    fn apply_parts(&mut self, rig: &mut Rig) {
        if self.plant > 0.0 {
            let (s, r) = (tilt_sink(self.tilt, self.front, self.back, self.bottom) * self.plant, self.tilt.to_radians());
            self.foot_l_lift -= s * r.cos();
            self.foot_r_lift -= s * r.cos();
            self.foot_l_fwd += s * r.sin();
            self.foot_r_fwd += s * r.sin();
            self.foot_l_turn -= self.tilt * self.plant;
            self.foot_r_turn -= self.tilt * self.plant;
        }
        rig.turn(self.flip_l, self.arm_l[0], self.arm_l[1], self.arm_l[2]).turn(self.flip_r, self.arm_r[0], self.arm_r[1], self.arm_r[2]);
        // A bola de neve só aparecia na guerra de neve com outros jogadores.
        rig.hide(self.ball, true);
        rig.shift(self.foot_l, 0.0, self.foot_l_lift, self.foot_l_fwd).turn(self.foot_l, self.foot_l_turn, 0.0, 0.0);
        rig.shift(self.foot_r, 0.0, self.foot_r_lift, self.foot_r_fwd).turn(self.foot_r, self.foot_r_turn, 0.0, 0.0);
        rig.turn(self.end_back, self.back_x, 0.0, self.back_z).turn(self.end_front, self.front_x, 0.0, self.front_z).hide(self.end_front, self.front_hidden);
        rig.turn(self.tail, 0.0, self.tail_turn, 0.0);
        rig.stretch3(self.eye_l, 1.0, self.eyes, 1.0).stretch3(self.eye_r, 1.0, self.eyes, 1.0);
    }
}

impl Especie for Pinguim {
    fn place(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo) {
        self.px = b.ax;
        self.pz = b.az;
        // O chão sob ele, procurando mais fundo se preciso.
        self.ground_y = (0..3).map(|i| m.chao(self.px, b.ay + 1.0 - 6.0 * i as f64, self.pz, 6.0)).find(|g| !g.is_nan()).unwrap_or(b.ay);
        self.heading = b.ayaw;
        self.last_heading = b.ayaw;
        self.head_yaw = b.ayaw;
        self.head_pitch = 0.0;
        self.head_bank = 0.0;
        self.tilt = 0.0;
        self.bank = 0.0;
        self.hop = 0.0;
        self.lie = 0.0;
        self.bow = 0.0;
        self.walk = 0.0;
        self.phase = 0.0;
        self.speed = 0.0;
        self.modo = Modo::Andando;
        self.modo_at = b.age;
        self.skate_from = -1;
        self.ato = Ato::Nenhum;
        // Chega com um pulinho.
        self.bounce(b.age, 6, 0.22);
        self.rest();
        self.write(rig);
        self.apply_parts(rig);
    }

    fn animate(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        let dt = if self.last_frame < 0 { ATUALIZA_A_CADA } else { (t - self.last_frame).clamp(1, 10) };
        self.last_frame = t;
        self.track_owner(b, t);
        self.rest_ticks = if b.pet_walking || self.ato != Ato::Nenhum || self.modo == Modo::Deslizando { 0 } else { self.rest_ticks + dt };
        self.rest();
        let dt = dt as f64;
        if self.ato == Ato::Nenhum || !self.action(b, rig, m, t, dt) {
            self.ato = Ato::Nenhum;
            self.locomotion(b, rig, m, t, dt);
        }
        if !self.scarf_held {
            let sc = scarf(self.speed, self.phase, self.walk, t, self.lie);
            self.back_x = sc[0];
            self.back_z = sc[1];
            self.front_x = sc[2];
            self.front_z = sc[3];
        }
        // Os olhos: felizes (semicerrados) depois de um carinho; piscam de vez em quando.
        if self.eyes >= 1.0 {
            if t < self.happy_until {
                self.eyes = 0.28;
            } else if t >= self.blink_at {
                self.eyes = 0.12;
                self.blink_at = t + if b.chance(0.2) { 6 } else { 50 + b.sorteio.int(80) as i64 };
            }
        }
        self.head_frame(dt);
        self.write(rig);
        self.apply_parts(rig);
        self.last_heading = self.heading;
    }

    fn on_arrive(&mut self, b: &mut Base, _rig: &mut Rig) {
        self.neve(b, self.px, self.ground_y + 0.3, self.pz, 8, 0.25, 0.2, 0.02);
    }

    fn on_jump(&mut self, b: &mut Base, _rig: &mut Rig, _m: &Mundo) {
        if !matches!(self.ato, Ato::Nenhum | Ato::Imita) || !b.cool("pinguim.pulo", JUMP_COOLDOWN) {
            return;
        }
        if self.modo == Modo::Deslizando && self.lie > 0.5 {
            // Já está de barriga: um pulinho de barriga com neve na aterrissagem.
            self.slide_hop_at = b.age;
            self.slide_hop_landed = false;
            return;
        }
        self.start(b, Ato::Barrigada);
    }

    fn on_swing(&mut self, b: &mut Base, _rig: &mut Rig) {
        if self.ato == Ato::Nenhum && self.modo == Modo::Andando && self.walk == 0.0 && self.lie == 0.0 && b.chance(0.35) && b.cool("pinguim.imita", 80) {
            self.start(b, Ato::Imita);
        }
    }

    fn on_click(&mut self, b: &mut Base, _rig: &mut Rig, _left: bool) {
        let livre = matches!(self.ato, Ato::Nenhum | Ato::Imita) && self.lie < 0.5;
        if livre && b.cool("pinguim.pose", POSE_COOLDOWN) {
            self.start(b, Ato::Pose);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn em_pe_sem_tombo_o_osso_so_tem_yaw() {
        let o = orient(30.0, 0.0, 0.0);
        assert!((o[0] - 30.0).abs() < 1e-9 && o[1].abs() < 1e-9 && o[2].abs() < 1e-9);
        // De barriga (80°): o pitch é o tombo.
        assert!((orient(0.0, 80.0, 0.0)[1] - 80.0).abs() < 1e-9);
    }

    #[test]
    fn de_barriga_o_corpo_sobe_para_nao_entrar_no_chao() {
        assert_eq!(tilt_sink(0.0, 0.2, -0.2, 0.0), 0.0);
        assert!(tilt_sink(80.0, 0.2, -0.2, 0.0) > 0.19);
    }

    #[test]
    fn quadros_chave_interpolam_e_seguram_as_pontas() {
        assert_eq!(keyframe(&SALUTE_ARM, -5.0), [0.0, 0.0, 0.0]);
        assert_eq!(keyframe(&SALUTE_ARM, 3.0), [0.0, 0.0, -95.0]);
        assert_eq!(keyframe(&SALUTE_ARM, 99.0), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn oval_volta_ao_angulo_de_onde_saiu() {
        for angulo in [0.0, 45.0, 170.0, -90.0] {
            let o = oval(10.0, -3.0, 30.0, OVAL_ALONG, OVAL_ACROSS, angulo);
            let a = oval_angle(o[0] - 10.0, o[1] + 3.0, 30.0, OVAL_ALONG, OVAL_ACROSS);
            assert!(motion::wrap(a - angulo).abs() < 1e-6, "{angulo}: {a}");
        }
    }
}
