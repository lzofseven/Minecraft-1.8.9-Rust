//! Módulo "Trilha" do LzTweaks (`mod_trilha`): um rastro que fica no caminho por onde o próprio jogador passa
//! (pegadas de fogo, poeira estelar, faíscas, pétalas, fumaça de fantasma, notas) e some com o tempo. Só visual e só
//! no cliente, independente da Aura (as duas juntas funcionam).
//!
//! O rastro sai pela distância andada (parado não deixa nada) ao longo do caminho dos pés entre dois ticks, e sempre
//! um tick atrás: o trecho de um tick só é solto no seguinte, quando o jogador desenhado já passou dele (assim nada
//! aparece à frente dos pés). Um salto de posição (teleporte, pérola, respawn) corta o rastro; invisível ou
//! espectador, ele some.
//!
//! Usa o brilho próprio da Aura (sprites do `atlas`, a partícula `Faisca` e o `Brilho` do quadro), num vetor fixo de
//! `MAX_GOTAS`: quando enche, a mais antiga dá lugar à nova. Nada é alocado por tick nem por quadro.

use super::atlas::Sprite;
use super::{de_hsv, misturar, rgb, suave, suave_f, Brilho, Contexto, Cor, Faisca, Paleta, COR_PERSONALIZADA_PADRAO};
use crate::lzcfg::LzConfig;
use crate::mth::hash01;
use glam::DVec3;
use mc_render::{ParticleBatch, ParticleDraw, Tex};
use std::f64::consts::TAU;

const CAT: &str = "mod_trilha";

/// Teto de partículas da trilha (próprio, fora o da Aura).
pub const MAX_GOTAS: usize = 150;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Estilo {
    Fogo,
    Estelar,
    Eletrica,
    Petalas,
    Fantasma,
    Notas,
}

/// As trilhas pelo valor gravado em `I:trilha`.
pub const TODOS: [Estilo; 6] = [Estilo::Fogo, Estilo::Estelar, Estilo::Eletrica, Estilo::Petalas, Estilo::Fantasma, Estilo::Notas];
pub const NOMES: [&str; 6] = ["Pegadas de fogo", "Poeira estelar", "Faíscas elétricas", "Pétalas", "Fantasma", "Notas musicais"];
pub const DESCRICOES: [&str; 6] = [
    "Pegadas em chamas a cada passo, soltando brasas",
    "Rastro de arco-íris com estrelas piscando que caem devagar",
    "Raios pequenos estalando nos pés e faíscas pulando",
    "Pétalas de cerejeira caindo e pousando no caminho",
    "Fumaça de fantasma subindo devagar, com luzinhas",
    "Notas coloridas subindo por onde você passa",
];
const _: () = assert!(TODOS.len() == NOMES.len() && TODOS.len() == DESCRICOES.len());

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrilhaCfg {
    pub ligada: bool,
    pub estilo: Estilo,
    /// 0 Suave, 1 Normal, 2 Forte: densidade e duração.
    pub intensidade: u8,
    pub cor: Cor,
}

impl Default for TrilhaCfg {
    fn default() -> Self {
        Self { ligada: false, estilo: Estilo::Fogo, intensidade: 1, cor: Cor::DoEstilo }
    }
}

impl TrilhaCfg {
    pub fn from(c: &LzConfig) -> Self {
        let d = Self::default();
        let estilo = usize::try_from(c.int(CAT, "trilha", 0)).ok().and_then(|i| TODOS.get(i)).copied().unwrap_or(d.estilo);
        let cor = match c.int(CAT, "cor", 0) {
            1 => Cor::Fixa(rgb(c.color(CAT, "corPersonalizada", COR_PERSONALIZADA_PADRAO))),
            2 => Cor::ArcoIris,
            _ => Cor::DoEstilo,
        };
        Self {
            ligada: c.present() && c.bool(CAT, "enabled", d.ligada),
            estilo,
            intensidade: c.int(CAT, "intensidade", d.intensidade as i32).clamp(0, super::INTENSIDADES.len() as i32 - 1) as u8,
            cor,
        }
    }
}

