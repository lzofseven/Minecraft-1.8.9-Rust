//! Módulo "Animações de abate" do LzTweaks (`mod_abate`): quando alguém que você acertou morre, o corpo dele vira
//! um efeito próprio (render e shader do [`mc_render::abate`], nada de partícula nem animação do jogo). Só visual e
//! só no cliente: nada vai para a rede e a vítima só some da sua tela enquanto o efeito dura.
//!
//! Cinco estilos:
//! - **Vidro**: o corpo congela a partir do ponto do golpe, racha como espelho e explode em cacos que refletem o
//!   cenário, quicam no chão e somem.
//! - **Poeira**: a skin acinzenta da cabeça para os pés, o corpo se desfaz em grãos com a borda em brasa e o vento
//!   (do matador para a vítima) leva tudo.
//! - **Glitch**: fatias deslocadas, separação RGB, piscadas entre posições e um corte seco de tubo de TV no fim.
//! - **Supernova**: o corpo esquenta, encolhe até um ponto, implode e explode em clarão, onda de choque e nebulosa.
//! - **Água**: o corpo derrete em água da cabeça aos pés, desaba e vira uma poça que se espalha no chão (refração,
//!   reflexo, ondas das gotas que respingam) e seca.
//!
//! Como funciona: o golpe (`golpe`) marca o alvo; a morte dele (S19 status 3, vida 0 no S1C ou o S13 logo depois do
//! golpe) pede a captura do modelo do próximo quadro ([`Palco`], preenchido pelo `Entities::draw`). O efeito nasce
//! dessa captura (pose congelada, skin e luz do momento) e anda por tick, interpolado no quadro.

mod agua;
pub mod corpo;
mod glitch;
mod poeira;
mod supernova;
mod vidro;
#[cfg(test)]
mod tests;

use glam::{DVec3, Vec3};
use mc_render::abate::AbateLote;
use mc_render::LuzPontual;

use crate::lzcfg::LzConfig;
use crate::mth::hash01;
use corpo::Palco;
use corpo::Corpo;

pub const CAT: &str = "mod_abates";

pub const ESTILOS: [&str; 6] = ["Vidro", "Poeira", "Glitch", "Supernova", "Água", "Aleatório"];
pub const DESCRICOES: [&str; 6] = [
    "Congela, racha como espelho e explode em cacos que refletem o cenário",
    "A skin acinzenta e o corpo vira poeira da cabeça aos pés, levada pelo vento",
    "Fatias deslocadas, cores separadas, piscadas e um corte seco de TV antiga",
    "Esquenta, encolhe até um ponto e explode em clarão, onda de choque e nebulosa",
    "Derrete em água, desaba e se espalha numa poça que reflete o cenário e seca",
    "Um estilo sorteado a cada abate",
];
pub const INTENSIDADES: [&str; 3] = ["Leve", "Média", "Exagerada"];
/// Tamanho e duração (multiplicadores) no menu.
pub const ESCALA_MIN: f64 = 0.5;
pub const ESCALA_MAX: f64 = 2.0;
pub const ESCALA_PASSO: f64 = 0.1;

/// Ticks por segundo.
pub const TPS: f32 = 20.0;
/// O abate conta até tanto depois do último golpe (5 s: sangramento, queda, fogo do golpe).
pub const JANELA_ABATE: u64 = 100;
/// A entidade sumir (S13) só conta como abate colada no golpe (servidores que tiram o morto na hora).
pub const JANELA_SUMIU: u64 = 8;
/// Alvos lembrados ao mesmo tempo.
const MAX_ALVOS: usize = 8;
/// Efeitos ao mesmo tempo (um novo toma o lugar do mais velho).
pub const MAX_EFEITOS: usize = 6;
/// Pedido de captura que não voltou em tanto tempo (a entidade saiu sem ser desenhada) é esquecido.
const PEDIDO_VALIDADE: u64 = 10;
/// Ticks que o corpo segue escondido depois do efeito: o `deathTime` em que o jogo tira o morto do mundo
/// (`EntityLivingBase.onDeathUpdate`), para o cadáver não reaparecer deitado quando o efeito é curto.
const OCULTO_DEPOIS: u64 = 20;
/// Tick em que o gancho de teste dispara (o mundo e as skins de teste já estão prontos).
const TESTE_TICK: u64 = 20;
/// Id da primeira vítima do gancho (as do `MINE_RS_TEST_MOBS` são -100, -101...).
const TESTE_ID0: i32 = -100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Estilo {
    Vidro,
    Poeira,
    Glitch,
    Supernova,
    Agua,
}

