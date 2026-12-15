//! Mush Overlay (`MushOverlay` + `MushApi`): stats de quem está na tab pela API pública do Mush
//! (https://mush.com.br/api), no minigame do placar lateral (`mush_jogos`), ordenadas pela primeira coluna do
//! jogo. Cada jogador é validado só pelo NICK que a tab mostra: se a API responde que o nick não existe, a
//! linha diz DISFARÇADO (nick fake) em vez de stats zeradas. O nick real só aparece quando vem de fonte
//! confiável (`real_identity`) ou da UUID da tab (`revelar`): com o nick fake o Mush troca só o nome e mantém a
//! UUID da conta (conferido em 12/12/2026 nas gravações: 28 de 30 fakes com a UUID da conta original), e a API
//! aceita a UUID no lugar do nick (conta original e pirata). A UUID só entra para quem já é suspeito: nick que a
//! API não conhece, ou nick de outra conta (a conta que a API devolve tem outra UUID).
//!
//! A API roda em 4 threads com a janela de 55 pedidos por minuto, 150 ms entre pedidos e a pausa do limite do
//! servidor: um pedido por nick a cada TTL, e o nick real acima da cabeça não faz pedido nenhum.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use mc_render::ui::UiBatch;
use serde_json::Value;

use crate::lzcfg::LzConfig;
use crate::lzhud::LzFont;
use crate::mush_jogos::{self as jogos, Jogo, BED_WARS};
use crate::mush_perfil::{self as perfil, Perfil, Resposta};

pub const BASE: &str = "https://mush.com.br/api";
const USER_AGENT: &str = "LzClient/2.0 (Minecraft 1.8.9; Mush overlay)";
/// Pedidos por janela, a janela, a folga mínima entre dois pedidos e a pausa quando o servidor avisa que
/// restam poucos (`x-ratelimit-remaining`) ou manda esperar sem dizer quanto (`Retry-After`).
const WINDOW_LIMIT: usize = 55;
const RATE_WINDOW: Duration = Duration::from_secs(60);
const MIN_GAP: Duration = Duration::from_millis(150);
const SERVER_PAUSE: Duration = Duration::from_secs(15);
const RETRY_AFTER_LIMITS: (u64, u64) = (2, 120);
const READY_TTL: Duration = Duration::from_secs(5 * 60);
const DISFARCADO_TTL: Duration = Duration::from_secs(10 * 60);
const ERROR_TTL: Duration = Duration::from_secs(20);
const WORKERS: usize = 4;
/// Acima disso o cache descarta quem já venceu o TTL (lobbies com milhares de nicks numa sessão longa).
const CACHE_MAX: usize = 2000;
/// Fichas da busca guardadas (cada uma é a resposta inteira já formatada).
const PERFIS_MAX: usize = 32;
/// Depois de um erro, a busca pode tentar de novo (o botão "Tentar de novo" fica desligado até lá).
pub const RETENTAR: Duration = Duration::from_secs(3);
/// Teto da resposta da API lida da rede.
const RESPOSTA_MAX: u64 = 256 * 1024;
const GRANDE_DEMAIS: &str = "resposta grande demais";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Loading,
    Ready,
    /// A API não conhece o nick mostrado na tab: é um nick fake.
    Disfarcado,
    Error,
}

/// `MushApi.Player`: o que a API disse do nick e o nick real, quando se sabe.
#[derive(Clone, Debug)]
pub struct Player {
    pub state: State,
    /// O nick que a tab mostra, o mesmo que vai para a API.
    pub nick: String,
    /// O nick real, só de fonte confiável e só quando é outro nome (`real_identity`).
    pub real: Option<String>,
    /// `response.stats` da API (só as seções que algum jogo lê), lida por `mush_jogos`.
    pub stats: Arc<Value>,
    /// `response.account`: a UUID e o nick da conta que a API devolveu.
    pub account: Option<(u128, String)>,
    fetched_at: Option<Instant>,
    queued: bool,
}

impl Player {
    fn new(nick: &str) -> Self {
        Self { state: State::Loading, nick: nick.to_string(), real: None, stats: Default::default(), account: None, fetched_at: None, queued: false }
    }

    fn expired(&self, now: Instant) -> bool {
        vencido(self.state, self.fetched_at, now)
    }

    /// Disfarçado: a API não conhece o nick, ou o nick real (confiável) é outro. As stats do nick, se houver,
    /// seriam de outra conta.
    pub fn disfarcado(&self) -> bool {
        self.state == State::Disfarcado || self.real.is_some()
    }
}

/// A resposta venceu o TTL do estado (Ready 5 min, Disfarcado 10 min, Error 20 s); carregando nunca vence.
fn vencido(state: State, fetched_at: Option<Instant>, now: Instant) -> bool {
    let ttl = match state {
        State::Ready => READY_TTL,
        State::Disfarcado => DISFARCADO_TTL,
        State::Error => ERROR_TTL,
        State::Loading => return false,
    };
    fetched_at.is_none_or(|t| now.duration_since(t) > ttl)
}

/// Uma ficha da busca de jogador: o estado da resposta e a ficha já formatada. `Disfarcado` aqui é "ninguém usa esse
/// nick" (404); com erro, a ficha anterior (se houver) continua guardada para o aviso "dados de antes".
#[derive(Clone, Debug)]
pub struct EntradaPerfil {
    pub estado: State,
    pub perfil: Option<Arc<Perfil>>,
    /// A UUID e o nick da conta que a API devolveu.
    pub conta: Option<(u128, String)>,
    /// O detalhe curto do erro ("tempo esgotado", "HTTP 503").
    pub erro: Option<String>,
    fetched_at: Option<Instant>,
    queued: bool,
}

impl EntradaPerfil {
    fn new() -> Self {
        Self { estado: State::Loading, perfil: None, conta: None, erro: None, fetched_at: None, queued: false }
    }

    fn expired(&self, now: Instant) -> bool {
        vencido(self.estado, self.fetched_at, now)
    }

    /// A resposta pronta e dentro do TTL (abrir a busca de novo mostra "do cache").
    pub fn em_cache(&self) -> bool {
        !self.queued && self.estado == State::Ready && !self.expired(Instant::now())
    }

    /// Há quanto tempo a resposta chegou.
    pub fn idade(&self) -> Option<Duration> {
        self.fetched_at.map(|t| t.elapsed())
    }

    /// A resposta montada (`mush_perfil::montar`) no lugar da anterior.
    fn guardar(&mut self, r: Resposta, now: Instant) {
        match r {
            Resposta::Pronto(p) => {
                self.estado = State::Ready;
                self.conta.clone_from(&p.conta);
                self.perfil = Some(Arc::new(p));
                self.erro = None;
            }
            Resposta::NaoExiste => {
                self.estado = State::Disfarcado;
                self.perfil = None;
                self.conta = None;
                self.erro = None;
            }
            Resposta::Erro(e) => {
                self.estado = State::Error;
                self.erro = Some(e);
            }
        }
        self.fetched_at = Some(now);
        self.queued = false;
    }
}

/// Por que a busca não pediu nada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recusa {
    /// A consulta não é nick (`valid_name`) nem UUID.
    Invalida,
    /// Já há `PERFIS_MAX` fichas esperando na fila: a nova espera uma delas responder.
    Cheia,
}

/// UUID de conta original (versão 4, variante IETF). Só filtra quem pode ter textura assinada com o próprio
/// id (evita o RSA nos outros); não valida o jogador.
fn original_uuid(u: u128) -> bool {
    (u >> 76) & 0xF == 4 && (u >> 62) & 0x3 == 2
}

/// NPC do servidor (UUID versão 2).
fn npc_uuid(u: u128) -> bool {
    (u >> 76) & 0xF == 2
}

/// UUID de conta de jogador: versão 3 (pirata, gerada pelo Mush) ou 4 (original). Fora: os NPCs (versão 2) e os
/// bonecos do lobby (versão 4 com a metade de baixo zerada, nome em hexadecimal).
pub(crate) fn account_uuid(u: u128) -> bool {
    matches!((u >> 76) & 0xF, 3 | 4) && u as u64 != 0
}

/// Pedido na fila das threads da API: pelo nick (em minúsculas, a chave do cache), pela UUID da tab ou a ficha da
/// busca de jogador (pela chave de `mush_perfil::chave`: o nick em minúsculas ou os 32 dígitos da UUID).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Pedido {
    Nick(String),
    Uuid(u128),
    Perfil(String),
}