// --- Caminho --------------------------------------------------------------------------------------------------------
/// Salto de posição (além do próprio movimento) que conta como teleporte, como na Aura.
const TELEPORTE: f64 = 1.0;
/// Trecho mais longo de um tick que ainda vira rastro (queda livre chega a ~3,9 blocos por tick).
const MAX_TRECHO: f64 = 4.0;
/// Grupos soltos num tick no máximo (numa queda longa o rastro fica mais ralo, sem estourar o teto de uma vez).
const MAX_GRUPOS: usize = 12;
/// Densidade (multiplica quantos grupos por bloco) e duração por intensidade (Suave, Normal, Forte).
const DENSIDADE: [f64; 3] = [0.6, 1.0, 1.4];
const DURACAO: [f64; 3] = [0.8, 1.0, 1.25];
/// Volta do arco-íris ao longo do caminho (fração do matiz por bloco andado).
const MATIZ_POR_BLOCO: f64 = 0.1;

// --- Quadro ---------------------------------------------------------------------------------------------------------
/// Perto da câmera a partícula encolhe e some (distância em blocos: some de vez em `PERTO_SOME`, inteira a partir de
/// `PERTO_INTEIRA`): em primeira pessoa, andando de costas, nada tapa a tela.
const PERTO_SOME: f64 = 0.5;
const PERTO_INTEIRA: f64 = 1.3;
/// Escala de todos os sprites (os tamanhos abaixo são de referência; vistos da câmera de 3ª pessoa, a 4 blocos, eles
/// precisam deste tanto para ler como forma e não como pó) e o maior meio-lado de um sprite.
const ESCALA: f32 = 1.35;
const TAM_MAX: f32 = 0.4;

// --- Desenho de cada trilha (blocos, ticks) ----------------------------------------------------------------------------
/// Pegadas: distância entre dois passos, afastamento de cada pé do meio do caminho e a vida das chamas.
const PASSO_PEGADA: f64 = 0.6;
const PE_DE_LADO: f64 = 0.13;
const VIDA_PEGADA: f64 = 46.0;
/// Brasas por pegada (Suave, Normal, Forte) e no ar a cada `PASSO_AR`.
const BRASAS_POR_PASSO: [usize; 3] = [0, 1, 2];
const PASSO_AR: f64 = 0.35;
const PASSO_ESTELAR: f64 = 0.15;
/// Uma estrela a cada tantos pontos do rastro estelar.
const ESTRELA_A_CADA: u64 = 3;
const PASSO_ELETRICA: f64 = 0.32;
const PONTOS_RAIO: usize = 5;
const PASSO_PETALA: f64 = 0.3;
const PASSO_FANTASMA: f64 = 0.28;
const PASSO_NOTA: f64 = 0.4;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Trecho {
    a: DVec3,
    b: DVec3,
    no_chao: bool,
    /// Aterrissou no fim do trecho.
    pousou: bool,
    /// Direção horizontal do movimento (unitária).
    dir: [f64; 2],
}

/// O estado da trilha: as partículas, o trecho esperando para ser solto e o caminho andado.
pub struct Trilha {
    gotas: [Faisca; MAX_GOTAS],
    /// Próxima vaga (a mais antiga quando o vetor está cheio).
    prox: usize,
    vivas: usize,
    visto: bool,
    tick: u64,
    pes: DVec3,
    no_chao: bool,
    dir: [f64; 2],
    pendente: Option<Trecho>,
    /// Distância andada desde o último grupo.
    resto: f64,
    /// Distância total (o arco-íris segue o caminho).
    andado: f64,
    /// Grupos soltos até agora: o sorteio de cada um e o pé da pegada (esquerdo e direito alternam).
    serie: u64,
    ativa: bool,
    estilo: Estilo,
}

