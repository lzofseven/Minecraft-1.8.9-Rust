//! Água-viva Abissal: uma água-viva bioluminescente que "nada" no ar. A cada `PULSE` ticks o sino contrai e dá
//! um impulso; entre os pulsos ela afunda devagar. Os quatro tentáculos são correntes frouxas com inércia e
//! gravidade leve. Agachar acende uma onda de luz; pular dispara um pulso forte e ela desce planando; clicar
//! troca a paleta do núcleo (clique esquerdo: um choquinho de faíscas); parada 10 s, dorme pulsando devagar.

use crate::pets::base::{Base, Particula, ATUALIZA_A_CADA};
use crate::pets::motion::{self, Chain};
use crate::pets::mundo::Mundo;
use crate::pets::rig::Rig;
use crate::pets::Especie;

const PULSE: i64 = 24;
const SLEEP_PULSE: i64 = 48;
const CLOSE: f64 = 0.22;
const RISE: f64 = 0.32;
const SQUEEZE: f64 = 0.2;
const STRETCH: f64 = 0.1;
const LIFT: f64 = 0.09;
const SLEEP_LIFT: f64 = 0.05;
const KICK: f64 = 0.035;
const BOOST: f64 = 2.0;
const BOOST_UP: i64 = 12;
const BOOST_GLIDE: i64 = 60;
const WAVE_STEP: i64 = 4;
const WAVE_FADE: i64 = 8;
const SLEEP_AFTER: i64 = 200;
const TENTACLES: usize = 4;
const JOINTS: usize = 4;
const GRAVITY: f64 = 0.09;
const DAMPING: f64 = 0.82;
const MAX_JOINT: f64 = 0.6;
const OPEN_FLARE: [f64; 3] = [26.0, 10.0, -8.0];
const CLOSED_FLARE: [f64; 3] = [6.0, -6.0, -10.0];
const DROOP: f64 = 0.6;
const WIGGLE: f64 = 10.0;
const SPRING: f64 = 0.09;
const FRICTION: f64 = 0.72;
const MAX_SPEED: f64 = 1.2;
const AWAKE_SPOT: [f64; 3] = [0.0, 2.2, 0.0];
const SLEEP_SPOT: [f64; 3] = [0.0, 1.15, 0.0];
const GLASS_LIGHT: i32 = 12;
const ARM_LIGHT: i32 = 14;
const SEGMENT_LIGHT: i32 = 13;
const TIP_LIGHT: i32 = 15;
const CORE_LIGHT: i32 = 15;
const GLASS_SLEEP: i32 = 7;
const ARM_SLEEP: i32 = 6;
const SEGMENT_SLEEP: i32 = 6;
const TIP_SLEEP: i32 = 8;
const CORE_SLEEP: i32 = 6;
const CORE_SPIN: f64 = 0.75;

