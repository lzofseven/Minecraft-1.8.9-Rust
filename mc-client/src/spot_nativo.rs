//! O som nativo da Caixa de Som: o próprio jogo vira um aparelho do Spotify (Spotify Connect) e toca pela saída
//! de áudio dele, sem navegador e sem pacote de recursos. Quem faz isso é o `librespot` (cliente de Spotify em
//! Rust, o mesmo do spotifyd e do ncspot; exige conta Premium): ele busca e decodifica o áudio e aparece na lista
//! de aparelhos da conta com o nome `NOME`. O resto (tocar, pausar, fila, volume) segue pela Web API, como para
//! qualquer outro aparelho.
//!
//! O login é o do próprio librespot: na primeira vez o navegador abre a página de autorização do Spotify e, com o
//! "aceitar", as credenciais ficam guardadas (`~/.config/mine-rs/spotify`); depois disso não pede mais nada. Um
//! token de outro app (o do player web) não serve: o Spotify Connect só aceita a credencial emitida para o
//! identificador de cliente do próprio Spotify. `mc-client --spotify-login` faz esse login pelo terminal.
//!
//! Roda numa thread própria com o seu próprio executor; o jogo só lê a fase.

use librespot::connect::{ConnectConfig, LoadRequest, LoadRequestOptions, Spirc};
use librespot::core::{authentication::Credentials, cache::Cache, config::SessionConfig, session::Session};
use librespot::playback::config::{AudioFormat, PlayerConfig};
use librespot::playback::mixer::{self, MixerConfig};
use librespot::playback::{audio_backend, player::Player};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

/// O nome do jogo na lista de aparelhos do Spotify.
pub const NOME: &str = "Minecraft (Caixa de Som)";

/// Para onde o Spotify devolve a autorização (o librespot escuta nesta porta só durante o login).
const RETORNO: &str = "http://127.0.0.1:8898/login";
/// As permissões pedidas na autorização (as mesmas do librespot).
const ESCOPOS: [&str; 26] = [
    "app-remote-control",
    "playlist-modify",
    "playlist-modify-private",
    "playlist-modify-public",
    "playlist-read",
    "playlist-read-collaborative",
    "playlist-read-private",
    "streaming",
    "ugc-image-upload",
    "user-follow-modify",
    "user-follow-read",
    "user-library-modify",
    "user-library-read",
    "user-modify",
    "user-modify-playback-state",
    "user-modify-private",
    "user-personalized",
    "user-read-birthdate",
    "user-read-currently-playing",
    "user-read-email",
    "user-read-play-history",
    "user-read-playback-position",
    "user-read-playback-state",
    "user-read-private",
    "user-read-recently-played",
    "user-top-read",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fase {
    #[default]
    Desligado,
    Ligando,
    Pronto,
    Falhou,
    /// Esperando o dono aceitar a autorização no navegador (só na primeira vez).
    Autorizando,
}

impl Fase {
    fn de(v: u8) -> Self {
        match v {
            1 => Fase::Ligando,
            2 => Fase::Pronto,
            3 => Fase::Falhou,
            4 => Fase::Autorizando,
            _ => Fase::Desligado,
        }
    }
}

/// A pasta das credenciais guardadas do aparelho do jogo.
pub fn pasta() -> PathBuf {
    crate::settings::config_dir().join("spotify")
}

/// Pede a autorização do dono no navegador e devolve o token de acesso dela (espera até ele aceitar).
async fn autoriza() -> Result<Credentials, String> {
    let cliente = librespot_oauth::OAuthClientBuilder::new(&SessionConfig::default().client_id, RETORNO, ESCOPOS.to_vec())
        .open_in_browser()
        .with_custom_message("Pronto! O Minecraft já pode tocar pelo seu Spotify. Pode fechar esta aba.")
        .build()
        .map_err(|e| format!("autorização: {e}"))?;
    let token = cliente.get_access_token_async().await.map_err(|e| format!("autorização: {e}"))?;
    Ok(Credentials::with_access_token(token.access_token))
}

/// `mc-client --spotify-login`: faz a autorização pelo terminal e guarda as credenciais. Devolve o código de saída.
pub fn login_no_terminal() -> i32 {
    liga_registro();
    let pasta = pasta();
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("Não foi possível iniciar: {e}");
            return 1;
        }
    };
    println!("Abrindo o navegador para autorizar o Spotify (se não abrir, use o endereço que aparecer abaixo)...");
    let resultado: Result<String, String> = rt.block_on(async {
        prepara_pasta(&pasta).map_err(|e| format!("pasta das credenciais: {e}"))?;
        let cache = Cache::new(Some(pasta.clone()), Some(pasta.clone()), None::<PathBuf>, None).map_err(|e| e.to_string())?;
        let credenciais = autoriza().await?;
        let session = Session::new(SessionConfig::default(), Some(cache));
        session.connect(credenciais, true).await.map_err(|e| e.to_string())?;
        Ok(session.username())
    });
    match resultado {
        Ok(usuario) => {
            println!("Login do Spotify guardado em {} (conta {usuario}).", pasta.display());
            0
        }
        Err(e) => {
            eprintln!("O login do Spotify falhou: {e}");
            1
        }
    }
}