impl Default for Trilha {
    fn default() -> Self {
        Self {
            gotas: [Faisca::MORTA; MAX_GOTAS],
            prox: 0,
            vivas: 0,
            visto: false,
            tick: 0,
            pes: DVec3::ZERO,
            no_chao: true,
            dir: [0.0, 1.0],
            pendente: None,
            resto: 0.0,
            andado: 0.0,
            serie: 0,
            ativa: false,
            estilo: Estilo::Fogo,
        }
    }
}

/// A câmera do quadro: fração do tick e a posição do olho no mundo.
#[derive(Clone, Copy, Debug, Default)]
pub struct Vista {
    pub parcial: f64,
    pub olho: DVec3,
}

/// As partículas de um quadro, em coordenadas do mundo, sem alocar.
pub struct Saida {
    itens: [Brilho; MAX_GOTAS],
    n: usize,
}

impl Default for Saida {
    fn default() -> Self {
        Self { itens: [Brilho::VAZIO; MAX_GOTAS], n: 0 }
    }
}

impl Saida {
    pub fn iter(&self) -> impl Iterator<Item = &Brilho> {
        self.itens[..self.n].iter()
    }

    pub fn len(&self) -> usize {
        self.n
    }
}

/// Ponto deslocado `lado` blocos para a direita de `dir` e `frente` para a frente, `y` acima.
fn ao_lado(p: DVec3, dir: [f64; 2], lado: f64, frente: f64, y: f64) -> DVec3 {
    DVec3::new(p.x + dir[0] * frente - dir[1] * lado, p.y + y, p.z + dir[1] * frente + dir[0] * lado)
}

/// A cor de cada trilha na opção "Do estilo" (o rastro estelar e as notas são arco-íris).
fn cor_do_estilo(e: Estilo) -> Option<[f32; 3]> {
    match e {
        Estilo::Fogo => Some([1.0, 0.45, 0.08]),
        Estilo::Eletrica => Some([0.45, 0.8, 1.0]),
        Estilo::Petalas => Some([1.0, 0.72, 0.86]),
        Estilo::Fantasma => Some([0.72, 0.68, 1.0]),
        Estilo::Estelar | Estilo::Notas => None,
    }
}

impl Trilha {
    /// Partículas da trilha vivas agora.
    pub fn vivas(&self) -> usize {
        self.vivas
    }

    /// Avança um tick: as partículas andam, o trecho do tick anterior vira rastro e o deste fica para o próximo.
    pub fn tick(&mut self, cfg: &TrilhaCfg, cx: &Contexto) {
        let mut vivas = 0;
        for g in self.gotas.iter_mut().filter(|g| g.viva()) {
            g.avancar(DVec3::ZERO, DVec3::ZERO);
            vivas += g.viva() as usize;
        }
        self.vivas = vivas;
        let ativa = cfg.ligada && !cx.oculto;
        // Desligou, sumiu ou trocou de trilha: o rastro some junto.
        if !ativa || cfg.estilo != self.estilo {
            self.limpar();
        }
        self.ativa = ativa;
        self.estilo = cfg.estilo;
        if !ativa {
            return;
        }
        if let Some(t) = self.pendente.take() {
            self.soltar_trecho(cfg, &t);
        }
        let d = cx.pes - self.pes;
        let salto = !self.visto || cx.tick != self.tick.wrapping_add(1) || (d - cx.mov).length() > TELEPORTE || d.length() > MAX_TRECHO;
        if salto {
            self.resto = 0.0;
        } else {
            let h = d.x.hypot(d.z);
            if h > 1e-6 {
                self.dir = [d.x / h, d.z / h];
            }
            self.pendente = Some(Trecho { a: self.pes, b: cx.pes, no_chao: cx.no_chao, pousou: !self.no_chao && cx.no_chao, dir: self.dir });
        }
        self.pes = cx.pes;
        self.no_chao = cx.no_chao;
        self.tick = cx.tick;
        self.visto = true;
    }

    fn limpar(&mut self) {
        for g in &mut self.gotas {
            g.idade = g.vida;
        }
        self.vivas = 0;
        self.pendente = None;
        self.resto = 0.0;
        self.visto = false;
    }