/// `s` em minúsculas num buffer da thread, sem alocar a cada chamada (o `identity` roda por tick e por jogador).
fn com_minusculo<R>(s: &str, f: impl FnOnce(&str) -> R) -> R {
    thread_local! {
        static BUF: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    BUF.with(|b| {
        let mut b = b.borrow_mut();
        b.clear();
        b.extend(s.chars().map(|c| c.to_ascii_lowercase()));
        f(&b)
    })
}

/// O que a UUID da tab diz de quem a tab mostra como `nick` (`revelar`).
#[derive(Debug, PartialEq)]
enum Revelacao {
    /// Não é suspeito (a própria conta, NPC, boneco do lobby ou a API ainda não respondeu pelo nick).
    Nada,
    /// Suspeito: falta a resposta pela UUID da tab (ou ela não achou a conta).
    Pedir,
    /// Fake: a conta da UUID da tab tem este outro nick.
    Real(String),
    /// A conta da UUID da tab tem o mesmo nick (outra conta com o mesmo nome no Mush): não é fake, e as stats certas
    /// são as da resposta pela UUID.
    MesmoNome,
}

/// O nick real revelado pela UUID da tab. `by_nick` é a resposta pelo nick que a tab mostra; `by_uuid`, a resposta
/// pela UUID da tab (se já houver).
/// - Nick que a API não conhece: é fake; a conta da UUID diz quem é.
/// - Nick que a API conhece mas com outra UUID: é o nick de outra pessoa usado como fake.
/// - Nick com a mesma UUID: é a própria conta, nada a revelar.
fn revelar(nick: &str, tab_uuid: u128, by_nick: &Player, by_uuid: Option<&Player>) -> Revelacao {
    if !suspeito(tab_uuid, by_nick) {
        return Revelacao::Nada;
    }
    decidir(nick, tab_uuid, by_uuid)
}

/// Suspeito de nick fake pela resposta do nick (com UUID de conta na tab): a API não conhece o nick, ou devolveu a
/// conta de outra UUID.
fn suspeito(tab_uuid: u128, by_nick: &Player) -> bool {
    account_uuid(tab_uuid)
        && match (by_nick.state, &by_nick.account) {
            (State::Disfarcado, _) => true,
            (State::Ready, Some((id, _))) => *id != tab_uuid,
            _ => false,
        }
}

/// Para o suspeito, o que a resposta pela UUID da tab diz (`Pedir` enquanto ela não chegou ou não achou a conta).
fn decidir(nick: &str, tab_uuid: u128, by_uuid: Option<&Player>) -> Revelacao {
    match by_uuid.filter(|p| p.state == State::Ready).and_then(|p| p.account.as_ref()) {
        Some((id, name)) if *id == tab_uuid && name.eq_ignore_ascii_case(nick) => Revelacao::MesmoNome,
        Some((id, name)) if *id == tab_uuid && valid_name(name) => Revelacao::Real(name.clone()),
        _ => Revelacao::Pedir,
    }
}

pub(crate) fn valid_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// O nick real de quem está disfarçado, só de fonte confiável e só se for outro nome:
/// - o perfil que o servidor mandou na tab, quando a tab mostra outro nome (o servidor trocou só a exibição);
/// - o `profileName` da textura assinada pela Mojang do próprio jogador (`texture_profile`).
///
/// O nome da conta que a API devolve não entra: a validação é só pelo nick.
fn real_identity(nick: &str, profile: &str, texture_name: Option<&str>) -> Option<String> {
    let other = |n: &&str| valid_name(n) && !n.eq_ignore_ascii_case(nick);
    Some(profile).filter(other).or(texture_name.filter(other)).map(str::to_string)
}

/// `profileName` da carga da textura, se o `profileId` é o próprio jogador: um nick fake com a skin de outra
/// conta não vira "nick real" dessa conta.
fn texture_profile(payload: &Value, uuid: u128) -> Option<&str> {
    let name = payload.get("profileName")?.as_str()?;
    let id = u128::from_str_radix(&payload.get("profileId")?.as_str()?.replace('-', ""), 16).ok()?;
    (id == uuid && valid_name(name)).then_some(name)
}

struct Rate {
    sent: VecDeque<Instant>,
    paused_until: Option<Instant>,
}

/// Ordem das travas, sempre: `cache` → `by_uuid` → `perfis` (quem pega uma não pega a anterior depois).
struct Shared {
    cache: Mutex<HashMap<String, Player>>,
    /// Respostas pela UUID da tab (só de suspeitos de nick fake). Trava sempre depois do `cache`, nunca antes.
    by_uuid: Mutex<HashMap<u128, Player>>,
    /// Fichas da busca de jogador, pela chave da consulta. Trava depois do `cache` e do `by_uuid`.
    perfis: Mutex<HashMap<String, EntradaPerfil>>,
    queue: Mutex<VecDeque<Pedido>>,
    wake: Condvar,
    rate: Mutex<Rate>,
    /// (UUID, hash da textura) → `profileName` verificado.
    texture_cache: Mutex<HashMap<(u128, u32), Option<String>>>,
    mojang_key: Option<rsa::RsaPublicKey>,
    agent: ureq::Agent,
    /// Sobe a cada resposta guardada: o overlay refaz as linhas quando muda.
    generation: AtomicU64,
}

/// O cliente da API (`MushApi`), compartilhado com as threads.
#[derive(Clone)]
pub struct MushApi {
    s: Arc<Shared>,
    started: Arc<Mutex<bool>>,
    /// `MINE_RS_TEST_MUSH`: stats inventadas por nick, sem rede (prints e testes do overlay).
    demo: bool,
}

impl MushApi {
    pub fn new() -> Self {
        Self::with_demo(std::env::var_os("MINE_RS_TEST_MUSH").is_some())
    }

    pub(crate) fn with_demo(demo: bool) -> Self {
        Self {
            s: Arc::new(Shared {
                cache: Mutex::new(HashMap::new()),
                by_uuid: Mutex::new(HashMap::new()),
                perfis: Mutex::new(HashMap::new()),
                queue: Mutex::new(VecDeque::new()),
                wake: Condvar::new(),
                rate: Mutex::new(Rate { sent: VecDeque::new(), paused_until: None }),
                texture_cache: Mutex::new(HashMap::new()),
                mojang_key: if demo { None } else { mojang_key() },
                agent: ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(6)).timeout_read(Duration::from_secs(8)).build(),
                generation: AtomicU64::new(0),
            }),
            started: Arc::new(Mutex::new(false)),
            demo,
        }
    }

    pub fn pending(&self) -> usize {
        self.s.queue.lock().map_or(0, |q| q.len())
    }

    pub fn limited(&self) -> bool {
        self.s.rate.lock().ok().and_then(|r| r.paused_until).is_some_and(|t| Instant::now() < t)
    }

    pub fn generation(&self) -> u64 {
        self.s.generation.load(Ordering::Relaxed)
    }

    /// Quanto falta da pausa do limite da API (`None` sem pausa).
    pub fn pausa_restante(&self) -> Option<Duration> {
        if self.demo {
            // Demo: o nick "limite" fica 12 s fixos no limite (prints).
            let limite = self.s.perfis.lock().ok()?.get(DEMO_LIMITE).is_some_and(|e| e.queued);
            return limite.then_some(DEMO_PAUSA);
        }
        let t = self.s.rate.lock().ok()?.paused_until?;
        t.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())
    }

    /// A posição (1 = a próxima) da ficha `chave` na fila, se ela está esperando lá. A busca chama 1 vez por segundo.
    pub fn posicao(&self, chave: &str) -> Option<usize> {
        if self.demo {
            // Demo: o nick "fila" espera na 3ª posição (prints).
            return (chave == DEMO_FILA && self.s.perfis.lock().ok()?.get(chave).is_some_and(|e| e.queued)).then_some(DEMO_POSICAO);
        }
        let q = self.s.queue.lock().ok()?;
        q.iter().position(|p| matches!(p, Pedido::Perfil(k) if k == chave)).map(|i| i + 1)
    }

    /// A ficha da chave, como está agora (só leitura, sem pedido).
    pub fn perfil(&self, chave: &str) -> Option<EntradaPerfil> {
        self.s.perfis.lock().ok()?.get(chave).cloned()
    }

    /// A conta da UUID da tab tem o mesmo nome que `nick` (outra conta com o mesmo nome no Mush): não é disfarce.
    pub fn mesmo_nome(&self, nick: &str, uuid: u128) -> bool {
        if self.demo {
            // Demo: a conta da tab é a dona do nome, menos os disfarçados.
            return demo_disguise(nick).is_none();
        }
        self.s.by_uuid.lock().is_ok_and(|b| decidir(nick, uuid, b.get(&uuid)) == Revelacao::MesmoNome)
    }

    /// Busca de jogador: pede a ficha de `consulta` (nick ou UUID) uma vez a cada TTL, na frente da fila e dentro da
    /// mesma cota do overlay. Nick que o overlay já sabe que não existe (DISFARÇADO no cache, dentro do TTL) vira "não
    /// existe" na hora, sem pedido.
    pub fn buscar(&self, consulta: &str) -> Result<(), Recusa> {
        let chave = perfil::chave(consulta).ok_or(Recusa::Invalida)?;
        let now = Instant::now();
        if self.demo {
            return self.demo_buscar(consulta.trim(), &chave, now);
        }
        let atalho = perfil::chave_uuid(&chave).is_none().then(|| self.s.cache.lock().ok()?.get(&chave).filter(|p| p.state == State::Disfarcado && !p.expired(now)).and_then(|p| p.fetched_at)).flatten();
        {
            let mut perfis = self.s.perfis.lock().unwrap();
            // Dentro do TTL não pede de novo; o erro pode ser tentado de novo depois de `RETENTAR`.
            let retentar = |e: &EntradaPerfil| e.estado == State::Error && e.fetched_at.is_some_and(|t| now.duration_since(t) >= RETENTAR);
            if perfis.get(&chave).is_some_and(|e| e.queued || (!e.expired(now) && !retentar(e))) {
                return Ok(());
            }
            if !abrir_espaco(&mut perfis, &chave, now) {
                return Err(Recusa::Cheia);
            }
            let e = perfis.entry(chave.clone()).or_insert_with(EntradaPerfil::new);
            if let Some(t) = atalho {
                e.guardar(Resposta::NaoExiste, now);
                e.fetched_at = Some(t);
                drop(perfis);
                self.s.generation.fetch_add(1, Ordering::Relaxed);
                return Ok(());
            }
            e.queued = true;
            if e.estado != State::Ready {
                e.estado = State::Loading;
            }
        }
        self.s.queue.lock().unwrap().push_front(Pedido::Perfil(chave));
        self.s.wake.notify_all();
        self.start();
        Ok(())
    }

    /// `buscar` na demo: responde na hora com a ficha da fixture (ou um dos estados especiais dos prints).
    fn demo_buscar(&self, nick: &str, chave: &str, now: Instant) -> Result<(), Recusa> {
        let mut e = EntradaPerfil::new();
        match chave {
            DEMO_CARREGANDO | DEMO_LIMITE | DEMO_FILA => e.queued = true,
            "erro" => e.guardar(Resposta::Erro("tempo esgotado".into()), now),
            "naoexiste" => e.guardar(Resposta::NaoExiste, now),
            k if demo_disguise(k).is_some() => e.guardar(Resposta::NaoExiste, now),
            k => {
                // Pela UUID da partida, a demo "descobre" a conta original.
                let nome = if perfil::chave_uuid(k).is_some() { "ContaOriginal" } else { nick };
                e.guardar(perfil::montar(&perfil::demo_resposta(nome, k == "pirata"), perfil::DEMO_AGORA_MS), now);
            }
        }
        {
            let mut p = self.s.perfis.lock().unwrap();
            if !abrir_espaco(&mut p, chave, now) {
                return Err(Recusa::Cheia);
            }
            p.insert(chave.to_string(), e);
        }
        self.s.generation.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// O nick real de quem a tab mostra como `nick`, sem pedido à API: o de fonte confiável (`real_identity`) ou o
    /// que a UUID da tab já revelou (`revelar`, com as respostas que já estão no cache).
    pub fn identity(&self, nick: &str, profile: &str, uuid: u128, textures: Option<(&str, Option<&str>)>) -> Option<String> {
        if self.demo {
            return demo_disguise(nick).flatten().map(str::to_string);
        }
        if let Some(real) = self.identity_trusted(nick, profile, uuid, textures) {
            return Some(real);
        }
        if !account_uuid(uuid) {
            return None;
        }
        let cache = self.s.cache.lock().ok()?;
        let by_nick = com_minusculo(nick, |k| cache.get(k))?;
        if !suspeito(uuid, by_nick) {
            return None;
        }
        let by_uuid = self.s.by_uuid.lock().ok()?;
        match decidir(nick, uuid, by_uuid.get(&uuid)) {
            Revelacao::Real(name) => Some(name),
            _ => None,
        }
    }

    /// `real_identity`: o perfil da tab ou a textura assinada pela Mojang.
    fn identity_trusted(&self, nick: &str, profile: &str, uuid: u128, textures: Option<(&str, Option<&str>)>) -> Option<String> {
        if let Some(real) = real_identity(nick, profile, None) {
            return Some(real);
        }
        self.with_texture_name(uuid, textures, |t| real_identity(nick, profile, t))
    }

    /// `MushApi.get`: as stats do nick mostrado na tab (um pedido por nick a cada TTL) e o nick real.
    pub fn get(&self, nick: &str, profile: &str, uuid: u128, textures: Option<(&str, Option<&str>)>) -> Player {
        if self.demo {
            return demo_player(nick);
        }
        let trusted = self.identity_trusted(nick, profile, uuid, textures);
        let key = nick.to_ascii_lowercase();
        let now = Instant::now();
        let mut pedidos: Vec<Pedido> = Vec::new();
        let snapshot = {
            let mut cache = self.s.cache.lock().unwrap();
            if cache.len() >= CACHE_MAX && !cache.contains_key(&key) {
                evict(&mut cache, now);
            }
            let p = cache.entry(key.clone()).or_insert_with(|| Player::new(nick));
            if p.nick != nick {
                p.nick.clear();
                p.nick.push_str(nick);
            }
            if !p.queued && (p.fetched_at.is_none() || p.expired(now)) {
                p.queued = true;
                pedidos.push(Pedido::Nick(key.clone()));
            }
            let mut snap = p.clone();
            let mut revealed = None;
            // Suspeito de fake: a conta da UUID da tab, pedida uma vez a cada TTL como um nick.
            if suspeito(uuid, &snap) {
                let mut by_uuid = self.s.by_uuid.lock().unwrap();
                if by_uuid.len() >= CACHE_MAX && !by_uuid.contains_key(&uuid) {
                    evict(&mut by_uuid, now);
                }
                let u = by_uuid.entry(uuid).or_insert_with(|| Player::new(&format!("{uuid:032x}")));
                if !u.queued && (u.fetched_at.is_none() || u.expired(now)) {
                    u.queued = true;
                    pedidos.push(Pedido::Uuid(uuid));
                }
                match decidir(nick, uuid, Some(&*u)) {
                    Revelacao::MesmoNome => {
                        // Outra conta com o mesmo nome: valem as stats da conta que está na tab.
                        snap.state = State::Ready;
                        snap.stats = u.stats.clone();
                        snap.account.clone_from(&u.account);
                    }
                    r => {
                        if let Revelacao::Real(name) = r {
                            revealed = Some(name);
                        }
                        // Nick de outra conta (a API devolveu outra UUID): é fake desde já, e as stats não são dele.
                        if snap.state == State::Ready {
                            snap.state = State::Disfarcado;
                            snap.stats = Default::default();
                        }
                    }
                }
            }
            snap.real = trusted.or(revealed);
            snap
        };
        if !pedidos.is_empty() {
            self.s.queue.lock().unwrap().extend(pedidos);
            self.s.wake.notify_all();
            self.start();
        }
        snapshot
    }

    /// `signedTextureName`: chama `f` com o `profileName` da textura assinada pela Mojang, se o `profileId` é o
    /// próprio jogador (verificado uma vez por textura).
    fn with_texture_name<R>(&self, uuid: u128, textures: Option<(&str, Option<&str>)>, f: impl FnOnce(Option<&str>) -> R) -> R {
        let Some((value, Some(sig))) = textures.filter(|_| original_uuid(uuid)) else { return f(None) };
        let key = (uuid, java_hash(value));
        let Ok(mut cache) = self.s.texture_cache.lock() else { return f(None) };
        let name = cache.entry(key).or_insert_with(|| {
            let mojang = self.s.mojang_key.as_ref()?;
            if !verify(mojang, value, &b64_decode(sig)?) {
                return None;
            }
            let payload: Value = serde_json::from_slice(&b64_decode(value)?).ok()?;
            texture_profile(&payload, uuid).map(str::to_string)
        });
        f(name.as_deref())
    }

    fn start(&self) {
        let mut started = self.started.lock().unwrap();
        if *started {
            return;
        }
        *started = true;
        for i in 0..WORKERS {
            let s = self.s.clone();
            let _ = std::thread::Builder::new().name(format!("Lz Client Mush API {}", i + 1)).spawn(move || worker(s));
        }
    }
}

/// Há lugar para a ficha `chave` (ela já está guardada, ou o despejo abriu espaço). Com as `PERFIS_MAX` fichas
/// esperando na fila, não há: o mapa nunca passa do teto.
fn abrir_espaco(perfis: &mut HashMap<String, EntradaPerfil>, chave: &str, now: Instant) -> bool {
    if perfis.len() >= PERFIS_MAX && !perfis.contains_key(chave) {
        despejar_perfis(perfis, now);
    }
    perfis.contains_key(chave) || perfis.len() < PERFIS_MAX
}

/// Abre espaço nas fichas da busca: sai quem venceu o TTL e, se ninguém venceu, a mais antiga que não está na fila.
fn despejar_perfis(perfis: &mut HashMap<String, EntradaPerfil>, now: Instant) {
    perfis.retain(|_, e| e.queued || !e.expired(now));
    while perfis.len() >= PERFIS_MAX {
        let Some(k) = perfis.iter().filter(|(_, e)| !e.queued).min_by_key(|(_, e)| e.fetched_at).map(|(k, _)| k.clone()) else { break };
        perfis.remove(&k);
    }
}

/// Abre espaço no cache: sai quem venceu o TTL e, se ninguém venceu, a metade mais antiga, primeiro quem não
/// está na fila. Tirar alguém da fila é seguro: o worker pula a chave que sumiu ou que já não espera pedido.
fn evict<K: Clone + Ord + std::hash::Hash + Eq>(cache: &mut HashMap<K, Player>, now: Instant) {
    cache.retain(|_, p| p.queued || !p.expired(now));
    if cache.len() < CACHE_MAX {
        return;
    }
    let mut old: Vec<(bool, Option<Instant>, K)> = cache.iter().map(|(k, p)| (p.queued, p.fetched_at, k.clone())).collect();
    old.sort_unstable();
    let excess = cache.len().saturating_sub(CACHE_MAX / 2);
    for (_, _, k) in old.into_iter().take(excess) {
        cache.remove(&k);
    }
}

/// A entrada da chave tirada da fila, só se ela ainda espera o pedido: uma chave repetida (a entrada saiu do
/// cache e voltou) não pede duas vezes.
fn pending_entry(s: &Shared, pedido: &Pedido) -> Option<Player> {
    match pedido {
        Pedido::Nick(key) => s.cache.lock().unwrap().get(key).filter(|p| p.queued).cloned(),
        Pedido::Uuid(u) => s.by_uuid.lock().unwrap().get(u).filter(|p| p.queued).cloned(),
        Pedido::Perfil(_) => None,
    }
}

/// Copia a resposta para a entrada do cache e tira a entrada da fila.
fn copiar(c: &mut Player, p: &Player) {
    c.state = p.state;
    c.stats = p.stats.clone();
    c.account.clone_from(&p.account);
    c.fetched_at = p.fetched_at;
    c.queued = false;
}

/// Guarda a resposta do pedido. A tab pode ter mudado enquanto o pedido rodava: o nick da entrada continua o dela.
fn guardar(s: &Shared, pedido: &Pedido, p: Player) {
    match pedido {
        Pedido::Nick(key) => s.cache.lock().unwrap().get_mut(key).map(|c| copiar(c, &p)),
        Pedido::Uuid(u) => s.by_uuid.lock().unwrap().get_mut(u).map(|c| copiar(c, &p)),
        Pedido::Perfil(_) => None,
    };
    s.generation.fetch_add(1, Ordering::Relaxed);
}

/// A ficha da busca: montada na thread da API. A mesma resposta alimenta o overlay (o `parse` de sempre, na entrada
/// do nick ou da UUID, se ela não está esperando um pedido próprio): o overlay não pede esse nick de novo.
fn guardar_perfil(s: &Shared, chave: &str, v: &Value, code: u16) {
    let agora_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    let resposta = perfil::montar(v, agora_ms);
    let now = Instant::now();
    let mut p = Player::new(chave);
    parse(&mut p, v, code);
    if matches!(p.state, State::Ready | State::Disfarcado) {
        match perfil::chave_uuid(chave) {
            None => {
                let mut cache = s.cache.lock().unwrap();
                if cache.len() >= CACHE_MAX && !cache.contains_key(chave) {
                    evict(&mut cache, now);
                }
                let c = cache.entry(chave.to_string()).or_insert_with(|| Player::new(chave));
                if !c.queued {
                    copiar(c, &p);
                }
            }
            Some(u) => {
                if let Some(c) = s.by_uuid.lock().unwrap().get_mut(&u).filter(|c| !c.queued) {
                    copiar(c, &p);
                }
            }
        }
    }
    if let Some(e) = s.perfis.lock().unwrap().get_mut(chave) {
        e.guardar(resposta, now);
    }
    s.generation.fetch_add(1, Ordering::Relaxed);
}

