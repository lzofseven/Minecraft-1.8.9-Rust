//! Disco Voador: um mini disco voador cromado com cúpula de vidro, um tripulante de um olho só com antena e um anel
//! de luzes que gira trocando de cor. Paira acima do ponto onde está, acompanha o dono mirando um pouco à frente do
//! movimento e, de vez em quando, faz um zigue-zague de OVNI. Agachar liga o raio trator sobre o dono (olhando para
//! o disco: o tripulante acena e ele dá uma pirueta); pular faz um salto de dobra; clique esquerdo escaneia o dono;
//! parado 10 s, pousa, abre a cúpula e o tripulante sobe para olhar.

use crate::pets::base::{Base, Particula, ATUALIZA_A_CADA};
use crate::pets::motion;
use crate::pets::mundo::Mundo;
use crate::pets::rig::Rig;
use crate::pets::Especie;
use std::f64::consts::{PI, TAU};

/// Altura de pairo sobre o chão do próprio ponto (mais baixo sob teto baixo, no ombro num túnel).
const HOVER: f64 = 2.3;
const LOW_HOVER: f64 = 2.0;
const SHOULDER: f64 = 1.35;
/// A primeira chegada desce desta altura acima do ponto.
const ARRIVE_DROP: f64 = 1.2;
/// Seguindo: fatia do caminho por atualização (mais quando longe) e quantos ticks do movimento ele mira à frente.
const FOLLOW: f64 = 0.3;
const CATCH_UP: f64 = 0.55;
const LEAD: f64 = 3.0;
/// Quão rápido o "atrás do dono" acompanha o olhar dele (graus por tick): andando e só girando a câmera.
const FACE_WALKING: f64 = 12.0;
const FACE_STANDING: f64 = 2.5;
/// O pairo: balanço (blocos, ticks por ciclo) e oscilação (graus, ticks por ciclo).
const BOB: f64 = 0.055;
const BOB_PERIOD: f64 = 46.0;
const WOBBLE: f64 = 1.6;
const WOBBLE_PERIOD: f64 = 110.0;
/// Inclinar para o movimento (graus na velocidade cheia, em blocos por tick) e quão rápido o casco vira.
const MAX_LEAN: f64 = 8.0;
const FULL_SPEED: f64 = 0.25;
const TURN: f64 = 7.0;
/// O anel de luzes, em graus por tick: cruzeiro, sob o raio, escaneando, pousado; e o máximo de giro por atualização.
const SPIN: f64 = 12.0;
const SPIN_BEAM: f64 = 20.0;
const SPIN_SCAN: f64 = 24.0;
const SPIN_LANDED: f64 = 0.0;
const MAX_SPIN_STEP: f64 = 30.0;
/// Ticks entre dois passos de cor do anel.
const COLOR_STEP: i64 = 6;
/// As cores do anel, na ordem em que correm em volta; o raio deixa tudo verdejante e o escaneamento ocre.
const COLORS: [&str; 3] = ["bloco:minecraft:pearlescent_froglight", "bloco:minecraft:verdant_froglight", "bloco:minecraft:ochre_froglight"];
const VERDANT: usize = 1;
const OCHRE: usize = 2;
/// Níveis de luz: rodando, estacionado e o emissor estacionado.
const LIGHT_ON: i32 = 15;
const LIGHT_PARKED: i32 = 8;
const EMITTER_PARKED: i32 = 6;
/// O zigue-zague: duração, ticks no primeiro salto, e a espera entre dois (mínimo e máximo).
const ZIG_TICKS: i64 = 12;
const ZIG_HOLD: f64 = 6.0;
const ZIG_MIN: i64 = 200;
const ZIG_MAX: i64 = 400;
/// Os dois saltos (esquerda, cima, frente em blocos).
const ZIG_A: [f64; 3] = [0.75, 0.12, 0.25];
const ZIG_B: [f64; 3] = [-0.6, -0.08, 0.5];
/// O salto de dobra: espera, ticks do rastro de faíscas, quão perto e longe do dono ele sai e quanto à frente quando estava em cima dele.
const WARP_COOL: i64 = 80;
const TRAIL: i64 = 24;
const WARP_MIN: f64 = 0.45;
const WARP_MAX: f64 = 2.4;
const WARP_FRONT: f64 = 1.2;
/// O raio: fatia do caminho para baixo e para cima por atualização, giro (graus por tick) e fundura do topo sob o centro.
const BEAM_DOWN: f64 = 0.2;
const BEAM_UP: f64 = 0.34;
const BEAM_SPIN: f64 = 4.0;
const EMITTER: f64 = 0.09;
const BEAM_COOL: i64 = 20;
/// A pirueta: espera, pausa antes do giro, ticks do giro e do aceno; o pulinho (blocos), o aceno (graus) e quão perto o dono precisa olhar.
const PIROUETTE_COOL: i64 = 120;
const ROLL_DELAY: i64 = 8;
const ROLL_TICKS: f64 = 16.0;
const WAVE_TICKS: i64 = 32;
const HOP: f64 = 0.35;
const WAVE: f64 = 25.0;
const LOOK_DEGREES: f64 = 15.0;
/// O escaneamento: ticks do anel da cabeça aos pés, até onde o dono pode se afastar, a inclinação para ele e a altura dele.
const SCAN_TICKS: f64 = 22.0;
const SCAN_RANGE: f64 = 10.0;
const SCAN_TILT: f64 = 12.0;
const OWNER_HEIGHT: f64 = 1.8;
/// Pouso: ticks parado antes de pousar, quão para o lado, altura do centro apoiado no emissor, subida do tripulante e abertura da cúpula.
const LAND_AFTER: i64 = 200;
const LAND_SIDE: f64 = 1.3;
const REST: f64 = 0.105;
const CREW_RISE: f64 = 0.07;
const DOME_OPEN: f64 = 108.0;
const GREEN: u32 = 0x7DFF6B;
const FLASH_COLOR: u32 = 0xB6FFAA;
const ROD: u32 = 0xFFFFFF;

