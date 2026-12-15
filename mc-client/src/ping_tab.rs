//! Ping dos jogadores no TAB em servidores que escondem a latência.
//!
//! O `S38` (lista de jogadores) leva o ping de cada um, mas há servidores que mandam 0 para todos e só mostram o
//! ping pelo comando `/ping <nick>`. Com o TAB aberto, este módulo pergunta por um jogador de cada vez, devagar (um
//! comando a cada [`INTERVALO`] ticks, para não parecer spam), guarda a resposta e deixa o chat sem as linhas dessas
//! consultas. Uma resposta vale [`VALIDADE`] ticks antes de ser perguntada de novo; o último valor conhecido
//! continua aparecendo.

use std::collections::HashMap;

/// Ticks entre duas consultas (1,5 s).
pub const INTERVALO: u64 = 30;
/// Ticks em que uma resposta é considerada nova (1 minuto).
pub const VALIDADE: u64 = 1200;
/// Ticks de espera pela resposta de uma consulta (2 s).
pub const ESPERA: u64 = 40;
/// Ticks sem perguntar de novo por um nick que não teve resposta com ping (5 minutos).
const SEM_RESPOSTA: u64 = 6000;

#[derive(Debug, Default)]
pub struct PingTab {
    /// Nick em minúsculas -> (ping em ms, tick da resposta).
    conhecidos: HashMap<String, (i32, u64)>,
    /// Nick em minúsculas -> tick em que a consulta ficou sem ping.
    sem_resposta: HashMap<String, u64>,
    /// Consulta em andamento: nick (como foi mandado) e o tick do envio.
    pendente: Option<(String, u64)>,
    ultimo_envio: Option<u64>,
}

/// Nick de jogador de verdade (3 a 16 letras, números ou `_`): só esses entram no comando.
fn nick_valido(nick: &str) -> bool {
    (3..=16).contains(&nick.len()) && nick.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// O primeiro número seguido de "ms" no texto ("45ms", "45 ms"), colado em nada que seja letra ou número antes.
fn ping_no_texto(texto: &str) -> Option<i32> {
    let b = texto.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
            let ini = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let mut j = i;
            if j < b.len() && b[j] == b' ' {
                j += 1;
            }
            let ms = b.len() >= j + 2 && b[j..j + 2].eq_ignore_ascii_case(b"ms") && (b.len() == j + 2 || !b[j + 2].is_ascii_alphanumeric());
            if ms && i - ini <= 5 {
                return texto[ini..i].parse().ok();
            }
        } else {
            i += 1;
        }
    }
    None
}