/// Pedido da ficha da busca, com a mesma cota (`throttle`) e o mesmo limite do overlay.
fn atender_perfil(s: &Shared, pedido: Pedido, chave: &str) {
    if !s.perfis.lock().unwrap().get(chave).is_some_and(|e| e.queued) {
        return;
    }
    throttle(s);
    match request(s, chave) {
        Ok((code, v)) => guardar_perfil(s, chave, &v, code),
        Err(Fail::Requeue) => {
            s.queue.lock().unwrap().push_front(pedido);
            s.wake.notify_one();
        }
        Err(Fail::Other(e)) => {
            eprintln!("[Mush Busca] {chave} sem resposta da API: {e}");
            if let Some(entry) = s.perfis.lock().unwrap().get_mut(chave) {
                entry.guardar(Resposta::Erro(erro_curto(&e)), Instant::now());
            }
            s.generation.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// O detalhe do erro de rede em poucas palavras para a tela (o texto técnico vai só para o log).
fn erro_curto(e: &str) -> String {
    let l = e.to_ascii_lowercase();
    if e == GRANDE_DEMAIS {
        return e.into();
    }
    if let Some(code) = e.strip_prefix("HTTP ").and_then(|r| r.split(':').next()) {
        return format!("HTTP {code}");
    }
    if l.contains("timed out") || l.contains("timeout") {
        "tempo esgotado".into()
    } else if l.contains("dns") || l.contains("resolve") {
        "sem internet".into()
    } else if l.contains("refused") || l.contains("reset") {
        "conexão recusada".into()
    } else {
        "falha de rede".into()
    }
}

impl Default for MushApi {
    fn default() -> Self {
        Self::new()
    }
}

/// `MINE_RS_TEST_MUSH`: quem aparece disfarçado na demo e o nick real que a demo "descobre".
const DEMO_DISFARCADOS: [(&str, Option<&str>); 2] = [("Jogador3", None), ("Jogador5", Some("ContaOriginal"))];
/// Busca da demo: o nick que fica carregando para sempre e o que fica no limite da API por `DEMO_PAUSA` fixos.
const DEMO_CARREGANDO: &str = "carregando";
const DEMO_LIMITE: &str = "limite";
/// Busca da demo que espera na fila, na posição `DEMO_POSICAO`.
const DEMO_FILA: &str = "fila";
const DEMO_POSICAO: usize = 3;
const DEMO_PAUSA: Duration = Duration::from_secs(12);

/// `Some(nick real)` para um disfarçado da demo.
fn demo_disguise(nick: &str) -> Option<Option<&'static str>> {
    DEMO_DISFARCADOS.iter().find(|(n, _)| n.eq_ignore_ascii_case(nick)).map(|(_, real)| *real)
}

/// Stats de mentira estáveis por nick para todos os jogos da tabela, com níveis e números de larguras variadas.
fn demo_player(nick: &str) -> Player {
    let mut p = Player::new(nick);
    p.fetched_at = Some(Instant::now());
    if let Some(real) = demo_disguise(nick) {
        p.state = State::Disfarcado;
        p.real = real.map(str::to_string);
        return p;
    }
    p.state = State::Ready;
    p.stats = Arc::new(demo_stats(nick));
    p
}

fn demo_num(h: u32, key: &str, m: u32) -> u32 {
    ((h ^ java_hash(key)).wrapping_mul(0x9E37_79B1) >> 8) % m
}

fn demo_stats(nick: &str) -> Value {
    // Selos reais do Mush (API e placar): a cor e o símbolo são do servidor, por faixa de prestígio.
    const SELOS: [(u64, &str); 4] = [(0, "&7[0&l✫&7]"), (18, "&a[18&l✶&a]"), (29, "&b[29&l✽&b]"), (89, "&9[89&l✵&9]")];
    const PARTIDAS: [f64; 5] = [40.0, 250.0, 1200.0, 5000.0, 20000.0];
    let h0 = java_hash(nick);
    let mut all = serde_json::Map::new();
    for j in jogos::JOGOS {
        // Cada jogo com os próprios números, todos tirados das partidas: vitórias nunca passam das partidas.
        let h = h0 ^ java_hash(j.nome);
        let r = |key: &str, lo: f64, hi: f64| lo + (hi - lo) * demo_num(h, key, 1000) as f64 / 1000.0;
        let partidas = PARTIDAS[demo_num(h, "partidas", PARTIDAS.len() as u32) as usize] * r("escala", 0.6, 1.4);
        let vitorias = partidas * r("vitorias", 0.05, 0.6);
        let valor = |k: &str| match k {
            "played" | "games_played" => partidas,
            "wins" | "first_place" => vitorias,
            "losses" => partidas - vitorias,
            "kills" | "final_kills" => partidas * r(k, 0.2, 6.0),
            "deaths" | "final_deaths" => partidas * r(k, 0.3, 1.0),
            "points" => partidas * r(k, 5.0, 60.0),
            "rounds" => partidas * r(k, 3.0, 10.0),
            "stars" => vitorias * r(k, 1.0, 3.0),
            "winstreak" => [0.0f64, 2.0, 7.0, 15.0, 31.0][demo_num(h, k, 5) as usize].min(vitorias),
            k if k.starts_with("max_") => r(k, 2.0, 40.0),
            // Feitos raros por partida (construções perfeitas, assassino pego, bandeira devolvida).
            _ => partidas * r(k, 0.0, 0.5),
        };
        let Some(sec) = all.entry(j.secao).or_insert_with(|| Value::Object(Default::default())).as_object_mut() else { continue };
        for c in j.colunas {
            let (a, b) = match c.valor {
                jogos::Valor::Num(k) => (k, None),
                jogos::Valor::Razao(a, b) => (a, Some(b)),
            };
            for k in std::iter::once(a).chain(b) {
                sec.entry(format!("{}{k}", j.prefixo)).or_insert((valor(k).round().max(0.0) as u64).into());
            }
        }
        if let Some((nivel, selo)) = j.nivel {
            let (level, selo_real) = SELOS[demo_num(h0, j.secao, SELOS.len() as u32) as usize];
            sec.entry(format!("{}{nivel}", j.prefixo)).or_insert(level.into());
            if !selo.is_empty() {
                sec.entry(format!("{}{selo}", j.prefixo)).or_insert_with(|| serde_json::json!({ "format": selo_real }));
            }
        }
    }
    Value::Object(all)
}

/// `String.hashCode` do Java.
pub(crate) fn java_hash(s: &str) -> u32 {
    s.encode_utf16().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32))
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a' + 26) as u32,
            b'0'..=b'9' => (c - b'0' + 52) as u32,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        })
    };
    let bytes: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut acc = 0u32;
        for (i, c) in chunk.iter().enumerate() {
            acc |= val(*c)? << (18 - 6 * i);
        }
        out.push((acc >> 16) as u8);
        if chunk.len() > 2 {
            out.push((acc >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(acc as u8);
        }
    }
    Some(out)
}

/// `yggdrasil_session_pubkey.der` do authlib (o mesmo que o Java carrega do classpath).
fn mojang_key() -> Option<rsa::RsaPublicKey> {
    use rsa::pkcs8::DecodePublicKey;
    let base = std::path::PathBuf::from(std::env::var_os("HOME")?).join(".local/share/PrismLauncher/libraries/com/mojang/authlib");
    let mut jars: Vec<_> = std::fs::read_dir(base).ok()?.flatten().flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "jar")).collect();
    // O 1.5.21 é o do 1.8.9.
    jars.sort_by_key(|p| !p.to_string_lossy().contains("1.5.21"));
    for jar in jars {
        let Ok(f) = std::fs::File::open(&jar) else { continue };
        let Ok(mut z) = zip::ZipArchive::new(f) else { continue };
        let Ok(mut e) = z.by_name("yggdrasil_session_pubkey.der") else { continue };
        let mut der = Vec::new();
        if std::io::Read::read_to_end(&mut e, &mut der).is_ok() {
            if let Ok(k) = rsa::RsaPublicKey::from_public_key_der(&der) {
                return Some(k);
            }
        }
    }
    None
}

/// `Property.isSignatureValid`: SHA1withRSA sobre os bytes do valor.
fn verify(key: &rsa::RsaPublicKey, value: &str, sig: &[u8]) -> bool {
    use sha1::Digest;
    // DigestInfo do SHA-1 (o prefixo do PKCS#1 v1.5).
    const PREFIX: [u8; 15] = [0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14];
    let digest = sha1::Sha1::digest(value.as_bytes());
    let scheme = rsa::Pkcs1v15Sign { hash_len: Some(20), prefix: PREFIX.to_vec().into_boxed_slice() };
    key.verify(scheme, &digest, sig).is_ok()
}

/// `throttle`: pausa do servidor, 55 por minuto e 150 ms entre pedidos.
fn throttle(s: &Shared) {
    loop {
        let wait = {
            let mut r = s.rate.lock().unwrap();
            let now = Instant::now();
            match r.paused_until {
                Some(t) if now < t => (t - now).min(Duration::from_secs(1)),
                _ => {
                    while r.sent.front().is_some_and(|t| now.duration_since(*t) > RATE_WINDOW) {
                        r.sent.pop_front();
                    }
                    if r.sent.len() >= WINDOW_LIMIT {
                        (r.sent[0] + RATE_WINDOW).saturating_duration_since(now).max(Duration::from_millis(50))
                    } else {
                        let gap = r.sent.back().map_or(MIN_GAP, |t| now.duration_since(*t));
                        if gap < MIN_GAP {
                            MIN_GAP - gap
                        } else {
                            r.sent.push_back(now);
                            return;
                        }
                    }
                }
            }
        };
        std::thread::sleep(wait.max(Duration::from_millis(10)));
    }
}

fn pause(s: &Shared, d: Duration) {
    s.rate.lock().unwrap().paused_until = Some(Instant::now() + d);
}

enum Fail {
    Requeue,
    Other(String),
}

/// `request`: (código HTTP, JSON); o limite (429 no HTTP ou no corpo) pausa e devolve o nick à frente da fila.
fn request(s: &Shared, nick: &str) -> Result<(u16, Value), Fail> {
    let resp = match s.agent.get(&format!("{BASE}/player/{nick}")).set("User-Agent", USER_AGENT).set("Accept", "application/json").call() {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => return Err(Fail::Other(e.to_string())),
    };
    let code = resp.status();
    if resp.header("x-ratelimit-remaining").and_then(|v| v.trim().parse::<i32>().ok()).is_some_and(|v| v <= 1) {
        pause(s, SERVER_PAUSE);
    }
    let retry = resp.header("Retry-After").and_then(|v| v.trim().parse::<u64>().ok()).map(|v| Duration::from_secs(v.clamp(RETRY_AFTER_LIMITS.0, RETRY_AFTER_LIMITS.1)));
    if code == 429 {
        pause(s, retry.unwrap_or(SERVER_PAUSE));
        return Err(Fail::Requeue);
    }
    // A resposta inteira de um jogador tem uns 15 KB: acima do teto é erro (servidor estranho, ou não é a API).
    let mut corpo = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(resp.into_reader(), RESPOSTA_MAX + 1), &mut corpo).map_err(|e| Fail::Other(format!("HTTP {code}: {e}")))?;
    if corpo.len() as u64 > RESPOSTA_MAX {
        return Err(Fail::Other(GRANDE_DEMAIS.into()));
    }
    let v: Value = serde_json::from_slice(&corpo).map_err(|e| Fail::Other(format!("HTTP {code}: {e}")))?;
    if v.get("error_code").and_then(Value::as_i64) == Some(429) {
        pause(s, retry.unwrap_or(SERVER_PAUSE));
        return Err(Fail::Requeue);
    }
    Ok((code, v))
}

/// `MushApi.parse`. O Mush responde HTTP 200 com `{"success":false,"error_code":404}` para nick que não existe:
/// é o nick fake (DISFARÇADO). Outros erros não dizem nada do jogador.
pub fn parse(p: &mut Player, root: &Value, code: u16) {
    p.fetched_at = Some(Instant::now());
    if !root.get("success").and_then(Value::as_bool).unwrap_or(false) {
        let error = root.get("error_code").and_then(Value::as_i64).unwrap_or(code as i64);
        p.state = if matches!(error, 400 | 404) { State::Disfarcado } else { State::Error };
        if p.state == State::Disfarcado {
            p.stats = Default::default();
            p.account = None;
        }
        return;
    }
    // Só as seções que algum jogo do overlay lê: a resposta inteira tem milhares de chaves por jogador.
    let mut keep = serde_json::Map::new();
    if let Some(all) = root.get("response").and_then(|r| r.get("stats")).and_then(Value::as_object) {
        for j in jogos::JOGOS {
            if let Some(sec) = all.get(j.secao) {
                keep.entry(j.secao).or_insert_with(|| sec.clone());
            }
        }
    }
    p.stats = Arc::new(Value::Object(keep));
    p.account = root.pointer("/response/account").and_then(|a| {
        let id = u128::from_str_radix(&a.get("unique_id")?.as_str()?.replace('-', ""), 16).ok()?;
        Some((id, a.get("username")?.as_str()?.to_string()))
    });
    p.state = State::Ready;
}

fn worker(s: Arc<Shared>) {
    loop {
        let pedido = {
            let mut q = s.queue.lock().unwrap();
            loop {
                if let Some(k) = q.pop_front() {
                    break k;
                }
                q = s.wake.wait(q).unwrap();
            }
        };
        if let Pedido::Perfil(chave) = &pedido {
            let chave = chave.clone();
            atender_perfil(&s, pedido, &chave);
            continue;
        }
        let Some(mut p) = pending_entry(&s, &pedido) else { continue };
        // Pela UUID, o pedido leva os 32 dígitos (a entrada já nasce com eles no lugar do nick).
        if matches!(pedido, Pedido::Uuid(_)) || valid_name(&p.nick) {
            throttle(&s);
            match request(&s, &p.nick) {
                Ok((code, v)) => parse(&mut p, &v, code),
                Err(Fail::Requeue) => {
                    s.queue.lock().unwrap().push_front(pedido);
                    s.wake.notify_one();
                    continue;
                }
                Err(Fail::Other(e)) => {
                    eprintln!("[Mush Overlay] {} sem resposta da API: {e}", p.nick);
                    if p.state != State::Ready {
                        p.state = State::Error;
                    }
                    p.fetched_at = Some(Instant::now());
                }
            }
        } else {
            // Nenhuma conta tem esse nome: nem vale o pedido.
            p.state = State::Disfarcado;
            p.fetched_at = Some(Instant::now());
        }
        guardar(&s, &pedido, p);
    }
}

// ------------------------------------------------------------------------------------------------- overlay

/// Tema vidro do overlay: todas as cores (ARGB) e raios num lugar só. O que coincide com os tokens da interface
/// (`mc_render::theme`) sai de lá; o resto é a paleta própria do overlay aprovada no crítico visual.
pub mod tema {
    pub const RAIO_PAINEL: f32 = 12.0;
    pub const RAIO_LINHA: f32 = 5.0;
    pub const RAIO_PILULA: f32 = 7.0;
    pub const RAIO_ETIQUETA: f32 = 3.0;
    /// Fundo sem o vidro líquido (com ele, a tinta é a do `GlassStyle::PANEL`).
    pub const PAINEL: u32 = 0xFF22222A;
    /// Piso do fundo: a opacidade das opções (0 a 1) vai de `OPACIDADE_MIN` a 1, para os números coloridos
    /// continuarem legíveis sobre o céu claro ou um bloco escuro atrás do painel.
    pub const OPACIDADE_MIN: f32 = 0.6;
    pub const SOMBRA: u32 = 0x50000000;
    pub const SOMBRA_TAM: f32 = 14.0;
    pub const CONTORNO: u32 = 0x40FFFFFF;
    /// Véu escuro neutro sobre o vidro líquido: o céu que passa pelo vidro deixava o painel azulado e os selos
    /// azuis do servidor sumiam.
    pub const VEU: u32 = mc_render::theme::SUNKEN;
    /// O véu como tinta do próprio vidro (o shader multiplica o alfa da tinta por 0,8): o miolo fica como o do véu
    /// chapado por cima, e a borda luminosa do vidro não apaga.
    pub const VEU_VIDRO: u32 = ((VEU >> 24) * 5 / 4) << 24 | (VEU & 0xFF_FFFF);
    pub const TEXTO: u32 = 0xFFFFFFFF;
    pub const TEXTO_FRACO: u32 = 0xD8FFFFFF;
    /// Cor do nível sem selo (o selo do Mush traz as próprias cores).
    pub const NIVEL: u32 = 0xFFAAAAAA;
    /// Quem está assistindo (eliminado): a linha inteira em cinza, sem as cores das faixas, e um pouco apagada.
    pub const ESPECTADOR: u32 = 0xFF9A9AA4;
    pub const ESPECTADOR_ALFA: f32 = 0.85;
    pub const PILULA: u32 = 0x26FFFFFF;
    pub const LINHA: u32 = 0x12FFFFFF;
    pub const LINHA_VOCE: u32 = 0x2EFFFFFF;
    pub const VOCE_FUNDO: u32 = 0xFFFFFFFF;
    pub const VOCE_TEXTO: u32 = 0xFF111111;
    /// Etiqueta DISFARÇADO: sólida como a VOCÊ, para ler sobre qualquer fundo.
    pub const DISFARCADO: u32 = 0xFF2B1206;
    pub const DISFARCADO_FUNDO: u32 = 0xFFFF8A65;
    pub const LINHA_DISFARCADO: u32 = 0x40FF8A65;
    pub const ERRO: u32 = 0xFF777777;
    pub const CARREGANDO: u32 = 0x10FFFFFF;
    pub const CARREGANDO_BRILHO: u32 = 0x22FFFFFF;
    /// Opacidade do véu sólido sobre o vidro da busca de jogador (tela de leitura).
    pub const VEU_BUSCA: f32 = 0.9;
}

/// `mod_mush` do lztweaks.cfg e as animações da interface (`lz_interface`).
#[derive(Clone, Debug)]
pub struct MushCfg {
    pub key: i32,
    /// Tecla dedicada da busca de jogador (0 = nenhuma; com o overlay na tela, Enter também abre).
    pub busca_key: i32,
    pub toggle_mode: bool,
    pub only_bedwars: bool,
    pub only_mush: bool,
    pub show_self: bool,
    pub real_above: bool,
    pub finals: bool,
    pub ws: bool,
    pub prefetch: bool,
    pub scale: f32,
    pub opacity: f32,
    pub animations: bool,
}

impl MushCfg {
    pub fn from(c: &LzConfig, key: i32, busca_key: i32) -> Option<Self> {
        let m = "mod_mush";
        if !(c.present() && c.bool(m, "enabled", true)) {
            return None;
        }
        Some(Self {
            key,
            busca_key,
            toggle_mode: c.int(m, "mode", 0) == 1,
            only_bedwars: c.bool(m, "onlyBedwars", true),
            only_mush: c.bool(m, "onlyMush", true),
            show_self: c.bool(m, "self", true),
            real_above: c.bool(m, "realAbove", true),
            finals: c.bool(m, "finals", true),
            ws: c.bool(m, "ws", true),
            prefetch: c.bool(m, "prefetch", true),
            scale: c.float(m, "scale", 1.0),
            opacity: c.float(m, "opacity", 0.88),
            animations: c.bool("lz_interface", "animacoes", true),
        })
    }
}

/// Quem está na tab, como o overlay lê do `NetworkPlayerInfo`.
pub struct TabEntry<'a> {
    pub profile_name: &'a str,
    /// Nome de exibição já sem códigos (`getDisplayName().getFormattedText()` sem formatação), se o servidor mandou.
    pub display: Option<String>,
    pub uuid: u128,
    pub spectator: bool,
    pub textures: Option<(&'a str, Option<&'a str>)>,
}