// ================= regras puras =================

/// O zigue-zague {ticks} depois de começar: dois saltos repentinos (esquerda, cima, frente) e a volta; zeros fora dele.
fn zigzag(ticks: f64) -> [f64; 3] {
    match zig_hop(ticks) {
        h if h < 0 => [0.0; 3],
        0 => ZIG_A,
        _ => ZIG_B,
    }
}

/// Qual salto do zigue-zague aparece {ticks} depois de começar (0 ou 1), ou -1 em casa.
fn zig_hop(ticks: f64) -> i32 {
    if ticks < 0.0 || ticks >= ZIG_TICKS as f64 {
        -1
    } else if ticks < ZIG_HOLD {
        0
    } else {
        1
    }
}

/// A cor (índice em COLORS) da luz {light} no passo {step}: as cores correm em volta uma luz por passo, no sentido do giro.
fn color_of(light: usize, step: i64) -> usize {
    (light as i64 - step).rem_euclid(COLORS.len() as i64) as usize
}

/// Quanto o anel gira numa atualização de {ticks} a {rate} graus por tick, nunca mais que MAX_SPIN_STEP.
fn spin_step(rate: f64, ticks: i64) -> f64 {
    (rate.max(0.0) * ticks as f64).min(MAX_SPIN_STEP)
}

/// A inclinação (graus, frente para baixo) numa velocidade horizontal em blocos por tick.
fn lean(speed: f64) -> f64 {
    MAX_LEAN.min(speed.max(0.0) / FULL_SPEED * MAX_LEAN)
}

/// Onde o salto de dobra sai: o ponto do disco (x, z) espelhado pelo dono (ox, oz), no máximo WARP_MAX dele; à frente dele (yaw) quando estava em cima da cabeça. [x, z].
fn warp_spot(ox: f64, oz: f64, yaw: f64, x: f64, z: f64) -> [f64; 2] {
    let (dx, dz) = (ox - x, oz - z);
    let d = dx.hypot(dz);
    if d < WARP_MIN {
        return motion::beside(ox, oz, yaw, 0.0, -WARP_FRONT);
    }
    let k = d.min(WARP_MAX) / d;
    [ox + dx * k, oz + dz * k]
}

/// O giro da pirueta {ticks} depois de começar: uma volta (0 a 360 graus, suave), 0 fora dela.
fn roll(ticks: f64) -> f64 {
    if ticks <= 0.0 || ticks >= ROLL_TICKS {
        0.0
    } else {
        360.0 * motion::smooth(ticks / ROLL_TICKS)
    }
}

/// A altura do anel de escaneamento {ticks} depois de começar: de {top} (sobre a cabeça) a {bottom} (os pés).
fn scan_height(ticks: f64, top: f64, bottom: f64) -> f64 {
    top + (bottom - top) * motion::smooth(ticks / SCAN_TICKS)
}

/// O esticar do raio para um disco cujo centro está {height} blocos sobre o chão (o modelo chega ao chão a partir de HOVER).
fn beam_scale(height: f64) -> f64 {
    ((height - EMITTER) / (HOVER - EMITTER)).clamp(0.2, 1.6)
}

/// Um anel plano de pó colorido.
fn dust_ring(b: &mut Base, cx: f64, cy: f64, cz: f64, radius: f64, rgb: u32, count: u32) {
    for i in 0..count {
        let a = i as f64 * TAU / count as f64;
        b.particle(Particula::Po, cx + a.cos() * radius, cy, cz + a.sin() * radius, 1, 0.0, 0.0, 0.0, 0.0, rgb);
    }
}

fn flash(b: &mut Base, fx: f64, fy: f64, fz: f64) {
    b.particle(Particula::Po, fx, fy, fz, 1, 0.0, 0.0, 0.0, 0.0, FLASH_COLOR);
    b.particle(Particula::Po, fx, fy, fz, 8, 0.25, 0.2, 0.25, 0.04, ROD);
}

// ================= o pet =================

pub struct Disco {
    hull: usize,
    beam_bone: usize,
    eye: usize,
    pupil: usize,
    antenna: usize,
    emitter: usize,
    beam_top: usize,
    beam_low: usize,
    lights: Vec<usize>,
    crew: Vec<usize>,
    dome: Vec<usize>,
    beam: Vec<usize>,
    body: Vec<usize>,
    /// O disco: centro suavizado (sem balanço, zigue-zague nem pulinho), onde estava na atualização anterior, para onde olha, inclinação, quanto voa (0 apoiado).
    x: f64,
    y: f64,
    z: f64,
    last_x: f64,
    last_z: f64,
    yaw: f64,
    tilt: f64,
    air_k: f64,
    /// Atrás do dono: o olhar preguiçoso dele, a dianteira do movimento e a altura de pairo para o teto.
    home_yaw: f64,
    last_a: Option<[f64; 2]>,
    lead_x: f64,
    lead_z: f64,
    hover: f64,
    last_t: i64,
    roof_at: i64,
    /// O anel: giro, velocidade, passo de cor e a cor que cada luz recebeu por último (só a mudança é enviada).
    spin: f64,
    spin_rate: f64,
    color_step: i64,
    color_at: i64,
    light_look: Vec<i32>,
    /// O raio: pedido (o dono agacha), armado (o osso foi posto sob o disco enquanto escondido), quão desceu (0..1) e o esticar.
    beam_on: bool,
    beam_armed: bool,
    beam_k: f64,
    beam_len: f64,
    /// Pouso: pousado (ou pedido), tocou o chão, o ponto, a cúpula (0 fechada .. 1 aberta) e a subida do tripulante (0 .. 1).
    landed: bool,
    touched: bool,
    land_x: f64,
    land_y: f64,
    land_z: f64,
    dome_k: f64,
    crew_k: f64,
    /// O tripulante: para onde olha (graus a partir da frente do casco), para onde quer olhar, se observa o dono, se já o cumprimentou, o próximo olhar e as piscadas.
    crew_yaw: f64,
    crew_goal: f64,
    watching: bool,
    greeted: bool,
    look_at: i64,
    blink_at: i64,
    blink_until: i64,
    hop_at: i64,
    /// O salto de dobra: etapa (0 nenhuma, 1 sumindo, 2 movendo escondido, 3 voltando), onde sai e até quando o rastro de faíscas.
    warp: i32,
    warp_x: f64,
    warp_y: f64,
    warp_z: f64,
    trail_until: i64,
    /// O zigue-zague (quando começou, qual salto aparece, para que lado), o próximo, a pirueta e o aceno (quando começaram).
    zig_at: i64,
    next_zig: i64,
    zig_sign: f64,
    zig_shown: i32,
    roll_at: i64,
    wave_at: i64,
    /// O escaneamento do dono: ativo e desde quando.
    scanned: bool,
    scan_at: i64,
    /// Ticks que ficou parado no ponto (pousa depois de LAND_AFTER).
    rest_ticks: i64,
}