/// O que o jogo manda direto ao próprio aparelho (sem passar pela Web API).
enum Comando {
    /// Toca estas faixas (URIs), a primeira agora, e traz o som para o jogo.
    Tocar(Vec<String>),
}

#[derive(Default)]
pub struct Nativo {
    fase: Arc<AtomicU8>,
    erro: Arc<Mutex<String>>,
    parar: Option<tokio::sync::oneshot::Sender<()>>,
    comandos: Option<tokio::sync::mpsc::UnboundedSender<Comando>>,
}

/// O registro do librespot no stderr do jogo: avisos e erros sempre; tudo com `MINE_RS_SPOT_LOG=debug`.
struct Registro;

impl log::Log for Registro {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.target().starts_with("librespot") || m.target().starts_with("rodio") || m.target().starts_with("cpal")
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("[spotify] {} {}: {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

fn liga_registro() {
    static REGISTRO: Registro = Registro;
    // Outro registro já instalado (nenhum hoje) fica como está.
    if log::set_logger(&REGISTRO).is_ok() {
        let tudo = std::env::var("MINE_RS_SPOT_LOG").is_ok_and(|v| v == "debug");
        log::set_max_level(if tudo { log::LevelFilter::Debug } else { log::LevelFilter::Warn });
    }
}

/// A pasta das credenciais guardadas do aparelho (só o dono lê).
fn prepara_pasta(pasta: &PathBuf) -> std::io::Result<()> {
    std::fs::create_dir_all(pasta)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(pasta, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Monta o aparelho com estas credenciais e devolve o controle dele e a tarefa que o mantém vivo.
async fn monta(credenciais: Credentials, cache: Option<Cache>) -> Result<(Spirc, impl std::future::Future<Output = ()>), String> {
    let session = Session::new(SessionConfig::default(), cache);
    let mixer = (mixer::find(None).ok_or("sem controle de volume")?)(MixerConfig::default()).map_err(|e| format!("volume: {e}"))?;
    let saida = audio_backend::find(None).ok_or("sem saída de áudio")?;
    let formato = AudioFormat::default();
    let player = Player::new(PlayerConfig::default(), session.clone(), mixer.get_soft_volume(), move || saida(None, formato));
    let config = ConnectConfig { name: NOME.to_string(), ..ConnectConfig::default() };
    Spirc::new(config, session, credenciais, player, mixer).await.map_err(|e| e.to_string())
}

impl Nativo {
    pub fn fase(&self) -> Fase {
        Fase::de(self.fase.load(Ordering::Relaxed))
    }

    /// Por que falhou (vazio quando não falhou).
    pub fn erro(&self) -> String {
        self.erro.lock().map(|e| e.clone()).unwrap_or_default()
    }

    /// Liga o aparelho do jogo (nada acontece se já está ligando, autorizando ou pronto). Com credenciais guardadas
    /// é direto; sem elas (ou se o Spotify as recusar), abre a autorização no navegador e espera o aceite.
    pub fn ligar(&mut self) {
        if matches!(self.fase(), Fase::Ligando | Fase::Autorizando | Fase::Pronto) {
            return;
        }
        let pasta = pasta();
        liga_registro();
        self.fase.store(Fase::Ligando as u8, Ordering::Relaxed);
        let (parar_tx, mut parar_rx) = tokio::sync::oneshot::channel::<()>();
        self.parar = Some(parar_tx);
        let (comandos_tx, mut comandos_rx) = tokio::sync::mpsc::unbounded_channel::<Comando>();
        self.comandos = Some(comandos_tx);
        let (fase, erro) = (self.fase.clone(), self.erro.clone());
        let falha = {
            let (fase, erro) = (fase.clone(), erro.clone());
            move |texto: String| {
                eprintln!("[spotify] som no jogo falhou: {texto}");
                if let Ok(mut e) = erro.lock() {
                    *e = texto;
                }
                fase.store(Fase::Falhou as u8, Ordering::Relaxed);
            }
        };
        let falha_ao_nascer = falha.clone();
        let nasceu = std::thread::Builder::new().name("spotify-som".into()).spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(rt) => rt,
                Err(e) => return falha(format!("executor: {e}")),
            };
            rt.block_on(async move {
                let cache = prepara_pasta(&pasta).ok().and_then(|_| Cache::new(Some(pasta.clone()), Some(pasta.clone()), None::<PathBuf>, None).ok());
                let guardadas = cache.as_ref().and_then(|c| c.credentials());
                let mut resultado = match guardadas {
                    Some(c) => monta(c, cache.clone()).await,
                    None => Err(String::new()),
                };
                if let Err(motivo) = &resultado {
                    if !motivo.is_empty() {
                        eprintln!("[spotify] as credenciais guardadas não serviram ({motivo}); pedindo a autorização de novo");
                    }
                    fase.store(Fase::Autorizando as u8, Ordering::Relaxed);
                    resultado = match autoriza().await {
                        Ok(c) => {
                            fase.store(Fase::Ligando as u8, Ordering::Relaxed);
                            monta(c, cache).await
                        }
                        Err(e) => Err(e),
                    };
                }
                match resultado {
                    Ok((spirc, tarefa)) => {
                        eprintln!("[spotify] aparelho do jogo no ar: {NOME}");
                        fase.store(Fase::Pronto as u8, Ordering::Relaxed);
                        tokio::pin!(tarefa);
                        loop {
                            tokio::select! {
                                _ = &mut tarefa => break,
                                _ = &mut parar_rx => {
                                    let _ = spirc.shutdown();
                                    break;
                                }
                                Some(comando) = comandos_rx.recv() => match comando {
                                    Comando::Tocar(faixas) => {
                                        // O jogo vira o aparelho ativo e carrega as faixas (como o /me/player/play).
                                        let pedido = LoadRequest::from_tracks(faixas, LoadRequestOptions { start_playing: true, ..Default::default() });
                                        if let Err(e) = spirc.activate().and_then(|_| spirc.load(pedido)) {
                                            eprintln!("[spotify] não consegui tocar no jogo: {e}");
                                        }
                                    }
                                },
                            }
                        }
                        eprintln!("[spotify] o aparelho do jogo saiu do ar");
                        fase.store(Fase::Desligado as u8, Ordering::Relaxed);
                    }
                    Err(e) => falha(format!("o Spotify recusou o aparelho do jogo: {e}")),
                }
            });
        });
        if nasceu.is_err() {
            falha_ao_nascer("não foi possível criar a thread do som".into());
        }
    }

    /// Toca estas faixas no próprio jogo. Falso quando o aparelho do jogo não está pronto.
    pub fn tocar(&self, faixas: Vec<String>) -> bool {
        self.fase() == Fase::Pronto && self.comandos.as_ref().is_some_and(|c| c.send(Comando::Tocar(faixas)).is_ok())
    }

    pub fn desligar(&mut self) {
        if let Some(parar) = self.parar.take() {
            let _ = parar.send(());
        }
    }
}

impl Drop for Nativo {
    fn drop(&mut self) {
        self.desligar();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fase_volta_do_numero_guardado() {
        for f in [Fase::Desligado, Fase::Ligando, Fase::Pronto, Fase::Falhou, Fase::Autorizando] {
            assert_eq!(Fase::de(f as u8), f);
        }
        assert_eq!(Fase::de(200), Fase::Desligado);
    }

    #[test]
    fn nasce_desligado_e_sem_erro() {
        let n = Nativo::default();
        assert_eq!(n.fase(), Fase::Desligado);
        assert!(n.erro().is_empty());
    }
}
