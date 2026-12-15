//! Login online: sessão Microsoft/Mojang + resposta de criptografia.

use num_bigint::BigInt;
use rand::RngCore;
use rsa::{pkcs8::DecodePublicKey, Pkcs1v15Encrypt, RsaPublicKey};
use sha1::{Digest, Sha1};

use mc_protocol::{Reader, WriteExt};

use crate::net::BoxErr;

#[derive(Clone)]
pub struct Session {
    pub name: String,
    /// UUID sem hífens.
    pub uuid: String,
    pub access_token: String,
    /// O `auth.json` de onde veio: com ele a sessão se renova sozinha (`sessao`).
    pub source: Option<std::path::PathBuf>,
}

impl std::fmt::Debug for Session {
    /// Sem o token.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session").field("name", &self.name).field("uuid", &self.uuid).field("source", &self.source).finish_non_exhaustive()
    }
}

impl PartialEq for Session {
    fn eq(&self, o: &Self) -> bool {
        self.name == o.name && self.uuid == o.uuid && self.access_token == o.access_token && self.source == o.source
    }
}

impl Session {
    /// Lê a sessão salva pelo launcher do lzofseven (auth.json).
    pub fn load(path: &str) -> Result<Self, BoxErr> {
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
        let field = |k: &str| {
            v[k].as_str().map(str::to_string).ok_or_else(|| format!("campo '{k}' ausente em {path}"))
        };
        Ok(Self { name: field("name")?, uuid: field("uuid")?, access_token: field("access_token")?, source: Some(std::path::PathBuf::from(path)) })
    }
}

/// Hash do servidor no formato do Minecraft (SHA-1 como inteiro com sinal, em hex).
pub fn server_hash(server_id: &str, secret: &[u8], public_key_der: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(server_id.as_bytes());
    h.update(secret);
    h.update(public_key_der);
    BigInt::from_signed_bytes_be(&h.finalize()).to_str_radix(16)
}

pub struct EncryptionReply {
    pub packet: Vec<u8>,
    pub secret: [u8; 16],
    pub hash: String,
}

/// Processa o Encryption Request (0x01) e monta o Encryption Response.
pub fn answer_encryption_request(body: &[u8]) -> Result<EncryptionReply, BoxErr> {
    let mut r = Reader::new(body);
    let server_id = r.string()?;
    let key_len = r.varint()? as usize;
    let key_der = r.bytes(key_len)?.to_vec();
    let tok_len = r.varint()? as usize;
    let token = r.bytes(tok_len)?.to_vec();

    let key = RsaPublicKey::from_public_key_der(&key_der)?;
    let mut secret = [0u8; 16];
    let mut rng = rand::thread_rng();
    rng.fill_bytes(&mut secret);

    let enc_secret = key.encrypt(&mut rng, Pkcs1v15Encrypt, &secret)?;
    let enc_token = key.encrypt(&mut rng, Pkcs1v15Encrypt, &token)?;

    let mut packet = Vec::new();
    packet.put_varint(0x01);
    packet.put_varint(enc_secret.len() as i32);
    packet.extend_from_slice(&enc_secret);
    packet.put_varint(enc_token.len() as i32);
    packet.extend_from_slice(&enc_token);

    Ok(EncryptionReply { hash: server_hash(&server_id, &secret, &key_der), packet, secret })
}

/// Registra o join na sessão da Mojang (bloqueante). Renova a sessão antes se o token estiver no fim e, se a Mojang
/// recusar, renova à força e tenta mais uma vez: com o jogo aberto há dias, o join continua passando.
pub fn session_join(s: &Session, hash: &str) -> Result<(), BoxErr> {
    join_renovando(s, hash, &|s: &Session| crate::sessao::para_join(s), &|s: &Session| crate::sessao::apos_recusa(s), &join_mojang)
}

/// `session_join` com as peças trocáveis (testes).
fn join_renovando(
    s: &Session,
    hash: &str,
    para_join: &dyn Fn(&Session) -> Result<Session, crate::sessao::Falha>,
    apos_recusa: &dyn Fn(&Session) -> Result<Session, crate::sessao::Falha>,
    join: &dyn Fn(&Session, &str) -> Result<(), JoinErro>,
) -> Result<(), BoxErr> {
    let s = para_join(s)?;
    match join(&s, hash) {
        Ok(()) => Ok(()),
        Err(JoinErro::Recusado(401 | 403)) if s.source.is_some() => {
            let nova = apos_recusa(&s)?;
            join(&nova, hash).map_err(|e| e.mensagem(true).into())
        }
        Err(e) => Err(e.mensagem(s.source.is_some()).into()),
    }
}

#[derive(Debug, PartialEq)]
enum JoinErro {
    Recusado(u16),
    Rede(String),
}

