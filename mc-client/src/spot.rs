//! Spotify da Caixa de Som (`mod_pet`): o jogo controla a conta do dono pela Web API oficial do Spotify.
//!
//! O token não mora aqui: um servidor de player próprio (endereço em `MINE_RS_SPOT_SERVIDOR`) guarda o
//! refresh token e entrega um token de acesso curto a quem apresenta a chave local (`MINE_RS_SPOT_CHAVE`). Sem os
//! dois, o controle pela Web API fica desligado; o som nativo (`spot_nativo`) funciona à parte. O som sai no aparelho do Spotify que estiver ativo (o player web, o
//! aplicativo, o celular); daqui saem só os comandos: tocar, pausar, pular, buscar, curtidas, volume, aparelho.
//!
//! Toda a rede roda numa thread própria; o jogo lê o `Estado` e manda `Pedido`s sem nunca esperar.

use serde_json::Value;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// O servidor do player web (onde o som sai quando nenhum aparelho está ativo), se configurado.
pub fn player() -> Option<String> {
    std::env::var("MINE_RS_SPOT_SERVIDOR").ok().map(|s| s.trim().trim_end_matches('/').to_string()).filter(|s| s.starts_with("https://"))
}
const API: &str = "https://api.spotify.com/v1";
/// O contexto interno do AI DJ (não dá para iniciar pela API; só reconhecer quando está tocando).
const DJ_CONTEXT: &str = "spotify:playlist:37i9dQZF1EYkqdzj48dyYq";
/// Lado da capa guardada (pixels), do tamanho de um ícone do atlas da interface.
pub const CAPA: u32 = 32;
/// Quantas curtidas entram no embaralhado e quantas faixas vão num pedido de tocar.
const CURTIDAS_MAX: usize = 150;
const LOTE: usize = 50;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Faixa {
    pub uri: String,
    pub nome: String,
    pub artistas: String,
    pub album: String,
    pub duracao_ms: u32,
    /// URL da menor capa do álbum.
    pub capa: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Aparelho {
    pub id: String,
    pub nome: String,
    pub ativo: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Situacao {
    /// Ainda não falou com o servidor.
    #[default]
    Conectando,
    Pronto,
    /// Sem a chave local, servidor fora do ar, conta sem sessão: o texto diz o que fazer.
    Erro(String),
}

#[derive(Clone, Debug)]
pub struct Estado {
    pub situacao: Situacao,
    pub tocando: bool,
    pub faixa: Option<Faixa>,
    pub progresso_ms: u32,
    /// Quando o progresso foi lido (o quadro soma o tempo passado enquanto toca).
    pub lido_em: Instant,
    pub aparelho: Option<Aparelho>,
    pub aparelhos: Vec<Aparelho>,
    pub volume: u8,
    pub dj: bool,
    pub busca: Vec<Faixa>,
    /// O texto da busca que gerou `busca`.
    pub busca_de: String,
    pub buscando: bool,
    pub curtidas: Vec<Faixa>,
    pub fila: Vec<Faixa>,
    /// A capa da faixa atual (RGBA de `CAPA` x `CAPA`) e o número da troca.
    pub capa: Option<Vec<u8>>,
    pub capa_rev: u32,
    /// Aviso curto para a tela (erro de um comando, "nenhum aparelho ativo").
    pub aviso: Option<(String, Instant)>,
    /// O aparelho do próprio jogo (o som nativo): desligado, ligando, pronto ou falhou.
    pub som_no_jogo: crate::spot_nativo::Fase,
    /// Por que o som no jogo falhou (vazio quando não falhou).
    pub som_erro: String,
}

impl Default for Estado {
    fn default() -> Self {
        Self {
            situacao: Situacao::Conectando,
            tocando: false,
            faixa: None,
            progresso_ms: 0,
            lido_em: Instant::now(),
            aparelho: None,
            aparelhos: Vec::new(),
            volume: 50,
            dj: false,
            busca: Vec::new(),
            busca_de: String::new(),
            buscando: false,
            curtidas: Vec::new(),
            fila: Vec::new(),
            capa: None,
            capa_rev: 0,
            aviso: None,
            som_no_jogo: crate::spot_nativo::Fase::Desligado,
            som_erro: String::new(),
        }
    }
}

impl Estado {
    /// O progresso agora (o lido mais o tempo passado, enquanto toca), preso à duração.
    pub fn progresso(&self) -> u32 {
        let dur = self.faixa.as_ref().map_or(u32::MAX, |f| f.duracao_ms);
        let passou = if self.tocando { self.lido_em.elapsed().as_millis() as u32 } else { 0 };
        self.progresso_ms.saturating_add(passou).min(dur)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pedido {
    Atualizar,
    Alternar,
    Proxima,
    Anterior,
    Buscar(String),
    Curtidas,
    Fila,
    /// Toca estas faixas (URIs), a primeira agora.
    Tocar(Vec<String>),
    /// Embaralha as curtidas e toca.
    TocarCurtidas,
    Volume(u8),
    Posicao(u32),
    Transferir(String),
    Aparelhos,
}

/// De quanto em quanto tempo o estado é lido sozinho: com a tela aberta, só com a caixa no mundo, ou nunca.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ritmo {
    Parado,
    Fundo,
    Tela,
}

impl Ritmo {
    fn ms(self) -> u32 {
        match self {
            Ritmo::Parado => 0,
            Ritmo::Fundo => 6_000,
            Ritmo::Tela => 1_500,
        }
    }
}

pub struct Spot {
    tx: Option<Sender<Pedido>>,
    estado: Arc<Mutex<Estado>>,
    ritmo: Arc<AtomicU32>,
}

impl Default for Spot {
    fn default() -> Self {
        Self { tx: None, estado: Arc::new(Mutex::new(Estado::default())), ritmo: Arc::new(AtomicU32::new(0)) }
    }
}

impl Spot {
    /// Lê o estado mais recente sem copiar (a trava dura só o tempo de `f`; a thread da rede só a pega para gravar).
    pub fn com_estado<R>(&self, f: impl FnOnce(&Estado) -> R) -> R {
        match self.estado.lock() {
            Ok(e) => f(&e),
            Err(envenenada) => f(&envenenada.into_inner()),
        }
    }

    /// Se tem música tocando, sem copiar o estado (o woofer da caixa pergunta todo tick).
    pub fn tocando(&self) -> bool {
        self.estado.lock().is_ok_and(|e| e.tocando)
    }

    /// Ajusta o ritmo das leituras; a thread nasce no primeiro ritmo que não é parado.
    pub fn ritmo(&mut self, r: Ritmo) {
        let antes = self.ritmo.swap(r.ms(), Ordering::Relaxed);
        if r != Ritmo::Parado && self.tx.is_none() {
            self.ligar();
        }
        // De parado (ou do fundo) para a tela: lê agora, sem esperar o próximo ciclo.
        if r == Ritmo::Tela && antes != r.ms() {
            self.pedir(Pedido::Atualizar);
            self.pedir(Pedido::Aparelhos);
        }
    }

    pub fn pedir(&mut self, p: Pedido) {
        if self.tx.is_none() {
            self.ligar();
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(p);
        }
    }

    fn ligar(&mut self) {
        // MINE_RS_TEST_SPOT: um estado de mentira, sem rede (prints da tela).
        if crate::test_world::env("SPOT").is_some() {
            if let Ok(mut e) = self.estado.lock() {
                *e = estado_de_teste();
            }
            let (tx, _rx) = mpsc::channel();
            self.tx = Some(tx);
            return;
        }
        let (tx, rx) = mpsc::channel();
        let (estado, ritmo) = (self.estado.clone(), self.ritmo.clone());
        let nasceu = std::thread::Builder::new().name("spotify".into()).spawn(move || Trabalho::new(estado, ritmo).rodar(rx));
        if nasceu.is_ok() {
            self.tx = Some(tx);
        }
    }
}

// ------------------------------------------------------------------ a thread

struct Trabalho {
    estado: Arc<Mutex<Estado>>,
    ritmo: Arc<AtomicU32>,
    agente: ureq::Agent,
    token: Option<(String, Instant)>,
    capa_de: String,
    semente: u64,
    /// O jogo como aparelho do Spotify (som nativo).
    nativo: crate::spot_nativo::Nativo,
    /// A última fase do aparelho do jogo já passada para a tela.
    fase_vista: crate::spot_nativo::Fase,
}

/// O que deu errado num pedido, já em texto para o jogador.
struct Falha(String);

fn txt(v: &Value, chave: &str) -> String {
    v.get(chave).and_then(Value::as_str).unwrap_or("").to_string()
}

/// Uma faixa do JSON da Web API (`None` para episódio, faixa local ou item vazio).
pub fn faixa_de(v: &Value) -> Option<Faixa> {
    let uri = txt(v, "uri");
    if !uri.starts_with("spotify:track:") {
        return None;
    }
    let artistas = v.get("artists").and_then(Value::as_array).map(|a| a.iter().map(|x| txt(x, "name")).filter(|n| !n.is_empty()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    let album = v.get("album");
    // As imagens vêm da maior para a menor: a última basta para um ícone.
    let capa = album.and_then(|a| a.get("images")).and_then(Value::as_array).and_then(|i| i.last()).map(|i| txt(i, "url")).unwrap_or_default();
    Some(Faixa { uri, nome: txt(v, "name"), artistas, album: album.map(|a| txt(a, "name")).unwrap_or_default(), duracao_ms: v.get("duration_ms").and_then(Value::as_u64).unwrap_or(0) as u32, capa })
}

/// Texto seguro para a query de uma URL.
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Embaralha no lugar (Fisher-Yates com um gerador simples: só precisa variar).
pub fn embaralha<T>(itens: &mut [T], mut semente: u64) {
    for i in (1..itens.len()).rev() {
        semente = semente.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        itens.swap(i, (semente >> 33) as usize % (i + 1));
    }
}

fn chave_local() -> Result<String, Falha> {
    let caminho = std::env::var_os("MINE_RS_SPOT_CHAVE").map(std::path::PathBuf::from).ok_or_else(|| Falha("Falta a chave do player (MINE_RS_SPOT_CHAVE)".into()))?;
    let chave = std::fs::read_to_string(&caminho).map_err(|_| Falha("Não deu para ler a chave do player (MINE_RS_SPOT_CHAVE)".into()))?;
    let chave = chave.trim().to_string();
    if chave.is_empty() || !chave.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Falha("A chave do player está vazia ou inválida".into()));
    }
    Ok(chave)
}

impl Trabalho {
    fn new(estado: Arc<Mutex<Estado>>, ritmo: Arc<AtomicU32>) -> Self {
        let agente = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(6)).timeout_read(Duration::from_secs(10)).build();
        let semente = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        Self { estado, ritmo, agente, token: None, capa_de: String::new(), semente, nativo: Default::default(), fase_vista: Default::default() }
    }

    /// Liga o aparelho do próprio jogo (o som nativo) se ainda não está ligado. O login dele é à parte do token do
    /// player: na primeira vez abre a autorização do Spotify no navegador.
    fn liga_nativo(&mut self) {
        if self.nativo.fase() == crate::spot_nativo::Fase::Desligado {
            self.nativo.ligar();
        }
    }

    /// Passa para a tela a fase do aparelho do jogo; quando ele fica pronto, relê a lista de aparelhos.
    fn acompanha_nativo(&mut self) {
        use crate::spot_nativo::Fase;
        let fase = self.nativo.fase();
        if fase == self.fase_vista {
            return;
        }
        self.fase_vista = fase;
        let erro = if fase == Fase::Falhou { self.nativo.erro() } else { String::new() };
        self.muda(|e| {
            e.som_no_jogo = fase;
            e.som_erro = erro;
        });
        match fase {
            Fase::Pronto => {
                // O aparelho leva um instante para aparecer na conta.
                std::thread::sleep(Duration::from_millis(600));
                let _ = self.aparelhos();
            }
            _ => {}
        }
    }

    /// Se o aparelho do próprio jogo está pronto para tocar, esperando um pouco se ele ainda está ligando.
    fn jogo_pronto(&mut self) -> bool {
        use crate::spot_nativo::Fase;
        self.liga_nativo();
        for _ in 0..40 {
            if self.nativo.fase() != Fase::Ligando {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        self.acompanha_nativo();
        self.nativo.fase() == Fase::Pronto
    }

    fn muda(&self, f: impl FnOnce(&mut Estado)) {
        if let Ok(mut e) = self.estado.lock() {
            f(&mut e);
        }
    }

    fn avisa(&self, texto: impl Into<String>) {
        let texto = texto.into();
        self.muda(|e| e.aviso = Some((texto, Instant::now())));
    }

    fn rodar(mut self, rx: Receiver<Pedido>) {
        let mut reler_em: Option<Instant> = None;
        loop {
            let ritmo = self.ritmo.load(Ordering::Relaxed);
            // Dorme até o próximo ciclo, até a releitura marcada por um comando, ou até chegar um pedido.
            let mut espera = if ritmo == 0 { Duration::from_secs(3600) } else { Duration::from_millis(ritmo as u64) };
            if let Some(em) = reler_em {
                espera = espera.min(em.saturating_duration_since(Instant::now()));
            }
            match rx.recv_timeout(espera) {
                Ok(p) => {
                    let comando = !matches!(p, Pedido::Atualizar | Pedido::Buscar(_) | Pedido::Curtidas | Pedido::Fila | Pedido::Aparelhos);
                    if let Err(Falha(texto)) = self.atende(p) {
                        self.avisa(texto);
                    }
                    // Um comando muda o que toca: relê logo depois (o Spotify leva um instante para refletir).
                    if comando {
                        reler_em = Some(Instant::now() + Duration::from_millis(450));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    // A releitura marcada por um comando vale mesmo com as leituras periódicas paradas.
                    let marcada = reler_em.take().is_some();
                    if marcada || ritmo != 0 {
                        if let Err(Falha(texto)) = self.atualiza() {
                            self.muda(|e| e.situacao = Situacao::Erro(texto));
                        }
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// O token de acesso, pedido ao servidor do player com a chave local e guardado até perto de vencer.
    fn token(&mut self, forcar: bool) -> Result<String, Falha> {
        if let Some((t, vence)) = &self.token {
            if !forcar && Instant::now() < *vence {
                return Ok(t.clone());
            }
        }
        let chave = chave_local()?;
        let servidor = player().ok_or_else(|| Falha("Controle do Spotify desligado: configure MINE_RS_SPOT_SERVIDOR (https://...)".into()))?;
        let url = format!("{servidor}/api/remote?action=token{}", if forcar { "&force=1" } else { "" });
        let resp = match self.agente.post(&url).set("authorization", &format!("Bearer {chave}")).set("content-length", "0").call() {
            Ok(r) => r,
            Err(ureq::Error::Status(401, _)) => return Err(Falha("O player recusou a chave local".into())),
            Err(ureq::Error::Status(409, _)) => return Err(Falha("O player não está logado no Spotify: entre no player web".into())),
            Err(ureq::Error::Status(400 | 404, _)) => return Err(Falha("O player ainda não entrega o token ao jogo (falta atualizar o servidor)".into())),
            Err(ureq::Error::Status(c, _)) => return Err(Falha(format!("O player respondeu {c}"))),
            Err(_) => return Err(Falha("Sem conexão com o player".into())),
        };
        let v: Value = resp.into_json().map_err(|_| Falha("Resposta inválida do player".into()))?;
        let token = txt(&v, "access_token");
        if token.is_empty() {
            return Err(Falha("O player não devolveu um token".into()));
        }
        let dura = v.get("expires_in").and_then(Value::as_u64).unwrap_or(300).saturating_sub(30).max(15);
        self.token = Some((token.clone(), Instant::now() + Duration::from_secs(dura)));
        Ok(token)
    }

    /// Uma chamada à Web API. `Ok(None)`: 204 ou corpo vazio.
    fn api(&mut self, metodo: &str, caminho: &str, corpo: Option<Value>) -> Result<Option<Value>, Falha> {
        for tentativa in 0..2 {
            let token = self.token(tentativa > 0)?;
            let req = self.agente.request(metodo, &format!("{API}{caminho}")).set("authorization", &format!("Bearer {token}"));
            let resp = match &corpo {
                Some(c) => req.send_json(c.clone()),
                None if metodo == "GET" => req.call(),
                None => req.set("content-length", "0").call(),
            };
            return match resp {
                Ok(r) if r.status() == 204 => Ok(None),
                Ok(r) => Ok(r.into_string().ok().filter(|s| !s.trim().is_empty()).and_then(|s| serde_json::from_str(&s).ok())),
                Err(ureq::Error::Status(401, _)) if tentativa == 0 => continue,
                // Numa leitura, 404 é "não há nada" (nenhum player ativo), não uma falha.
                Err(ureq::Error::Status(404, _)) if metodo == "GET" => Ok(None),
                Err(ureq::Error::Status(codigo, r)) => {
                    let motivo = r.into_json::<Value>().ok().and_then(|v| v.get("error").map(|e| txt(e, "reason"))).unwrap_or_default();
                    Err(Falha(match (codigo, motivo.as_str()) {
                        (404, _) | (_, "NO_ACTIVE_DEVICE") => "Nenhum aparelho do Spotify ativo: abra o player e escolha um aparelho".into(),
                        (403, "PREMIUM_REQUIRED") => "Precisa do Spotify Premium".into(),
                        (403, _) => "O Spotify não permitiu essa ação agora".into(),
                        (429, _) => "Muitos pedidos ao Spotify: espere um instante".into(),
                        (401, _) => "Sessão do Spotify vencida: entre de novo no player web".into(),
                        _ => format!("O Spotify respondeu {codigo}"),
                    }))
                }
                Err(_) => Err(Falha("Sem conexão com o Spotify".into())),
            };
        }
        Err(Falha("Sessão do Spotify vencida".into()))
    }

    fn atende(&mut self, p: Pedido) -> Result<(), Falha> {
        match p {
            Pedido::Atualizar => self.atualiza(),
            Pedido::Alternar => {
                let tocando = self.estado.lock().is_ok_and(|e| e.tocando);
                self.api("PUT", if tocando { "/me/player/pause" } else { "/me/player/play" }, None)?;
                self.muda(|e| {
                    e.progresso_ms = e.progresso();
                    e.lido_em = Instant::now();
                    e.tocando = !tocando;
                });
                Ok(())
            }
            Pedido::Proxima => self.api("POST", "/me/player/next", None).map(drop),
            Pedido::Anterior => self.api("POST", "/me/player/previous", None).map(drop),
            Pedido::Volume(v) => {
                let v = v.min(100);
                self.api("PUT", &format!("/me/player/volume?volume_percent={v}"), None)?;
                self.muda(|e| e.volume = v);
                Ok(())
            }
            Pedido::Posicao(ms) => {
                self.api("PUT", &format!("/me/player/seek?position_ms={ms}"), None)?;
                self.muda(|e| {
                    e.progresso_ms = ms;
                    e.lido_em = Instant::now();
                });
                Ok(())
            }
            Pedido::Transferir(id) => {
                self.api("PUT", "/me/player", Some(serde_json::json!({ "device_ids": [id], "play": true })))?;
                self.aparelhos()
            }
            Pedido::Aparelhos => {
                // A tela abriu: o aparelho do jogo já fica de pé para o som sair aqui.
                self.liga_nativo();
                self.aparelhos()
            }
            Pedido::Tocar(uris) => self.toca(uris),
            Pedido::TocarCurtidas => {
                let mut curtidas = self.le_curtidas()?;
                if curtidas.is_empty() {
                    return Err(Falha("Você ainda não tem músicas curtidas".into()));
                }
                self.semente = self.semente.wrapping_add(0x9E37_79B9_7F4A_7C15);
                embaralha(&mut curtidas, self.semente);
                self.toca(curtidas.into_iter().take(LOTE).map(|f| f.uri).collect())
            }
            Pedido::Curtidas => self.le_curtidas().map(drop),
            Pedido::Fila => {
                let v = self.api("GET", "/me/player/queue", None)?;
                let fila = v.as_ref().and_then(|v| v.get("queue")).and_then(Value::as_array).map(|a| a.iter().filter_map(faixa_de).take(40).collect()).unwrap_or_default();
                self.muda(|e| e.fila = fila);
                Ok(())
            }
            Pedido::Buscar(q) => {
                let q = q.trim().to_string();
                if q.is_empty() {
                    self.muda(|e| {
                        e.busca.clear();
                        e.busca_de.clear();
                        e.buscando = false;
                    });
                    return Ok(());
                }
                self.muda(|e| e.buscando = true);
                let r = self.api("GET", &format!("/search?q={}&type=track&limit=20", url_encode(&q)), None);
                let faixas = r.as_ref().ok().and_then(|v| v.as_ref()).and_then(|v| v.get("tracks")).and_then(|t| t.get("items")).and_then(Value::as_array).map(|a| a.iter().filter_map(faixa_de).collect()).unwrap_or_default();
                self.muda(|e| {
                    e.busca = faixas;
                    e.busca_de = q;
                    e.buscando = false;
                });
                r.map(drop)
            }
        }
    }

    /// Toca as faixas no próprio jogo (o som nativo). Se o aparelho do jogo não está disponível, toca no aparelho
    /// ativo e, sem nenhum ativo, no primeiro que existir.
    fn toca(&mut self, uris: Vec<String>) -> Result<(), Falha> {
        if uris.is_empty() {
            return Ok(());
        }
        // O aparelho do jogo recebe as faixas direto (sem a Web API no meio): é mais rápido e não depende de o
        // Spotify repassar o pedido.
        if self.jogo_pronto() && self.nativo.tocar(uris.iter().take(LOTE).cloned().collect()) {
            return Ok(());
        }
        let corpo = serde_json::json!({ "uris": uris.iter().take(LOTE).collect::<Vec<_>>() });
        match self.api("PUT", "/me/player/play", Some(corpo.clone())) {
            Ok(_) => Ok(()),
            Err(falha) => {
                self.aparelhos()?;
                let Some(id) = self.estado.lock().ok().and_then(|e| e.aparelhos.first().map(|a| a.id.clone())) else { return Err(falha) };
                self.api("PUT", &format!("/me/player/play?device_id={}", url_encode(&id)), Some(corpo)).map(drop)
            }
        }
    }

    fn aparelhos(&mut self) -> Result<(), Falha> {
        let v = self.api("GET", "/me/player/devices", None)?;
        let lista: Vec<Aparelho> = v
            .as_ref()
            .and_then(|v| v.get("devices"))
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|d| Aparelho { id: txt(d, "id"), nome: txt(d, "name"), ativo: d.get("is_active").and_then(Value::as_bool).unwrap_or(false) }).filter(|d| !d.id.is_empty()).collect())
            .unwrap_or_default();
        self.muda(|e| e.aparelhos = lista);
        Ok(())
    }

    fn le_curtidas(&mut self) -> Result<Vec<Faixa>, Falha> {
        let mut todas: Vec<Faixa> = Vec::new();
        while todas.len() < CURTIDAS_MAX {
            let v = self.api("GET", &format!("/me/tracks?limit=50&offset={}", todas.len()), None)?;
            let itens = v.as_ref().and_then(|v| v.get("items")).and_then(Value::as_array).cloned().unwrap_or_default();
            let antes = todas.len();
            todas.extend(itens.iter().filter_map(|i| i.get("track").and_then(faixa_de)));
            if itens.len() < 50 || todas.len() == antes {
                break;
            }
        }
        let copia = todas.clone();
        self.muda(|e| e.curtidas = copia);
        Ok(todas)
    }

    /// Lê o que está tocando (e a capa, quando a faixa muda).
    fn atualiza(&mut self) -> Result<(), Falha> {
        self.acompanha_nativo();
        let v = self.api("GET", "/me/player", None)?;
        let agora = Instant::now();
        let faixa = v.as_ref().and_then(|v| v.get("item")).and_then(faixa_de);
        let capa_url = faixa.as_ref().map(|f| f.capa.clone()).unwrap_or_default();
        self.muda(|e| {
            e.situacao = Situacao::Pronto;
            match &v {
                None => {
                    // Nenhum aparelho ativo.
                    e.tocando = false;
                    e.aparelho = None;
                    e.dj = false;
                }
                Some(v) => {
                    e.tocando = v.get("is_playing").and_then(Value::as_bool).unwrap_or(false);
                    e.progresso_ms = v.get("progress_ms").and_then(Value::as_u64).unwrap_or(0) as u32;
                    e.lido_em = agora;
                    e.dj = v.get("context").map(|c| txt(c, "uri")).is_some_and(|u| u == DJ_CONTEXT);
                    let d = v.get("device");
                    e.aparelho = d.map(|d| Aparelho { id: txt(d, "id"), nome: txt(d, "name"), ativo: true }).filter(|d| !d.nome.is_empty());
                    if let Some(vol) = d.and_then(|d| d.get("volume_percent")).and_then(Value::as_u64) {
                        e.volume = vol.min(100) as u8;
                    }
                    // Durante a locução do DJ o item vem vazio: fica a última faixa.
                    if faixa.is_some() || !e.dj {
                        e.faixa = faixa.clone();
                    }
                }
            }
        });
        if !capa_url.is_empty() && capa_url != self.capa_de {
            self.capa_de = capa_url.clone();
            let pixels = self.baixa_capa(&capa_url);
            self.muda(|e| {
                e.capa = pixels;
                e.capa_rev = e.capa_rev.wrapping_add(1);
            });
        }
        Ok(())
    }

    /// A capa reduzida para o ícone. Só aceita o CDN de imagens do Spotify e arquivo pequeno.
    fn baixa_capa(&self, url: &str) -> Option<Vec<u8>> {
        if !url.starts_with("https://i.scdn.co/") {
            return None;
        }
        let resp = self.agente.get(url).call().ok()?;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(resp.into_reader(), 2 * 1024 * 1024), &mut bytes).ok()?;
        let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
        Some(image::imageops::resize(&img, CAPA, CAPA, image::imageops::FilterType::Triangle).into_raw())
    }
}

/// O estado de mentira dos prints (`MINE_RS_TEST_SPOT`).
fn estado_de_teste() -> Estado {
    let f = |i: u32, nome: &str, artistas: &str, album: &str, seg: u32| Faixa { uri: format!("spotify:track:teste{i}"), nome: nome.into(), artistas: artistas.into(), album: album.into(), duracao_ms: seg * 1000, capa: String::new() };
    let lista = vec![
        f(1, "Céu de Blocos", "Banda do Lobby", "Madrugada", 214),
        f(2, "Pulo Duplo", "Os Patinadores", "Gelo Fino", 187),
        f(3, "Raposa das Nove", "Fogo-Fátuo", "Espíritos", 241),
        f(4, "Água-viva", "Abissal", "Tentáculos de Luz", 203),
        f(5, "Tatu-Bola Rock", "Carapaça", "Rola e Volta", 176),
        f(6, "Disco Voador", "Raio Trator", "Zigue-Zague", 229),
    ];
    // Uma capa de mentira: degradê diagonal.
    let capa = (0..CAPA * CAPA).flat_map(|i| [(40 + (i % CAPA) * 6) as u8, (200 - (i / CAPA) * 4) as u8, 180, 255]).collect();
    Estado {
        situacao: Situacao::Pronto,
        tocando: true,
        faixa: Some(lista[0].clone()),
        progresso_ms: 83_000,
        aparelho: Some(Aparelho { id: "a".into(), nome: "Spotify UltraLite".into(), ativo: true }),
        aparelhos: vec![Aparelho { id: "a".into(), nome: "Spotify UltraLite".into(), ativo: true }, Aparelho { id: "b".into(), nome: "Celular".into(), ativo: false }],
        volume: 70,
        busca: lista.clone(),
        busca_de: "bloc".into(),
        curtidas: lista.iter().rev().cloned().collect(),
        fila: lista[1..4].to_vec(),
        capa: Some(capa),
        capa_rev: 1,
        ..Estado::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_faixa_da_api_e_recusa_o_que_nao_e_faixa() {
        let v: Value = serde_json::from_str(
            r#"{"uri": "spotify:track:abc", "name": "Música", "duration_ms": 201000,
                "artists": [{"name": "A"}, {"name": "B"}],
                "album": {"name": "Disco", "images": [{"url": "https://i.scdn.co/image/g"}, {"url": "https://i.scdn.co/image/p"}]}}"#,
        )
        .unwrap();
        let f = faixa_de(&v).unwrap();
        assert_eq!((f.nome.as_str(), f.artistas.as_str(), f.album.as_str(), f.duracao_ms), ("Música", "A, B", "Disco", 201_000));
        assert_eq!(f.capa, "https://i.scdn.co/image/p");
        assert!(faixa_de(&serde_json::json!({"uri": "spotify:episode:x", "name": "Podcast"})).is_none());
        assert!(faixa_de(&serde_json::json!({"uri": "spotify:local:x"})).is_none());
        assert!(faixa_de(&Value::Null).is_none());
    }

    #[test]
    fn query_da_busca_vai_codificada() {
        assert_eq!(url_encode("mc livinho & cia"), "mc%20livinho%20%26%20cia");
        assert_eq!(url_encode("açaí?x=1#"), "a%C3%A7a%C3%AD%3Fx%3D1%23");
        assert_eq!(url_encode("abc-_.~123"), "abc-_.~123");
    }

    #[test]
    fn embaralhar_mantem_os_itens_e_muda_a_ordem() {
        let original: Vec<u32> = (0..50).collect();
        let mut a = original.clone();
        embaralha(&mut a, 42);
        assert_ne!(a, original);
        let mut ordenado = a.clone();
        ordenado.sort_unstable();
        assert_eq!(ordenado, original);
        let mut vazio: Vec<u32> = Vec::new();
        embaralha(&mut vazio, 1);
    }

    #[test]
    fn progresso_anda_so_enquanto_toca_e_para_na_duracao() {
        let mut e = Estado { progresso_ms: 1_000, lido_em: Instant::now() - Duration::from_millis(500), faixa: Some(Faixa { duracao_ms: 1_200, ..Default::default() }), ..Default::default() };
        assert_eq!(e.progresso(), 1_000);
        e.tocando = true;
        assert_eq!(e.progresso(), 1_200);
        e.faixa.as_mut().unwrap().duracao_ms = 60_000;
        assert!((1_500..1_700).contains(&e.progresso()), "{}", e.progresso());
    }
}