/// O texto sem os códigos de cor (`§` e o caractere seguinte) que alguns servidores deixam dentro da mensagem.
fn sem_cores(texto: &str) -> String {
    let mut out = String::with_capacity(texto.len());
    let mut chars = texto.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

impl PingTab {
    /// O ping conhecido de um nick (o último, mesmo já velho).
    pub fn ping(&self, nick: &str) -> Option<i32> {
        self.conhecidos.get(&nick.to_ascii_lowercase()).map(|p| p.0)
    }

    /// Chamado a cada tick com o TAB aberto: o comando da próxima consulta, se já é hora de uma. `nicks` na ordem
    /// do TAB; pergunta primeiro por quem nunca teve resposta e depois pela resposta mais velha.
    pub fn proxima<'a>(&mut self, tick: u64, nicks: impl Iterator<Item = &'a str>) -> Option<String> {
        if let Some((nick, t)) = &self.pendente {
            if tick.saturating_sub(*t) <= ESPERA {
                return None;
            }
            self.sem_resposta.insert(nick.to_ascii_lowercase(), tick);
            self.pendente = None;
        }
        if self.ultimo_envio.is_some_and(|t| tick.saturating_sub(t) < INTERVALO) {
            return None;
        }
        let mut escolhido: Option<(&str, u64)> = None;
        for nick in nicks.filter(|n| nick_valido(n)) {
            let chave = nick.to_ascii_lowercase();
            if self.sem_resposta.get(&chave).is_some_and(|t| tick.saturating_sub(*t) < SEM_RESPOSTA) {
                continue;
            }
            // Idade da resposta: quem nunca respondeu conta como a mais velha possível.
            let idade = self.conhecidos.get(&chave).map_or(u64::MAX, |p| tick.saturating_sub(p.1));
            if idade >= VALIDADE && escolhido.is_none_or(|e| idade > e.1) {
                escolhido = Some((nick, idade));
            }
        }
        let (nick, _) = escolhido?;
        self.pendente = Some((nick.to_string(), tick));
        self.ultimo_envio = Some(tick);
        Some(format!("/ping {nick}"))
    }

    /// Uma linha de chat (texto sem formatação). True quando é a resposta da consulta em andamento: a linha não vai
    /// para o chat. Só vale a linha que cita o nick consultado ou a palavra "ping"; com um número em ms ela vira o
    /// ping do nick, sem número (jogador saiu, comando recusado) o nick fica um tempo sem ser perguntado.
    pub fn resposta(&mut self, tick: u64, texto: &str) -> bool {
        let Some((nick, t)) = &self.pendente else { return false };
        if tick.saturating_sub(*t) > ESPERA {
            return false;
        }
        let texto = &sem_cores(texto);
        let baixo = texto.to_ascii_lowercase();
        let chave = nick.to_ascii_lowercase();
        if !baixo.contains(&chave) && !baixo.contains("ping") {
            return false;
        }
        match ping_no_texto(texto) {
            Some(ms) => {
                self.conhecidos.insert(chave, (ms, tick));
            }
            None => {
                self.sem_resposta.insert(chave, tick);
            }
        }
        self.pendente = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_o_ping_em_ms_de_varios_formatos() {
        assert_eq!(ping_no_texto("O ping de Fulano é de 45ms."), Some(45));
        assert_eq!(ping_no_texto("Ping: 120 ms"), Some(120));
        assert_eq!(ping_no_texto("Fulano123 » 7MS"), Some(7));
        assert_eq!(ping_no_texto("Seu ping: 0ms"), Some(0));
        // Número do nick, de hora ou sem "ms" não é ping.
        assert_eq!(ping_no_texto("Fulano123 não está online"), None);
        assert_eq!(ping_no_texto("abc45ms"), None);
        assert_eq!(ping_no_texto("45msg"), None);
        assert_eq!(ping_no_texto("faltam 30 segundos"), None);
    }

    #[test]
    fn consulta_um_por_vez_no_ritmo_e_guarda_a_resposta() {
        let mut p = PingTab::default();
        let nicks = ["Ana_1", "Bob22", "[NPC] Loja", "Ze"];
        // Só nicks de verdade entram, um por vez.
        assert_eq!(p.proxima(100, nicks.iter().copied()).as_deref(), Some("/ping Ana_1"));
        assert_eq!(p.proxima(101, nicks.iter().copied()), None, "espera a resposta");
        assert!(p.resposta(102, "Ping de Ana_1: 38ms"));
        assert_eq!(p.ping("ana_1"), Some(38));
        assert_eq!(p.proxima(110, nicks.iter().copied()), None, "respeita o intervalo entre comandos");
        assert_eq!(p.proxima(100 + INTERVALO, nicks.iter().copied()).as_deref(), Some("/ping Bob22"));
        assert!(p.resposta(100 + INTERVALO + 1, "Bob22 não está online."));
        assert_eq!(p.ping("Bob22"), None);
        // Todos respondidos ou sem resposta: nada a perguntar até a validade vencer; aí volta o mais velho.
        assert_eq!(p.proxima(400, nicks.iter().copied()), None);
        assert_eq!(p.proxima(102 + VALIDADE, nicks.iter().copied()).as_deref(), Some("/ping Ana_1"));
        // Sem resposta nenhuma em 2 s: o nick fica de molho e a fila anda.
        let t = 102 + VALIDADE + ESPERA + 1;
        assert_eq!(p.proxima(t, nicks.iter().copied()), None, "Ana_1 de molho, Bob22 também");
        assert_eq!(p.ping("Ana_1"), Some(38), "o último valor continua valendo para mostrar");
    }

    #[test]
    fn so_esconde_do_chat_a_resposta_da_propria_consulta() {
        let mut p = PingTab::default();
        assert!(!p.resposta(5, "Ping de Ana_1: 38ms"), "sem consulta em andamento o /ping digitado aparece normalmente");
        p.proxima(10, ["Ana_1"].into_iter());
        assert!(!p.resposta(11, "<Bob22> cheguei em 30ms kkk"), "conversa de outro jogador não é a resposta");
        assert_eq!(p.ping("Ana_1"), None);
        assert!(!p.resposta(10 + ESPERA + 1, "Ping de Ana_1: 38ms"), "resposta atrasada demais aparece no chat");
        // A consulta da Ana_1 ficou sem resposta (ela fica de molho); a próxima é de outro jogador.
        assert_eq!(p.proxima(200, ["Ana_1", "Bia_2"].into_iter()).as_deref(), Some("/ping Bia_2"));
        assert!(p.resposta(201, "Seu ping é de 41 ms"), "resposta sem o nick, mas com a palavra ping");
        assert_eq!(p.ping("Bia_2"), Some(41));
        // Códigos de cor no meio do texto não atrapalham.
        assert_eq!(p.proxima(201 + VALIDADE, ["Bia_2"].into_iter()).as_deref(), Some("/ping Bia_2"));
        assert!(p.resposta(202 + VALIDADE, "§aPing de §fBia_2§a: §f52§ams"));
        assert_eq!(p.ping("Bia_2"), Some(52));
    }
}