pub fn novo(b: &mut Base, rig: &mut Rig) -> Box<dyn Especie> {
    let hull = rig.bone("casco");
    let beam_bone = rig.bone("feixe");
    let lights = rig.group("anel");
    let crew = rig.group("tripulante");
    let dome = rig.group("cupula");
    let beam = rig.group("feixe");
    let eye = rig.part("olho");
    let pupil = rig.part("pupila");
    let antenna = rig.part("antena");
    let emitter = rig.part("emissor");
    let beam_top = rig.part("feixe_alto");
    let beam_low = rig.part("feixe_baixo");
    let body: Vec<usize> = (0..rig.parts()).filter(|&i| i != beam_top && i != beam_low).collect();
    for &p in &beam {
        rig.hide(p, true);
    }
    // O espaço que o disco precisa sobre o ponto dele.
    b.body_radius = 0.7;
    b.body_lift = 1.9;
    b.body_height = 0.9;
    let next_zig = ZIG_MIN + b.sorteio.int((ZIG_MAX - ZIG_MIN + 1) as usize) as i64;
    let blink_at = 60 + b.sorteio.int(80) as i64;
    let light_look = vec![-1; lights.len()];
    Box::new(Disco {
        hull,
        beam_bone,
        eye,
        pupil,
        antenna,
        emitter,
        beam_top,
        beam_low,
        lights,
        crew,
        dome,
        beam,
        body,
        x: 0.0,
        y: 0.0,
        z: 0.0,
        last_x: 0.0,
        last_z: 0.0,
        yaw: 0.0,
        tilt: 0.0,
        air_k: 1.0,
        home_yaw: 0.0,
        last_a: None,
        lead_x: 0.0,
        lead_z: 0.0,
        hover: HOVER,
        last_t: -1,
        roof_at: -100,
        spin: 0.0,
        spin_rate: SPIN,
        color_step: 0,
        color_at: 0,
        light_look,
        beam_on: false,
        beam_armed: false,
        beam_k: 0.0,
        beam_len: 1.0,
        landed: false,
        touched: false,
        land_x: 0.0,
        land_y: 0.0,
        land_z: 0.0,
        dome_k: 0.0,
        crew_k: 0.0,
        crew_yaw: 0.0,
        crew_goal: 0.0,
        watching: false,
        greeted: false,
        look_at: 0,
        blink_at,
        blink_until: 0,
        hop_at: -1000,
        warp: 0,
        warp_x: 0.0,
        warp_y: 0.0,
        warp_z: 0.0,
        trail_until: -1,
        zig_at: -1000,
        next_zig,
        zig_sign: 1.0,
        zig_shown: -1,
        roll_at: -1000,
        wave_at: -1000,
        scanned: false,
        scan_at: 0,
        rest_ticks: 0,
    })
}

impl Disco {
    // ================= voo =================

    /// Onde o disco quer estar: sobre o próprio ponto (bem sobre a cabeça do dono com o raio) ou no ponto de pouso.
    fn home(&self, b: &Base) -> [f64; 3] {
        if self.landed || self.dome_k > 0.15 {
            return [self.land_x, self.land_y, self.land_z];
        }
        if self.beam_on {
            return [b.ox, b.oy + self.hover, b.oz];
        }
        [b.ax + self.lead_x, b.ay + self.hover, b.az + self.lead_z]
    }

    /// O "atrás" segue o do âncora rápido enquanto viaja e devagar parado; o movimento da âncora dá a dianteira.
    fn face(&mut self, b: &Base, dt: i64) {
        let rate = if b.pet_walking { FACE_WALKING } else { FACE_STANDING };
        self.home_yaw = motion::turn_towards(self.home_yaw, b.ayaw, rate * dt as f64);
        if let Some([lax, laz]) = self.last_a {
            let (mut vx, mut vz) = ((b.ax - lax) / dt as f64, (b.az - laz) / dt as f64);
            if vx.abs() > 1.5 || vz.abs() > 1.5 {
                // Um teleporte, não uma caminhada.
                vx = 0.0;
                vz = 0.0;
            }
            self.lead_x = motion::ease(self.lead_x, vx * LEAD, 0.5);
            self.lead_z = motion::ease(self.lead_z, vz * LEAD, 0.5);
        }
        self.last_a = Some([b.ax, b.az]);
    }