impl JoinErro {
    fn mensagem(&self, renovavel: bool) -> String {
        match self {
            JoinErro::Recusado(code) if renovavel => format!("a Mojang recusou a sessão mesmo renovada (HTTP {code}); clique em \"Reconectar\""),
            JoinErro::Recusado(code) => format!("sessão Mojang recusou o join (HTTP {code}); entre de novo na conta (Microsoft) para renovar a sessão"),
            JoinErro::Rede(e) => format!("sem resposta da sessão da Mojang ({e})"),
        }
    }
}

fn join_mojang(s: &Session, hash: &str) -> Result<(), JoinErro> {
    let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(15)).build();
    let res = agent.post("https://sessionserver.mojang.com/session/minecraft/join").send_json(serde_json::json!({
        "accessToken": s.access_token,
        "selectedProfile": s.uuid,
        "serverId": hash,
    }));
    match res {
        Ok(_) => Ok(()),
        Err(ureq::Error::Status(code, _)) => Err(JoinErro::Recusado(code)),
        Err(ureq::Error::Transport(t)) => Err(JoinErro::Rede(t.kind().to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vetores conhecidos da wiki.vg (hash de login do Minecraft).
    fn sessao(token: &str, source: bool) -> Session {
        Session { name: "Lohan".into(), uuid: "u".into(), access_token: token.into(), source: source.then(|| "/x/auth.json".into()) }
    }

    /// Join falso: recusa o token "velho", aceita os outros; conta as chamadas.
    fn join_falso(chamadas: &std::cell::RefCell<Vec<String>>) -> impl Fn(&Session, &str) -> Result<(), JoinErro> + '_ {
        move |s, _| {
            chamadas.borrow_mut().push(s.access_token.clone());
            if s.access_token == "velho" { Err(JoinErro::Recusado(403)) } else { Ok(()) }
        }
    }

    #[test]
    fn join_recusado_renova_e_tenta_de_novo() {
        let chamadas = Default::default();
        let r = join_renovando(&sessao("velho", true), "h", &|s| Ok(s.clone()), &|_| Ok(sessao("novo", true)), &join_falso(&chamadas));
        assert!(r.is_ok());
        assert_eq!(*chamadas.borrow(), ["velho", "novo"]);
    }

    #[test]
    fn join_sem_arquivo_nao_renova() {
        let chamadas = Default::default();
        let renovou = std::cell::Cell::new(false);
        let r = join_renovando(&sessao("velho", false), "h", &|s| Ok(s.clone()), &|_| {
            renovou.set(true);
            Ok(sessao("novo", false))
        }, &join_falso(&chamadas));
        let e = r.unwrap_err().to_string();
        assert!(!renovou.get());
        assert!(e.contains("entre de novo") && !e.contains("velho"), "{e}");
        assert!(!e.contains("1.21.11"), "a mensagem antiga mandava rodar outro comando: {e}");
    }

    #[test]
    fn join_recusado_de_novo_vira_mensagem_e_renovacao_revogada_tambem() {
        let chamadas = Default::default();
        let e = join_renovando(&sessao("velho", true), "h", &|s| Ok(s.clone()), &|_| Ok(sessao("velho", true)), &join_falso(&chamadas)).unwrap_err().to_string();
        assert!(e.contains("Reconectar"), "{e}");
        assert_eq!(chamadas.borrow().len(), 2, "só uma nova tentativa");
        let chamadas = Default::default();
        let e = join_renovando(&sessao("velho", true), "h", &|s| Ok(s.clone()), &|_| Err(crate::sessao::Falha::Revogada("x".into())), &join_falso(&chamadas)).unwrap_err().to_string();
        assert!(e.contains("Entrar de novo na conta"), "{e}");
        // A renovação antes do join que falha por rede não chega a tentar o join.
        let chamadas = Default::default();
        let e = join_renovando(&sessao("velho", true), "h", &|_| Err(crate::sessao::Falha::Rede("Dns".into())), &|_| unreachable!(), &join_falso(&chamadas)).unwrap_err().to_string();
        assert!(e.contains("Reconectar") && chamadas.borrow().is_empty(), "{e}");
    }

    #[test]
    fn known_hashes() {
        let h = |s: &str| {
            let mut x = Sha1::new();
            x.update(s.as_bytes());
            BigInt::from_signed_bytes_be(&x.finalize()).to_str_radix(16)
        };
        assert_eq!(h("Notch"), "4ed1f46bbe04bc756bcb17c0c7ce3e4632f06a48");
        assert_eq!(h("jeb_"), "-7c9d5b0044c130109a5d7b5fb5c317c02b4e28c1");
        assert_eq!(h("simon"), "88e16a1019277b15d58faf0541e11910eb756f6");
    }
}