impl Estilo {
    pub const TODOS: [Estilo; 5] = [Estilo::Vidro, Estilo::Poeira, Estilo::Glitch, Estilo::Supernova, Estilo::Agua];

    /// O nome do gancho de teste (`vidro`, `poeira`, `glitch`, `supernova`, `agua`).
    pub fn do_nome(s: &str) -> Option<Self> {
        match s {
            "vidro" => Some(Estilo::Vidro),
            "poeira" => Some(Estilo::Poeira),
            "glitch" => Some(Estilo::Glitch),
            "supernova" => Some(Estilo::Supernova),
            "agua" => Some(Estilo::Agua),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AbateCfg {
    pub ligado: bool,
    /// `None` = sorteado a cada abate.
    pub estilo: Option<Estilo>,
    /// 0 Leve, 1 Média, 2 Exagerada.
    pub intensidade: u8,
    pub tamanho: f32,
    pub duracao: f32,
    /// Também nos mobs (o padrão é só em jogadores).
    pub mobs: bool,
}

impl Default for AbateCfg {
    fn default() -> Self {
        Self { ligado: true, estilo: Some(Estilo::Vidro), intensidade: 1, tamanho: 1.0, duracao: 1.0, mobs: false }
    }
}

impl AbateCfg {
    pub fn from(c: &LzConfig) -> Self {
        let d = Self::default();
        let escala = |k: &str, padrao: f32| Some(c.float(CAT, k, padrao)).filter(|v| v.is_finite()).map_or(padrao, |v| v.clamp(ESCALA_MIN as f32, ESCALA_MAX as f32));
        Self {
            ligado: c.bool(CAT, "enabled", d.ligado),
            estilo: Estilo::TODOS.get(c.int(CAT, "estilo", 0).clamp(0, ESTILOS.len() as i32 - 1) as usize).copied(),
            intensidade: c.int(CAT, "intensidade", d.intensidade as i32).clamp(0, INTENSIDADES.len() as i32 - 1) as u8,
            tamanho: escala("tamanho", d.tamanho),
            duracao: escala("duracao", d.duracao),
            mobs: c.bool(CAT, "mobs", d.mobs),
        }
    }
}

/// Golpes recentes: quem você acertou e quando, para saber se a morte foi sua. Cada golpe conta um abate só.
#[derive(Clone, Debug, Default)]
pub struct Golpes {
    alvos: [Option<(i32, u64)>; MAX_ALVOS],
}

impl Golpes {
    /// Você acertou `id` no `tick` (o mais velho sai quando a lista enche).
    pub fn golpe(&mut self, id: i32, tick: u64) {
        let i = self.alvos.iter().position(|a| a.is_some_and(|(x, _)| x == id))
            .or_else(|| self.alvos.iter().position(Option::is_none))
            .unwrap_or_else(|| self.alvos.iter().enumerate().min_by_key(|(_, a)| a.map_or(0, |(_, t)| t)).map_or(0, |(i, _)| i));
        self.alvos[i] = Some((id, tick));
    }

    /// `id` morreu (ou sumiu, com `sumiu`) no `tick`: foi abate seu? Se foi, o golpe é consumido (conta uma vez).
    pub fn abate(&mut self, id: i32, tick: u64, sumiu: bool) -> bool {
        let janela = if sumiu { JANELA_SUMIU } else { JANELA_ABATE };
        let Some(a) = self.alvos.iter_mut().find(|a| a.is_some_and(|(x, t)| x == id && tick >= t && tick - t <= janela)) else { return false };
        *a = None;
        true
    }

    pub fn ha(&self) -> bool {
        self.alvos.iter().any(Option::is_some)
    }

    pub fn limpar(&mut self) {
        self.alvos = [None; MAX_ALVOS];
    }
}

/// O que o quadro precisa: tempo parcial do tick, olho e os eixos da tela (para os quadrados virados para a câmera).
#[derive(Clone, Copy, Debug)]
pub struct Vista {
    pub parcial: f32,
    pub olho: Vec3,
    pub direita: Vec3,
    pub cima: Vec3,
    /// Segundos desde o começo (anima ruídos do shader).
    pub tempo: f32,
}

impl Vista {
    /// Os eixos de uma matriz de visão (mundo para a câmera).
    pub fn da_visao(parcial: f32, olho: Vec3, visao: &glam::Mat4, tempo: f32) -> Self {
        Self { parcial, olho, direita: visao.row(0).truncate().normalize_or(Vec3::X), cima: visao.row(1).truncate().normalize_or(Vec3::Y), tempo }
    }
}

/// O tempo de um efeito, por tick. `pino` (testes) para o efeito numa idade fixa.
#[derive(Clone, Copy, Debug)]
pub struct Relogio {
    pub ticks: u32,
    pub fim: u32,
    pub pino: Option<u32>,
}

impl Relogio {
    pub fn novo(fim_s: f32, pino_s: Option<f32>) -> Self {
        Self { ticks: 0, fim: (fim_s * TPS).ceil().max(1.0) as u32, pino: pino_s.map(|p| (p * TPS).round().max(0.0) as u32) }
    }

    /// Mais um tick? Falso parado no pino (o estado não muda).
    pub fn avancar(&mut self) -> bool {
        if self.pino.is_some_and(|p| self.ticks >= p) {
            return false;
        }
        self.ticks += 1;
        true
    }

    pub fn parado(&self) -> bool {
        self.pino.is_some_and(|p| self.ticks >= p)
    }

    /// Fração entre o estado anterior e o atual (1 parado).
    pub fn parcial(&self, p: f32) -> f32 {
        if self.parado() { 1.0 } else { p.clamp(0.0, 1.0) }
    }

    /// Idade em segundos no quadro: o estado atual é o fim do tick `ticks`, o anterior o fim do `ticks - 1`.
    pub fn idade(&self, p: f32) -> f32 {
        ((self.ticks as f32 - 1.0 + self.parcial(p)).max(0.0)) / TPS
    }

    pub fn acabou(&self) -> bool {
        self.pino.is_none() && self.ticks >= self.fim
    }
}

/// Parâmetros de nascimento comuns a todos os estilos.
#[derive(Clone, Copy, Debug)]
pub struct Nascer {
    /// Olho do matador (de onde veio o golpe).
    pub matador: Vec3,
    pub semente: u64,
    pub intensidade: u8,
    pub tamanho: f32,
    pub duracao: f32,
    pub pino: Option<f32>,
}

/// Um efeito vivo.
pub trait Efeito {
    /// Um tick de simulação; `solido` diz se o bloco é sólido (chão e paredes dos cacos e grãos).
    fn tick(&mut self, solido: &dyn Fn(i32, i32, i32) -> bool);
    fn acabou(&self) -> bool;
    fn desenhar(&self, v: &Vista, lote: &mut AbateLote);
    /// Luz pontual do efeito (a supernova ilumina o terreno): centro, raio e cor x força.
    fn luz(&self, _v: &Vista) -> Option<LuzPontual> {
        None
    }
}

fn criar(estilo: Estilo, corpo: Corpo, n: &Nascer) -> Box<dyn Efeito> {
    match estilo {
        Estilo::Vidro => Box::new(vidro::Vidro::novo(corpo, n)),
        Estilo::Poeira => Box::new(poeira::Poeira::novo(corpo, n)),
        Estilo::Glitch => Box::new(glitch::Glitch::novo(corpo, n)),
        Estilo::Supernova => Box::new(supernova::Supernova::novo(corpo, n)),
        Estilo::Agua => Box::new(agua::Agua::novo(corpo, n)),
    }
}

/// Morte esperando a captura do corpo.
#[derive(Clone, Copy, Debug)]
struct Pendente {
    id: i32,
    estilo: Estilo,
    matador: Vec3,
    tick: u64,
    pino: Option<f32>,
}

/// Os golpes, as mortes esperando captura e os efeitos vivos; o lote do quadro é reaproveitado.
#[derive(Default)]
pub struct Abates {
    golpes: Golpes,
    pendentes: Vec<Pendente>,
    efeitos: Vec<(i32, Box<dyn Efeito>)>,
    lote: AbateLote,
    /// Abates já disparados (semente de cada efeito).
    disparos: u64,
    /// Gancho de teste: vítimas (id, estilo, idade presa) disparadas no tick `TESTE_TICK`, golpeadas de `teste_de`.
    teste: Vec<(i32, Estilo, Option<f32>)>,
    teste_de: Vec3,
}

impl Abates {
    #[cfg(test)]
    pub fn ativo(&self) -> bool {
        !self.efeitos.is_empty() || !self.pendentes.is_empty()
    }

    #[cfg(test)]
    pub fn efeitos_vivos(&self) -> usize {
        self.efeitos.len()
    }

    pub fn golpe(&mut self, id: i32, tick: u64) {
        self.golpes.golpe(id, tick);
    }

    /// `id` morreu (status 3, vida 0) ou sumiu (`sumiu`, S13) no `tick`. Com o abate sendo seu e o efeito valendo
    /// para ele (`jogador`), pede a captura do corpo e devolve verdadeiro (quem sumiu precisa ficar até ela).
    pub fn morte(&mut self, cfg: &AbateCfg, palco: &mut Palco, id: i32, tick: u64, sumiu: bool, jogador: bool, matador: DVec3) -> bool {
        if !cfg.ligado || !(jogador || cfg.mobs) || self.efeitos.iter().any(|(e, _)| *e == id) || self.pendentes.iter().any(|p| p.id == id) {
            return false;
        }
        if !self.golpes.abate(id, tick, sumiu) {
            return false;
        }
        let estilo = cfg.estilo.unwrap_or_else(|| Estilo::TODOS[(hash01(self.disparos, 0x5EED) * Estilo::TODOS.len() as f64) as usize % Estilo::TODOS.len()]);
        self.pedir(palco, id, estilo, matador.as_vec3(), tick, None);
        true
    }

    /// Um pacote de entidade ANTES do `Entities::handle`: morte (status 3 ou vida 0 no metadado 6) ou sumiço (S13) de
    /// quem você acertou vira abate. `matador` = seu olho.
    pub fn pacote(&mut self, cfg: &AbateCfg, ents: &mut crate::entities::Entities, p: &crate::entity_net::EntityPacket, tick: u64, matador: DVec3) {
        use crate::entities::Kind;
        use crate::entity_net::{EntityPacket as P, MetaValue};
        if !cfg.ligado || !self.golpes.ha() {
            return;
        }
        let mut morreu = |id: i32, sumiu: bool| {
            let Some(e) = ents.list.get(&id).filter(|_| Some(id) != ents.own_id) else { return };
            let jogador = match e.kind {
                Kind::Player { .. } => true,
                Kind::Mob(_) => false,
                Kind::Object { .. } => return,
            };
            self.morte(cfg, &mut ents.abate_palco, id, tick, sumiu, jogador, matador);
        };
        match p {
            P::Status { id, status: 3 } => morreu(*id, false),
            P::Metadata { id, meta } if meta.iter().any(|(k, v)| *k == 6 && matches!(v, MetaValue::Float(f) if *f <= 0.0)) => morreu(*id, false),
            P::Destroy(ids) => ids.iter().for_each(|&id| morreu(id, true)),
            _ => {}
        }
    }

    /// Dispara direto, sem golpe (testes de unidade).
    #[cfg(test)]
    pub fn disparar(&mut self, palco: &mut Palco, id: i32, estilo: Estilo, matador: Vec3, tick: u64, pino: Option<f32>) {
        self.pedir(palco, id, estilo, matador, tick, pino);
    }

    fn pedir(&mut self, palco: &mut Palco, id: i32, estilo: Estilo, matador: Vec3, tick: u64, pino: Option<f32>) {
        self.pendentes.push(Pendente { id, estilo, matador, tick, pino });
        palco.pedir(id);
    }

    /// Transforma as capturas do último quadro em efeitos.
    pub fn receber(&mut self, cfg: &AbateCfg, palco: &mut Palco) {
        while let Some(c) = palco.capturas.pop() {
            let Some(i) = self.pendentes.iter().position(|p| p.id == c.id) else { continue };
            let p = self.pendentes.swap_remove(i);
            let Some(corpo) = Corpo::da_captura(&c) else {
                palco.soltar(c.id);
                continue;
            };
            palco.devolver(c);
            self.disparos += 1;
            let n = Nascer { matador: p.matador, semente: self.disparos, intensidade: cfg.intensidade, tamanho: cfg.tamanho, duracao: cfg.duracao, pino: p.pino };
            if self.efeitos.len() >= MAX_EFEITOS {
                let (velho, _) = self.efeitos.remove(0);
                palco.soltar(velho);
            }
            self.efeitos.push((p.id, criar(p.estilo, corpo, &n)));
        }
    }

    /// `MINE_RS_TEST_ABATE=estilo[:segundos],...`: a n-ésima vítima de teste (id -100 - n) morre com o n-ésimo estilo,
    /// golpeada de `matador`; com `:segundos` o efeito fica preso nessa idade (prints).
    pub fn agendar_teste(&mut self, spec: &str, matador: Vec3) {
        self.teste = teste_spec(spec).into_iter().enumerate().map(|(n, (e, pino))| (TESTE_ID0 - n as i32, e, pino)).collect();
        self.teste_de = matador;
    }

    /// Um tick: anda os efeitos, solta da tela quem acabou e esquece pedidos velhos.
    pub fn tick(&mut self, palco: &mut Palco, tick: u64, solido: &dyn Fn(i32, i32, i32) -> bool) {
        if tick >= TESTE_TICK && !self.teste.is_empty() {
            for (id, estilo, pino) in std::mem::take(&mut self.teste) {
                self.pedir(palco, id, estilo, self.teste_de, tick, pino);
            }
        }
        for (_, e) in &mut self.efeitos {
            e.tick(solido);
        }
        self.efeitos.retain(|(id, e)| {
            let fica = !e.acabou();
            if !fica {
                palco.encerrar(*id, tick + OCULTO_DEPOIS);
            }
            fica
        });
        palco.tick(tick);
        self.pendentes.retain(|p| {
            let fica = tick.saturating_sub(p.tick) <= PEDIDO_VALIDADE;
            if !fica {
                palco.esquecer(p.id);
            }
            fica
        });
    }

    /// Monta o lote do quadro (`None` sem nada para desenhar).
    pub fn desenhar(&mut self, v: &Vista) -> Option<&AbateLote> {
        self.lote.limpar();
        self.lote.tempo = v.tempo;
        for (_, e) in &self.efeitos {
            e.desenhar(v, &mut self.lote);
        }
        (!self.lote.vazio()).then_some(&self.lote)
    }

    /// A luz mais forte entre os efeitos.
    pub fn luz(&self, v: &Vista) -> Option<LuzPontual> {
        self.efeitos.iter().filter_map(|(_, e)| e.luz(v)).max_by(|a, b| a.cor.iter().sum::<f32>().total_cmp(&b.cor.iter().sum::<f32>()))
    }

    pub fn limpar(&mut self, palco: &mut Palco) {
        self.golpes.limpar();
        self.pendentes.clear();
        self.efeitos.clear();
        self.lote.limpar();
        palco.limpar();
    }
}

// --- Ferramentas comuns aos estilos ------------------------------------------------------------------------------

/// Número em [0, 1) de uma semente e um índice.
pub(crate) fn h(semente: u64, i: u64) -> f32 {
    hash01(semente, i) as f32
}

pub(crate) fn suave(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn sai(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t)
}

/// Um sprite procedural (camada de brilho, textura `Tex::Ui`): centro, meios-eixos do quadrado, forma (`FORMA_*`),
/// cor rgba (alfa = força), calor do miolo (vai a branco), cobertura do fundo (0 soma, 1 cobre) e `info2`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sprite(lote: &mut AbateLote, c: Vec3, ex: Vec3, ey: Vec3, forma: u32, cor: [u8; 4], calor: f32, cobertura: f32, info2: [u8; 4]) {
    use mc_render::abate::{AbateVertice, FORMA_SHIFT, MODO_SPRITE};
    let normal = corpo::snorm(ex.cross(ey).normalize_or(Vec3::Z));
    let modo = MODO_SPRITE | forma << FORMA_SHIFT;
    let v = |sx: f32, sy: f32| AbateVertice { pos: (c + ex * sx + ey * sy).into(), uv: [0.0; 2], normal, cor, luz: [255, 255, 255, 0], info: [sx, sy, calor, cobertura], info2, modo };
    lote.quad([v(-1.0, -1.0), v(1.0, -1.0), v(1.0, 1.0), v(-1.0, 1.0)]);
}

/// Direção horizontal do matador para a vítima (o "vento" do golpe); `+Z` sem direção.
pub(crate) fn dir_golpe(matador: Vec3, vitima: Vec3) -> Vec3 {
    let d = vitima - matador;
    Vec3::new(d.x, 0.0, d.z).normalize_or(Vec3::Z)
}

/// Gancho `MINE_RS_TEST_ABATE=estilo[:segundos],...`: os estilos das vítimas de teste e a idade presa de cada uma.
pub fn teste_spec(spec: &str) -> Vec<(Estilo, Option<f32>)> {
    spec.split(',').map(str::trim).filter_map(|s| {
        let (nome, pino) = s.split_once(':').unwrap_or((s, ""));
        Estilo::do_nome(nome).map(|e| (e, pino.parse::<f32>().ok().filter(|p| p.is_finite() && *p >= 0.0)))
    }).collect()
}