    /// Mais baixo sob teto baixo, no ombro num túnel (conferido duas vezes por segundo).
    fn roof(&mut self, b: &Base, m: &Mundo, t: i64) {
        if t - self.roof_at < 10 {
            return;
        }
        self.roof_at = t;
        let (ax, ay, az) = (b.ax, b.ay, b.az);
        if m.livre(ax, ay + HOVER, az) && m.livre(ax, ay + HOVER + 0.3, az) {
            self.hover = HOVER;
        } else if m.livre(ax, ay + LOW_HOVER, az) && m.livre(ax, ay + LOW_HOVER + 0.25, az) {
            self.hover = LOW_HOVER;
        } else {
            self.hover = SHOULDER;
        }
    }

    /// Um seguir suave do ponto, mais rápido quando ficou para trás.
    fn follow(&mut self, b: &Base, dt: i64) {
        let h = self.home(b);
        let (dx, dz) = (h[0] - self.x, h[2] - self.z);
        let rate = if self.landed || self.dome_k > 0.0 {
            0.25
        } else if dx.hypot(dz) > 5.0 {
            CATCH_UP
        } else {
            FOLLOW
        };
        let passos = dt as f64 / ATUALIZA_A_CADA as f64;
        let k = 1.0 - (1.0 - rate).powf(passos);
        self.x += dx * k;
        self.z += dz * k;
        let rate_y: f64 = if self.landed { 0.22 } else { 0.25 };
        self.y += (h[1] - self.y) * (1.0 - (1.0 - rate_y).powf(passos));
    }

    /// Para onde o casco olha e inclina: para o dono escaneado, para onde o dono olha sob o raio, para onde anda (inclinando) ou para onde o dono olha.
    fn orient(&mut self, b: &Base, dt: i64, rolling: bool) {
        let (vx, vz) = ((self.x - self.last_x) / dt as f64, (self.z - self.last_z) / dt as f64);
        let speed = vx.hypot(vz);
        self.last_x = self.x;
        self.last_z = self.z;
        if self.landed && self.touched {
            self.tilt = motion::ease(self.tilt, 0.0, 0.35);
            return;
        }
        let mut goal_yaw = self.home_yaw;
        let mut goal_tilt = 0.0;
        if self.scanned {
            goal_yaw = motion::yaw_to(b.ox - self.x, b.oz - self.z);
            goal_tilt = SCAN_TILT;
        } else if !self.beam_on && speed > 0.02 {
            goal_yaw = motion::yaw_to(vx, vz);
            goal_tilt = lean(speed);
        }
        self.yaw = motion::turn_towards(self.yaw, goal_yaw, TURN * dt as f64);
        self.tilt = motion::ease(self.tilt, if rolling { 0.0 } else { goal_tilt }, 0.35);
    }

    /// O anel gira (mais ou menos rápido conforme o que o disco faz, parado quando estacionado) e as cores correm em volta.
    fn ring_frame(&mut self, rig: &mut Rig, t: i64, dt: i64) {
        let parked = self.landed && self.touched;
        let goal = if parked {
            SPIN_LANDED
        } else if self.scanned {
            SPIN_SCAN
        } else if self.beam_on {
            SPIN_BEAM
        } else {
            SPIN
        };
        self.spin_rate = motion::approach(self.spin_rate, goal, 1.5 * dt as f64);
        if self.spin_rate > 0.0 {
            self.spin = (self.spin + spin_step(self.spin_rate, dt)) % 360.0;
            for &p in &self.lights {
                rig.turn(p, 0.0, self.spin, 0.0);
            }
        }
        if t - self.color_at >= COLOR_STEP && !parked {
            self.color_at = t;
            self.color_step += 1;
        }
        let level = if parked { LIGHT_PARKED } else { LIGHT_ON };
        for i in 0..self.lights.len() {
            let look = if self.scanned {
                OCHRE
            } else if self.beam_on && self.beam_k > 0.0 {
                VERDANT
            } else {
                color_of(i, self.color_step)
            };
            let p = self.lights[i];
            if !parked && self.light_look[i] != look as i32 {
                self.light_look[i] = look as i32;
                rig.visual(p, COLORS[look]);
            }
            rig.light(p, level);
            rig.glow(p, None);
        }
        rig.light(self.emitter, if parked { EMITTER_PARKED } else { LIGHT_ON });
    }

    // ================= o tripulante e a cúpula =================

    /// O tripulante: olha para o dono (escaneando, ou pousado e perto), pisca, acena com a antena e sobe da cúpula aberta.
    fn crew_frame(&mut self, b: &mut Base, rig: &mut Rig, t: i64, rx: f64, rz: f64) {
        let (dx, dz) = (b.ox - rx, b.oz - rz);
        if self.watching && dx * dx + dz * dz > 64.0 {
            self.watching = false;
        }
        if self.scanned {
            self.crew_goal = self.facing(b.ox, b.oz, rx, rz);
        } else {
            if t >= self.look_at {
                self.look(b, rig, t);
            }
            if self.watching {
                self.crew_goal = self.facing(b.ox, b.oz, rx, rz);
            }
        }
        self.crew_yaw = motion::wrap(self.crew_yaw + motion::wrap(self.crew_goal - self.crew_yaw) * 0.35);
        if t >= self.blink_at {
            self.blink_until = t + 4;
            self.blink_at = t + 60 + b.sorteio.int(100) as i64;
        }
        let up = self.landed && self.touched && self.dome_k > 0.85;
        self.crew_k = motion::approach(self.crew_k, if up { 1.0 } else { 0.0 }, if up { 0.2 } else { 0.34 });
        let rise = CREW_RISE * motion::smooth(self.crew_k) + 0.05 * motion::hump((t - self.hop_at) as f64, 8.0);
        let since_wave = t - self.wave_at;
        let waving = (0..WAVE_TICKS).contains(&since_wave);
        let wave = if waving { WAVE * (since_wave as f64 * TAU / 8.0).sin() } else { 0.0 };
        let lit = !waving || (since_wave / ATUALIZA_A_CADA) % 2 == 0;
        for &p in &self.crew {
            rig.turn(p, 0.0, -self.crew_yaw, if p == self.antenna { wave } else { 0.0 });
            rig.shift(p, 0.0, rise, 0.0);
        }
        let squint = if t < self.blink_until { 0.12 } else { 1.0 };
        rig.stretch3(self.eye, 1.0, squint, 1.0);
        rig.stretch3(self.pupil, 1.0, squint, 1.0);
        rig.light(self.antenna, if lit { LIGHT_ON } else { 4 });
        rig.glow(self.antenna, if waving && lit { Some(GREEN) } else { None });
    }