    /// Distância entre dois grupos do rastro.
    fn passo(&self, cfg: &TrilhaCfg, no_chao: bool) -> f64 {
        let base = match cfg.estilo {
            // As pegadas seguem a passada; a intensidade muda as brasas e a duração.
            Estilo::Fogo if no_chao => return PASSO_PEGADA,
            Estilo::Fogo => PASSO_AR,
            Estilo::Estelar => PASSO_ESTELAR,
            Estilo::Eletrica => PASSO_ELETRICA,
            Estilo::Petalas => PASSO_PETALA,
            Estilo::Fantasma => PASSO_FANTASMA,
            Estilo::Notas => PASSO_NOTA,
        };
        base / DENSIDADE[cfg.intensidade as usize]
    }

    fn soltar_trecho(&mut self, cfg: &TrilhaCfg, t: &Trecho) {
        let seg = t.b - t.a;
        let d = seg.length();
        let passo = self.passo(cfg, t.no_chao);
        self.resto += d;
        let mut grupos = 0;
        while self.resto >= passo && d > 1e-9 {
            self.resto -= passo;
            if grupos == MAX_GRUPOS {
                self.resto %= passo;
                break;
            }
            grupos += 1;
            let p = t.a + seg * (1.0 - self.resto / d).clamp(0.0, 1.0);
            self.andado += passo;
            self.serie += 1;
            self.grupo(cfg, p, t.dir, t.no_chao);
        }
        if t.pousou {
            self.serie += 1;
            self.pouso(cfg, t.b);
        }
    }

    fn soltar(&mut self, g: Faisca) {
        self.gotas[self.prox] = g;
        self.prox = (self.prox + 1) % MAX_GOTAS;
    }

    /// Sorteio reproduzível do grupo atual.
    fn h(&self, sal: u64) -> f64 {
        hash01(self.serie, sal)
    }

    fn vida(&self, cfg: &TrilhaCfg, ticks: f64) -> u16 {
        (ticks * DURACAO[cfg.intensidade as usize]).round().max(1.0) as u16
    }

    /// Cor base: a do estilo, a personalizada ou o arco-íris pelo caminho andado (`k` desloca o tom).
    fn cor(&self, cfg: &TrilhaCfg, k: f64) -> [f32; 3] {
        let arco = || de_hsv((self.andado * MATIZ_POR_BLOCO + k).rem_euclid(1.0) as f32, 0.8, 1.0);
        match cfg.cor {
            Cor::DoEstilo => cor_do_estilo(cfg.estilo).unwrap_or_else(arco),
            Cor::Fixa(c) => c,
            Cor::ArcoIris => arco(),
        }
    }

    fn grupo(&mut self, cfg: &TrilhaCfg, p: DVec3, dir: [f64; 2], no_chao: bool) {
        match cfg.estilo {
            Estilo::Fogo if no_chao => self.pegada(cfg, p, dir),
            Estilo::Fogo => self.brasa_no_ar(cfg, p),
            Estilo::Estelar => self.estelar(cfg, p, dir),
            Estilo::Eletrica => self.eletrica(cfg, p, dir),
            Estilo::Petalas => self.petala(cfg, p, dir),
            Estilo::Fantasma => self.fantasma(cfg, p, dir),
            Estilo::Notas => self.nota(cfg, p, dir),
        }
    }

