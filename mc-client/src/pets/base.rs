//! O estado comum de um pet vivo (porte do `PetBase`): a âncora (onde o próprio pet está), o dono, a regra de
//! seguir, as esperas das reações e os pedidos de partícula. Cada espécie desenha o modelo no `Rig` e o move no
//! `animate`; o motor (`super::Pets`) faz o resto.
//!
//! Coordenadas: "a âncora" (`ax, ay, az, ayaw`) é onde o pet está (o piso embaixo dele, também para quem voa) e
//! para onde olha; `ox, oy, oz, oyaw` são os pés e o yaw do dono, para as reações que vão até ele.

use super::motion;
use super::mundo::{footprint, Mundo};
use super::seguir::{self, WolfFollow};

/// Mais longe da âncora do que isto (blocos), o pet é posto de volta com `place`.
pub const LEASH: f64 = 16.0;
/// Um segundo agachar dentro deste número de ticks do primeiro é um agachar duplo.
pub const DOUBLE_SNEAK_TICKS: i64 = 12;
/// Ticks entre duas poses (e o tempo da interpolação do quadro).
pub const ATUALIZA_A_CADA: i64 = 2;
/// Teto de pedidos de partícula guardados por atualização.
const MAX_EFEITOS: usize = 96;

/// As partículas que os pets pedem; o jogo traduz cada uma para a partícula da 1.8.9 mais próxima.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Particula {
    Nuvem,
    Fumaca,
    Chama,
    Faisca,
    Coracao,
    Nota,
    Neve,
    Critico,
    Feliz,
    Gota,
    Lava,
    Bruxa,
    Runa,
    Portal,
    Gosma,
    Bolha,
    /// Pó colorido (o `rgb` do pedido).
    Po,
}

#[derive(Clone, Copy, Debug)]
pub struct Efeito {
    pub tipo: Particula,
    pub pos: [f64; 3],
    pub quantos: u8,
    pub espalha: [f64; 3],
    pub velocidade: f64,
    pub rgb: u32,
}

#[derive(Clone, Debug)]
pub struct Emote {
    pub texto: String,
    pub rgb: u32,
    pub ate: i64,
    pub up: f64,
}

/// O que o jogo informa do dono a cada tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dono {
    pub pes: [f64; 3],
    pub yaw: f64,
    pub olho: [f64; 3],
    /// Direção do olhar (unitária).
    pub olhar: [f64; 3],
    pub agachado: bool,
    pub correndo: bool,
    pub no_chao: bool,
    pub voando: bool,
}

/// Gerador simples (xorshift): os pets só precisam de variedade, não de qualidade estatística.
#[derive(Clone, Debug)]
pub struct Sorteio(u64);