    /// Para quem o tripulante olha em seguida: pousado e com o dono perto, ele (cumprimentando com um pulinho na primeira vez); pousado, senão, em volta.
    fn look(&mut self, b: &mut Base, rig: &Rig, t: i64) {
        let espera = if self.landed { 30 } else { 60 };
        self.look_at = t + espera + b.sorteio.int(40) as i64;
        self.watching = false;
        self.crew_goal = 0.0;
        let (cx, cz) = (rig.x(self.hull), rig.z(self.hull));
        let (dx, dz) = (b.ox - cx, b.oz - cz);
        // O dono só é candidato com o disco pousado (no ar ele fica sob o disco) e a até 6 blocos.
        if self.landed && dx * dx + dz * dz <= 36.0 {
            self.watching = true;
            if self.touched && !self.greeted {
                self.greeted = true;
                self.hop_at = t;
                if b.cool("oi", 100) {
                    b.emote("!", GREEN, 24, 0.5);
                }
            }
        } else if self.landed {
            self.crew_goal = (b.sorteio.f() * 2.0 - 1.0) * 70.0;
        }
    }

    /// O olhar do tripulante para um ponto, em graus a partir da frente do casco (ao alcance do pescoço).
    fn facing(&self, tx: f64, tz: f64, fx: f64, fz: f64) -> f64 {
        (motion::wrap(motion::yaw_to(tx - fx, tz - fz) - self.yaw)).clamp(-150.0, 150.0)
    }

    /// A cúpula abre na dobradiça de trás quando o disco pousou e fecha (com o tripulante dentro) antes de decolar.
    fn dome_frame(&mut self, rig: &mut Rig) {
        let goal = if (self.landed && self.touched) || self.crew_k > 0.3 { 1.0 } else { 0.0 };
        self.dome_k = motion::approach(self.dome_k, goal, if goal > self.dome_k { 0.12 } else { 0.25 });
        let open = -DOME_OPEN * motion::smooth(self.dome_k);
        for &p in &self.dome {
            rig.turn(p, open, 0.0, 0.0);
        }
    }

    // ================= pouso =================

    /// Estacionado: depois de LAND_AFTER ticks parado no ponto, pousa ali; decola quando precisa seguir o dono (ou ele quer o raio).
    fn landing(&mut self, b: &mut Base, m: &Mundo, t: i64) {
        if self.landed {
            if b.pet_walking || self.beam_on {
                self.landed = false;
            } else if !self.touched && (self.y - self.land_y).abs() < 0.03 && (self.x - self.land_x).hypot(self.z - self.land_z) < 0.06 {
                self.touched = true;
                b.particle(Particula::Nuvem, self.land_x, self.land_y - 0.05, self.land_z, 6, 0.3, 0.02, 0.3, 0.01, 0);
            }
            return;
        }
        if self.touched && self.dome_k <= 0.15 {
            // A cúpula fechou: decola.
            self.touched = false;
            self.greeted = false;
            b.particle(Particula::Nuvem, self.land_x, self.land_y - 0.05, self.land_z, 5, 0.25, 0.02, 0.25, 0.02, 0);
        }
        if self.touched || self.dome_k > 0.0 || self.rest_ticks < LAND_AFTER || self.busy(t) || !b.cool("pouso", 40) {
            return;
        }
        for side in [0.0, LAND_SIDE, -LAND_SIDE] {
            let p = b.anchor_point(side, 0.0, 0.0);
            let g = m.chao(p[0], b.ay + 1.2, p[2], 6.0);
            if g.is_nan() || (g - b.ay).abs() > 1.1 {
                continue;
            }
            let cy = g + REST;
            if !m.livre(p[0], cy + 0.1, p[2]) || !m.livre(p[0], cy + 0.45, p[2]) {
                continue;
            }
            self.land_x = p[0];
            self.land_y = cy;
            self.land_z = p[2];
            self.landed = true;
            return;
        }
    }

    /// Algo acontece (raio, dobra, escaneamento, pirueta, zigue-zague): nada de pouso nem zigue-zague agora.
    fn busy(&self, t: i64) -> bool {
        self.beam_on
            || self.beam_k > 0.0
            || self.warp > 0
            || self.scanned
            || t - self.roll_at < ROLL_DELAY + ROLL_TICKS as i64
            || t - self.zig_at < ZIG_TICKS
    }

    // ================= o raio =================