    /// Uma pegada em chamas (dedos, meio e calcanhar), alternando o pé, e as brasas subindo dela.
    fn pegada(&mut self, cfg: &TrilhaCfg, p: DVec3, dir: [f64; 2]) {
        let pal = Paleta::de(self.cor(cfg, 0.0));
        let lado = if self.serie % 2 == 0 { PE_DE_LADO } else { -PE_DE_LADO };
        let vida = self.vida(cfg, VIDA_PEGADA);
        let lado = lado + (self.h(1) - 0.5) * 0.03;
        // A marca em brasa no chão, embaixo das chamas.
        self.soltar(Faisca::nova(Sprite::Brilho, ao_lado(p, dir, lado, 0.0, 0.03), DVec3::ZERO, vida, [0.17, 0.1], pal.base).alfa(0.75).calor(0.35).cobre(0.4));
        for (frente, tam, cor) in [(0.1, 0.095, pal.claro), (0.0, 0.085, pal.base), (-0.11, 0.1, pal.base)] {
            let pos = ao_lado(p, dir, lado, frente, 0.07);
            self.soltar(Faisca::nova(Sprite::Chama, pos, DVec3::ZERO, vida, [tam, tam * 0.5], cor).calor(0.55).cobre(0.6).pisca(1.1));
        }
        for i in 0..BRASAS_POR_PASSO[cfg.intensidade as usize] {
            self.brasa(cfg, ao_lado(p, dir, lado, 0.0, 0.1), pal.claro, i as u64);
        }
    }

    fn brasa(&mut self, cfg: &TrilhaCfg, pos: DVec3, cor: [f32; 3], i: u64) {
        let vel = DVec3::new((self.h(10 + i) - 0.5) * 0.02, 0.03 + 0.02 * self.h(20 + i), (self.h(30 + i) - 0.5) * 0.02);
        let vida = self.vida(cfg, 22.0);
        self.soltar(Faisca::nova(Sprite::Nucleo, pos, vel, vida, [0.03, 0.01], cor).arrasto(0.96).calor(0.9).cobre(0.3));
    }

    /// No ar não há pegada: chamas pequenas e brasas seguindo o pulo.
    fn brasa_no_ar(&mut self, cfg: &TrilhaCfg, p: DVec3) {
        let pal = Paleta::de(self.cor(cfg, 0.0));
        let vida = self.vida(cfg, 16.0);
        let pos = p + DVec3::new(0.0, 0.1, 0.0);
        self.soltar(Faisca::nova(Sprite::Chama, pos, DVec3::new(0.0, 0.01, 0.0), vida, [0.05, 0.02], pal.base).calor(0.6).cobre(0.5));
        self.brasa(cfg, pos, pal.claro, 0);
    }

    /// Uma fita de luz rente ao chão com o arco-íris seguindo o caminho, e estrelas piscando que caem devagar.
    fn estelar(&mut self, cfg: &TrilhaCfg, p: DVec3, dir: [f64; 2]) {
        let pal = Paleta::de(self.cor(cfg, 0.0));
        let pos = ao_lado(p, dir, (self.h(1) - 0.5) * 0.08, 0.0, 0.1 + 0.04 * self.h(2));
        let vida = self.vida(cfg, 30.0);
        self.soltar(Faisca::nova(Sprite::Brilho, pos, DVec3::ZERO, vida, [0.09, 0.04], pal.claro).calor(0.4).cobre(0.45));
        if self.serie % ESTRELA_A_CADA == 0 {
            let pos = ao_lado(p, dir, (self.h(3) - 0.5) * 0.7, 0.0, 0.15 + 0.7 * self.h(4));
            let vel = DVec3::new((self.h(5) - 0.5) * 0.008, -0.008, (self.h(6) - 0.5) * 0.008);
            let vida = self.vida(cfg, 40.0);
            let roda = (self.h(7) * TAU) as f32;
            self.soltar(Faisca::nova(Sprite::Estrela, pos, vel, vida, [0.12, 0.04], pal.claro).calor(0.8).cobre(0.45).pisca(0.5).roda(roda, 0.04));
        }
    }

