//! Mod Buraco negro: quem você mata vira um buraco negro que entorta o espaço em volta e some. Só você vê.
//!
//! Duas camadas, como as Explosões (`explosao.rs`), sem nenhuma partícula do Minecraft:
//! - a lente (`mc_render::lente`): um passe de tela que entorta o mundo em volta do buraco, gira o fundo perto do
//!   horizonte e pinta a sombra preta com o anel de fótons;
//! - os brilhos do atlas das auras, calculados a cada quadro só pela idade do buraco (sem estado por partícula): o
//!   corpo sugado em espiral, a onda que implode, o disco de acreção deitado, a poeira caindo, os jatos e o clarão
//!   final com a onda que se abre quando ele some.
//!
//! O abate: um golpe seu num jogador (ou mob, com a opção) e, até `JANELA_ABATE` ticks depois, a vida dele zerando
//! (metadado 6 ou o status 3). Servidores que tiram o morto do mundo na hora (o S13 logo depois do golpe) também
//! contam, mas só com o golpe bem recente (`JANELA_SUMIU`). O corpo some na hora e o "puf" de morte não nasce.

use crate::aura::atlas::Sprite;
use crate::aura::{de_hsv, Paleta};
use crate::explosao::{misturar, suave, vezes, Item, Saida};
use crate::lzcfg::LzConfig;
use crate::mth::hash01;
use glam::DVec3;
use mc_render::lente::Lente;
use mc_render::{LuzPontual, ParticleBatch, ParticleDraw, Tex};
use std::f64::consts::{PI, TAU};

pub const CAT: &str = "mod_buraconegro";

pub const CORES: [&str; 5] = ["Dourado", "Roxo", "Azul", "Arco-íris", "Cor da aura"];
pub const INTENSIDADES: [&str; 3] = ["Leve", "Média", "Exagerada"];
pub const ESCALA_MIN: f64 = 0.5;
pub const ESCALA_MAX: f64 = 2.0;
pub const ESCALA_PASSO: f64 = 0.1;

const CORES_FIXAS: [[f32; 3]; 3] = [[1.0, 0.62, 0.22], [0.66, 0.34, 1.0], [0.3, 0.62, 1.0]];

/// Buracos ao mesmo tempo (o mais velho dá lugar ao novo).
pub const MAX_BURACOS: usize = 4;
/// Id que não é de ninguém (vaga vazia dos golpes; a vítima do gancho de teste).
pub const NINGUEM: i32 = i32::MIN;
/// Vítimas lembradas para esconder o corpo até ele sumir do mundo ou voltar a viver.
pub const MAX_SUMIDOS: usize = 8;
/// Teto de sprites do quadro (todos os buracos juntos).
pub const MAX_DESENHO: usize = 900;

const TPS: f64 = 20.0;
/// Duração base (segundos) com "Duração" 1x.
const DURACAO: f64 = 2.2;
/// Fases em fração da duração: forma até `FORMA`, estável até `COLAPSO`, implode até `SOME`, clarão até o fim.
const FORMA: f64 = 0.16;
const COLAPSO: f64 = 0.7;
const SOME: f64 = 0.86;
/// Raio de Einstein (blocos) para um jogador (1,8 de altura) com tamanho 1x e intensidade média.
const RE_JOGADOR: f64 = 0.78;
const ALTURA_JOGADOR: f64 = 1.8;
/// Sombra preta em fração do raio de Einstein.
const SOMBRA: f32 = 0.55;
/// Giro do fundo no raio de Einstein (radianos) na fase estável.
const GIRO: f64 = 0.9;
/// Multiplicador de quantidade e de raio por intensidade.
const QTD: [f64; 3] = [0.55, 1.0, 1.6];
const RAIO_INT: [f64; 3] = [0.8, 1.0, 1.25];

/// Golpe seu até estes ticks antes da morte conta como abate (5 s, a vida pode zerar por fogo ou queda depois).
pub const JANELA_ABATE: u64 = 100;
/// Sem a morte (o servidor tirou o jogador do mundo): só com o golpe nestes últimos ticks.
pub const JANELA_SUMIU: u64 = 8;
/// Golpes lembrados (os alvos mais recentes).
const MAX_GOLPES: usize = 8;