    /// O raio trator: o osso vai para baixo do disco escondido e então o cone desce até o chão, girando; sobe quando o dono se levanta.
    fn beam_frame(&mut self, b: &Base, rig: &mut Rig, m: &Mundo, t: i64, rx: f64, ry: f64, rz: f64) {
        let overhead = self.beam_on && !self.landed && self.dome_k <= 0.0 && self.warp == 0 && (self.x - b.ox).hypot(self.z - b.oz) < 0.7;
        let goal = if overhead { 1.0 } else { 0.0 };
        if goal > 0.0 && self.beam_k <= 0.0 && rig.hidden(self.beam_top) {
            rig.pose(self.beam_bone, rx, ry, rz, t as f64 * BEAM_SPIN, 0.0);
            if !self.beam_armed {
                // O cone escondido vai primeiro para baixo do disco.
                self.beam_armed = true;
                return;
            }
            self.beam_armed = false;
            let chao = b.ground(m, b.ox, b.oy + 0.5, b.oz, b.oy);
            self.beam_len = beam_scale(ry - chao);
            for &p in &self.beam {
                rig.hide(p, false);
            }
        }
        if self.beam_k <= 0.0 && goal <= 0.0 {
            // Estacionado e escondido: o osso não se mexe.
            self.beam_armed = false;
            return;
        }
        self.beam_k = motion::approach(self.beam_k, goal, if goal > self.beam_k { BEAM_DOWN } else { BEAM_UP });
        rig.pose(self.beam_bone, rx, ry, rz, t as f64 * BEAM_SPIN, 0.0);
        if self.beam_k <= 0.0 {
            self.beam_k = 0.0;
            for &p in &self.beam {
                rig.hide(p, true);
            }
            rig.glow(self.emitter, None);
            return;
        }
        let down = motion::smooth(self.beam_k);
        let k = down.max(0.02) * self.beam_len;
        let spread = 0.35 + 0.65 * down;
        rig.stretch3(self.beam_top, 1.0, k, 1.0);
        rig.stretch3(self.beam_low, spread, k, spread);
        rig.glow(self.emitter, Some(GREEN));
    }

    fn start_beam(&mut self) {
        self.beam_on = true;
        self.landed = false;
    }

    fn stop_beam(&mut self) {
        self.beam_on = false;
    }

    // ================= dobra e zigue-zague =================

    /// A dobra: some (esta atualização manda esconder), salta para o outro lado escondido e volta num clarão com um rastro de faíscas.
    fn warp_step(&mut self, b: &mut Base, rig: &mut Rig, t: i64) {
        if self.warp == 1 {
            self.warp = 2;
            return;
        }
        if self.warp == 2 {
            self.x = self.warp_x;
            self.y = self.warp_y;
            self.z = self.warp_z;
            self.last_x = self.x;
            self.last_z = self.z;
            self.warp = 3;
            return;
        }
        self.warp = 0;
        for &p in &self.body {
            rig.hide(p, false);
        }
        flash(b, self.x, self.y, self.z);
        self.trail_until = t + TRAIL;
    }

    fn warp_to(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo) {
        let (cx, cy, cz) = (rig.x(self.hull), rig.y(self.hull), rig.z(self.hull));
        let spot = warp_spot(b.ox, b.oz, b.oyaw, self.x, self.z);
        // Ele fica do outro lado do dono: esse é o ponto dele agora (quando há espaço).
        b.relocate(m, spot[0], spot[1]);
        self.warp_x = spot[0];
        self.warp_z = spot[1];
        self.warp_y = b.ay + self.hover + 0.15;
        self.landed = false;
        self.touched = false;
        self.dome_k = 0.0;
        self.crew_k = 0.0;
        self.air_k = 1.0;
        self.warp = 1;
        for p in 0..rig.parts() {
            rig.hide(p, true);
        }
        flash(b, cx, cy, cz);
        // O rastro do salto, daqui até lá.
        for i in 1..=7 {
            let f = i as f64 / 8.0;
            b.particle(Particula::Faisca, cx + (self.warp_x - cx) * f, cy + (self.warp_y - cy) * f, cz + (self.warp_z - cz) * f, 1, 0.0, 0.0, 0.0, 0.0, 0);
        }
    }

    /// A cada 10 a 20 s e sem nada acontecendo: um zigue-zague; cada salto solta faíscas onde acontece.
    fn zigzag_tick(&mut self, b: &mut Base, rig: &Rig, t: i64) {
        if zig_hop((t - self.zig_at) as f64) < 0 && t >= self.next_zig {
            self.next_zig = t + ZIG_MIN + b.sorteio.int((ZIG_MAX - ZIG_MIN + 1) as usize) as i64;
            if !self.landed && self.dome_k <= 0.0 && !self.busy(t) {
                self.zig_at = t;
                self.zig_sign = if b.chance(0.5) { 1.0 } else { -1.0 };
            }
        }
        let hop = zig_hop((t - self.zig_at) as f64);
        if hop == self.zig_shown {
            return;
        }
        self.zig_shown = hop;
        let (cx, cy, cz) = (rig.x(self.hull), rig.y(self.hull), rig.z(self.hull));
        b.particle(Particula::Faisca, cx, cy, cz, 3, 0.1, 0.1, 0.1, 0.02, 0);
    }

    // ================= escaneamento e efeitos =================

    /// O escaneamento do dono: o disco olha para ele, um anel de pó verde desce da cabeça aos pés e então vem o resultado.
    fn scan_frame(&mut self, b: &mut Base, t: i64, rx: f64, ry: f64, rz: f64) {
        let (dx, dz) = (b.ox - rx, b.oz - rz);
        if dx * dx + dz * dz > SCAN_RANGE * SCAN_RANGE {
            self.scanned = false;
            return;
        }
        let (ox, oz) = (b.ox, b.oz);
        let e = (t - self.scan_at) as f64;
        let top = b.oy + OWNER_HEIGHT + 0.1;
        let bottom = b.oy + 0.05;
        if e <= SCAN_TICKS {
            let h = scan_height(e, top, bottom);
            dust_ring(b, ox, h, oz, 0.5, GREEN, 14);
            // O raio de escaneamento, do emissor até o anel.
            for i in 1..=5 {
                let f = i as f64 / 6.0;
                b.particle(Particula::Po, rx + (ox - rx) * f, ry - 0.1 + (h - ry + 0.1) * f, rz + (oz - rz) * f, 1, 0.0, 0.0, 0.0, 0.0, FLASH_COLOR);
            }
        }
        if e < SCAN_TICKS + 2.0 {
            return;
        }
        dust_ring(b, ox, bottom + 0.05, oz, 0.7, GREEN, 18);
        b.emote("✔", GREEN, 30, 0.55);
        self.scanned = false;
    }

