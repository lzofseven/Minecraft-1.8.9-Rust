//! Renovação da sessão com o jogo aberto: desligada nesta versão aberta.
//!
//! A versão privada renova o arquivo de sessão de um lançador próprio. Aqui as funções mantêm a mesma interface,
//! mas não renovam nada: o token usado é o que o jogo recebeu ao abrir (login pela tela de conta ou `--session`).
//! Se a Mojang recusar o token, a tela de erro do join aparece normalmente.

use std::sync::mpsc;

use crate::auth::Session;

/// Por que a sessão não renovou.
#[derive(Debug, Clone, PartialEq)]
pub enum Falha {
    /// Só entrando de novo resolve.
    Revogada(String),
    /// Rede ou serviço fora do ar.
    Rede(String),
}

impl std::fmt::Display for Falha {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Falha::Revogada(m) => write!(f, "Sua sessão Microsoft precisa de um login novo ({m}). Entrar de novo na conta: menu principal, botão \"Conta\"."),
            Falha::Rede(m) => write!(f, "Não deu para falar com a sessão Microsoft agora ({m}). Clique em \"Reconectar\" para tentar de novo."),
        }
    }
}

impl std::error::Error for Falha {}

/// O que o login de novo avisa ao jogo (nunca emitido nesta versão).
pub enum Evento {
    Codigo { url: String, codigo: String, abriu: bool, copiou: bool },
    Pronto(Result<Session, String>),
}

pub fn renovada() -> Option<Session> {
    None
}

pub fn cancelar_login() {}

pub fn precisa_entrar() -> bool {
    false
}

pub fn para_join(s: &Session) -> Result<Session, Falha> {
    Ok(s.clone())
}

pub fn apos_recusa(_s: &Session) -> Result<Session, Falha> {
    Err(Falha::Revogada("renovação automática desligada nesta versão".into()))
}

pub fn apos_expulsao(s: &Session) -> Result<Session, Falha> {
    apos_recusa(s)
}

/// Motivo de expulsão no login que é sessão velha (o servidor não achou o join na Mojang).
pub fn expulso_por_sessao(motivo: &str) -> bool {
    let m = motivo.to_ascii_lowercase();
    ["failed to verify username", "invalid session", "bad login", "not authenticated with minecraft.net"].iter().any(|k| m.contains(k))
}

pub fn vigiar(_s: &Session) {}

pub fn entrar_de_novo(_s: &Session) -> Option<mpsc::Receiver<Evento>> {
    None
}