    /// Um raio pequeno em zigue-zague subindo do chão, duas faíscas pulando e a marca acesa no chão.
    fn eletrica(&mut self, cfg: &TrilhaCfg, p: DVec3, dir: [f64; 2]) {
        let pal = Paleta::de(self.cor(cfg, 0.0));
        // O zigue-zague vai de lado e um pouco para trás (nada à frente dos pés).
        let (mut lado, mut atras, mut y) = ((self.h(1) - 0.5) * 0.3, 0.1 * self.h(2), 0.02);
        let vida = self.vida(cfg, 9.0);
        for i in 0..PONTOS_RAIO as u64 {
            let cor = if i % 2 == 0 { pal.branco } else { pal.claro };
            let pos = ao_lado(p, dir, lado, -atras, y);
            self.soltar(Faisca::nova(Sprite::Nucleo, pos, DVec3::ZERO, vida, [0.055, 0.035], cor).calor(0.9).cobre(0.3).pisca(3.0));
            lado += (self.h(10 + i) - 0.5) * 0.14;
            atras += 0.03 * self.h(30 + i);
            y += 0.07 + 0.03 * self.h(20 + i);
        }
        let vida = self.vida(cfg, 14.0);
        for i in 0..2u64 {
            let a = self.h(40 + i) * TAU;
            let vel = DVec3::new(0.05 * a.cos(), 0.06 + 0.03 * self.h(50 + i), 0.05 * a.sin());
            let g = Faisca::nova(Sprite::Nucleo, p + DVec3::new(0.0, 0.03, 0.0), vel, vida, [0.03, 0.01], pal.claro).grav(0.012).arrasto(0.95).piso(p.y + 0.02).calor(0.9).cobre(0.3);
            self.soltar(g);
        }
        let vida = self.vida(cfg, 24.0);
        self.soltar(Faisca::nova(Sprite::Brilho, p + DVec3::new(0.0, 0.03, 0.0), DVec3::ZERO, vida, [0.13, 0.08], pal.base).alfa(0.7).calor(0.3).cobre(0.3));
    }

    /// Uma pétala caindo devagar e girando até pousar no caminho; de vez em quando, um grão de pólen aceso.
    fn petala(&mut self, cfg: &TrilhaCfg, p: DVec3, dir: [f64; 2]) {
        let pal = Paleta::de(self.cor(cfg, 0.0));
        let pos = ao_lado(p, dir, (self.h(1) - 0.5) * 0.6, -0.1, 0.3 + 0.7 * self.h(2));
        let vel = DVec3::new((self.h(3) - 0.5) * 0.025, -0.005, (self.h(4) - 0.5) * 0.025);
        let vida = self.vida(cfg, 60.0);
        let roda = (self.h(5) * TAU) as f32;
        let vroda = ((0.05 + 0.07 * self.h(6)) * if self.h(7) < 0.5 { -1.0 } else { 1.0 }) as f32;
        let cor = misturar(pal.claro, pal.base, self.h(8));
        let g = Faisca::nova(Sprite::Petala, pos, vel, vida, [0.075, 0.065], cor).grav(0.0016).arrasto(0.93).piso(p.y + 0.02).calor(0.2).cobre(0.8).roda(roda, vroda);
        self.soltar(g);
        if self.serie % 3 == 0 {
            let pos = ao_lado(p, dir, (self.h(9) - 0.5) * 0.5, 0.0, 0.2 + 0.4 * self.h(10));
            let vida = self.vida(cfg, 26.0);
            self.soltar(Faisca::nova(Sprite::Brilho, pos, DVec3::new(0.0, 0.004, 0.0), vida, [0.03, 0.01], pal.branco).calor(0.7).cobre(0.1).pisca(0.8));
        }
    }

    /// Fumaça translúcida subindo e abrindo, e luzinhas soltas no meio dela.
    fn fantasma(&mut self, cfg: &TrilhaCfg, p: DVec3, dir: [f64; 2]) {
        let pal = Paleta::de(self.cor(cfg, 0.0));
        let pos = ao_lado(p, dir, (self.h(1) - 0.5) * 0.24, 0.0, 0.08 + 0.42 * self.h(2));
        let vel = DVec3::new((self.h(3) - 0.5) * 0.006, 0.008, (self.h(4) - 0.5) * 0.006);
        let vida = self.vida(cfg, 40.0);
        let roda = (self.h(5) * TAU) as f32;
        let vroda = ((self.h(6) - 0.5) * 0.04) as f32;
        self.soltar(Faisca::nova(Sprite::Fumaca, pos, vel, vida, [0.15, 0.32], pal.claro).arrasto(0.985).alfa(0.42).calor(0.05).cobre(0.35).roda(roda, vroda));
        if self.serie % 2 == 0 {
            let pos = ao_lado(p, dir, (self.h(7) - 0.5) * 0.4, 0.0, 0.3 + 0.6 * self.h(8));
            let vida = self.vida(cfg, 30.0);
            self.soltar(Faisca::nova(Sprite::Brilho, pos, DVec3::new(0.0, 0.012, 0.0), vida, [0.04, 0.015], pal.branco).alfa(0.9).calor(0.7).cobre(0.1).pisca(0.7));
        }
    }