/// O que a faixa de números da linha mostra; a ordem é a da tabela (disfarçados no topo, é o que mais
/// importa na partida).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Kind {
    Disfarcado,
    Stats,
    Carregando,
    SemResposta,
}

/// Uma linha da tabela com todos os textos já prontos (refeita só quando a tab, o jogo ou a API mudam).
pub(crate) struct Row {
    pub(crate) nick: String,
    /// O nick cortado na largura máxima (medido no `table`).
    fitted: String,
    /// A UUID da tab (a busca abre a ficha pela linha clicada).
    pub(crate) uuid: u128,
    pub(crate) team: u32,
    spectator: bool,
    pub(crate) is_self: bool,
    pub(crate) kind: Kind,
    pub(crate) real: Option<String>,
    level: String,
    cells: Vec<String>,
    order: f64,
}

impl Row {
    #[allow(clippy::too_many_arguments)]
    fn new(nick: String, uuid: u128, team: u32, spectator: bool, is_self: bool, p: Player, g: &Jogo, finals: bool, ws: bool) -> Self {
        let kind = match (p.disfarcado(), p.state) {
            (true, _) => Kind::Disfarcado,
            (false, State::Ready) => Kind::Stats,
            (false, State::Loading) => Kind::Carregando,
            (false, State::Error | State::Disfarcado) => Kind::SemResposta,
        };
        let ready = kind == Kind::Stats;
        // Espectador em cinza: tira as cores das faixas uma vez aqui, não a cada quadro.
        let tint = |t: String| if spectator { crate::hud::plain(&t) } else { t };
        Self {
            nick,
            fitted: String::new(),
            uuid,
            team,
            spectator,
            is_self,
            kind,
            real: p.real,
            level: if ready {
                tint(jogos::nivel(&p.stats, g))
            } else if kind == Kind::Disfarcado {
                // A etiqueta DISFARÇADO já diz tudo: o nível fica vazio.
                String::new()
            } else {
                "§8[?]".to_string()
            },
            cells: if ready { jogos::colunas(g, finals, ws).map(|c| tint(jogos::celula(&p.stats, g, c))).collect() } else { Vec::new() },
            order: if ready { jogos::ordem(&p.stats, g) } else { 0.0 },
        }
    }
}

/// O jogo do placar lateral (`None` fora de um jogo reconhecido).
pub(crate) type Mode = Option<&'static Jogo>;

/// O que muda o texto da pílula do cabeçalho: (mensagem, linhas, disfarçados, na fila, limite da API).
type SubKey = (bool, usize, usize, usize, bool);

pub struct MushOverlay {
    pub cfg: MushCfg,
    pub api: MushApi,
    toggled: bool,
    was_visible: bool,
    pub(crate) open: f32,
    last: Option<Instant>,
    opened_at: Instant,
    mode_at: Option<Instant>,
    pub(crate) mode: Mode,
    /// O título do placar da última detecção: título novo detecta na hora.
    mode_title: String,
    /// `MINE_RS_TEST_MUSH=<título>`: o jogo dos prints, sem placar.
    demo_mode: Mode,
    /// Grava cada título novo do placar (para reconhecer os minigames pelos nomes reais).
    placares: jogos::GravadorPlacar,
    pub(crate) rows: Vec<Row>,
    hidden_rows: usize,
    hidden_text: String,
    /// Assinatura da tab, do jogo e das respostas da API usadas nas linhas (0 = refazer).
    rows_sig: u64,
    rows_at: Option<Instant>,
    /// Medidas das colunas; `None` quando as linhas mudaram.
    layout: Option<Table>,
    /// As mesmas colunas esticadas na largura do corpo da busca (refeitas junto com `layout`).
    pub(crate) layout_busca: Option<Table>,
    sub: String,
    sub_key: Option<SubKey>,
    hint: String,
    hint_key: Option<(bool, i32)>,
    ticks: u32,
    /// Largura do painel nesta abertura (só cresce enquanto aberto e no mesmo jogo).
    width: f32,
    /// Busca de jogador aberta (o painel fica na tela até ela fechar).
    pub busca: Option<crate::mush_busca::Busca>,
    /// As buscas da sessão (só na memória), mais nova primeiro; passam para a busca enquanto ela está aberta.
    recentes: VecDeque<String>,
}

pub(crate) const CODES: [u32; 16] = [0x000000, 0x0000AA, 0x00AA00, 0x00AAAA, 0xAA0000, 0xAA00AA, 0xFFAA00, 0xAAAAAA, 0x555555, 0x5555FF, 0x55FF55, 0x55FFFF, 0xFF5555, 0xFF55FF, 0xFFFF55, 0xFFFFFF];

/// `MushOverlay.displayedName`: o apelido literal da tab quando o servidor o separa do nome da conta. Não aloca
/// (roda na assinatura a cada quadro e nas plaquinhas a cada tick).
pub fn displayed_name<'a>(display: Option<&'a str>, profile: &'a str) -> &'a str {
    let Some(d) = display.map(str::trim) else { return profile };
    if valid_name(d) {
        return d;
    }
    if !contains_ignore_ascii_case(d, profile) {
        if let Some(w) = d.split_whitespace().rev().find(|w| valid_name(w)) {
            return w;
        }
    }
    profile
}

fn contains_ignore_ascii_case(hay: &str, needle: &str) -> bool {
    needle.is_empty() || hay.as_bytes().windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

fn last_color(prefix: &str) -> usize {
    let mut code = 15;
    let mut it = prefix.chars().peekable();
    while let Some(c) = it.next() {
        if c == '§' {
            if let Some(i) = it.peek().and_then(|n| "0123456789abcdef".find(n.to_ascii_lowercase())) {
                code = i;
            }
        }
    }
    code
}

/// O tamanho e as pontas da textura (a assinatura das linhas não lê o base64 inteiro a cada quadro).
fn pontas(v: &str) -> (usize, &[u8], &[u8]) {
    let b = v.as_bytes();
    (b.len(), &b[..b.len().min(TEXTURA_PONTA)], &b[b.len().saturating_sub(TEXTURA_PONTA)..])
}

/// O prefixo do time do jogador (pelo nome do perfil ou pelo que a tab mostra).
fn team_prefix<'a>(sb: &'a crate::hud::Scoreboard, profile: &str, shown: &str) -> Option<&'a str> {
    sb.player_team.get(profile).or_else(|| sb.player_team.get(shown)).and_then(|n| sb.teams.get(n)).map(|t| t.prefix.as_str())
}

/// `Ui.alpha(c, f)`.
use mc_render::theme::fade as alpha;

/// Alturas do cabeçalho, dos títulos das colunas e das linhas; linhas no máximo e o recuo das linhas.
const HEAD_H: f32 = 28.0;
pub(crate) const COL_H: f32 = 16.0;
pub(crate) const ROW_H: f32 = 15.0;
const MAX_ROWS: usize = 24;
pub(crate) const ROW_INSET: f32 = 6.0;
/// Altura do título no cabeçalho e o tamanho do ícone da cama ao lado dele.
const TITLE_Y: f32 = 9.0;
/// Altura da pílula da contagem no cabeçalho.
const PILULA_H: f32 = 14.0;
const ICON_SIZE: f32 = 16.0;
/// Folga embaixo da última linha (a mesma de cima do título).
const PAD_BAIXO: f32 = 14.0;
/// Espaço entre colunas, folga entre o nome e a etiqueta VOCÊ, nome mais largo antes do "..." e o espaçamento
/// das letras dos títulos e das etiquetas.
const COL_GAP: f32 = 16.0;
const TAG_GAP: f32 = 5.0;
/// Folga entre a etiqueta DISFARÇADO e o "nick real".
const NICK_GAP: f32 = 9.0;
/// Folga vertical e horizontal dentro das etiquetas (VOCÊ, DISFARÇADO).
const TAG_PAD: f32 = 1.0;
const TAG_PAD_X: f32 = 4.0;
const TAG_TRACKING: f32 = 0.6;
const NAME_MAX: f32 = 110.0;
const HEAD_TRACKING: f32 = 0.8;
/// O nível mais largo esperado (largura mínima da coluna).
const LEVEL_SAMPLE: &str = "§7[1000✫]";
/// Rótulos das etiquetas e do nick real (fora do `tema` para não colidir com as cores de mesmo nome).
const ROTULO_VOCE: &str = "VOCÊ";
const ROTULO_DISFARCADO: &str = "DISFARÇADO";
const ROTULO_NICK_REAL: &str = "nick real";
/// Coluna sem número na linha (disfarçado na busca).
const SEM_VALOR: &str = "—";
/// Quanto a detecção do jogo pelas linhas do placar (sem título novo) espera para repetir e quanto as linhas
/// podem ficar sem refazer (o TTL das stats vence e o nick volta para a fila).
const MODE_RECHECK: Duration = Duration::from_secs(1);
const ROWS_REFRESH: Duration = Duration::from_secs(2);
/// Bytes de cada ponta da textura que entram na assinatura das linhas.
const TEXTURA_PONTA: usize = 64;
pub(crate) const MSG_MUSH: (&str, &str) = ("Conecte-se ao Mush para ver as stats", "mush.com.br  •  ou desative \"Só no servidor Mush\"");
pub(crate) const MSG_JOGO: (&str, &str) = ("Jogo não reconhecido no placar", "Entre em uma partida ou desative \"Só em partidas\" (mostra Bed Wars)");

/// Onde cada coluna da tabela fica, medida pelo conteúdo (`MushOverlay::table`).
#[derive(Clone)]
pub(crate) struct Table {
    /// O jogo tem nível (Party, SkyWars e outros não: a coluna some).
    level: bool,
    level_x: f32,
    name_x: f32,
    /// O nome mais largo (com a etiqueta VOCÊ, se for o caso).
    name_w: f32,
    /// Título e borda direita de cada coluna de números (alinhados à direita).
    stats: Vec<(&'static str, f32)>,
    /// Onde começa a etiqueta DISFARÇADO: na borda esquerda do título da primeira coluna de números (a mesma em
    /// todas as linhas).
    disguise_x: f32,
    pub(crate) width: f32,
}

impl Table {
    /// A mesma tabela esticada até `largura` (a busca ocupa o corpo inteiro): o nível e o nome ficam à esquerda e a
    /// sobra vai igual para os espaços entre as colunas de números, que terminam na borda direita.
    fn esticada(&self, largura: f32) -> Table {
        let mut t = self.clone();
        let extra = largura - self.width;
        let n = t.stats.len();
        if extra <= 0.0 || n == 0 {
            return t;
        }
        for (i, s) in t.stats.iter_mut().enumerate() {
            s.1 += extra * (i + 1) as f32 / n as f32;
        }
        t.disguise_x += extra / n as f32;
        t.width = largura;
        t
    }
}

use mc_render::theme::ease_out as out_cubic;

/// As três fontes do `Ui` usadas no overlay: `bold` (SemiBold 11), `font` (Regular 11) e `small` (SemiBold 8.5).
pub struct MushFonts {
    pub bold: LzFont,
    pub font: LzFont,
    pub small: LzFont,
}

impl MushFonts {
    pub fn load() -> Option<Self> {
        let semi = crate::lzhud::font_file("Inter-SemiBold.ttf")?;
        let regular = crate::lzhud::font_file("Inter-Regular.ttf")?;
        Some(Self { bold: LzFont::from_bytes(semi.clone(), 11.0, 3.0, 1)?, font: LzFont::from_bytes(regular, 11.0, 3.0, 2)?, small: LzFont::from_bytes(semi, 8.5, 3.0, 3)? })
    }

    fn tag_w(&self, s: &str) -> f32 {
        self.small.width_t(s, TAG_TRACKING) + 2.0 * TAG_PAD_X
    }

    /// A etiqueta DISFARÇADO e, se houver, "nick real <nome>" ao lado.
    fn disguise_w(&self, real: Option<&str>) -> f32 {
        self.tag_w(ROTULO_DISFARCADO) + real.map_or(0.0, |r| NICK_GAP + self.small.width(ROTULO_NICK_REAL) + TAG_GAP + self.small.width(r))
    }
}

/// O que o overlay lê do jogo neste quadro.
pub struct Scene<'a> {
    pub on_mush: bool,
    pub world: bool,
    pub no_screen: bool,
    pub key_down: bool,
    pub me: &'a str,
    pub my_uuid: Option<u128>,
    pub tab: Vec<TabEntry<'a>>,
    pub board: &'a crate::hud::Scoreboard,
    /// O mouse em px da GUI (a busca de jogador é clicável).
    pub mouse: (f32, f32),
}

impl MushOverlay {
    pub fn new(cfg: MushCfg) -> Self {
        let demo_mode = std::env::var("MINE_RS_TEST_MUSH").ok().and_then(|v| jogos::por_titulo(&jogos::normaliza(&v)));
        Self::with_api(cfg, MushApi::new(), demo_mode)
    }

    pub(crate) fn with_api(cfg: MushCfg, api: MushApi, demo_mode: Mode) -> Self {
        Self {
            cfg,
            api,
            toggled: false,
            was_visible: false,
            open: 0.0,
            last: None,
            opened_at: Instant::now(),
            mode_at: None,
            mode: demo_mode,
            mode_title: String::new(),
            demo_mode,
            placares: Default::default(),
            rows: Vec::new(),
            hidden_rows: 0,
            hidden_text: String::new(),
            rows_sig: 0,
            rows_at: None,
            layout: None,
            layout_busca: None,
            sub: String::new(),
            sub_key: None,
            hint: String::new(),
            hint_key: None,
            ticks: 0,
            width: 0.0,
            busca: None,
            recentes: VecDeque::new(),
        }
    }

    /// Tecla do overlay apertada (`KEY.isPressed`) sem tela aberta.
    pub fn key_pressed(&mut self) {
        if self.cfg.toggle_mode {
            self.toggled = !self.toggled;
        }
    }

    /// `MushOverlay.tick` (fim do tick): pré-carrega as stats a cada segundo numa partida no Mush.
    pub fn tick(&mut self, sc: &Scene) {
        if !sc.world {
            self.toggled = false;
            self.fechar_busca();
            return;
        }
        self.ticks += 1;
        if self.ticks % 20 == 0 && self.cfg.prefetch && sc.on_mush && self.mode(sc).is_some() {
            self.collect(sc);
        }
    }

    /// O jogo do placar: título novo detecta na hora; o mesmo título repete a detecção (pelas linhas) a cada
    /// `MODE_RECHECK`. Trocar de jogo recomeça as linhas e a largura (as colunas são outras).
    fn mode(&mut self, sc: &Scene) -> Mode {
        if self.demo_mode.is_some() {
            return self.demo_mode;
        }
        let now = Instant::now();
        let title = sc.board.sidebar_objective().and_then(|o| sc.board.objectives.get(o)).map_or("", String::as_str);
        let same_title = title == self.mode_title;
        if same_title && self.mode_at.is_some_and(|t| now.duration_since(t) < MODE_RECHECK) {
            return self.mode;
        }
        if !same_title {
            self.mode_title.clear();
            self.mode_title.push_str(title);
        }
        self.mode_at = Some(now);
        if sc.on_mush {
            self.placares.ver(sc.board);
        }
        let mode = detect(sc.board);
        if mode.map(std::ptr::from_ref) != self.mode.map(std::ptr::from_ref) {
            self.width = 0.0;
            self.rows_sig = 0;
            self.layout = None;
        }
        self.mode = mode;
        mode
    }

    /// Assinatura de tudo o que as linhas mostram: a tab (independente da ordem), os times, o jogo, as respostas
    /// da API e as opções. Não aloca: roda a cada quadro com o overlay aberto.
    fn signature(&self, sc: &Scene, g: &Jogo) -> u64 {
        let mut tab = 0u64;
        for t in &sc.tab {
            let mut h = DefaultHasher::new();
            // A textura que chega depois pode revelar o nick real; o time é procurado como nas linhas. Da textura
            // entram o tamanho e as pontas (o começo do base64 traz o timestamp, o fim a skin): barato a cada quadro.
            (t.profile_name, &t.display, t.uuid, t.spectator, t.textures.map(|(v, s)| (pontas(v), s.is_some()))).hash(&mut h);
            team_prefix(sc.board, t.profile_name, displayed_name(t.display.as_deref(), t.profile_name)).hash(&mut h);
            tab = tab.wrapping_add(h.finish());
        }
        let mut h = DefaultHasher::new();
        (tab, std::ptr::from_ref(g) as usize, self.api.generation(), self.cfg.show_self, self.cfg.finals, self.cfg.ws, sc.me, sc.my_uuid).hash(&mut h);
        h.finish() | 1
    }