impl Sorteio {
    pub fn new(semente: u64) -> Self {
        Self(semente | 1)
    }
    fn prox(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    /// Em [0, 1).
    pub fn f(&mut self) -> f64 {
        (self.prox() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Em [0, n).
    pub fn int(&mut self, n: usize) -> usize {
        (self.prox() % n.max(1) as u64) as usize
    }
    /// Aproximação de uma gaussiana padrão (soma de uniformes).
    pub fn gauss(&mut self) -> f64 {
        (self.f() + self.f() + self.f() + self.f() - 2.0) * 1.7320508
    }
}

pub struct Base {
    /// Anda no chão (só chega com o dono em cima de algo); senão voa.
    pub grounded: bool,
    /// Ticks desde que o pet chegou.
    pub age: i64,
    pub ax: f64,
    pub ay: f64,
    pub az: f64,
    pub ayaw: f64,
    pub ox: f64,
    pub oy: f64,
    pub oz: f64,
    pub oyaw: f64,
    /// Blocos por tick que a âncora andou desde a última pose, e se está indo até o dono.
    pub pet_speed: f64,
    pub pet_walking: bool,
    /// O espaço que o corpo precisa: meia largura, e de que altura acima do piso (`body_lift`, voadores) por quantos blocos.
    pub body_radius: f64,
    pub body_lift: f64,
    pub body_height: f64,
    pub owner_speed: f64,
    pub idle_ticks: i32,
    pub sneaking: bool,
    pub sprinting: bool,
    pub on_ground: bool,
    /// Tem música tocando (informado pelo jogo a cada tick).
    pub musica: bool,
    pub dono: Dono,
    pub sorteio: Sorteio,
    pub efeitos: Vec<Efeito>,
    pub emote: Option<Emote>,
    cooldowns: Vec<(&'static str, i64)>,
    last: Option<(f64, f64)>,
    sneak_down_at: i64,
    previous_sneak_down_at: i64,
    wolf: Option<WolfFollow>,
    vanished: bool,
}

impl Base {
    pub fn new(grounded: bool, follows_wolf: bool, semente: u64) -> Self {
        Self {
            grounded,
            age: 0,
            ax: 0.0,
            ay: 0.0,
            az: 0.0,
            ayaw: 0.0,
            ox: 0.0,
            oy: 0.0,
            oz: 0.0,
            oyaw: 0.0,
            pet_speed: 0.0,
            pet_walking: false,
            body_radius: 0.3,
            body_lift: 1.0,
            body_height: 1.2,
            owner_speed: 0.0,
            idle_ticks: 0,
            sneaking: false,
            sprinting: false,
            on_ground: true,
            musica: false,
            dono: Dono::default(),
            sorteio: Sorteio::new(semente),
            efeitos: Vec::with_capacity(MAX_EFEITOS),
            emote: None,
            cooldowns: Vec::new(),
            last: None,
            sneak_down_at: -1_000,
            previous_sneak_down_at: -100_000,
            wolf: follows_wolf.then(|| WolfFollow::new(seguir::PET_STUCK)),
            vanished: false,
        }
    }

    // ---------------------------------------------------------------- ajudas das espécies
    /// Verdadeiro (e começa a espera) quando `chave` não está em espera: toda reação passa por aqui.
    pub fn cool(&mut self, chave: &'static str, ticks: i64) -> bool {
        let age = self.age;
        match self.cooldowns.iter_mut().find(|c| c.0 == chave) {
            Some(c) if age < c.1 => false,
            Some(c) => {
                c.1 = age + ticks;
                true
            }
            None => {
                self.cooldowns.push((chave, age + ticks));
                true
            }
        }
    }
    /// Se `chave` ainda está em espera (sem começar).
    pub fn cooling(&self, chave: &str) -> bool {
        self.cooldowns.iter().any(|c| c.0 == chave && self.age < c.1)
    }
    /// Este agachar veio logo depois de outro.
    pub fn double_sneak(&self) -> bool {
        self.sneak_down_at - self.previous_sneak_down_at <= DOUBLE_SNEAK_TICKS
    }
    /// Ticks que o dono está agachado (0 em pé).
    pub fn sneak_held(&self) -> i64 {
        if self.sneaking { self.age - self.sneak_down_at } else { 0 }
    }
    pub fn chance(&mut self, p: f64) -> bool {
        self.sorteio.f() < p
    }
    #[allow(clippy::too_many_arguments)]
    pub fn particle(&mut self, tipo: Particula, x: f64, y: f64, z: f64, quantos: u32, dx: f64, dy: f64, dz: f64, velocidade: f64, rgb: u32) {
        if self.efeitos.len() < MAX_EFEITOS {
            self.efeitos.push(Efeito { tipo, pos: [x, y, z], quantos: quantos.min(32) as u8, espalha: [dx, dy, dz], velocidade, rgb });
        }
    }
    /// Um símbolo ou palavra curta sobre o pet (♥, ♪, !, ?, zZz) por `ticks` ticks, no máximo um por segundo.
    pub fn emote(&mut self, texto: &str, rgb: u32, ticks: i64, up: f64) {
        if self.cool("pet.emote", 20) {
            self.emote = Some(Emote { texto: texto.to_string(), rgb, ate: self.age + ticks.max(1), up });
        }
    }
    /// Um ponto em volta do dono (esquerda, cima, frente dele): um ombro, uma mão.
    pub fn owner_point(&self, left: f64, up: f64, fwd: f64) -> [f64; 3] {
        let d = motion::local(self.oyaw, 0.0, left, up, fwd);
        [self.ox + d[0], self.oy + d[1], self.oz + d[2]]
    }
    /// Um ponto em volta da âncora (esquerda, cima, frente de para onde o pet olha).
    pub fn anchor_point(&self, left: f64, up: f64, fwd: f64) -> [f64; 3] {
        let d = motion::local(self.ayaw, 0.0, left, up, fwd);
        [self.ax + d[0], self.ay + d[1], self.az + d[2]]
    }
    /// Se o dono olha para o ponto, a até `graus` do centro da tela.
    pub fn owner_looks_at(&self, x: f64, y: f64, z: f64, graus: f64) -> bool {
        let (e, l) = (self.dono.olho, self.dono.olhar);
        let (dx, dy, dz) = (x - e[0], y - e[1], z - e[2]);
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        d < 1e-6 || (dx * l[0] + dy * l[1] + dz * l[2]) / d >= graus.to_radians().cos()
    }
    /// Topo do chão sob (x, z), procurando 6 blocos abaixo de `from_y`; `reserva` quando não há.
    pub fn ground(&self, m: &Mundo, x: f64, from_y: f64, z: f64, reserva: f64) -> f64 {
        let g = m.chao(x, from_y, z, 6.0);
        if g.is_nan() { reserva } else { g }
    }
    /// O piso onde este pet poderia ficar (ou pairar) em (x, z) vindo da altura `from_y`, ou NaN.
    pub fn floor_at(&self, m: &Mundo, x: f64, z: f64, from_y: f64) -> f64 {
        self.stand_on(m, x, z, from_y)
    }
    /// O pet foi sozinho para (x, z) (um salto): esse passa a ser o lugar dele. Falso quando não cabe ali.
    pub fn relocate(&mut self, m: &Mundo, x: f64, z: f64) -> bool {
        let Some(y) = self.wolf.as_ref().map(|w| w.y) else { return false };
        let g = self.stand_on(m, x, z, y);
        if g.is_nan() {
            return false;
        }
        let w = self.wolf.as_mut().unwrap();
        w.x = x;
        w.z = z;
        w.y = g;
        w.halt();
        self.ax = x;
        self.ay = g;
        self.az = z;
        true
    }
    pub fn vanished(&self) -> bool {
        self.vanished
    }

    // ---------------------------------------------------------------- tocado pelo motor
    fn stand_on(&self, m: &Mundo, x: f64, z: f64, from_y: f64) -> f64 {
        let fp = footprint(self.body_radius);
        if self.grounded {
            m.stand(&fp, &[0.3, self.body_height.max(0.4)], x, z, from_y)
        } else {
            m.hover(&fp, self.body_lift, self.body_height, self.oy, seguir::STEP_UP, 12.0, x, z, from_y)
        }
    }

    /// O lugar e o movimento do dono, antes de cada pose.
    pub(super) fn observe(&mut self, d: &Dono) {
        self.dono = *d;
        self.ox = d.pes[0];
        self.oy = d.pes[1];
        self.oz = d.pes[2];
        self.oyaw = d.yaw;
        if self.wolf.is_none() {
            // Um pet preso ao dono: a âncora é o dono.
            self.ax = self.ox;
            self.ay = self.oy;
            self.az = self.oz;
            self.ayaw = self.oyaw;
        }
        let (moved, every) = match self.last {
            Some((lx, lz)) => ((self.ox - lx).hypot(self.oz - lz), ATUALIZA_A_CADA as f64),
            None => (0.0, 1.0),
        };
        self.last = Some((self.ox, self.oz));
        self.owner_speed = moved / every;
        self.idle_ticks = if self.owner_speed < 0.01 { self.idle_ticks + ATUALIZA_A_CADA as i32 } else { 0 };
        self.sneaking = d.agachado;
        self.sprinting = d.correndo;
        self.on_ground = d.no_chao;
    }

    /// O pet começa num ponto livre perto do dono, do lado de trás, virado para ele.
    pub(super) fn start_following(&mut self, m: &Mundo, d: &Dono) {
        self.observe(d);
        let Some(mut wolf) = self.wolf.take() else { return };
        let (x, y, z, yaw) = (d.pes[0], d.pes[1], d.pes[2], d.yaw);
        let terreno = |tx: f64, tz: f64, ty: f64| self.stand_on(m, tx, tz, ty);
        match seguir::free_near(&terreno, x, y, z, yaw + 180.0) {
            Some(f) => {
                wolf.x = f[0];
                wolf.z = f[1];
                wolf.y = f[2];
            }
            None => {
                let b = motion::beside(x, z, yaw, 0.0, 1.5);
                wolf.x = b[0];
                wolf.z = b[1];
                wolf.y = y;
            }
        }
        wolf.yaw = seguir::yaw_of(x - wolf.x, z - wolf.z);
        self.ax = wolf.x;
        self.ay = wolf.y;
        self.az = wolf.z;
        self.ayaw = motion::wrap(wolf.yaw);
        self.wolf = Some(wolf);
    }

    /// "Seguir como lobo": move a âncora, uma vez por pose. Devolve se o pet deve estar sumido (sem chão: o void).
    pub(super) fn follow(&mut self, m: &Mundo) -> bool {
        let Some(mut wolf) = self.wolf.take() else { return false };
        let can_teleport = !self.grounded || (self.on_ground && !self.dono.voando);
        let (ox, oy, oz, oyaw) = (self.ox, self.oy, self.oz, self.oyaw);
        let sumido = {
            let terreno = |tx: f64, tz: f64, ty: f64| self.stand_on(m, tx, tz, ty);
            let mut vanished = self.vanished;
            let mut regra_do_chao = |wolf: &mut WolfFollow, vanished: &mut bool| -> bool {
                if *vanished {
                    if !can_teleport || !wolf.teleport_near(&terreno, ox, oy, oz, oyaw, true) {
                        return true;
                    }
                    *vanished = false;
                    return false;
                }
                let g = seguir::floor_below(&terreno, wolf.x, wolf.z, wolf.y);
                if g.is_nan() {
                    *vanished = true;
                    wolf.halt();
                    return true;
                }
                if g < wolf.y - 0.01 {
                    wolf.y = g;
                    wolf.halt();
                }
                false
            };
            let mut walked = None;
            if !(self.grounded && regra_do_chao(&mut wolf, &mut vanished)) {
                wolf.update(&terreno, ox, oy, oz, oyaw, can_teleport);
                walked = Some(wolf.moved);
                if !wolf.walking && self.age % 10 == 0 {
                    // Descansando: assenta no piso se o último passo parou antes dele, ou se o bloco embaixo mudou.
                    let g = terreno(wolf.x, wolf.z, wolf.y);
                    if !g.is_nan() && (g - wolf.y).abs() > 0.01 {
                        wolf.y += (g - wolf.y) * 0.5;
                    }
                }
                if self.grounded {
                    regra_do_chao(&mut wolf, &mut vanished);
                }
            }
            (vanished, walked)
        };
        self.vanished = sumido.0;
        match sumido.1 {
            Some(walked) => {
                self.ax = wolf.x;
                self.ay = wolf.y;
                self.az = wolf.z;
                self.ayaw = motion::wrap(wolf.yaw);
                self.pet_speed = walked / ATUALIZA_A_CADA as f64;
                self.pet_walking = wolf.walking;
            }
            None => {
                self.pet_speed = 0.0;
                self.pet_walking = false;
                if !self.vanished {
                    self.ax = wolf.x;
                    self.ay = wolf.y;
                    self.az = wolf.z;
                    self.ayaw = motion::wrap(wolf.yaw);
                }
            }
        }
        self.wolf = Some(wolf);
        self.vanished
    }

    pub(super) fn sneaked(&mut self, down: bool) {
        self.sneaking = down;
        if down {
            self.previous_sneak_down_at = self.sneak_down_at;
            self.sneak_down_at = self.age;
        }
    }
}