    /// Uma nota musical subindo, inclinada, com um brilho miúdo nela a cada duas.
    fn nota(&mut self, cfg: &TrilhaCfg, p: DVec3, dir: [f64; 2]) {
        // "Do estilo" e arco-íris: cada nota com um tom (como as do bloco musical).
        let k = if cfg.cor == Cor::DoEstilo { self.h(9) } else { 0.0 };
        let pal = Paleta::de(self.cor(cfg, k));
        let pos = ao_lado(p, dir, (self.h(1) - 0.5) * 0.5, 0.0, 0.25 + 0.35 * self.h(2));
        let vel = DVec3::new((self.h(3) - 0.5) * 0.006, 0.018, (self.h(4) - 0.5) * 0.006);
        let vida = self.vida(cfg, 40.0);
        let inclina = ((self.h(5) - 0.5) * 0.6) as f32;
        self.soltar(Faisca::nova(Sprite::Nota, pos, vel, vida, [0.12, 0.1], pal.claro).arrasto(0.985).calor(0.3).cobre(0.85).roda(inclina, 0.0));
        if self.serie % 2 == 0 {
            let vida = self.vida(cfg, 20.0);
            self.soltar(Faisca::nova(Sprite::Estrela, pos + DVec3::new(0.0, 0.08, 0.0), vel, vida, [0.04, 0.01], pal.branco).calor(0.9).cobre(0.2).pisca(1.0));
        }
    }

    /// A aterrissagem: um anel abrindo no chão em volta dos pés com a partícula de cada trilha.
    fn pouso(&mut self, cfg: &TrilhaCfg, p: DVec3) {
        const PONTOS: usize = 8;
        const RAIO: f64 = 0.45;
        let giro = self.h(60) * TAU;
        let pal = Paleta::de(self.cor(cfg, 0.0));
        for i in 0..PONTOS {
            let a = giro + i as f64 * TAU / PONTOS as f64;
            let (c, s) = (a.cos(), a.sin());
            let perto = p + DVec3::new(RAIO * c, 0.05, RAIO * s);
            let g = match cfg.estilo {
                Estilo::Fogo => Faisca::nova(Sprite::Chama, perto, DVec3::new(0.02 * c, 0.0, 0.02 * s), self.vida(cfg, 26.0), [0.08, 0.04], pal.base).arrasto(0.9).calor(0.6).cobre(0.6),
                Estilo::Estelar => {
                    let cor = Paleta::de(self.cor(cfg, i as f64 / PONTOS as f64)).branco;
                    Faisca::nova(Sprite::Estrela, perto, DVec3::new(0.05 * c, 0.01, 0.05 * s), self.vida(cfg, 26.0), [0.08, 0.02], cor).arrasto(0.9).calor(0.85).pisca(0.6)
                }
                Estilo::Eletrica => {
                    Faisca::nova(Sprite::Nucleo, perto, DVec3::new(0.07 * c, 0.08, 0.07 * s), self.vida(cfg, 14.0), [0.025, 0.01], pal.branco).grav(0.012).arrasto(0.95).piso(p.y + 0.02).calor(0.95)
                }
                Estilo::Petalas => {
                    let roda = (a * 2.0) as f32;
                    Faisca::nova(Sprite::Petala, perto, DVec3::new(0.03 * c, 0.05, 0.03 * s), self.vida(cfg, 40.0), [0.07, 0.06], pal.claro).grav(0.004).arrasto(0.93).piso(p.y + 0.02).cobre(0.8).roda(roda, 0.08)
                }
                Estilo::Fantasma => Faisca::nova(Sprite::Fumaca, perto, DVec3::new(0.03 * c, 0.005, 0.03 * s), self.vida(cfg, 30.0), [0.12, 0.26], pal.claro).arrasto(0.93).alfa(0.4).cobre(0.35),
                Estilo::Notas if i % 3 != 0 => continue,
                Estilo::Notas => {
                    let cor = Paleta::de(self.cor(cfg, a / TAU)).claro;
                    Faisca::nova(Sprite::Nota, perto, DVec3::new(0.01 * c, 0.03, 0.01 * s), self.vida(cfg, 34.0), [0.1, 0.085], cor).arrasto(0.985).calor(0.3).cobre(0.85)
                }
            };
            self.soltar(g);
        }
    }