    /// Refaz as linhas quando a tab, o jogo ou as respostas mudam (na hora), ou a cada `ROWS_REFRESH`.
    fn collect(&mut self, sc: &Scene) {
        let g = self.mode.unwrap_or(&BED_WARS);
        let sig = self.signature(sc, g);
        let now = Instant::now();
        if sig == self.rows_sig && self.rows_at.is_some_and(|t| now.duration_since(t) < ROWS_REFRESH) {
            return;
        }
        self.rows_sig = sig;
        self.rows_at = Some(now);
        self.layout = None;
        self.rows.clear();
        let (finals, ws) = (self.cfg.finals, self.cfg.ws);
        for t in &sc.tab {
            if npc_uuid(t.uuid) {
                continue;
            }
            let nick = displayed_name(t.display.as_deref(), t.profile_name);
            if !valid_name(nick) {
                continue;
            }
            let is_self = nick.eq_ignore_ascii_case(sc.me) || sc.my_uuid == Some(t.uuid);
            if is_self && !self.cfg.show_self {
                continue;
            }
            let team = 0xFF000000 | CODES[team_prefix(sc.board, t.profile_name, nick).map_or(15, last_color)];
            let p = self.api.get(nick, t.profile_name, t.uuid, t.textures);
            self.rows.push(Row::new(nick.to_string(), t.uuid, team, t.spectator, is_self, p, g, finals, ws));
        }
        self.rows.sort_by(|a, b| {
            a.kind.cmp(&b.kind).then_with(|| b.order.total_cmp(&a.order)).then_with(|| a.nick.bytes().map(|c| c.to_ascii_lowercase()).cmp(b.nick.bytes().map(|c| c.to_ascii_lowercase())))
        });
        self.hidden_rows = self.rows.len().saturating_sub(MAX_ROWS);
        self.rows.truncate(MAX_ROWS);
        self.hidden_text.clear();
        if self.hidden_rows > 0 {
            let _ = write!(self.hidden_text, "+{} jogadores", self.hidden_rows);
        }
    }

    /// Os textos do cabeçalho, refeitos só quando o que eles mostram muda.
    fn refresh_header(&mut self, message: bool) {
        let disguised = self.rows.iter().filter(|r| r.kind == Kind::Disfarcado).count();
        let key = (message, self.rows.len(), disguised, self.api.pending(), self.api.limited());
        if self.sub_key != Some(key) {
            self.sub_key = Some(key);
            self.sub.clear();
            let (_, n, disguised, pending, limited) = key;
            if message {
                self.sub.push_str("stats do minigame do placar");
            } else {
                let _ = write!(self.sub, "{n} {}", if n == 1 { "jogador" } else { "jogadores" });
                if disguised > 0 {
                    let _ = write!(self.sub, "  •  {disguised} {}", if disguised == 1 { "disfarçado" } else { "disfarçados" });
                }
                if pending > 0 {
                    let _ = write!(self.sub, "  •  carregando {pending}");
                }
                if limited {
                    self.sub.push_str("  •  limite da API");
                }
            }
        }
        let hk = (self.cfg.toggle_mode, self.cfg.key);
        if self.hint_key != Some(hk) {
            self.hint_key = Some(hk);
            self.hint.clear();
            let _ = write!(self.hint, "{} {}", if self.cfg.toggle_mode { "alternar" } else { "segure" }, crate::settings::key_name(self.cfg.key));
        }
    }

    /// `MushOverlay.overlay` + `render` (RenderGameOverlayEvent.Post ALL). Não aloca por quadro: os textos das
    /// linhas e do cabeçalho e as medidas só são refeitos quando mudam. Com a busca de jogador aberta, o painel é o
    /// dela (`mush_busca`), com a tabela clicável dentro.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, ui: &mut UiBatch, f: &MushFonts, sc: &Scene, sw: f32, sh: f32, mut bed_icon: impl FnMut(&mut UiBatch, f32, f32, f32, u32)) {
        use tema::*;
        let now = Instant::now();
        let dt = self.last.map_or(0.0, |l| now.duration_since(l).as_secs_f32().min(0.1));
        self.last = Some(now);
        // A demo (prints) e a busca de jogador ficam sempre abertas.
        let show = self.api.demo || self.busca.is_some() || (sc.no_screen && if self.cfg.toggle_mode { self.toggled } else { sc.key_down });
        if show && !self.was_visible {
            self.opened_at = now;
            self.rows_sig = 0;
            self.width = 0.0;
        }
        self.was_visible = show;
        self.open += ((show as i32 as f32) - self.open) * (1.0 - (-dt * 16.0).exp());
        if self.open < 0.01 || !sc.world {
            if !show {
                self.open = 0.0;
            }
            return;
        }
        let t = now.duration_since(self.opened_at).as_secs_f64();
        let ga = self.open;
        let on_mush = sc.on_mush || self.api.demo;
        let message = if self.cfg.only_mush && !on_mush {
            Some(MSG_MUSH)
        } else if self.cfg.only_bedwars && self.mode(sc).is_none() {
            Some(MSG_JOGO)
        } else {
            self.mode(sc);
            self.collect(sc);
            None
        };
        // Fora de um jogo reconhecido (com "Só em partidas" desligado) vale o Bed Wars.
        let g = self.mode.unwrap_or(&BED_WARS);
        if message.is_none() && self.layout.is_none() {
            self.layout = Some(self.table(f, g));
            self.layout_busca = None;
        }
        let panel_a = OPACIDADE_MIN + (1.0 - OPACIDADE_MIN) * self.cfg.opacity.clamp(0.0, 1.0);
        if let Some(mut b) = self.busca.take() {
            self.desenhar_busca(&mut b, ui, f, sc, sw, sh, message, t);
            self.busca = Some(b);
            return;
        }
        self.refresh_header(message.is_some());
        let table = if message.is_none() { self.layout.as_ref() } else { None };
        // Largura pelo conteúdo: cabeçalho (título, contagem e dica da tecla), mensagem ou as colunas da tabela.
        let title_x = if jogo_de_cama(g) { 30.0 } else { 10.0 };
        let header_w = title_x + 6.0 + f.bold.width(g.nome) + f.small.width(&self.sub) + 12.0 + 16.0 + f.font.width(&self.hint) + 10.0;
        let body_w = match (table, message) {
            (Some(tb), _) => tb.width,
            (None, Some((msg, detail))) => f.bold.width(msg).max(f.small.width(detail)) + 40.0,
            (None, None) => 0.0,
        };
        // Aberto, o painel só cresce: as stats que chegam não fazem a largura pular de um lado para o outro.
        self.width = self.width.max(header_w.max(body_w));
        let w = self.width;
        let h = if message.is_some() { HEAD_H + 34.0 } else { HEAD_H + self.altura_tabela() + PAD_BAIXO };
        // Cabe na tela na largura e na altura (janela pequena ou GUI grande), centralizado no topo e sem cobrir a
        // hotbar (22 de altura + folga) embaixo.
        let scale = self.cfg.scale.min((sw - 8.0) / w).min((sh - 8.0 - 28.0) / h).max(0.25);
        // Posição em pixels inteiros da GUI: o texto não fica entre dois pixels.
        let x = ((sw - w * scale) / 2.0).round();
        let y = (8.0 - (1.0 - out_cubic(self.open)) * 10.0).round();
        let saved = ui.transform;
        ui.transform = Some([scale, 0.0, 0.0, scale, x, y]);
        let col = |c: u32| alpha(c, ga);
        self.painel(ui, w, h, panel_a);
        // Pixel físico no espaço do painel (a escala da GUI vezes a do overlay): texto fora dele fica borrado.
        let fisico = 1.0 / (f.bold.gui_scale() * scale);
        let snap = |v: f32| (v / fisico).round() * fisico;
        // Linha central do cabeçalho: o centro das maiúsculas do título. Ícone, pílula com a contagem e a dica da tecla
        // ficam centrados nela (antes cada um tinha um y solto e a contagem ficava caída na pílula).
        let head_mid = TITLE_Y + f.bold.cap_mid();
        if jogo_de_cama(g) {
            bed_icon(ui, 9.0, snap(head_mid - ICON_SIZE / 2.0), ICON_SIZE, col(TEXTO));
        }
        f.bold.draw(ui, g.nome, title_x, TITLE_Y, col(TEXTO), 0.0);
        let px = title_x + 6.0 + f.bold.width(g.nome);
        let py = snap(head_mid - PILULA_H / 2.0);
        ui.round_rect(px, py, f.small.width(&self.sub) + 12.0, PILULA_H, RAIO_PILULA, col(PILULA));
        f.small.draw(ui, &self.sub, px + 6.0, snap(f.small.y_for_mid(py + PILULA_H / 2.0)), col(TEXTO_FRACO), 0.0);
        f.font.right(ui, &self.hint, w - 10.0, snap(f.font.y_for_mid(head_mid)), col(TEXTO_FRACO));
        match table {
            Some(tb) => self.desenhar_tabela(ui, f, tb, w, HEAD_H, t, fisico, &[], false),
            None => {
                if let Some((msg, detail)) = message {
                    f.bold.center(ui, msg, w / 2.0, HEAD_H + 6.0, col(TEXTO));
                    f.small.center(ui, detail, w / 2.0, HEAD_H + 22.0, col(TEXTO_FRACO));
                }
            }
        }
        ui.transform = saved;
    }

    /// O fundo do painel: o vidro do overlay ou, sem vidro, a superfície chapada com sombra; e o contorno.
    fn painel(&self, ui: &mut UiBatch, w: f32, h: f32, panel_a: f32) {
        use tema::*;
        let col = |c: u32| alpha(c, self.open);
        if ui.glass_enabled {
            ui.glass_ex(0.0, 0.0, w, h, vidro_do_painel(panel_a), self.open, 0.0);
        } else {
            ui.round_glow(0.0, 2.0, w, h, RAIO_PAINEL, SOMBRA_TAM, col(SOMBRA));
            ui.round_rect(0.0, 0.0, w, h, RAIO_PAINEL, col(alpha(PAINEL, panel_a)));
        }
        ui.round_outline(0.0, 0.0, w, h, RAIO_PAINEL, col(CONTORNO));
    }

    /// O painel da busca de jogador: largura fixa, a mesma entrada do overlay e a captura do vidro nova (os cartões de
    /// vidro da busca entram na mesma captura do painel).
    #[allow(clippy::too_many_arguments)]
    fn desenhar_busca(&mut self, b: &mut crate::mush_busca::Busca, ui: &mut UiBatch, f: &MushFonts, sc: &Scene, sw: f32, sh: f32, message: Option<(&'static str, &'static str)>, t: f64) {
        use crate::mush_busca::{altura, BUSCA_W, LARGURA_TABELA};
        let w = BUSCA_W;
        if self.layout_busca.is_none() {
            self.layout_busca = self.layout.as_ref().map(|t| t.esticada(LARGURA_TABELA));
        }
        // Largura fixa: a escala sai da largura, e a altura usa o que sobra da tela nessa escala (acima da hotbar).
        let largura = self.cfg.scale.min((sw - 8.0) / w).max(0.25);
        // Sem ficha, o painel encolhe até o que o corpo pediu no quadro anterior (sem buraco embaixo da tabela).
        let h = altura(sh, largura).min(b.altura_pedida().max(crate::mush_busca::ALTURA_MIN));
        let scale = largura.min((sh - 36.0) / h).max(0.25);
        let x = ((sw - w * scale) / 2.0).round();
        let y = (8.0 - (1.0 - out_cubic(self.open)) * 10.0).round();
        let saved = ui.transform;
        let base = [scale, 0.0, 0.0, scale, x, y];
        ui.transform = Some(base);
        if ui.glass_enabled {
            ui.glass_layer();
        }
        // A busca é tela de leitura: o painel opaco (com o vidro, um véu sólido escuro por cima dele) e os cartões
        // chapados, sem o mundo passando atrás dos números.
        self.painel(ui, w, h, 1.0);
        if ui.glass_enabled {
            ui.round_rect(0.0, 0.0, w, h, tema::RAIO_PAINEL, alpha(alpha(tema::PAINEL, tema::VEU_BUSCA), self.open));
        }
        let k = crate::vidro::Kit { f, base, px: 1.0 / (f.bold.gui_scale() * scale), a: self.open, glass: false };
        b.desenhar(ui, &k, self, sc.mouse, message, t, h);
        ui.transform = saved;
    }

    /// Altura da tabela (títulos das colunas, linhas e o "+N jogadores").
    pub(crate) fn altura_tabela(&self) -> f32 {
        COL_H + self.rows.len().max(1) as f32 * ROW_H + if self.hidden_rows > 0 { 12.0 } else { 0.0 }
    }

    /// A faixa da linha `i` da tabela que começa em `y0`: (topo, altura). A mesma no desenho e no clique da busca.
    pub(crate) fn faixa_da_linha(f: &MushFonts, y0: f32, i: usize) -> (f32, f32) {
        let mid = y0 + COL_H + 2.0 + i as f32 * ROW_H + 1.0 + f.bold.cap_mid();
        (mid - (ROW_H - 1.0) / 2.0, ROW_H - 1.0)
    }

    /// A tabela (títulos das colunas e linhas) de largura `w` a partir de `y0`, no espaço da transformação atual;
    /// `fisico` é o pixel físico nesse espaço. `hover` (a busca): quanto cada linha acende sob o mouse.
    #[allow(clippy::too_many_arguments)]
    /// `colunas_fixas` (a busca): a etiqueta DISFARÇADO e o nick real não entram na última coluna de números (o nick
    /// real é cortado com "..."), e as colunas livres da linha mostram um traço.
    pub(crate) fn desenhar_tabela(&self, ui: &mut UiBatch, f: &MushFonts, tb: &Table, w: f32, y0: f32, t: f64, fisico: f32, hover: &[f32], colunas_fixas: bool) {
        use tema::*;
        let ga = self.open;
        let col = |c: u32| alpha(c, ga);
        let snap = |v: f32| (v / fisico).round() * fisico;
        // Títulos: nível e jogador à esquerda; os números alinhados à direita, como os valores embaixo.
        let cy = y0 + 4.0;
        if tb.level {
            f.small.draw(ui, "NÍVEL", tb.level_x, cy, col(TEXTO_FRACO), HEAD_TRACKING);
        }
        f.small.draw(ui, "JOGADOR", tb.name_x, cy, col(TEXTO_FRACO), HEAD_TRACKING);
        for (head, right) in &tb.stats {
            f.small.draw(ui, head, right - f.small.width_t(head, HEAD_TRACKING), cy, col(TEXTO_FRACO), HEAD_TRACKING);
        }
        let (stats_left, stats_right) = (tb.name_x + tb.name_w + COL_GAP, tb.stats.last().map_or(w - 12.0, |s| s.1));
        let ry = y0 + COL_H + 2.0;
        if self.rows.is_empty() {
            f.small.center(ui, "Nenhum jogador na lista (TAB)", w / 2.0, ry + 3.0, col(TEXTO_FRACO));
        }
        // Centro das maiúsculas do nome: faixa, bolinha, nível, nome, números e etiquetas centrados na mesma linha,
        // cada fonte pela própria régua (`y_for_mid`).
        for (i, row) in self.rows.iter().enumerate() {
            let e = if self.cfg.animations { out_cubic(((t - 0.015 * i as f64) / 0.2).clamp(0.0, 1.0) as f32) } else { 1.0 };
            let ra = ga * e * if row.spectator { ESPECTADOR_ALFA } else { 1.0 };
            let c = |v: u32| alpha(v, ra);
            let yy = ry + i as f32 * ROW_H;
            let band = match (row.is_self, row.kind) {
                (true, _) => LINHA_VOCE,
                (false, Kind::Disfarcado) => LINHA_DISFARCADO,
                _ => LINHA,
            };
            let band = mc_render::theme::mix(band, LINHA_VOCE, hover.get(i).copied().unwrap_or(0.0));
            let (top, bh) = Self::faixa_da_linha(f, y0, i);
            let mid = top + bh / 2.0;
            ui.round_rect(ROW_INSET, top, w - 2.0 * ROW_INSET, bh, RAIO_LINHA, c(band));
            ui.circle(12.0, mid, 3.2, c(if row.spectator { ESPECTADOR } else { row.team }));
            let (y_font, y_bold, y_small) = (snap(f.font.y_for_mid(mid)), snap(f.bold.y_for_mid(mid)), snap(f.small.y_for_mid(mid)));
            if tb.level {
                f.font.formatted(ui, &row.level, tb.level_x, y_font, c(if row.spectator { ESPECTADOR } else { NIVEL }), true);
            }
            f.bold.shadow(ui, &row.fitted, tb.name_x, y_bold, c(if row.spectator { ESPECTADOR } else { row.team }));
            if row.is_self {
                tag(ui, f, ROTULO_VOCE, tb.name_x + f.bold.width(&row.fitted) + TAG_GAP, mid, c(VOCE_FUNDO), c(VOCE_TEXTO), snap);
            }
            match row.kind {
                Kind::Disfarcado => {
                    let after = tag(ui, f, ROTULO_DISFARCADO, tb.disguise_x, mid, c(DISFARCADO_FUNDO), c(DISFARCADO), snap);
                    // Colunas fixas: o texto para antes da última coluna de números (que fica com o traço).
                    let n = tb.stats.len();
                    let esquerda = |i: usize| if i == 0 { tb.name_x + tb.name_w + COL_GAP } else { tb.stats[i - 1].1 + COL_GAP };
                    let limite = if colunas_fixas && n >= 2 { esquerda(n - 1) - COL_GAP / 2.0 } else { f32::MAX };
                    let mut fim = after;
                    if let Some(real) = &row.real {
                        // Com as colunas fixas o rótulo "nick real" sai (a etiqueta já diz) e o nick ganha o espaço.
                        let rx = after + NICK_GAP;
                        let nx = if colunas_fixas { rx } else { rx + f.small.width(ROTULO_NICK_REAL) + TAG_GAP };
                        if !colunas_fixas {
                            f.small.draw(ui, ROTULO_NICK_REAL, rx, y_small, c(TEXTO_FRACO), 0.0);
                        }
                        fim = nx + f.small.draw_fit(ui, real, nx, y_small, limite - nx, c(TEXTO));
                    }
                    if colunas_fixas {
                        for (i, (_, right)) in tb.stats.iter().enumerate().filter(|(i, _)| esquerda(*i) >= fim) {
                            f.font.center(ui, SEM_VALOR, (esquerda(i) + right) / 2.0, y_font, c(TEXTO_FRACO));
                        }
                    }
                }
                Kind::Stats => {
                    for (text, (_, right)) in row.cells.iter().zip(&tb.stats) {
                        f.font.formatted(ui, text, right - f.font.width(text), y_font, c(if row.spectator { ESPECTADOR } else { TEXTO }), true);
                    }
                }
                Kind::SemResposta => f.small.center(ui, "sem resposta da API", (stats_left + stats_right) / 2.0, y_small, c(ERRO)),
                Kind::Carregando => {
                    let span = stats_right - stats_left;
                    let shift = ((t * 1.4 + i as f64 * 0.07) % 1.4) as f32 - 0.2;
                    ui.round_rect(stats_left, yy + 3.0, span, ROW_H - 8.0, RAIO_ETIQUETA, c(CARREGANDO));
                    ui.hgradient(stats_left + shift * (span - 20.0), yy + 3.0, 20.0, ROW_H - 8.0, c(CARREGANDO_BRILHO & 0xFFFFFF), c(CARREGANDO_BRILHO));
                }
            }
        }
        if self.hidden_rows > 0 {
            f.small.center(ui, &self.hidden_text, w / 2.0, ry + self.rows.len() as f32 * ROW_H + 1.0, col(TEXTO_FRACO));
        }
    }

    /// Abre a busca de jogador (com o nick da mira no campo, todo selecionado). `ignorar`: as teclas ainda apertadas
    /// (a do overlay e a que abriu), cuja repetição não digita nada.
    pub fn abrir_busca(&mut self, pre: Option<&str>, ignorar: [Option<winit::keyboard::KeyCode>; 2]) {
        let mut b = crate::mush_busca::Busca::new(pre, std::mem::take(&mut self.recentes));
        b.ignorar_repeticao = ignorar;
        self.busca = Some(b);
    }

    /// Fecha a busca (as buscas recentes ficam para a próxima abertura).
    pub fn fechar_busca(&mut self) {
        if let Some(b) = self.busca.take() {
            self.recentes = b.recentes;
        }
    }

    /// Tecla com a busca aberta; `true` = fechar.
    pub fn busca_tecla(&mut self, code: winit::keyboard::KeyCode, text: Option<&str>, repeat: bool, ctrl: bool, shift: bool) -> bool {
        let Some(mut b) = self.busca.take() else { return true };
        let s = b.tecla(code, text, repeat, ctrl, shift);
        let fechar = self.busca_saida(&mut b, s);
        self.busca = Some(b);
        fechar
    }

    /// Tecla solta com a busca aberta (acaba o descarte da repetição dela).
    pub fn busca_soltar(&mut self, code: winit::keyboard::KeyCode) {
        if let Some(b) = self.busca.as_mut() {
            b.soltar(code);
        }
    }

    /// Clique (px da GUI) com a busca aberta; `true` = fechar.
    pub fn busca_clique(&mut self, mx: f32, my: f32, botao: u8) -> bool {
        let Some(mut b) = self.busca.take() else { return true };
        let s = b.clique(mx, my, botao);
        let fechar = self.busca_saida(&mut b, s);
        self.busca = Some(b);
        fechar
    }

    /// Roda do mouse com a busca aberta (`passo` > 0 = para cima).
    pub fn busca_roda(&mut self, mx: f32, my: f32, passo: i32) {
        if let Some(b) = self.busca.as_mut() {
            b.roda(mx, my, passo);
        }
    }

    /// `MINE_RS_TEST_MUSH_BUSCA`: uma pose fixa da busca (prints e testes); `true` = fechar.
    pub fn busca_pose(&mut self, pose: &str) -> bool {
        let Some(mut b) = self.busca.take() else { return true };
        let s = b.test_pose(pose);
        let fechar = self.busca_saida(&mut b, s);
        b.sincronizar(&self.api, &self.rows, self.mode);
        if let Some(sec) = pose.strip_prefix("secao:") {
            b.escolher_secao(sec);
        }
        self.busca = Some(b);
        fechar
    }

    /// O que a busca pediu: buscar um nick ou UUID, abrir a linha da tabela ou fechar.
    fn busca_saida(&mut self, b: &mut crate::mush_busca::Busca, s: crate::mush_busca::SaidaBusca) -> bool {
        use crate::mush_busca::SaidaBusca;
        match s {
            SaidaBusca::Nada => false,
            SaidaBusca::Fechar => true,
            SaidaBusca::Pedir(c) => {
                b.pedir(&self.api, &self.rows, &c);
                b.sincronizar(&self.api, &self.rows, self.mode);
                false
            }
            SaidaBusca::Linha(i) => {
                if let Some(r) = self.rows.get(i) {
                    // Com o nick real já conhecido, a ficha é a dele; senão a do nick mostrado, lembrando a UUID da tab.
                    match &r.real {
                        Some(real) => {
                            let real = real.clone();
                            b.pedir(&self.api, &[], &real);
                        }
                        None => {
                            let nick = r.nick.clone();
                            b.alvo_tab = Some((nick.clone(), r.uuid));
                            b.pedir(&self.api, &self.rows, &nick);
                        }
                    }
                    b.sincronizar(&self.api, &self.rows, self.mode);
                }
                false
            }
        }
    }

    /// Testes: o jogo do placar e as linhas da tab, como o quadro faz.
    #[cfg(test)]
    pub(crate) fn preparar_linhas(&mut self, sc: &Scene) {
        self.mode(sc);
        self.collect(sc);
    }

    /// Aberto (ou ainda sumindo): os HUDs do LzTweaks saem da frente para a tabela ficar legível.
    pub fn covering(&self) -> bool {
        self.open > 0.01
    }

    /// Colunas medidas pelo conteúdo das linhas e pelos títulos, com uma largura mínima por coluna de números
    /// para o painel não crescer quando as stats chegam. A etiqueta DISFARÇADO (com o nick real) cabe na faixa
    /// das colunas de números. Também corta os nomes compridos (`Row::fitted`).
    fn table(&mut self, f: &MushFonts, g: &Jogo) -> Table {
        let (finals, ws) = (self.cfg.finals, self.cfg.ws);
        let voce_w = f.tag_w(ROTULO_VOCE);
        let level = g.nivel.is_some();
        let mut level_w = if level { f.small.width_t("NÍVEL", HEAD_TRACKING).max(f.font.width(LEVEL_SAMPLE)) } else { 0.0 };
        let mut name_w = f.small.width_t("JOGADOR", HEAD_TRACKING);
        let heads: Vec<&'static jogos::Coluna> = jogos::colunas(g, finals, ws).collect();
        let mut widths: Vec<f32> = heads.iter().map(|c| f.small.width_t(c.titulo, HEAD_TRACKING).max(f.font.width(c.exemplo))).collect();
        let mut disguise_w = 0.0f32;
        for row in &mut self.rows {
            row.fitted = f.bold.fit(&row.nick, NAME_MAX);
            if level {
                level_w = level_w.max(f.font.width(&row.level));
            }
            name_w = name_w.max(f.bold.width(&row.fitted) + if row.is_self { TAG_GAP + voce_w } else { 0.0 });
            for (w, cell) in widths.iter_mut().zip(&row.cells) {
                *w = w.max(f.font.width(cell));
            }
            if row.kind == Kind::Disfarcado {
                disguise_w = disguise_w.max(f.disguise_w(row.real.as_deref()));
            }
        }
        // A etiqueta começa no título da primeira coluna (alinhada à grade) e o grupo tem que caber até a borda da
        // última. A sobra vai igual para todas as colunas: o espaçamento continua igual entre elas. Com uma coluna
        // só, a etiqueta começa na borda da coluna.
        let n = widths.len();
        let head0 = heads.first().map_or(0.0, |c| f.small.width_t(c.titulo, HEAD_TRACKING));
        let inset0 = if n > 1 { widths[0] - head0 } else { 0.0 };
        let span = widths.iter().sum::<f32>() + COL_GAP * n.saturating_sub(1) as f32;
        let extra = if n > 1 { (disguise_w + inset0 - span).max(0.0) / (n - 1) as f32 } else { (disguise_w - span).max(0.0) };
        widths.iter_mut().for_each(|w| *w += extra);
        let level_x = 22.0;
        let name_x = if level { level_x + level_w + 8.0 } else { level_x };
        let mut right = name_x + name_w;
        let stats = heads.iter().zip(widths).map(|(c, w)| {
            right += COL_GAP + w;
            (c.titulo, right)
        }).collect();
        let disguise_x = if n > 1 { name_x + name_w + COL_GAP + inset0 + extra } else { name_x + name_w + COL_GAP };
        Table { level, level_x, name_x, name_w, stats, disguise_x, width: right + 12.0 }
    }

    /// `Nametags.realName`: o nick real de quem usa nick fake, para pôr acima da cabeça no Mush. Não faz pedido.
    pub fn real_name(&self, on_mush: bool, profile_name: &str, uuid: u128, display: Option<&str>, textures: Option<(&str, Option<&str>)>) -> Option<String> {
        if !self.cfg.real_above || !on_mush || npc_uuid(uuid) {
            return None;
        }
        let nick = displayed_name(display, profile_name);
        valid_name(nick).then(|| self.api.identity(nick, profile_name, uuid, textures)).flatten()
    }
}