    /// O rastro de faíscas da dobra e a espiral do raio e o anel de pó nos pés dele.
    fn effects(&mut self, b: &mut Base, t: i64, rx: f64, ry: f64, rz: f64) {
        if t < self.trail_until {
            b.particle(Particula::Faisca, rx, ry - 0.05, rz, 2, 0.08, 0.08, 0.08, 0.02, 0);
            b.particle(Particula::Faisca, rx, ry - 0.05, rz, 1, 0.05, 0.05, 0.05, 0.01, 0);
        }
        if self.beam_k > 0.6 {
            let (ox, oz) = (b.ox, b.oz);
            let foot = ry - EMITTER - self.beam_len * (HOVER - EMITTER);
            for i in 0..2 {
                let a = t as f64 * 0.55 + i as f64 * PI;
                // No Java a partícula sobe (contagem 0 com direção); aqui sai um pó pálido com velocidade.
                b.particle(Particula::Po, ox + a.cos() * 0.55, foot + 0.1, oz + a.sin() * 0.55, 1, 0.0, 0.0, 0.0, 0.09, ROD);
            }
            if t % 8 < ATUALIZA_A_CADA {
                dust_ring(b, ox, foot + 0.05, oz, 0.6, GREEN, 10);
            }
        }
    }

    /// O tripulante acena (a antena piscando) e, se voa, o disco dá uma volta com um pulinho.
    fn pirouette(&mut self, b: &mut Base) {
        self.wave_at = b.age;
        if !self.landed && self.dome_k <= 0.0 {
            self.roll_at = b.age;
        }
        b.emote("o/", GREEN, 30, 0.55);
    }

    fn scan(&mut self, b: &mut Base) {
        self.scanned = true;
        self.scan_at = b.age;
        b.emote("?", GREEN, 20, 0.55);
    }
}

impl Especie for Disco {
    fn place(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo) {
        self.landed = false;
        self.touched = false;
        self.dome_k = 0.0;
        self.crew_k = 0.0;
        self.air_k = 1.0;
        self.beam_on = false;
        self.beam_armed = false;
        self.beam_k = 0.0;
        self.warp = 0;
        self.scanned = false;
        self.roll_at = -1000;
        self.wave_at = -1000;
        self.zig_at = -1000;
        self.zig_shown = -1;
        self.last_a = None;
        self.lead_x = 0.0;
        self.lead_z = 0.0;
        self.home_yaw = b.ayaw;
        self.rest_ticks = 0;
        self.roof_at = -100;
        let age = b.age;
        self.roof(b, m, age);
        let h = self.home(b);
        // A primeira chegada desce do alto (quando há espaço).
        let entrance = b.age == 0 && m.livre(h[0], h[1] + ARRIVE_DROP, h[2]);
        self.x = h[0];
        self.y = h[1] + if entrance { ARRIVE_DROP } else { 0.0 };
        self.z = h[2];
        self.last_x = self.x;
        self.last_z = self.z;
        self.yaw = self.home_yaw;
        self.tilt = 0.0;
        self.crew_yaw = 0.0;
        self.crew_goal = 0.0;
        for &p in &self.body {
            rig.hide(p, false);
        }
        for &p in &self.crew {
            rig.reset(p);
        }
        for &p in &self.dome {
            rig.reset(p);
        }
        for &p in &self.beam {
            rig.hide(p, true);
        }
        for &p in &self.lights {
            rig.glow(p, None);
        }
        rig.glow(self.emitter, None);
        rig.glow(self.antenna, None);
        rig.pose(self.hull, self.x, self.y, self.z, self.yaw, 0.0).roll(self.hull, 0.0);
        rig.pose(self.beam_bone, self.x, self.y, self.z, 0.0, 0.0);
    }

    fn animate(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo, t: i64) {
        let dt = if self.last_t < 0 { ATUALIZA_A_CADA } else { (t - self.last_t).clamp(1, 10) };
        self.last_t = t;
        self.rest_ticks = if b.pet_walking || self.beam_on { 0 } else { self.rest_ticks + dt };
        self.roof(b, m, t);
        self.face(b, dt);
        if self.warp > 0 {
            self.warp_step(b, rig, t);
        }
        self.landing(b, m, t);
        self.zigzag_tick(b, rig, t);
        self.follow(b, dt);
        // O balanço some enquanto desce para pousar (nunca afunda no chão).
        self.air_k = motion::approach(self.air_k, if self.landed || self.touched { 0.0 } else { 1.0 }, 0.2);
        // O que se desenha: o centro suavizado, balançando, mais o zigue-zague e o pulinho de uma pirueta.
        let mut rx = self.x;
        let mut ry = self.y + motion::bob(t as f64, BOB, BOB_PERIOD) * self.air_k;
        let mut rz = self.z;
        let zig = zigzag((t - self.zig_at) as f64);
        if zig[0] != 0.0 || zig[1] != 0.0 || zig[2] != 0.0 {
            let w = motion::local(self.yaw, 0.0, zig[0] * self.zig_sign, zig[1], zig[2]);
            rx += w[0];
            ry += w[1];
            rz += w[2];
        }
        let rolled = (t - self.roll_at - ROLL_DELAY) as f64;
        let giro = roll(rolled);
        ry += HOP * motion::hump(rolled, ROLL_TICKS);
        self.orient(b, dt, giro != 0.0);
        let wobble = if self.landed || self.beam_on || giro != 0.0 { 0.0 } else { WOBBLE * (t as f64 * TAU / WOBBLE_PERIOD).sin() * self.air_k };
        rig.pose(self.hull, rx, ry, rz, self.yaw, self.tilt + wobble).roll(self.hull, giro);
        self.ring_frame(rig, t, dt);
        self.crew_frame(b, rig, t, rx, rz);
        self.dome_frame(rig);
        self.beam_frame(b, rig, m, t, rx, ry, rz);
        if self.scanned {
            self.scan_frame(b, t, rx, ry, rz);
        }
        self.effects(b, t, rx, ry, rz);
    }