    /// Todas as partículas do quadro, em coordenadas do mundo.
    pub fn figura(&self, cfg: &TrilhaCfg, vista: &Vista, out: &mut Saida) {
        out.n = 0;
        if !self.ativa || !cfg.ligada {
            return;
        }
        let parcial = vista.parcial.clamp(0.0, 1.0);
        let t = (self.tick as f64 + parcial) as f32;
        for (i, g) in self.gotas.iter().enumerate() {
            if !g.viva() {
                continue;
            }
            let k = ((g.idade as f64 + parcial) / g.vida as f64) as f32;
            if k >= 1.0 {
                continue;
            }
            let pos = g.ant.lerp(g.pos, parcial);
            let perto = suave(PERTO_SOME, PERTO_INTEIRA, (pos - vista.olho).length()) as f32;
            if perto <= 0.0 {
                continue;
            }
            let nasce = suave_f(0.0, 0.08, k);
            // A luz (brilhos, fumaça, núcleos) se apaga pelo alfa; o que tem forma (chama, pétala, nota, estrela) some
            // encolhendo, inteiro até quase o fim (translúcido, a cor dele misturada ao fundo vira sujeira).
            let luz = matches!(g.sprite, Sprite::Brilho | Sprite::Fumaca | Sprite::Nucleo);
            let (escala, apaga) = if luz { (1.0, 1.0 - suave_f(0.35, 1.0, k)) } else { (1.0 - 0.9 * suave_f(0.55, 1.0, k), 1.0 - suave_f(0.92, 1.0, k)) };
            let pisca = if g.pisca == 0.0 { 1.0 } else { 0.7 + 0.3 * (t * g.pisca + i as f32 * 2.399).sin() };
            let tam = ((g.tam[0] + (g.tam[1] - g.tam[0]) * k) * ESCALA * nasce.sqrt() * escala * perto).min(TAM_MAX);
            let alfa = g.alfa * apaga * pisca * if luz { perto } else { 1.0 };
            if tam <= 0.0 || alfa <= 0.004 {
                continue;
            }
            let rot = g.roda + g.vroda * (g.idade as f32 + parcial as f32);
            out.itens[out.n] = Brilho { off: pos, tam, cor: g.cor, alfa, calor: g.calor, cobre: g.cobre, sprite: g.sprite, rot };
            out.n += 1;
        }
    }

    /// Junta as partículas do quadro ao lote das partículas do jogo (um trecho de brilho com a textura `tex`).
    pub fn desenhar(&self, cfg: &TrilhaCfg, vista: &Vista, tex: u32, batch: &mut ParticleBatch) {
        let mut s = Saida::default();
        self.figura(cfg, vista, &mut s);
        if s.n == 0 {
            return;
        }
        let ini = batch.instances.len() as u32;
        batch.instances.extend(s.iter().map(|b| b.instancia(DVec3::ZERO)));
        batch.draws.push(ParticleDraw { tex: Tex::Custom(tex), translucent: true, glow: true, range: ini..batch.instances.len() as u32 });
    }
}

#[cfg(test)]
mod tests;