/// Jogos de cama (Bed Wars e os de Duels com cama): o ícone da cama no cabeçalho só faz sentido neles.
fn jogo_de_cama(g: &Jogo) -> bool {
    g.secao == "bedwars" || g.prefixo.starts_with("bed_")
}

/// Etiqueta (VOCÊ, DISFARÇADO) com a altura da tinta do texto e folga igual em cima e embaixo, centralizada em
/// `mid`. Devolve a borda direita.
#[allow(clippy::too_many_arguments)]
fn tag(ui: &mut UiBatch, f: &MushFonts, text: &str, x: f32, mid: f32, bg: u32, fg: u32, snap: impl Fn(f32) -> f32) -> f32 {
    let w = f.tag_w(text);
    // Altura pelas maiúsculas (igual em todas as etiquetas; o acento do Ê e o rabo do Ç passam um pouco da folga).
    let h = f.small.cap_height() + 2.0 * TAG_PAD;
    ui.round_rect(x, snap(mid - h / 2.0), w, h, tema::RAIO_ETIQUETA, bg);
    f.small.draw(ui, text, x + TAG_PAD_X, snap(f.small.y_for_mid(mid)), fg, TAG_TRACKING);
    x + w
}

/// `MushOverlay.detect`: o título do placar lateral, ou as linhas (marcas de cama) nele.
fn detect(sb: &crate::hud::Scoreboard) -> Mode {
    let obj = sb.sidebar_objective()?;
    let display = sb.objectives.get(obj)?;
    if let Some(g) = jogos::por_titulo(&jogos::normaliza(display)) {
        return Some(g);
    }
    let mut marks = 0;
    if let Some(scores) = sb.scores.get(obj) {
        for p in scores.keys() {
            let line = crate::hud::plain(&sb.format_name(p));
            if let Some(g) = jogos::por_titulo(&jogos::normaliza(&line)).filter(|g| std::ptr::eq(*g, &jogos::BED_FIGHT) || std::ptr::eq(*g, &BED_WARS)) {
                return Some(g);
            }
            if line.to_uppercase().contains("CAMA") || line.contains(['✔', '✓', '✘', '✗']) {
                marks += 1;
            }
        }
    }
    (marks >= 2).then_some(&BED_WARS)
}