/// Perto do olho a lente e os brilhos somem (o buraco no rosto não cobre a tela toda).
const PERTO_SOME: f64 = 0.9;
const PERTO_INTEIRO: f64 = 2.2;
/// A lente atrás de um bloco apaga nestes ticks (e volta no mesmo ritmo).
const OCULTA_TICKS: f64 = 4.0;
/// Segundos até o corpo ser escondido: até lá a própria lente o entorta e o puxa para dentro (sumir no primeiro
/// quadro parecia um corte). Fixo, mais curto que o "puf" da morte (20 ticks), mesmo com a duração no máximo.
const ENGOLE: f64 = FORMA * DURACAO;

const LUZ_RAIOS: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CorEsc {
    Fixa([f32; 3]),
    ArcoIris,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuracoCfg {
    pub ligado: bool,
    pub cor: CorEsc,
    pub intensidade: u8,
    pub tamanho: f64,
    pub duracao: f64,
    /// A distorção do espaço (o passe de tela); sem ela, só os brilhos e um miolo escuro.
    pub distorcao: bool,
    /// Também nos mobs que você mata.
    pub mobs: bool,
}

impl Default for BuracoCfg {
    fn default() -> Self {
        Self { ligado: true, cor: CorEsc::Fixa(CORES_FIXAS[0]), intensidade: 1, tamanho: 1.0, duracao: 1.0, distorcao: true, mobs: false }
    }
}

impl BuracoCfg {
    pub fn from(c: &LzConfig) -> Self {
        let d = Self::default();
        let cor = match c.int(CAT, "cor", 0) {
            i @ 0..=2 => CorEsc::Fixa(CORES_FIXAS[i as usize]),
            3 => CorEsc::ArcoIris,
            4 => crate::aura::AuraCfg::from(c).cor_principal().map_or(CorEsc::ArcoIris, CorEsc::Fixa),
            _ => d.cor,
        };
        let escala = |k: &str, padrao: f64| Some(c.float(CAT, k, padrao as f32) as f64).filter(|v| v.is_finite()).map_or(padrao, |v| v.clamp(ESCALA_MIN, ESCALA_MAX));
        Self {
            ligado: c.bool(CAT, "enabled", d.ligado),
            cor,
            intensidade: c.int(CAT, "intensidade", d.intensidade as i32).clamp(0, INTENSIDADES.len() as i32 - 1) as u8,
            tamanho: escala("tamanho", d.tamanho),
            duracao: escala("duracao", d.duracao),
            distorcao: c.bool(CAT, "distorcao", d.distorcao),
            mobs: c.bool(CAT, "mobs", d.mobs),
        }
    }
}

/// Os últimos golpes seus: quem e em que tick.
#[derive(Clone, Copy, Debug)]
pub struct Golpes {
    alvos: [(i32, u64); MAX_GOLPES],
}

impl Default for Golpes {
    fn default() -> Self {
        Self { alvos: [(NINGUEM, 0); MAX_GOLPES] }
    }
}

impl Golpes {
    /// Você bateu em `id` no `tick`.
    pub fn golpe(&mut self, id: i32, tick: u64) {
        let vaga = self.alvos.iter().position(|a| a.0 == id).unwrap_or_else(|| {
            // O mais antigo dá lugar.
            (0..MAX_GOLPES).min_by_key(|&i| if self.alvos[i].0 == NINGUEM { 0 } else { self.alvos[i].1 + 1 }).unwrap_or(0)
        });
        self.alvos[vaga] = (id, tick);
    }

    /// Há quantos ticks foi o último golpe em `id` (`None` = não bateu ou faz tempo demais).
    pub fn ha(&self, id: i32, tick: u64) -> Option<u64> {
        self.alvos.iter().find(|a| a.0 == id && id != NINGUEM).map(|a| tick.saturating_sub(a.1)).filter(|&d| d <= JANELA_ABATE)
    }

    /// A morte de `id` agora é um abate seu? Conta uma vez só: o golpe é esquecido.
    pub fn abate(&mut self, id: i32, tick: u64, sumiu: bool) -> bool {
        let janela = if sumiu { JANELA_SUMIU } else { JANELA_ABATE };
        let Some(i) = self.alvos.iter().position(|a| a.0 == id && id != NINGUEM) else { return false };
        let ok = tick.saturating_sub(self.alvos[i].1) <= janela;
        if ok {
            self.alvos[i] = (NINGUEM, 0);
        }
        ok
    }
}

/// O que o quadro precisa para desenhar: o tempo e o olho.
#[derive(Clone, Copy, Debug)]
pub struct Vista {
    pub tick: u64,
    pub parcial: f64,
    pub olho: DVec3,
}

impl Vista {
    fn agora(&self) -> f64 {
        self.tick as f64 + self.parcial.clamp(0.0, 1.0)
    }
}

/// Um buraco: o centro, o tamanho e o tempo.
#[derive(Clone, Copy, Debug)]
struct Buraco {
    viva: bool,
    /// Tick (com a fração do quadro) em que nasceu.
    t0: f64,
    /// Duração (segundos).
    dur: f64,
    centro: DVec3,
    /// Raio de Einstein (blocos).
    re: f64,
    /// Corpo de quem morreu (largura, altura) e onde estavam os pés: o que é sugado.
    corpo: (f64, f64),
    pes: DVec3,
    /// Quem morreu, enquanto o corpo ainda não foi escondido (`NINGUEM` depois, ou sem vítima).
    vitima: i32,
    cor: CorEsc,
    intensidade: u8,
    distorcao: bool,
    semente: u64,
    /// Sentido do giro (+1 ou -1).
    sentido: f64,
    /// Quanto o centro está à vista (0 atrás de blocos, 1 livre), suavizado tick a tick.
    vis: f64,
    vis_ant: f64,
}

impl Buraco {
    const VAZIO: Self = Self {
        viva: false,
        t0: 0.0,
        dur: DURACAO,
        centro: DVec3::ZERO,
        re: RE_JOGADOR,
        corpo: (0.6, ALTURA_JOGADOR),
        pes: DVec3::ZERO,
        vitima: NINGUEM,
        cor: CorEsc::Fixa(CORES_FIXAS[0]),
        intensidade: 1,
        distorcao: true,
        semente: 0,
        sentido: 1.0,
        vis: 1.0,
        vis_ant: 1.0,
    };

    fn idade(&self, agora: f64) -> f64 {
        ((agora - self.t0) / TPS).max(0.0)
    }

    fn h(&self, i: u64) -> f64 {
        hash01(self.semente, i)
    }

    fn paleta(&self, k: f64) -> Paleta {
        match self.cor {
            CorEsc::Fixa(c) => Paleta::de(c),
            CorEsc::ArcoIris => Paleta::de(de_hsv((k + self.h(7)).rem_euclid(1.0) as f32, 0.85, 1.0)),
        }
    }

    /// Raio de Einstein na idade `a` (segundos): cresce com um tranco, respira, implode e some.
    fn raio(&self, a: f64) -> f64 {
        let u = a / self.dur;
        let k = if u < FORMA {
            let v = u / FORMA;
            (1.0 - (1.0 - v).powi(3)) * (1.0 + 0.18 * (v * PI).sin())
        } else if u < COLAPSO {
            1.0 + 0.04 * (a * 9.0 + self.h(3) * TAU).sin()
        } else if u < SOME {
            // Incha um pouco e cai de vez.
            let v = (u - COLAPSO) / (SOME - COLAPSO);
            (1.0 + 0.2 * (v * PI).sin()) * (1.0 - v * v * v)
        } else {
            0.0
        };
        self.re * k
    }

    /// Giro do fundo (radianos no raio de Einstein): acelera até o colapso, que dá o puxão mais forte.
    fn giro(&self, a: f64) -> f64 {
        let u = a / self.dur;
        let k = if u < COLAPSO { 0.35 + 0.65 * suave(0.0, COLAPSO, u) } else { 1.0 + 2.2 * suave(COLAPSO, SOME, u) };
        GIRO * k * self.sentido
    }

    /// Quanto vale (perto do olho some; atrás de blocos apaga).
    fn presenca(&self, olho: DVec3, parcial: f64) -> f64 {
        let d = (self.centro - olho).length();
        let vis = self.vis_ant + (self.vis - self.vis_ant) * parcial.clamp(0.0, 1.0);
        suave(PERTO_SOME, PERTO_INTEIRO, d) * vis
    }
}

pub struct Buracos {
    buracos: [Buraco; MAX_BURACOS],
    disparos: u64,
    pub golpes: Golpes,
    /// Quem virou buraco: o corpo morto fica escondido até o servidor tirá-lo do mundo (ou ele voltar a viver),
    /// mesmo depois do efeito (o morto pode ficar caído vários segundos até renascer).
    sumidos: [Option<i32>; MAX_SUMIDOS],
    proximo_sumido: usize,
}

impl Default for Buracos {
    fn default() -> Self {
        Self { buracos: [Buraco::VAZIO; MAX_BURACOS], disparos: 0, golpes: Golpes::default(), sumidos: [None; MAX_SUMIDOS], proximo_sumido: 0 }
    }
}

impl Buracos {
    pub fn ativo(&self) -> bool {
        self.buracos.iter().any(|b| b.viva)
    }

    #[cfg(test)]
    pub fn vivos(&self) -> usize {
        self.buracos.iter().filter(|b| b.viva).count()
    }

    pub fn limpar(&mut self) {
        *self = Self { disparos: self.disparos, ..Self::default() };
    }

    /// Quem morreu (`vitima`, pés em `pes`, corpo `largura` x `altura`) vira buraco agora (`tick` + `parcial`).
    #[allow(clippy::too_many_arguments)]
    pub fn disparar(&mut self, cfg: &BuracoCfg, vitima: i32, pes: DVec3, largura: f64, altura: f64, tick: u64, parcial: f64) {
        if !cfg.ligado || !pes.is_finite() {
            return;
        }
        let altura = if altura.is_finite() && altura > 0.1 { altura.min(4.0) } else { ALTURA_JOGADOR };
        let largura = if largura.is_finite() && largura > 0.1 { largura.min(4.0) } else { 0.6 };
        let semente = self.disparos.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ (vitima as u64).wrapping_mul(0x9E37_79B9) ^ tick;
        self.disparos += 1;
        // A vaga livre ou a do mais velho.
        let i = self.buracos.iter().position(|b| !b.viva).unwrap_or_else(|| {
            (0..MAX_BURACOS).min_by(|&a, &b| self.buracos[a].t0.total_cmp(&self.buracos[b].t0)).unwrap_or(0)
        });
        let n = cfg.intensidade.min(2) as usize;
        let re = RE_JOGADOR * cfg.tamanho * RAIO_INT[n] * (altura / ALTURA_JOGADOR).clamp(0.5, 1.6);
        self.buracos[i] = Buraco {
            viva: true,
            t0: tick as f64 + parcial.clamp(0.0, 1.0),
            dur: DURACAO * cfg.duracao,
            centro: pes + DVec3::Y * altura * 0.55,
            re,
            corpo: (largura, altura),
            pes,
            vitima,
            cor: cfg.cor,
            intensidade: n as u8,
            distorcao: cfg.distorcao,
            semente,
            sentido: if hash01(semente, 1) < 0.5 { 1.0 } else { -1.0 },
            vis: 1.0,
            vis_ant: 1.0,
        };
    }

    /// Por tick: acaba os velhos e mede se o centro está à vista do `olho` (`livre(olho, centro)`).
    /// E esconde o corpo de quem já foi engolido.
    pub fn tick(&mut self, tick: u64, olho: DVec3, livre: impl Fn(DVec3, DVec3) -> bool) {
        for i in 0..MAX_BURACOS {
            let b = &mut self.buracos[i];
            if !b.viva {
                continue;
            }
            let idade = b.idade(tick as f64);
            if b.vitima != NINGUEM && idade >= ENGOLE {
                let id = std::mem::replace(&mut b.vitima, NINGUEM);
                self.esconder(id);
            }
            let b = &mut self.buracos[i];
            if idade > b.dur {
                b.viva = false;
                continue;
            }
            b.vis_ant = b.vis;
            let alvo = if livre(olho, b.centro) { 1.0 } else { 0.0 };
            let passo = 1.0 / OCULTA_TICKS;
            b.vis = if alvo > b.vis { (b.vis + passo).min(alvo) } else { (b.vis - passo).max(alvo) };
        }
    }

    /// Quem virou buraco e ainda está morto no mundo (o corpo e o nome não são desenhados, o "puf" não nasce).
    pub fn sumidos(&self) -> [Option<i32>; MAX_SUMIDOS] {
        self.sumidos
    }

    /// Quem está sendo engolido agora (o corpo ainda aparece, entortado pela lente).
    pub fn engolindo(&self) -> [Option<i32>; MAX_BURACOS] {
        self.buracos.map(|b| (b.viva && b.vitima != NINGUEM).then_some(b.vitima))
    }

    /// Esquece as vítimas que `voltou(id)` diz que saíram do mundo ou estão vivas de novo (renasceram com o mesmo
    /// id, ou o abate foi engano): o corpo volta a aparecer.
    pub fn esquecer(&mut self, voltou: impl Fn(i32) -> bool) {
        for s in &mut self.sumidos {
            if s.is_some_and(&voltou) {
                *s = None;
            }
        }
        // Quem voltou antes de ser engolido não é mais escondido.
        for b in &mut self.buracos {
            if b.vitima != NINGUEM && voltou(b.vitima) {
                b.vitima = NINGUEM;
            }
        }
    }

    fn esconder(&mut self, id: i32) {
        if !self.sumidos.contains(&Some(id)) {
            self.sumidos[self.proximo_sumido] = Some(id);
            self.proximo_sumido = (self.proximo_sumido + 1) % MAX_SUMIDOS;
        }
    }

    /// As lentes do quadro (vazio sem buraco ou com a distorção desligada).
    pub fn lentes(&self, vista: &Vista, out: &mut [Lente; MAX_BURACOS]) -> usize {
        let agora = vista.agora();
        let mut n = 0;
        for b in self.buracos.iter().filter(|b| b.viva && b.distorcao) {
            let a = b.idade(agora);
            let re = b.raio(a);
            let forca = b.presenca(vista.olho, vista.parcial);
            if re <= 0.01 || forca <= 0.01 {
                continue;
            }
            let pal = b.paleta(a * 0.1);
            let u = a / b.dur;
            // O anel de fótons acende com o buraco, pisca de leve e estoura no colapso.
            let anel = 0.55 * suave(0.0, FORMA, u) * (0.85 + 0.15 * (a * 23.0).sin()) + 0.9 * suave(COLAPSO, SOME, u);
            out[n] = Lente {
                pos: [b.centro.x as f32, b.centro.y as f32, b.centro.z as f32],
                raio: re as f32,
                sombra: SOMBRA,
                giro: b.giro(a) as f32,
                anel: anel as f32,
                cor: misturar(pal.branco, pal.claro, 0.35),
                forca: forca as f32,
            };
            n += 1;
        }
        n
    }

    /// O brilho do disco (e os clarões do nascer e do sumir) iluminando o terreno: o mais forte do quadro.
    pub fn luz(&self, vista: &Vista) -> Option<LuzPontual> {
        let agora = vista.agora();
        let mut melhor: Option<(f64, LuzPontual)> = None;
        for b in self.buracos.iter().filter(|b| b.viva) {
            let a = b.idade(agora);
            let u = a / b.dur;
            let nasce = (-a / 0.08).exp() * 1.3;
            let disco = 0.45 * suave(0.0, FORMA, u) * (1.0 - suave(COLAPSO, SOME, u));
            let fim = if u >= SOME { 1.5 * (1.0 - (u - SOME) / (1.0 - SOME)).max(0.0).powi(2) } else { 0.0 };
            let i = (nasce + disco + fim) * [0.7, 1.0, 1.25][b.intensidade as usize];
            if i <= 0.02 || melhor.is_some_and(|m| m.0 >= i) {
                continue;
            }
            let pal = b.paleta(a * 0.1);
            let c = vezes(pal.claro, i);
            melhor = Some((i, LuzPontual { pos: [b.centro.x as f32, b.centro.y as f32, b.centro.z as f32], raio: (b.re * LUZ_RAIOS) as f32, cor: c }));
        }
        melhor.map(|m| m.1)
    }

    /// Junta os brilhos do quadro ao lote das partículas, com a textura `tex` (o atlas das auras). Chamar depois do
    /// `Particles::draw_into` (usa a câmera dele).
    pub fn desenhar(&self, vista: &Vista, tex: u32, batch: &mut ParticleBatch) {
        if !self.ativo() {
            return;
        }
        let rot = batch.rot;
        // Direita e cima da tela no mundo (os vetores do `vs_particle`): os riscos seguem a velocidade na tela.
        let tela = (DVec3::new(rot[0] as f64, 0.0, rot[1] as f64), DVec3::new(rot[2] as f64, rot[4] as f64, rot[3] as f64));
        let ini = batch.instances.len() as u32;
        let agora = vista.agora();
        // Teto dividido entre os buracos vivos: com vários no Exagerada, nenhum perde o miolo por vir depois no array.
        let vivos = self.buracos.iter().filter(|b| b.viva).count().max(1);
        for b in self.buracos.iter().filter(|b| b.viva) {
            let mut s = Saida { out: &mut batch.instances, olho: vista.olho, n: 0, teto: MAX_DESENHO / vivos };
            let presenca = suave(PERTO_SOME, PERTO_INTEIRO, (b.centro - vista.olho).length());
            formas(b, b.idade(agora), presenca, tela, &mut s);
        }
        let fim = batch.instances.len() as u32;
        if fim > ini {
            batch.draws.push(ParticleDraw { tex: Tex::Custom(tex), translucent: true, glow: true, range: ini..fim });
        }
    }
}

/// O giro de um risco que anda `v` no mundo, alinhado na tela.
fn giro_na_tela(v: DVec3, tela: (DVec3, DVec3)) -> f64 {
    v.dot(tela.1).atan2(v.dot(tela.0))
}

/// Ponto no disco (plano horizontal do centro) no raio `r` e ângulo `ang`.
fn no_disco(c: DVec3, r: f64, ang: f64) -> DVec3 {
    c + DVec3::new(ang.cos() * r, 0.0, ang.sin() * r)
}

/// Os brilhos de um buraco na idade `a` (segundos); `presenca` apaga perto do olho.
fn formas(b: &Buraco, a: f64, presenca: f64, tela: (DVec3, DVec3), s: &mut Saida) {
    let (d, c, re0) = (b.dur, b.centro, b.re);
    let u = a / d;
    let re = b.raio(a);
    let qtd = QTD[b.intensidade as usize];
    let pal = b.paleta(a * 0.1);
    let quente = misturar(pal.branco, pal.claro, 0.4);
    let p = presenca;

    // O miolo escuro vai por último (abaixo): somados depois dele, os brilhos do centro o apagavam. Guarda as duas
    // vagas dele no teto.
    let teto = s.teto;
    s.teto = teto.saturating_sub(2);

    // 1. O corpo sugado: riscos que saem do volume de quem morreu e caem em espiral no centro.
    let t_corpo = 0.42 * d.min(DURACAO);
    if a < t_corpo {
        let n = (46.0 * qtd) as u64;
        for i in 0..n {
            let atraso = b.h(100 + i) * 0.35 * t_corpo;
            let v = (a - atraso) / (t_corpo - atraso).max(0.05);
            if !(0.0..1.0).contains(&v) {
                continue;
            }
            // Ponto de partida no corpo (uma coluna larga x alta em volta dos pés).
            let (w, h) = b.corpo;
            let ang0 = b.h(200 + i) * TAU;
            let raio0 = (b.h(300 + i).sqrt() * w * 0.6).max(0.05);
            let y0 = b.pes.y + b.h(400 + i) * h;
            let ini = DVec3::new(b.pes.x + ang0.cos() * raio0, y0, b.pes.z + ang0.sin() * raio0) - c;
            // Cai acelerando (v³) e gira cada vez mais rápido perto do centro.
            let k = 1.0 - v * v * v;
            let ang = b.sentido * (1.0 - k) * (2.4 + 1.2 * b.h(500 + i)) * PI;
            let (sa, ca) = ang.sin_cos();
            let rel = DVec3::new(ini.x * ca - ini.z * sa, ini.y, ini.x * sa + ini.z * ca) * k;
            let pos = c + rel;
            // Direção do movimento: a diferença para um instante adiante.
            let k2 = 1.0 - (v + 0.02).min(1.0).powi(3);
            let ang2 = b.sentido * (1.0 - k2) * (2.4 + 1.2 * b.h(500 + i)) * PI;
            let (sb, cb) = ang2.sin_cos();
            let rel2 = DVec3::new(ini.x * cb - ini.z * sb, ini.y, ini.x * sb + ini.z * cb) * k2;
            let cor = if b.h(600 + i) < 0.3 { pal.branco } else { misturar(pal.claro, pal.base, b.h(700 + i)) };
            let alfa = 0.95 * suave(0.0, 0.08, v) * (1.0 - suave(0.8, 1.0, v)) * p;
            s.por(Item { rot: giro_na_tela(rel2 - rel, tela), ponto: true, ..Item::novo(Sprite::Risco, pos, 0.16 + 0.22 * v, cor, alfa, 0.8) });
        }
    }

    // 2. O nascimento: um clarão e uma onda que implode até o horizonte.
    let t_onda = FORMA * d * 1.3;
    if a < t_onda {
        let v = a / t_onda;
        let tam = re0 * (3.2 - 2.6 * (1.0 - (1.0 - v).powi(2)));
        s.por(Item { rot: a * 2.0, ..Item::novo(Sprite::Anel, c, tam, misturar(pal.branco, pal.claro, v), 0.85 * suave(0.0, 0.1, v) * (1.0 - suave(0.75, 1.0, v)) * p, 0.6) });
        s.por(Item { rot: -a * 3.0, ..Item::novo(Sprite::Anel, c, tam * 0.7, pal.base, 0.5 * suave(0.1, 0.3, v) * (1.0 - suave(0.7, 1.0, v)) * p, 0.4) });
    }
    let clarao = (-a / 0.05).exp();
    if clarao > 0.02 {
        s.por(Item::novo(Sprite::Brilho, c, re0 * 1.6, pal.claro, 0.55 * clarao * p, 0.7));
        s.por(Item { rot: b.h(4) * TAU, ..Item::novo(Sprite::Estrela, c, re0 * 2.2, pal.branco, 0.8 * clarao * p, 0.9) });
    }

    // 3. O disco de acreção: anéis deitados que giram (de dentro, quente, para fora, na cor), com grumos em órbita.
    // Nasce do horizonte para fora e, no colapso, é engolido para dentro.
    let abre = suave(FORMA * 0.4, FORMA * 1.6, u);
    let engole = if u < COLAPSO { 1.0 } else { (1.0 - suave(COLAPSO, SOME, u)).powf(0.7) };
    let disco = abre * (1.0 - suave(COLAPSO + 0.05, SOME, u));
    if disco > 0.01 {
        const ANEIS: [(f64, f64); 4] = [(1.25, 1.0), (1.7, 0.8), (2.25, 0.6), (2.9, 0.38)];
        for (k, &(raio, forte)) in ANEIS.iter().enumerate() {
            let r = re0 * raio * (0.4 + 0.6 * abre) * engole;
            let cor = misturar(quente, pal.escuro, k as f64 / 3.0);
            let giro = b.sentido * a * (3.2 / raio) + k as f64;
            // O Anel do atlas tem o contorno em `ANEL_RAIO` do tamanho.
            s.por(Item { chao: true, rot: giro, ..Item::novo(Sprite::Anel, c, r / 0.66, cor, 0.8 * forte * disco * p, 0.6) });
        }
        // Grumos: órbitas de Kepler (mais rápido dentro) que vão descendo.
        let n = (40.0 * qtd) as u64;
        for i in 0..n {
            let r0 = re0 * (1.2 + 2.0 * b.h(800 + i));
            let desce = 1.0 - 0.35 * suave(FORMA, COLAPSO, u) * b.h(900 + i);
            let r = r0 * desce * (0.4 + 0.6 * abre) * engole;
            let w = 5.5 * (re0 / r.max(0.05)).powf(1.5) * b.sentido;
            let ang = b.h(1000 + i) * TAU + a * w;
            let pos = no_disco(c, r, ang) + DVec3::Y * (b.h(1100 + i) - 0.5) * re0 * 0.12;
            let vel = DVec3::new(-ang.sin(), 0.0, ang.cos()) * w;
            let cor = misturar(pal.branco, pal.claro, (r / re0 - 1.2) / 2.0);
            let pisca = 0.7 + 0.3 * (a * (6.0 + 5.0 * b.h(1200 + i)) + i as f64).sin();
            s.por(Item { rot: giro_na_tela(vel, tela), ponto: true, ..Item::novo(Sprite::Risco, pos, 0.14 + 0.1 * b.h(1300 + i), cor, 0.9 * disco * pisca * p, 0.9) });
        }
        // Brilho morno do disco (dá volume ao plano).
        s.por(Item { chao: true, ..Item::novo(Sprite::Brilho, c, re0 * 3.4 * abre * engole, pal.base, 0.35 * disco * p, 0.3) });
    }

    // 4. Poeira caindo de longe: riscos que vêm de todos os lados, em espiral, e somem no horizonte.
    let poeira = suave(FORMA * 0.6, FORMA * 1.4, u) * (1.0 - suave(COLAPSO, SOME, u));
    if poeira > 0.01 {
        let n = (30.0 * qtd) as u64;
        const CICLO: f64 = 0.55;
        for i in 0..n {
            let fase = a / CICLO + b.h(1400 + i);
            let geracao = fase.floor() as u64;
            let v = fase.fract();
            let sem = i * 131 + geracao * 7919;
            // Direção de origem numa esfera achatada (mais perto do plano do disco).
            let ang0 = b.h(1500 + sem) * TAU;
            let y0 = (b.h(1600 + sem) - 0.5) * 1.2;
            let r0 = re0 * (4.5 + 1.5 * b.h(1700 + sem));
            let k = 1.0 - v * v;
            let ang = ang0 + b.sentido * (1.0 - k) * 2.2;
            let r = re0 * 0.5 + (r0 - re0 * 0.5) * k;
            let pos = c + DVec3::new(ang.cos() * r, y0 * r * 0.5, ang.sin() * r);
            let k2 = 1.0 - (v + 0.03).min(1.0).powi(2);
            let ang2 = ang0 + b.sentido * (1.0 - k2) * 2.2;
            let r2 = re0 * 0.5 + (r0 - re0 * 0.5) * k2;
            let pos2 = c + DVec3::new(ang2.cos() * r2, y0 * r2 * 0.5, ang2.sin() * r2);
            let alfa = 0.7 * suave(0.0, 0.2, v) * (1.0 - suave(0.85, 1.0, v)) * poeira * p;
            s.por(Item { rot: giro_na_tela(pos2 - pos, tela), ponto: true, ..Item::novo(Sprite::Risco, pos, 0.1 + 0.18 * v, pal.claro, alfa, 0.7) });
        }
    }

    // 5. Jatos: dois feixes finos nos polos, pulsando.
    let jato = suave(FORMA, FORMA * 2.5, u) * (1.0 - suave(COLAPSO, COLAPSO + 0.08, u)) * (QTD[b.intensidade as usize] / 1.6).min(1.0).max(0.5);
    if jato > 0.01 {
        let n = (10.0 * qtd) as u64;
        for lado in [1.0, -1.0] {
            for i in 0..n {
                let v = (a * 2.2 + i as f64 / n as f64 + b.h(1800 + i)).fract();
                let pos = c + DVec3::Y * lado * re0 * (0.7 + 3.8 * v);
                let tam = re0 * (0.35 - 0.2 * v);
                s.por(Item { rot: giro_na_tela(DVec3::Y * lado, tela), ponto: true, ..Item::novo(Sprite::Risco, pos, tam, misturar(pal.branco, pal.claro, v), 0.55 * (1.0 - v) * jato * p, 0.8) });
            }
        }
    }

    // 6. O fim: clarão no ponto onde estava, estrela de quatro pontas e uma onda que se abre.
    if u >= SOME {
        let v = (u - SOME) / (1.0 - SOME);
        let k = (1.0 - v).powi(2);
        s.por(Item::novo(Sprite::Nucleo, c, re0 * (0.5 + 0.8 * v), pal.branco, 0.85 * k * p, 1.0));
        s.por(Item { rot: b.h(5) * TAU + v * 0.6, ..Item::novo(Sprite::Estrela, c, re0 * (2.5 + 2.0 * v), pal.branco, 0.9 * k * p, 0.9) });
        s.por(Item { rot: v * 2.0, ..Item::novo(Sprite::Anel, c, re0 * (0.6 + 3.4 * (1.0 - (1.0 - v).powi(3))), pal.claro, 0.6 * (1.0 - v).powf(1.5) * p, 0.6) });
        s.por(Item { chao: true, ..Item::novo(Sprite::Anel, c, re0 * (1.0 + 3.5 * (1.0 - (1.0 - v).powi(2))) / 0.66, pal.base, 0.45 * (1.0 - v) * p, 0.4) });
        // Faíscas que escapam para fora.
        let n = (24.0 * qtd) as u64;
        for i in 0..n {
            let ang = b.h(1900 + i) * TAU;
            let y = (b.h(2000 + i) - 0.5) * 0.8;
            let dir = DVec3::new(ang.cos(), y, ang.sin()).normalize_or_zero();
            let r = re0 * (0.3 + 3.0 * (1.0 - (1.0 - v).powi(2)) * (0.6 + 0.4 * b.h(2100 + i)));
            s.por(Item { rot: giro_na_tela(dir, tela), ponto: true, ..Item::novo(Sprite::Risco, c + dir * r, 0.2 * (1.0 - v) + 0.06, pal.claro, (1.0 - v) * p, 0.9) });
        }
    }

    s.teto = teto;
    // Miolo escuro: com a distorção desligada (ou sem cópia do quadro) ainda há um buraco; com ela, a sombra da lente
    // o cobre. Por cima de tudo, então as faíscas que caem nele somem no preto.
    if re > 0.01 {
        // Duas camadas: a larga dá a borda macia; a menor fecha o centro (o `Brilho` sozinho cai rápido e fica cinza).
        let escuro = |tam: f64| Item { cobre: 1.0, firme: true, ..Item::novo(Sprite::Brilho, c, tam, [0.0; 3], 0.95 * p, 0.0) };
        // Com a lente, a sombra dela já faz o buraco e a camada larga mancharia de cinza o anel de fótons.
        if !b.distorcao {
            s.por(escuro(re * SOMBRA as f64 * 2.6));
        }
        s.por(escuro(re * SOMBRA as f64 * 1.3));
    }
}

#[cfg(test)]
mod tests;