    fn on_arrive(&mut self, b: &mut Base, rig: &mut Rig) {
        let (cx, cy, cz) = (rig.x(self.hull), rig.y(self.hull), rig.z(self.hull));
        for i in 0..6 {
            b.particle(Particula::Po, cx, cy - 0.25 - i as f64 * 0.3, cz, 1, 0.04, 0.04, 0.04, 0.01, ROD);
        }
    }

    /// A dobra: some num clarão e volta do outro lado do dono.
    fn on_jump(&mut self, b: &mut Base, rig: &mut Rig, m: &Mundo) {
        if self.beam_on || self.scanned || self.warp > 0 || !b.cool("dobra", WARP_COOL) {
            return;
        }
        self.warp_to(b, rig, m);
    }

    /// Agachar: o raio (até se levantar); agachar olhando para o disco: o tripulante acena e o disco dá uma pirueta.
    fn on_sneak(&mut self, b: &mut Base, rig: &mut Rig, down: bool) {
        if !down {
            self.stop_beam();
            return;
        }
        if self.warp > 0 {
            return;
        }
        let (cx, cy, cz) = (rig.x(self.hull), rig.y(self.hull), rig.z(self.hull));
        if b.owner_looks_at(cx, cy, cz, LOOK_DEGREES) {
            if b.cool("pirueta", PIROUETTE_COOL) {
                self.pirouette(b);
            }
            return;
        }
        if b.cool("raio", BEAM_COOL) {
            self.start_beam();
        }
    }

    /// No Java o dono nunca clicava no disco (só os outros, que o escaneavam): o clique direito não faz nada e o esquerdo escaneia o dono.
    fn on_click(&mut self, b: &mut Base, _rig: &mut Rig, left: bool) {
        if !left || self.scanned || self.warp > 0 {
            return;
        }
        if b.cool("scan", 100) {
            self.scan(b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perto(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn zigue_zague_tem_dois_saltos_e_volta_para_casa() {
        assert_eq!(zigzag(-1.0), [0.0; 3]);
        assert_eq!(zigzag(0.0), ZIG_A);
        assert_eq!(zigzag(5.9), ZIG_A);
        assert_eq!(zigzag(ZIG_HOLD), ZIG_B);
        assert_eq!(zigzag(ZIG_TICKS as f64), [0.0; 3]);
        assert_eq!((zig_hop(-0.1), zig_hop(0.0), zig_hop(6.0), zig_hop(12.0)), (-1, 0, 1, -1));
    }

    #[test]
    fn cores_correm_em_volta_do_anel_um_passo_por_vez() {
        assert_eq!(color_of(0, 0), 0);
        assert_eq!(color_of(1, 0), 1);
        assert_eq!(color_of(0, 1), 2);
        assert_eq!(color_of(2, 2), 0);
        assert_eq!(color_of(3, 3), 0);
        assert_eq!(color_of(0, -1), 1);
    }

    #[test]
    fn giro_do_anel_tem_teto_e_nao_anda_para_tras() {
        assert!(perto(spin_step(12.0, 2), 24.0));
        assert!(perto(spin_step(24.0, 10), MAX_SPIN_STEP));
        assert_eq!(spin_step(-5.0, 2), 0.0);
    }

    #[test]
    fn inclinacao_cresce_com_a_velocidade_ate_o_teto() {
        assert_eq!(lean(0.0), 0.0);
        assert!(perto(lean(FULL_SPEED / 2.0), MAX_LEAN / 2.0));
        assert_eq!(lean(5.0), MAX_LEAN);
        assert_eq!(lean(-1.0), 0.0);
    }

    #[test]
    fn dobra_sai_do_outro_lado_do_dono() {
        // O disco em (2, 0) e o dono na origem: sai em (-2, 0).
        let p = warp_spot(0.0, 0.0, 0.0, 2.0, 0.0);
        assert!(perto(p[0], -2.0) && perto(p[1], 0.0));
        // Longe demais: limitado a WARP_MAX do dono.
        let longe = warp_spot(0.0, 0.0, 0.0, 10.0, 0.0);
        assert!(perto(longe[0], -WARP_MAX) && perto(longe[1], 0.0));
        // Bem em cima da cabeça: à frente do dono (yaw 0 olha para +z).
        let em_cima = warp_spot(0.0, 0.0, 0.0, 0.1, 0.0);
        assert!(perto(em_cima[0], 0.0) && perto(em_cima[1], WARP_FRONT));
    }

    #[test]
    fn pirueta_da_uma_volta_e_o_raio_e_o_anel_tem_limites() {
        assert_eq!(roll(0.0), 0.0);
        assert!(perto(roll(ROLL_TICKS / 2.0), 180.0));
        assert_eq!(roll(ROLL_TICKS), 0.0);
        assert!(perto(scan_height(0.0, 2.0, 0.0), 2.0));
        assert!(perto(scan_height(SCAN_TICKS / 2.0, 2.0, 0.0), 1.0));
        assert!(perto(scan_height(SCAN_TICKS, 2.0, 0.0), 0.0));
        assert!(perto(beam_scale(HOVER), 1.0));
        assert_eq!(beam_scale(0.0), 0.2);
        assert_eq!(beam_scale(10.0), 1.6);
    }
}