/// (visual do núcleo, cor do brilho).
type Shade = (&'static str, u32);
const PALETTES: [(&str, &[Shade]); 4] = [
    ("Aurora", &[("bloco:minecraft:pearlescent_froglight", 0xF29BFF), ("bloco:minecraft:verdant_froglight", 0x7DFFB2), ("bloco:minecraft:ochre_froglight", 0xFFD166)]),
    ("Abissal", &[("bloco:minecraft:sea_lantern", 0x5AD1FF), ("bloco:minecraft:pearlescent_froglight", 0x9B7BFF)]),
    ("Coral", &[("bloco:minecraft:pearlescent_froglight", 0xFF7AB8), ("bloco:minecraft:ochre_froglight", 0xFFAE5C)]),
    ("Esmeralda", &[("bloco:minecraft:verdant_froglight", 0x52FFA8), ("bloco:minecraft:sea_lantern", 0x6FE7FF)]),
];

/// Quanto o sino está fechado (0..1) numa fase do pulso: fecha rápido, abre devagar.
fn stroke(phase: f64) -> f64 {
    let p = phase - phase.floor();
    if p < CLOSE { motion::smooth(p / CLOSE) } else { 1.0 - motion::smooth((p - CLOSE) / (1.0 - CLOSE)) }
}

/// Sobe no começo do pulso e afunda devagar no resto (-1..1).
fn lift(phase: f64) -> f64 {
    let p = phase - phase.floor();
    if p < RISE { -(std::f64::consts::PI * p / RISE).cos() } else { (std::f64::consts::PI * (p - RISE) / (1.0 - RISE)).cos() }
}

/// A altura do pulso forte: dispara para cima e desce planando.
fn boost(ticks: f64, height: f64) -> f64 {
    if ticks < 0.0 || ticks >= (BOOST_UP + BOOST_GLIDE) as f64 {
        return 0.0;
    }
    if ticks < BOOST_UP as f64 {
        let u = 1.0 - ticks / BOOST_UP as f64;
        return height * (1.0 - u * u * u);
    }
    height * (1.0 - motion::smooth((ticks - BOOST_UP as f64) / BOOST_GLIDE as f64))
}

/// Até onde o pulso forte cabe sob um teto.
fn room(height: f64, free: impl Fn(f64) -> bool) -> f64 {
    let mut up = 0.5;
    while up < height + 0.85 {
        if !free(up) {
            return (up - 0.85).clamp(0.0, height);
        }
        up += 0.5;
    }
    height
}

fn wave_light(ticks: i64, ring: usize, base: i32) -> i32 {
    let since = ticks - ring as i64 * WAVE_STEP;
    if since < 0 || since >= WAVE_STEP + WAVE_FADE {
        return base;
    }
    if since < WAVE_STEP {
        return 15;
    }
    (15.0 - (15 - base) as f64 * (since - WAVE_STEP) as f64 / WAVE_FADE as f64).round() as i32
}

fn flare(segment: usize, closed: f64) -> f64 {
    OPEN_FLARE[segment] + (CLOSED_FLARE[segment] - OPEN_FLARE[segment]) * closed
}

fn push(graus: f64) -> f64 {
    GRAVITY * graus.to_radians().tan()
}

struct Tentacle {
    chain: Chain,
    px: [f64; JOINTS],
    py: [f64; JOINTS],
    pz: [f64; JOINTS],
}

impl Tentacle {
    fn new(gap: f64) -> Self {
        Self { chain: Chain::new(JOINTS, gap, false, 0.0, 0.0, 0.0, 0.0), px: [0.0; JOINTS], py: [0.0; JOINTS], pz: [0.0; JOINTS] }
    }
    fn hang(&mut self, x: f64, y: f64, z: f64) {
        for i in 0..JOINTS {
            self.chain.x[i] = x;
            self.chain.y[i] = y - self.chain.gap * i as f64;
            self.chain.z[i] = z;
        }
        self.px.copy_from_slice(&self.chain.x);
        self.py.copy_from_slice(&self.chain.y);
        self.pz.copy_from_slice(&self.chain.z);
    }
    fn step(&mut self, x: f64, y: f64, z: f64, push_x: &[f64; JOINTS], push_z: &[f64; JOINTS]) {
        for i in 1..JOINTS {
            let mx = ((self.chain.x[i] - self.px[i]) * DAMPING).clamp(-MAX_JOINT, MAX_JOINT);
            let my = ((self.chain.y[i] - self.py[i]) * DAMPING).clamp(-MAX_JOINT, MAX_JOINT);
            let mz = ((self.chain.z[i] - self.pz[i]) * DAMPING).clamp(-MAX_JOINT, MAX_JOINT);
            self.px[i] = self.chain.x[i];
            self.py[i] = self.chain.y[i];
            self.pz[i] = self.chain.z[i];
            self.chain.x[i] += mx + push_x[i];
            self.chain.y[i] += my;
            self.chain.z[i] += mz + push_z[i];
        }
        self.chain.sag(GRAVITY);
        self.chain.lead(x, y, z);
    }
}

pub struct AguaViva {
    bell: usize,
    core: usize,
    glass: Vec<usize>,
    arms: Vec<usize>,
    seg_bone: [[usize; JOINTS]; TENTACLES],
    seg_part: [[usize; JOINTS]; TENTACLES],
    seg_yaw: [[f64; JOINTS]; TENTACLES],
    tentacles: [Tentacle; TENTACLES],
    gap: f64,
    corner: f64,
    x: f64,
    y: f64,
    z: f64,
    vx: f64,
    vz: f64,
    base_y: f64,
    yaw: f64,
    lean: f64,
    bank: f64,
    sxz: f64,
    sy: f64,
    bob: f64,
    boost_height: f64,
    rest_ticks: i64,
    stroke_at: i64,
    last_frame: i64,
    boost_at: i64,
    wave_at: i64,
    zap_at: i64,
    nudged_at: i64,
    strokes: i64,
    period: i64,
    palette: usize,
    step: usize,
    rings_done: i64,
    chimed: usize,
    asleep: bool,
    strong: bool,
}

pub fn novo(b: &mut Base, rig: &mut Rig) -> Box<dyn Especie> {
    let mut seg_bone = [[0; JOINTS]; TENTACLES];
    let mut seg_part = [[0; JOINTS]; TENTACLES];
    for k in 0..TENTACLES {
        for j in 0..JOINTS {
            let nome = format!("t{}s{}", k + 1, j + 1);
            seg_bone[k][j] = rig.bone(&nome);
            seg_part[k][j] = rig.part(&nome);
        }
    }
    // Comprido em y antes do próprio giro.
    let gap = rig.model.parts[seg_part[0][0]].size[1];
    let corner = rig.model.parts[rig.part("borda")].size[0] / 2.0 * 0.75;
    // O espaço que o sino e os tentáculos precisam sobre o ponto dele.
    b.body_radius = 0.5;
    b.body_lift = 1.4;
    b.body_height = 1.4;
    let a = AguaViva {
        bell: rig.bone("sino"),
        core: rig.part("nucleo"),
        glass: rig.group("sino"),
        arms: rig.group("braco"),
        seg_bone,
        seg_part,
        seg_yaw: [[0.0; JOINTS]; TENTACLES],
        tentacles: std::array::from_fn(|_| Tentacle::new(gap)),
        gap,
        corner,
        x: 0.0,
        y: 0.0,
        z: 0.0,
        vx: 0.0,
        vz: 0.0,
        base_y: 0.0,
        yaw: 0.0,
        lean: 0.0,
        bank: 0.0,
        sxz: 1.0,
        sy: 1.0,
        bob: 1.0,
        boost_height: BOOST,
        rest_ticks: 0,
        stroke_at: 0,
        last_frame: -1,
        boost_at: -10_000,
        wave_at: -10_000,
        zap_at: -10_000,
        nudged_at: -10_000,
        strokes: 0,
        period: PULSE,
        palette: 0,
        step: 0,
        rings_done: 0,
        chimed: JOINTS,
        asleep: false,
        strong: false,
    };
    rig.visual(a.core, a.shade().0);
    Box::new(a)
}

impl AguaViva {
    fn shade(&self) -> Shade {
        let s = PALETTES[self.palette].1;
        s[self.step % s.len()]
    }

    fn home(&self, b: &Base, m: &Mundo) -> [f64; 3] {
        let spot = if self.asleep { SLEEP_SPOT } else { AWAKE_SPOT };
        let at = b.anchor_point(spot[0], spot[1], spot[2]);
        if !self.asleep && !m.livre(at[0], at[1] + 0.2, at[2]) {
            return b.anchor_point(SLEEP_SPOT[0], SLEEP_SPOT[1], SLEEP_SPOT[2]);
        }
        at
    }

    fn follow(&mut self, h: [f64; 3]) {
        self.vx = self.vx * FRICTION + (h[0] - self.x) * SPRING;
        self.vz = self.vz * FRICTION + (h[2] - self.z) * SPRING;
        let speed = self.vx.hypot(self.vz);
        if speed > MAX_SPEED {
            self.vx *= MAX_SPEED / speed;
            self.vz *= MAX_SPEED / speed;
        }
        self.x += self.vx;
        self.z += self.vz;
        let dy = h[1] - self.base_y;
        self.base_y += dy * (0.12 + dy.abs() * 0.08).min(0.6);
    }

    fn pose_bell(&self, rig: &mut Rig) {
        rig.pose(self.bell, self.x, self.y, self.z, self.yaw, self.lean).roll(self.bell, -self.bank).scale3(self.bell, self.sxz, self.sy, self.sxz);
    }

    /// A raiz do tentáculo `k`, sob a borda do sino.
    fn root(&self, rig: &Rig, k: usize) -> [f64; 3] {
        let l = if k == 0 || k == 3 { self.corner } else { -self.corner } * self.sxz;
        let f = if k < 2 { self.corner } else { -self.corner } * self.sxz;
        let u = -0.01 * self.sy;
        let (sin, cos) = (-self.bank).to_radians().sin_cos();
        rig.world(self.bell, l * cos - u * sin, l * sin + u * cos, f)
    }

    fn pose_tentacles(&mut self, rig: &mut Rig) {
        for k in 0..TENTACLES {
            let c = &self.tentacles[k].chain;
            for j in 0..JOINTS - 1 {
                let (dx, dy, dz) = (c.x[j + 1] - c.x[j], c.y[j + 1] - c.y[j], c.z[j + 1] - c.z[j]);
                // Pendurado reto para baixo: mantém o yaw (sem girar à toa).
                if dx.hypot(dz) > self.gap * 0.02 {
                    self.seg_yaw[k][j] = motion::yaw_to(dx, dz);
                }
                rig.pose(self.seg_bone[k][j], c.x[j] + dx / 2.0, c.y[j] + dy / 2.0, c.z[j] + dz / 2.0, self.seg_yaw[k][j], motion::pitch_to(dx, dy, dz));
            }
            let tip = JOINTS - 1;
            rig.pose(self.seg_bone[k][tip], c.x[tip], c.y[tip], c.z[tip], self.yaw, 0.0);
        }
    }

    fn point(&self, k: usize, j: usize) -> [f64; 3] {
        let c = &self.tentacles[k].chain;
        if j >= JOINTS - 1 {
            return [c.x[JOINTS - 1], c.y[JOINTS - 1], c.z[JOINTS - 1]];
        }
        [(c.x[j] + c.x[j + 1]) / 2.0, (c.y[j] + c.y[j + 1]) / 2.0, (c.z[j] + c.z[j + 1]) / 2.0]
    }

    fn doze(&mut self, b: &mut Base, t: i64) {
        let sleepy = self.rest_ticks >= SLEEP_AFTER && t - self.nudged_at >= SLEEP_AFTER && t - self.boost_at >= BOOST_UP + BOOST_GLIDE;
        if sleepy == self.asleep {
            return;
        }
        self.asleep = sleepy;
        self.period = if sleepy { SLEEP_PULSE } else { PULSE };
        self.stroke_at = t;
        if !sleepy {
            b.particle(Particula::Bolha, self.x, self.y + 0.1, self.z, 4, 0.2, 0.1, 0.2, 0.02, 0);
        }
    }

    fn rhythm(&mut self, b: &mut Base, rig: &mut Rig, t: i64) {
        if t - self.stroke_at < self.period {
            return;
        }
        self.stroke_at += (t - self.stroke_at) / self.period * self.period;
        self.strokes += 1;
        self.strong = false;
        if self.asleep {
            return;
        }
        if t - self.boost_at >= BOOST_UP + BOOST_GLIDE {
            let f = motion::local(self.yaw, 0.0, 0.0, 0.0, 1.0);
            self.vx += f[0] * KICK;
            self.vz += f[2] * KICK;
        }
        if self.strokes % 2 == 0 {
            self.step += 1;
            rig.visual(self.core, self.shade().0);
        }
        if b.chance(0.5) {
            let (k, j) = (b.sorteio.int(TENTACLES), b.sorteio.int(JOINTS));
            let p = self.point(k, j);
            b.particle(Particula::Faisca, p[0], p[1], p[2], 1, 0.05, 0.05, 0.05, 0.0, 0);
        }
    }

    fn lights(&self, rig: &mut Rig, t: i64, closed: f64, boost_ticks: i64) {
        let flash = t - self.wave_at < 6 || (0..6).contains(&boost_ticks);
        let light = if self.asleep {
            GLASS_SLEEP + (2.0 * closed).round() as i32
        } else if flash {
            15
        } else {
            GLASS_LIGHT + (3.0 * closed).round() as i32
        };
        for &g in &self.glass {
            rig.light(g, light);
        }
        rig.light(self.core, if self.asleep { CORE_SLEEP + (4.0 * closed).round() as i32 } else { CORE_LIGHT });
        for &a in &self.arms {
            rig.light(a, if self.asleep { ARM_SLEEP } else { ARM_LIGHT });
        }
        let zapped = t - self.zap_at < 8;
        for k in 0..TENTACLES {
            for j in 0..JOINTS {
                let base = match (j == JOINTS - 1, self.asleep) {
                    (true, true) => TIP_SLEEP,
                    (true, false) => TIP_LIGHT,
                    (false, true) => SEGMENT_SLEEP,
                    (false, false) => SEGMENT_LIGHT,
                };
                rig.light(self.seg_part[k][j], if zapped { 15 } else { wave_light(t - self.wave_at, j, base) });
            }
        }
    }

    /// O contorno da cor nova que desce pelos tentáculos a cada troca de cor e na onda de luz.
    fn glows(&self, rig: &mut Rig, t: i64) {
        let (mut ring, mut front) = (usize::MAX, usize::MAX);
        if !self.asleep {
            let (since, wave) = (t - self.stroke_at, t - self.wave_at);
            if self.strokes % 2 == 0 && since < WAVE_STEP * JOINTS as i64 {
                ring = (since / WAVE_STEP) as usize;
            }
            if (0..WAVE_STEP * JOINTS as i64).contains(&wave) {
                front = (wave / WAVE_STEP) as usize;
            }
        }
        let cor = self.shade().1;
        for k in 0..TENTACLES {
            for j in 0..JOINTS {
                rig.glow(self.seg_part[k][j], (j == ring || j == front).then_some(cor));
            }
        }
    }

    fn ring(&self, b: &mut Base, cx: f64, cy: f64, cz: f64, radius: f64, rgb: u32) {
        for i in 0..12 {
            let a = i as f64 * std::f64::consts::PI / 6.0;
            b.particle(Particula::Po, cx + a.cos() * radius, cy, cz + a.sin() * radius, 1, 0.0, 0.0, 0.0, 0.0, rgb);
        }
    }

    fn effects(&mut self, b: &mut Base, t: i64, rising: bool, gliding: bool, boost_ticks: i64) {
        let since = t - self.wave_at;
        while self.chimed < JOINTS && since >= self.chimed as i64 * WAVE_STEP {
            let ring = self.chimed;
            self.chimed += 1;
            for k in 0..TENTACLES {
                let p = self.point(k, ring);
                b.particle(Particula::Faisca, p[0], p[1], p[2], 1, 0.03, 0.03, 0.03, 0.0, 0);
            }
            if ring == JOINTS - 1 {
                b.particle(Particula::Po, self.x, self.y - 0.55, self.z, 6, 0.25, 0.1, 0.25, 0.0, self.shade().1);
            }
        }
        if rising {
            b.particle(Particula::Bolha, self.x, self.y - 0.05, self.z, 2, 0.15, 0.05, 0.15, 0.01, 0);
            if self.rings_done < 2 && boost_ticks >= 4 * (self.rings_done + 1) {
                self.rings_done += 1;
                self.ring(b, self.x, self.y, self.z, 0.28 + 0.07 * self.rings_done as f64, self.shade().1);
            }
        } else if gliding && t / ATUALIZA_A_CADA % 3 == 0 {
            let tip = self.point(b.sorteio.int(TENTACLES), JOINTS - 1);
            b.particle(Particula::Gota, tip[0], tip[1] - 0.03, tip[2], 1, 0.0, 0.0, 0.0, 0.0, 0);
            if b.chance(0.35) {
                b.particle(Particula::Bolha, self.x, self.y + 0.1, self.z, 1, 0.2, 0.1, 0.2, 0.01, 0);
            }
        }
        if self.asleep && b.cool("zzz", 140) {
            b.emote("zZz", 0x9ADFFF, 40, 0.75);
        }
    }
}

impl Especie for AguaViva {
    fn place(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo) {
        let home = self.home(b, m);
        self.x = home[0];
        self.y = home[1];
        self.z = home[2];
        self.base_y = self.y;
        self.vx = 0.0;
        self.vz = 0.0;
        self.yaw = b.ayaw;
        self.lean = 0.0;
        self.bank = 0.0;
        self.sxz = 1.0;
        self.sy = 1.0;
        self.bob = 1.0;
        self.pose_bell(rig);
        for k in 0..TENTACLES {
            let r = self.root(rig, k);
            self.tentacles[k].hang(r[0], r[1], r[2]);
        }
        self.pose_tentacles(rig);
    }

    fn animate(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        let steps = if self.last_frame < 0 { 1 } else { ((t - self.last_frame) / ATUALIZA_A_CADA).clamp(1, 5) };
        self.last_frame = t;
        self.rest_ticks = if b.pet_walking { 0 } else { self.rest_ticks + steps * ATUALIZA_A_CADA };
        self.doze(b, t);
        self.rhythm(b, rig, t);
        let phase = (t - self.stroke_at) as f64 / self.period as f64;
        let boost_ticks = t - self.boost_at;
        let rising = (0..BOOST_UP).contains(&boost_ticks);
        let gliding = (BOOST_UP..BOOST_UP + BOOST_GLIDE).contains(&boost_ticks);
        let closed = stroke(phase);
        let c = closed * if self.asleep { 0.5 } else if self.strong { 1.4 } else { 1.0 };
        let home = self.home(b, m);
        for _ in 0..steps {
            self.follow(home);
        }
        self.bob = motion::approach(self.bob, if rising || gliding { 0.0 } else { 1.0 }, 0.1 * steps as f64);
        self.y = self.base_y + self.bob * if self.asleep { SLEEP_LIFT } else { LIFT } * lift(phase) + boost(boost_ticks as f64, self.boost_height);
        self.yaw = motion::turn_towards(self.yaw, b.ayaw + 12.0 * (t as f64 / 70.0).sin(), 4.0 * steps as f64);
        let (ahead, side) = (motion::local(self.yaw, 0.0, 0.0, 0.0, 1.0), motion::local(self.yaw, 0.0, 1.0, 0.0, 0.0));
        // O topo vai na frente, como uma água-viva nadando.
        self.lean = motion::ease(self.lean, ((self.vx * ahead[0] + self.vz * ahead[2]) * 40.0).clamp(-20.0, 20.0), 0.35);
        self.bank = motion::ease(self.bank, ((self.vx * side[0] + self.vz * side[2]) * 40.0).clamp(-20.0, 20.0), 0.35);
        if gliding {
            // Abre bem, como um paraquedas.
            let open = 0.07 * motion::hump((boost_ticks - BOOST_UP) as f64, BOOST_GLIDE as f64);
            self.sxz = 1.0 + open;
            self.sy = 1.0 - open * 1.2;
        } else {
            self.sxz = 1.0 - SQUEEZE * c;
            self.sy = 1.0 + STRETCH * c;
        }
        self.pose_bell(rig);
        rig.turn(self.core, 0.0, t as f64 * CORE_SPIN % 360.0, 0.0);
        let (swing, swing2) = (6.0 * (t as f64 / 9.0).sin(), 6.0 * (t as f64 / 11.0).cos());
        rig.turn(self.arms[0], self.lean * 0.6 + swing, 0.0, -self.bank * 0.6 + swing2);
        rig.turn(self.arms[1], self.lean * 0.6 - swing2 * 0.7, 0.0, -self.bank * 0.6 + swing * 0.7);
        let shape = if gliding { 0.0 } else { closed };
        let droop = if self.asleep { DROOP } else { 1.0 };
        let (mut push_x, mut push_z) = ([0.0; JOINTS], [0.0; JOINTS]);
        for k in 0..TENTACLES {
            let r = self.root(rig, k);
            let (mut rx, mut rz) = (r[0] - self.x, r[2] - self.z);
            let rl = rx.hypot(rz);
            if rl < 1e-6 {
                rx = 0.0;
                rz = 1.0;
            } else {
                rx /= rl;
                rz /= rl;
            }
            for j in 1..JOINTS {
                let out = push(flare(j - 1, shape) * droop);
                let around = push(WIGGLE * (t as f64 / 7.0 - j as f64 * 1.1 + k as f64 * 1.7).sin()) * j as f64 / (JOINTS - 1) as f64;
                push_x[j] = rx * out - rz * around;
                push_z[j] = rz * out + rx * around;
            }
            for _ in 0..steps {
                self.tentacles[k].step(r[0], r[1], r[2], &push_x, &push_z);
            }
        }
        self.pose_tentacles(rig);
        self.lights(rig, t, closed, boost_ticks);
        self.glows(rig, t);
        self.effects(b, t, rising, gliding, boost_ticks);
    }

    fn on_arrive(&mut self, b: &mut Base, _rig: &mut Rig) {
        b.particle(Particula::Bolha, self.x, self.y + 0.1, self.z, 8, 0.25, 0.2, 0.25, 0.02, 0);
        b.particle(Particula::Faisca, self.x, self.y, self.z, 5, 0.3, 0.3, 0.3, 0.0, 0);
    }

    fn on_jump(&mut self, b: &mut Base, _rig: &mut Rig, m: &Mundo) {
        if !b.cool("pulso", 60) {
            return;
        }
        self.nudged_at = b.age;
        self.boost_at = b.age;
        self.stroke_at = b.age;
        self.strong = true;
        self.rings_done = 0;
        let (x, top, z) = (self.x, self.y, self.z);
        self.boost_height = room(BOOST, |up| m.livre(x, top + up, z));
        self.ring(b, self.x, self.y, self.z, 0.28, self.shade().1);
        b.particle(Particula::Bolha, self.x, self.y - 0.05, self.z, 6, 0.2, 0.05, 0.2, 0.02, 0);
    }

    fn on_sneak(&mut self, b: &mut Base, _rig: &mut Rig, down: bool) {
        if !down || !b.cool("onda", 60) {
            return;
        }
        self.nudged_at = b.age;
        self.wave_at = b.age;
        self.chimed = 0;
    }

    fn on_click(&mut self, b: &mut Base, rig: &mut Rig, left: bool) {
        if left {
            // O choquinho: as faíscas estalam em volta dela mesma.
            if b.cool("choque", 80) {
                self.nudged_at = b.age;
                self.zap_at = b.age;
                b.emote("⚡", 0xFFE45C, 24, 0.8);
                b.particle(Particula::Faisca, self.x, self.y - 0.25, self.z, 12, 0.3, 0.3, 0.3, 0.05, 0);
            }
            return;
        }
        if !b.cool("paleta", 40) {
            return;
        }
        self.nudged_at = b.age;
        self.palette = (self.palette + 1) % PALETTES.len();
        self.step = 0;
        let now = self.shade();
        rig.visual(self.core, now.0);
        self.ring(b, self.x, self.y + 0.15, self.z, 0.36, now.1);
        b.particle(Particula::Faisca, self.x, self.y + 0.15, self.z, 6, 0.25, 0.2, 0.25, 0.0, 0);
        b.emote(PALETTES[self.palette].0, now.1, 30, 0.8);
        self.wave_at = b.age;
        self.chimed = JOINTS;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulso_fecha_rapido_e_abre_devagar() {
        assert_eq!(stroke(0.0), 0.0);
        assert!((stroke(CLOSE) - 1.0).abs() < 1e-9);
        assert!(stroke(0.6) > 0.0 && stroke(0.6) < 1.0);
        assert!(stroke(0.999) < 0.01);
    }

    #[test]
    fn pulso_forte_sobe_e_volta_ao_zero() {
        assert_eq!(boost(-1.0, 2.0), 0.0);
        assert!((boost(BOOST_UP as f64, 2.0) - 2.0).abs() < 1e-9);
        assert_eq!(boost((BOOST_UP + BOOST_GLIDE) as f64, 2.0), 0.0);
        assert!(boost(40.0, 2.0) > 0.0 && boost(40.0, 2.0) < 2.0);
    }

    #[test]
    fn teto_limita_o_pulso_forte() {
        assert_eq!(room(2.0, |_| true), 2.0);
        assert!((room(2.0, |up| up < 1.5) - 0.65).abs() < 1e-9);
        assert_eq!(room(2.0, |_| false), 0.0);
    }

    #[test]
    fn onda_de_luz_passa_por_cada_anel() {
        assert_eq!(wave_light(0, 0, 13), 15);
        assert_eq!(wave_light(0, 1, 13), 13);
        assert_eq!(wave_light(WAVE_STEP, 1, 13), 15);
        assert_eq!(wave_light(WAVE_STEP + WAVE_FADE, 0, 13), 13);
    }
}