/// O vidro do overlay: o do RSHIFT (a sombra vem do próprio vidro) com a tinta na opacidade `panel_a` (a do RSHIFT é
/// clara demais para números coloridos sobre o mundo) e, por cima dela, o véu dentro do mesmo vidro.
fn vidro_do_painel(panel_a: f32) -> mc_render::ui::GlassStyle {
    use mc_render::ui::{GlassBase, GlassStyle};
    let st = GlassStyle { radius: tema::RAIO_PAINEL, ..GlassStyle::PANEL };
    // O painel não está desenhado embaixo: entra só na conta do vidro, com o véu como tinta por cima.
    let painel = GlassBase { tint: alpha(st.tint | 0xFF00_0000, panel_a), drawn: false, ..GlassBase::of(&st) };
    // O véu não desfoca mais nada: o desfoque é o do painel.
    GlassStyle { tint: tema::VEU_VIDRO, blur: 0.0, base: Some(painel), ..st }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn cfg() -> MushCfg {
        MushCfg { key: 34, busca_key: 0, toggle_mode: false, only_bedwars: true, only_mush: true, show_self: true, real_above: true, finals: true, ws: true, prefetch: true, scale: 1.0, opacity: 0.88, animations: true }
    }

    fn resposta(id: &str, nome: &str) -> Player {
        let mut p = Player::new(nome);
        parse(&mut p, &serde_json::json!({"success": true, "error_code": -1, "response": {"account": {"type": "premium", "unique_id": id, "username": nome}, "stats": {}}}), 200);
        p
    }

    fn nao_existe(nick: &str) -> Player {
        let mut p = Player::new(nick);
        parse(&mut p, &serde_json::json!({"success": false, "error_code": 404}), 200);
        p
    }

    const CONTA: &str = "31aa3cbc-8f9e-4288-8b36-77fc84597ab0";
    fn conta() -> u128 {
        u128::from_str_radix(&CONTA.replace('-', ""), 16).unwrap()
    }

    #[test]
    fn a_resposta_guarda_a_conta_e_o_nao_existe_limpa() {
        let p = resposta(CONTA, "sepeeed3456");
        assert_eq!(p.account, Some((conta(), "sepeeed3456".to_string())));
        assert_eq!(nao_existe("joadavi231").account, None);
    }

    #[test]
    fn nick_fake_que_a_api_nao_conhece_e_revelado_pela_uuid_da_tab() {
        // Caso real das gravações: "joadavi231" na tab com a UUID da conta "sepeeed3456".
        let by_nick = nao_existe("joadavi231");
        assert_eq!(revelar("joadavi231", conta(), &by_nick, None), Revelacao::Pedir, "pede pela UUID");
        let by_uuid = resposta(CONTA, "sepeeed3456");
        assert_eq!(revelar("joadavi231", conta(), &by_nick, Some(&by_uuid)), Revelacao::Real("sepeeed3456".to_string()));
        // A UUID que a API também não conhece (404): continua suspeito, sem nick real.
        assert_eq!(revelar("joadavi231", conta(), &by_nick, Some(&nao_existe("x"))), Revelacao::Pedir);
    }

    #[test]
    fn nick_de_outra_conta_usado_como_fake_tambem_e_revelado() {
        // "FlexZera" existe no Mush, mas a conta dele tem outra UUID: quem está na tab é "SamuelWz".
        let outra = "8490235d-0000-4000-8000-000000000001";
        let by_nick = resposta(outra, "FlexZera");
        let tab = u128::from_str_radix("8490235dc10d44b5832c227a18443c17", 16).unwrap();
        let by_uuid = resposta("8490235d-c10d-44b5-832c-227a18443c17", "SamuelWz");
        assert_eq!(revelar("FlexZera", tab, &by_nick, None), Revelacao::Pedir, "suspeito antes da resposta pela UUID");
        assert_eq!(revelar("FlexZera", tab, &by_nick, Some(&by_uuid)), Revelacao::Real("SamuelWz".to_string()));
    }

    #[test]
    fn a_propria_conta_npc_e_boneco_nao_sao_revelados() {
        let by_nick = resposta(CONTA, "sepeeed3456");
        assert_eq!(revelar("sepeeed3456", conta(), &by_nick, None), Revelacao::Nada, "mesma UUID: é a própria conta");
        let fake = nao_existe("Fulano");
        let npc = 0x1234_5678_9abc_2def_8000_0000_0000_0001u128;
        assert_eq!(revelar("Fulano", npc, &fake, None), Revelacao::Nada, "NPC (versão 2)");
        let boneco = 0x156b_e45f_f102_4422_0000_0000_0000_0000u128;
        assert_eq!(revelar("156be45f", boneco, &fake, None), Revelacao::Nada, "boneco do lobby (metade de baixo zerada)");
        let carregando = Player::new("Fulano");
        assert_eq!(revelar("Fulano", conta(), &carregando, None), Revelacao::Nada, "a API ainda não respondeu pelo nick");
        // Resposta pela UUID de outra conta: não revela ninguém.
        let errada = resposta("8490235d-c10d-44b5-832c-227a18443c17", "Outro");
        assert_eq!(revelar("Fulano", conta(), &fake, Some(&errada)), Revelacao::Pedir);
        // A conta da UUID tem o mesmo nome (outra conta com o mesmo nome no Mush): não é fake.
        let mesmo = resposta(CONTA, "fulano");
        assert_eq!(revelar("Fulano", conta(), &fake, Some(&mesmo)), Revelacao::MesmoNome);
    }

    /// O que a fila tem, sem tirar nada.
    fn fila(api: &MushApi) -> Vec<Pedido> {
        api.s.queue.lock().unwrap().iter().cloned().collect()
    }

    /// Faz o papel de uma thread da API: tira o pedido da fila e guarda a resposta `v`.
    fn responder(api: &MushApi, pedido: Pedido, v: serde_json::Value) {
        api.s.queue.lock().unwrap().retain(|x| x != &pedido);
        let mut p = pending_entry(&api.s, &pedido).expect("o pedido estava esperando");
        parse(&mut p, &v, 200);
        guardar(&api.s, &pedido, p);
    }

    fn json_conta(id: &str, nome: &str, wins: u64) -> serde_json::Value {
        serde_json::json!({"success": true, "error_code": -1, "response": {"account": {"type": "premium", "unique_id": id, "username": nome}, "stats": {"bedwars": {"wins": wins}}}})
    }

    fn api_sem_rede() -> MushApi {
        let api = MushApi::with_demo(false);
        *api.started.lock().unwrap() = true; // sem threads: os testes respondem pela fila
        api
    }

    #[test]
    fn fake_e_revelado_pela_uuid_de_ponta_a_ponta() {
        let api = api_sem_rede();
        let tab = conta();
        assert_eq!(api.get("joadavi231", "joadavi231", tab, None).state, State::Loading);
        assert_eq!(fila(&api), vec![Pedido::Nick("joadavi231".into())], "primeiro só o nick");
        assert_eq!(api.identity("joadavi231", "joadavi231", tab, None), None);
        // A API não conhece o nick: suspeito, e o pedido pela UUID da tab entra na fila.
        responder(&api, Pedido::Nick("joadavi231".into()), serde_json::json!({"success": false, "error_code": 404}));
        let p = api.get("joadavi231", "joadavi231", tab, None);
        assert!(p.disfarcado() && p.real.is_none());
        assert_eq!(fila(&api), vec![Pedido::Uuid(tab)]);
        api.get("joadavi231", "joadavi231", tab, None);
        assert_eq!(fila(&api).len(), 1, "um pedido pela UUID só");
        // A conta da UUID diz quem é: na linha e acima da cabeça.
        responder(&api, Pedido::Uuid(tab), json_conta(CONTA, "sepeeed3456", 7));
        let p = api.get("joadavi231", "joadavi231", tab, None);
        assert_eq!((p.state, p.real.as_deref()), (State::Disfarcado, Some("sepeeed3456")));
        assert_eq!(api.identity("JOADAVI231", "joadavi231", tab, None).as_deref(), Some("sepeeed3456"));
        assert!(fila(&api).is_empty(), "nada pedido de novo antes do TTL");
    }

    #[test]
    fn nick_de_outra_conta_vira_disfarcado_na_hora_e_depois_e_revelado() {
        let api = api_sem_rede();
        let tab = u128::from_str_radix("8490235dc10d44b5832c227a18443c17", 16).unwrap();
        api.get("FlexZera", "FlexZera", tab, None);
        responder(&api, Pedido::Nick("flexzera".into()), json_conta("8490235d-0000-4000-8000-000000000001", "FlexZera", 900));
        let p = api.get("FlexZera", "FlexZera", tab, None);
        assert_eq!(p.state, State::Disfarcado, "a conta do nick é outra: as stats dela não aparecem");
        assert!(p.stats.get("bedwars").is_none(), "{:?}", p.stats);
        responder(&api, Pedido::Uuid(tab), json_conta("8490235d-c10d-44b5-832c-227a18443c17", "SamuelWz", 3));
        assert_eq!(api.get("FlexZera", "FlexZera", tab, None).real.as_deref(), Some("SamuelWz"));
    }

    #[test]
    fn conta_com_o_mesmo_nome_nao_e_fake_e_mostra_as_stats_dela() {
        let api = api_sem_rede();
        let tab = conta();
        api.get("Fulano", "Fulano", tab, None);
        responder(&api, Pedido::Nick("fulano".into()), json_conta("8490235d-0000-4000-8000-000000000001", "Fulano", 900));
        assert!(api.get("Fulano", "Fulano", tab, None).disfarcado(), "outra UUID: suspeito até a resposta pela UUID");
        responder(&api, Pedido::Uuid(tab), json_conta(CONTA, "fulano", 12));
        let p = api.get("Fulano", "Fulano", tab, None);
        assert!(!p.disfarcado(), "mesmo nome, outra conta: não é fake");
        assert_eq!(p.stats["bedwars"]["wins"].as_u64(), Some(12), "as stats da conta que está na tab");
        assert_eq!(api.identity("Fulano", "Fulano", tab, None), None);
    }

    #[test]
    fn npc_boneco_e_a_propria_conta_nao_pedem_pela_uuid() {
        let api = api_sem_rede();
        let npc = 0x1234_5678_9abc_2def_8000_0000_0000_0001u128;
        let boneco = 0x156b_e45f_f102_4422_0000_0000_0000_0000u128;
        for (nick, uuid) in [("Npc", npc), ("Boneco", boneco)] {
            api.get(nick, nick, uuid, None);
            responder(&api, Pedido::Nick(nick.to_lowercase()), serde_json::json!({"success": false, "error_code": 404}));
            api.get(nick, nick, uuid, None);
        }
        api.get("sepeeed3456", "sepeeed3456", conta(), None);
        responder(&api, Pedido::Nick("sepeeed3456".into()), json_conta(CONTA, "sepeeed3456", 1));
        assert!(!api.get("sepeeed3456", "sepeeed3456", conta(), None).disfarcado());
        assert!(fila(&api).is_empty(), "{:?}", fila(&api));
        assert!(api.s.by_uuid.lock().unwrap().is_empty());
    }

    /// Faz o papel da thread da API para a ficha da busca: tira o pedido da fila e guarda a resposta.
    fn responder_perfil(api: &MushApi, chave: &str, v: serde_json::Value) {
        let pedido = Pedido::Perfil(chave.to_string());
        api.s.queue.lock().unwrap().retain(|x| x != &pedido);
        assert!(api.s.perfis.lock().unwrap().get(chave).is_some_and(|e| e.queued), "a ficha estava esperando");
        guardar_perfil(&api.s, chave, &v, 200);
    }

    fn perfis_na_fila(api: &MushApi) -> usize {
        fila(api).iter().filter(|p| matches!(p, Pedido::Perfil(_))).count()
    }

    #[test]
    fn busca_pede_uma_vez_na_frente_da_fila_e_respeita_o_ttl() {
        let api = api_sem_rede();
        api.get("Outro", "Outro", conta(), None);
        assert_eq!(api.buscar("Fulano"), Ok(()));
        assert_eq!(api.buscar("FULANO"), Ok(()));
        assert_eq!(perfis_na_fila(&api), 1, "buscar 2x: 1 pedido");
        assert_eq!(fila(&api)[0], Pedido::Perfil("fulano".into()), "a busca vai para a frente da fila");
        assert_eq!(api.posicao("fulano"), Some(1));
        responder_perfil(&api, "fulano", json_conta(CONTA, "Fulano", 3));
        let e = api.perfil("fulano").unwrap();
        assert_eq!(e.estado, State::Ready);
        assert_eq!(e.perfil.as_ref().unwrap().nick, "Fulano");
        assert!(e.em_cache());
        api.buscar("fulano").unwrap();
        assert_eq!(perfis_na_fila(&api), 0, "dentro do TTL: nenhum pedido");
        assert_eq!(api.buscar("a!"), Err(Recusa::Invalida));
        assert_eq!(api.buscar(""), Err(Recusa::Invalida));
        assert_eq!(perfis_na_fila(&api), 0, "consulta inválida: nenhum pedido");
    }

    #[test]
    fn uuid_com_e_sem_tracos_e_a_mesma_ficha() {
        let api = api_sem_rede();
        api.buscar(CONTA).unwrap();
        api.buscar(&CONTA.replace('-', "").to_uppercase()).unwrap();
        assert_eq!(fila(&api), vec![Pedido::Perfil(CONTA.replace('-', ""))]);
    }

    #[test]
    fn disfarcado_no_cache_vira_nao_existe_sem_pedido() {
        let api = api_sem_rede();
        api.get("joadavi231", "joadavi231", 0, None);
        responder(&api, Pedido::Nick("joadavi231".into()), serde_json::json!({"success": false, "error_code": 404}));
        let antes = fila(&api).len();
        api.buscar("JoaDavi231").unwrap();
        assert_eq!(fila(&api).len(), antes, "0 pedidos");
        assert_eq!(api.perfil("joadavi231").unwrap().estado, State::Disfarcado);
    }

    #[test]
    fn a_ficha_alimenta_o_overlay() {
        let api = api_sem_rede();
        api.buscar("Fulano").unwrap();
        responder_perfil(&api, "fulano", json_conta(CONTA, "Fulano", 9));
        let p = api.get("Fulano", "Fulano", conta(), None);
        assert_eq!(p.state, State::Ready);
        assert_eq!(p.stats["bedwars"]["wins"].as_u64(), Some(9));
        assert!(fila(&api).is_empty(), "o overlay não pede o nick de novo: {:?}", fila(&api));
        // Pela UUID: atualiza a resposta da UUID que o overlay já tinha.
        api.s.by_uuid.lock().unwrap().insert(conta(), Player::new(&format!("{:032x}", conta())));
        api.buscar(CONTA).unwrap();
        responder_perfil(&api, &CONTA.replace('-', ""), json_conta(CONTA, "Fulano", 4));
        assert_eq!(api.s.by_uuid.lock().unwrap()[&conta()].state, State::Ready);
        // A entrada que espera o próprio pedido não é sobrescrita.
        api.get("Novo", "Novo", 0, None);
        api.buscar("Novo").unwrap();
        responder_perfil(&api, "novo", json_conta(CONTA, "Novo", 1));
        assert!(api.s.cache.lock().unwrap()["novo"].queued, "o pedido do overlay continua");
    }

    #[test]
    fn limite_devolve_a_busca_a_frente_e_mostra_a_pausa() {
        let api = api_sem_rede();
        api.get("Outro", "Outro", 0, None);
        api.buscar("Fulano").unwrap();
        // O worker tira o pedido, bate no limite (429) e o devolve à frente: a busca continua carregando.
        let p = api.s.queue.lock().unwrap().pop_front().unwrap();
        pause(&api.s, Duration::from_secs(9));
        api.s.queue.lock().unwrap().push_front(p);
        assert_eq!(fila(&api)[0], Pedido::Perfil("fulano".into()));
        assert_eq!(api.perfil("fulano").unwrap().estado, State::Loading);
        let resta = api.pausa_restante().unwrap();
        assert!(resta <= Duration::from_secs(9) && resta > Duration::from_secs(7), "{resta:?}");
        api.buscar("Fulano").unwrap();
        assert_eq!(perfis_na_fila(&api), 1, "na fila: não pede de novo");
    }

    #[test]
    fn erro_guarda_a_ficha_anterior_e_pode_tentar_de_novo() {
        let api = api_sem_rede();
        api.buscar("Fulano").unwrap();
        responder_perfil(&api, "fulano", serde_json::json!({"success": false, "error_code": 503}));
        let e = api.perfil("fulano").unwrap();
        assert_eq!((e.estado, e.erro.as_deref()), (State::Error, Some("erro 503 da API")));
        api.buscar("Fulano").unwrap();
        assert_eq!(perfis_na_fila(&api), 0, "antes de RETENTAR não pede");
        api.s.perfis.lock().unwrap().get_mut("fulano").unwrap().fetched_at = Some(Instant::now() - RETENTAR);
        api.buscar("Fulano").unwrap();
        assert_eq!(perfis_na_fila(&api), 1, "depois de RETENTAR, tentar de novo");
        assert_eq!(erro_curto("HTTP 503: corpo inválido"), "HTTP 503");
        assert_eq!(erro_curto("https://mush.com.br/api/player/x: Connection Failed: Connect error: timed out"), "tempo esgotado");
    }

    #[test]
    fn fila_cheia_recusa_sem_passar_do_teto() {
        let api = api_sem_rede();
        for i in 0..PERFIS_MAX {
            api.buscar(&format!("Fila{i}")).unwrap();
        }
        assert_eq!(api.buscar("Mais1"), Err(Recusa::Cheia));
        assert_eq!(api.s.perfis.lock().unwrap().len(), PERFIS_MAX);
        assert_eq!(perfis_na_fila(&api), PERFIS_MAX);
        // Uma responde: a nova entra.
        responder_perfil(&api, "fila0", json_conta(CONTA, "Fila0", 1));
        assert_eq!(api.buscar("Mais1"), Ok(()));
        // A demo respeita o mesmo teto.
        let demo = MushApi::with_demo(true);
        for i in 0..PERFIS_MAX {
            demo.buscar(if i % 2 == 0 { "carregando" } else { "fila" }).unwrap();
            demo.buscar(&format!("Demo{i}")).unwrap();
        }
        assert!(demo.s.perfis.lock().unwrap().len() <= PERFIS_MAX);
    }

    /// Um pedido da busca tirado da fila sem a ficha (limpeza) não deixa nada preso: a busca seguinte pede de novo.
    #[test]
    fn pedido_orfao_nao_prende_a_ficha() {
        let api = api_sem_rede();
        api.buscar("Fulano").unwrap();
        api.s.perfis.lock().unwrap().remove("fulano");
        let p = api.s.queue.lock().unwrap().pop_front().unwrap();
        // O worker pula a chave que sumiu (sem rede).
        atender_perfil(&api.s, p, "fulano");
        assert!(api.s.perfis.lock().unwrap().get("fulano").is_none());
        api.buscar("Fulano").unwrap();
        assert!(api.perfil("fulano").unwrap().queued && perfis_na_fila(&api) == 1);
        assert!(api.perfil("fulano").unwrap().estado == State::Loading);
        assert_eq!(erro_curto(GRANDE_DEMAIS), GRANDE_DEMAIS);
    }

    #[test]
    fn fichas_tem_limite() {
        let api = api_sem_rede();
        for i in 0..PERFIS_MAX + 8 {
            let nick = format!("Nick{i}");
            api.buscar(&nick).unwrap();
            responder_perfil(&api, &nick.to_lowercase(), json_conta(CONTA, &nick, 1));
        }
        let n = api.s.perfis.lock().unwrap().len();
        assert!(n <= PERFIS_MAX, "{n}");
        assert!(api.perfil(&format!("nick{}", PERFIS_MAX + 7)).is_some(), "a mais nova fica");
    }

    #[test]
    fn minusculo_sem_alocar_e_igual_ao_da_chave() {
        assert_eq!(com_minusculo("JoaDavi_231", str::to_string), "joadavi_231");
        assert_eq!(com_minusculo("", |s| s.len()), 0);
    }

    #[test]
    fn veu_dentro_do_vidro_e_o_mesmo_do_veu_por_cima() {
        use mc_render::theme::{glass_over, over};
        use mc_render::ui::GlassStyle;
        for a in [tema::OPACIDADE_MIN, 0.8, 1.0] {
            let v = vidro_do_painel(a);
            assert_eq!(v.blur, 0.0, "o véu não desfoca de novo");
            // Antes: o vidro com a tinta do painel e o véu chapado por cima.
            let painel = GlassStyle { tint: v.base.unwrap().tint, ..GlassStyle::PANEL };
            for bg in [0xFF00_0000u32, 0xFF78_A7FF, 0xFFFF_FFFF, 0xFF5A_8C3C, 0xFF80_8080] {
                let (dentro, por_cima) = (glass_over(bg, &v, 0.0), over(tema::VEU, glass_over(bg, &painel, 0.0)));
                let d = |s: u32| ((dentro >> s) & 255).abs_diff((por_cima >> s) & 255);
                assert!(d(16) <= 1 && d(8) <= 1 && d(0) <= 1, "{a} {bg:08X}: {dentro:08X} x {por_cima:08X}");
            }
        }
    }

    /// Overlay de cada jogo (tab cheia, com disfarçados, e vazia) com todo texto de caixa (linhas, pílula,
    /// etiquetas) centrado nela (`mc_render::ui::desalinhados`).
    #[test]
    fn overlay_com_texto_centrado_nas_caixas() {
        let Some(mut f) = MushFonts::load() else {
            eprintln!("sem o jar do lztweaks (MINE_RS_LZ_JAR): teste de alinhamento pulado");
            return;
        };
        for font in [&mut f.bold, &mut f.font, &mut f.small] {
            let _ = font.build(2, 1, 0);
        }
        let nomes: Vec<String> = (1..=8).map(|i| format!("Jogador{i}")).chain(["Eu".to_string()]).collect();
        let mut erros = Vec::new();
        for jogo in ["Bed Wars", "Sky Wars", "Party", "Bed Fight"] {
            for cheia in [true, false] {
                let g = jogos::por_titulo(&jogos::normaliza(jogo));
                let mut m = MushOverlay::with_api(cfg(), MushApi::with_demo(true), g);
                m.open = 1.0;
                let tab = if cheia { nomes.iter().enumerate().map(|(i, n)| entry(n, 0x1000_0000_0000_4000_8000_0000_0000_0001 + i as u128)).collect() } else { Vec::new() };
                let sb = board(jogo);
                let sc = scene(tab, &sb);
                let mut ui = UiBatch::new(mc_render::ui::Font::empty());
                ui.registro = Some(Vec::new());
                m.draw(&mut ui, &f, &sc, 640.0, 360.0, |_, _, _, _, _| {});
                assert!(ui.registro.as_ref().unwrap().len() > 3, "{jogo}: nada desenhado");
                for d in mc_render::ui::desalinhados(ui.registro.as_ref().unwrap(), 40.0, 0.6) {
                    erros.push(format!("{jogo} cheia={cheia}: \"{}\" {:+.2} na caixa {:?}", d.texto, d.desvio, d.caixa));
                }
            }
        }
        assert!(erros.is_empty(), "{} textos fora do centro:\n{}", erros.len(), erros.join("\n"));
    }

    pub(crate) fn entry(name: &str, uuid: u128) -> TabEntry<'_> {
        TabEntry { profile_name: name, display: None, uuid, spectator: false, textures: None }
    }

    pub(crate) fn scene<'a>(tab: Vec<TabEntry<'a>>, board: &'a crate::hud::Scoreboard) -> Scene<'a> {
        Scene { on_mush: true, world: true, no_screen: true, key_down: true, me: "Eu", my_uuid: None, tab, board, mouse: (0.0, 0.0) }
    }

    pub(crate) fn board(title: &str) -> crate::hud::Scoreboard {
        let mut sb = crate::hud::Scoreboard::default();
        sb.objectives.insert("lado".into(), title.into());
        sb.sidebar = Some("lado".into());
        sb
    }

    /// A resposta real do Mush para um nick que não existe (HTTP 200) vira DISFARÇADO, sem stats; outros erros
    /// não acusam o jogador.
    #[test]
    fn nick_inexistente_vira_disfarcado() {
        let mut p = Player::new("NickFake");
        p.stats = Arc::new(serde_json::json!({"bedwars": {"wins": 3}}));
        let v: Value = serde_json::from_str(r#"{"success":false,"error_code":404,"response":{"status":404,"message":"Not Found","details":{}}}"#).unwrap();
        parse(&mut p, &v, 200);
        assert_eq!(p.state, State::Disfarcado);
        assert!(p.disfarcado() && p.stats.is_null(), "sem stats velhas de outro nick");
        let mut q = Player::new("x");
        parse(&mut q, &serde_json::json!({"success":false,"error_code":400}), 200);
        assert_eq!(q.state, State::Disfarcado, "nick inválido para a API também não é conta");
        for (body, code) in [(serde_json::json!({"success":false,"error_code":500}), 200), (serde_json::json!({"oops":1}), 502)] {
            let mut e = Player::new("Fulano");
            parse(&mut e, &body, code);
            assert_eq!(e.state, State::Error, "{body}");
            assert!(!e.disfarcado());
        }
        let mut r = Player::new("Fulano");
        let ok: Value = serde_json::from_str(r#"{"success":true,"response":{"account":{"username":"OutroNome"},"stats":{"bedwars":{"level":120,"final_kills":30,"final_deaths":10,"wins":5,"losses":5,"winstreak":2,"level_badge":{"format":"&6[120✫]"}},"duels":{"bed_fight_kills":4,"bed_fight_deaths":0},"missions":{"x":1}}}}"#).unwrap();
        parse(&mut r, &ok, 200);
        assert_eq!(r.state, State::Ready);
        assert!(!r.disfarcado(), "o nome da conta na API não decide nada: a validação é só pelo nick");
        assert!(r.stats.get("missions").is_none(), "só as seções dos jogos");
        let v = |g, val| jogos::valor(&r.stats, g, val);
        use jogos::{Valor::Razao, BED_FIGHT};
        assert_eq!((v(&BED_WARS, Razao("final_kills", "final_deaths")), v(&BED_FIGHT, Razao("kills", "deaths"))), (3.0, 4.0));
        r.real = Some("Original".into());
        assert!(r.disfarcado(), "nick real confiável diferente: as stats seriam de outra conta");
    }

    #[test]
    fn nick_real_so_de_fonte_confiavel() {
        assert_eq!(real_identity("Fake", "Original", None).as_deref(), Some("Original"));
        assert_eq!(real_identity("Fake", "fake", Some("Original")).as_deref(), Some("Original"), "perfil igual ao nick: vale a textura");
        assert_eq!(real_identity("Fulano", "Fulano", Some("FULANO")), None, "mesmo nome em outra caixa não é disfarce");
        assert_eq!(real_identity("Fake", "§aTime", Some("nome inválido")), None);
        let uuid = 0x069a79f444e94726a5befca90e38aaf5u128;
        assert!(original_uuid(uuid) && !original_uuid(0x069a79f444e93726a5befca90e38aaf5));
        let payload = serde_json::json!({"profileId": "069a79f444e94726a5befca90e38aaf5", "profileName": "Notch"});
        assert_eq!(texture_profile(&payload, uuid), Some("Notch"));
        assert_eq!(texture_profile(&payload, uuid + 1), None, "skin de outra conta não é o nick real");
        assert_eq!(java_hash("abc"), 96354);
        assert_eq!(b64_decode("aGVsbG8=").unwrap(), b"hello");
    }

    /// Um pedido por nick: repetir o nick (em outra caixa) ou perguntar o nick real não põe nada a mais na fila.
    #[test]
    fn um_pedido_por_nick() {
        let api = MushApi::with_demo(false);
        *api.started.lock().unwrap() = true; // sem threads: a fila só cresce
        let uuid = 0x069a79f444e94726a5befca90e38aaf5u128;
        assert_eq!(api.get("Fulano", "Fulano", uuid, None).state, State::Loading);
        api.get("FULANO", "Fulano", uuid, None);
        assert_eq!(api.identity("Fulano", "Fulano", uuid, None), None);
        assert_eq!(api.pending(), 1);
        assert_eq!(api.get("Fake", "Original", uuid, None).real.as_deref(), Some("Original"));
        assert_eq!(api.pending(), 2);
    }

    /// A demo tem um disfarçado sem nick real e outro com; os outros têm stats em todos os jogos.
    #[test]
    fn demo_tem_disfarcados_e_stats_de_todos_os_jogos() {
        assert_eq!(demo_player("Jogador3").state, State::Disfarcado);
        assert_eq!(demo_player("Jogador5").real.as_deref(), Some("ContaOriginal"));
        let p = demo_player("Jogador7");
        assert_eq!(p.state, State::Ready);
        for g in jogos::JOGOS {
            assert!(jogos::ordem(&p.stats, g) > 0.0, "{}", g.nome);
        }
        assert_eq!(demo_player("Jogador7").stats, p.stats, "estável por nick");
        for i in 1..30 {
            let s = demo_player(&format!("J{i}")).stats;
            let n = |sec: &str, k: &str| s[sec][k].as_u64().unwrap();
            assert!(n("party", "first_place") <= n("party", "played"), "1º lugar não passa das partidas");
            assert!(n("ctf", "returns") <= n("ctf", "games_played") && n("bedwars", "wins") > 0, "feitos dentro das partidas");
        }
        // Entre vários jogadores a primeira coluna passa por várias faixas de cor, e o mesmo nível tem a mesma cor.
        let cores: std::collections::HashSet<String> = (1..30).map(|i| jogos::celula(&demo_player(&format!("J{i}")).stats, &BED_WARS, &BED_WARS.colunas[0])[..3].to_string()).collect();
        assert!(cores.len() >= 4, "{cores:?}");
        let selos: HashMap<String, String> = (1..30).map(|i| jogos::nivel(&demo_player(&format!("J{i}")).stats, &BED_WARS)).map(|n| (n[3..].to_string(), n[..3].to_string())).collect();
        for i in 1..30 {
            let n = jogos::nivel(&demo_player(&format!("J{i}")).stats, &BED_WARS);
            assert_eq!(selos[&n[3..]], n[..3], "nível {n} com cor trocada");
        }
    }

    /// O cache não passa do limite nem quando ninguém venceu o TTL (lobby enorme em poucos minutos).
    #[test]
    fn cache_tem_limite() {
        let api = MushApi::with_demo(false);
        *api.started.lock().unwrap() = true;
        {
            let mut cache = api.s.cache.lock().unwrap();
            for i in 0..CACHE_MAX {
                let mut p = Player::new(&format!("n{i}"));
                p.state = State::Ready;
                p.fetched_at = Some(Instant::now());
                cache.insert(format!("n{i}"), p);
            }
        }
        api.get("Novo", "Novo", 0, None);
        {
            let cache = api.s.cache.lock().unwrap();
            assert!(cache.len() <= CACHE_MAX / 2 + 1 && cache.contains_key("novo"), "{}", cache.len());
        }
        // Todos na fila (API pausada num lobby enorme): o limite vale do mesmo jeito.
        {
            let mut cache = api.s.cache.lock().unwrap();
            cache.clear();
            for i in 0..CACHE_MAX {
                let mut p = Player::new(&format!("q{i}"));
                p.queued = true;
                cache.insert(format!("q{i}"), p);
            }
        }
        api.get("Outro", "Outro", 0, None);
        assert!(api.s.cache.lock().unwrap().len() <= CACHE_MAX / 2 + 1);
        // A chave que saiu e voltou pode estar duas vezes na fila: só a entrada que espera pedido é atendida.
        let nick = |n: &str| Pedido::Nick(n.to_string());
        assert!(pending_entry(&api.s, &nick("outro")).is_some());
        api.s.cache.lock().unwrap().get_mut("outro").unwrap().queued = false;
        assert!(pending_entry(&api.s, &nick("outro")).is_none() && pending_entry(&api.s, &nick("q0")).is_none());
    }

    /// A troca de time de quem a tab mostra com prefixo ("[VIP] Fulano") e a textura que chega depois refazem
    /// as linhas na hora, sem esperar o `ROWS_REFRESH`.
    #[test]
    fn time_e_textura_mudam_a_assinatura() {
        let mut sb = board("§e§lBED WARS");
        sb.teams.insert("azul".into(), crate::hud::Team { prefix: "§9".into(), ..Default::default() });
        sb.teams.insert("verde".into(), crate::hud::Team { prefix: "§a".into(), ..Default::default() });
        sb.player_team.insert("Fulano".into(), "azul".into());
        let mut o = MushOverlay::with_api(cfg(), MushApi::with_demo(true), None);
        let vip = || TabEntry { profile_name: "Conta1", display: Some("[VIP] Fulano".into()), uuid: 0x11, spectator: false, textures: None };
        o.mode(&scene(Vec::new(), &sb));
        o.collect(&scene(vec![vip()], &sb));
        assert_eq!(o.rows[0].team, 0xFF5555FF);
        sb.player_team.insert("Fulano".into(), "verde".into());
        o.collect(&scene(vec![vip()], &sb));
        assert_eq!(o.rows[0].team, 0xFF55FF55, "time novo na hora");
        let antes = o.signature(&scene(vec![vip()], &sb), &BED_WARS);
        let com_textura = TabEntry { textures: Some(("abc", Some("sig"))), ..vip() };
        let depois = o.signature(&scene(vec![com_textura], &sb), &BED_WARS);
        assert_ne!(antes, depois, "textura nova refaz");
        let outra = TabEntry { textures: Some(("xyz", Some("sig"))), ..vip() };
        assert_ne!(depois, o.signature(&scene(vec![outra], &sb), &BED_WARS), "outra textura do mesmo tamanho também");
    }

    /// As linhas mudam no mesmo quadro em que alguém entra ou sai da tab ou o jogo do placar muda; disfarçados
    /// no topo; cada linha tem uma célula por coluna do jogo.
    #[test]
    fn linhas_em_tempo_real() {
        let sb = board("§e§lBED WARS");
        let mut o = MushOverlay::with_api(cfg(), MushApi::with_demo(true), None);
        o.mode(&scene(Vec::new(), &sb));
        o.collect(&scene(vec![entry("Jogador1", 0x11), entry("Jogador3", 0x33), entry("Jogador7", 0x77)], &sb));
        assert_eq!(o.rows.len(), 3);
        assert!(o.rows[0].kind == Kind::Disfarcado && o.rows[0].nick == "Jogador3" && o.rows[0].cells.is_empty() && o.rows[0].level.is_empty());
        assert!(o.rows[1..].iter().all(|r| r.cells.len() == 4), "FKDR, W/L, FINAIS e WS");
        o.collect(&scene(vec![entry("Jogador1", 0x11), entry("Jogador3", 0x33), entry("Jogador7", 0x77), entry("Jogador5", 0x55)], &sb));
        assert_eq!(o.rows.len(), 4, "entrou: refaz na hora");
        assert_eq!(o.rows.iter().filter(|r| r.kind == Kind::Disfarcado).count(), 2);
        o.collect(&scene(vec![entry("Jogador7", 0x77)], &sb));
        assert_eq!(o.rows.len(), 1, "saiu: refaz na hora");
        let fight = board("§b§lBED FIGHT");
        let sc = scene(vec![entry("Jogador7", 0x77)], &fight);
        assert_eq!(o.mode(&sc).map(|g| g.nome), Some("Bed Fight"), "título novo detecta sem esperar");
        o.collect(&sc);
        assert_eq!(o.rows[0].cells.len(), 4);
        assert!(o.rows[0].cells.iter().all(|c| c.starts_with('§')));
        let mut morto = entry("Jogador7", 0x77);
        morto.spectator = true;
        o.collect(&scene(vec![morto], &fight));
        assert!(o.rows[0].cells.iter().chain([&o.rows[0].level]).all(|c| !c.contains('§')), "espectador sem as cores das faixas");
        let mut npc = entry("Npc", 0);
        npc.uuid = 2 << 76;
        o.collect(&scene(vec![npc, entry("Eu", 0x99)], &fight));
        assert!(o.rows.len() == 1 && o.rows[0].is_self, "NPC fora, você dentro");
    }

    #[test]
    fn nomes_e_cores_da_tab() {
        assert_eq!(displayed_name(Some("[VIP] Fulano"), "Outro"), "Fulano");
        assert_eq!(displayed_name(Some("Fulano"), "Outro"), "Fulano");
        assert_eq!(displayed_name(None, "Outro"), "Outro");
        assert_eq!(displayed_name(Some("§7[MVP] fulano ✔"), "Fulano"), "Fulano", "o perfil aparece no nome (sem caixa)");
        assert_eq!(last_color("§a§lTIME §c"), 12);
        assert_eq!(last_color("sem cor"), 15);
    }
}
