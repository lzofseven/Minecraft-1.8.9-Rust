//! Ficha do jogador da busca do Mush Overlay: a resposta inteira da API (`/player/<nick ou UUID>`) vira textos
//! prontos (`Perfil`) uma vez, na thread da API. Lógica pura, sem desenho nem rede.
//!
//! Cada chave de `response.stats.<seção>` é rotulada por tabelas (`SECOES`, `STATS`): modo pelo prefixo mais longo,
//! subdivisão opcional (solo, duplas, diárias...) e a estatística pelo sufixo exato. O que não casa vira um rótulo
//! humanizado no cartão "Outros", para nada sumir se a API ganhar chaves novas.

use std::fmt::Write as _;

use serde_json::{Map, Value};

use crate::datas;
use crate::mush_jogos::{self as jogos, Jogo};

/// Como o número de uma estatística é mostrado. A unidade fica só aqui (uma linha da `STATS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Formato {
    Inteiro,
    /// Razão que a API manda vezes 100 (fkdr 319 = 3,19).
    Razao100,
    Segundos,
    /// Centésimos de segundo (Bridge Practice; unidade ainda não confirmada, ver `tempo_ponte`).
    Centesimos,
    /// Selo do nível (`{"format": "&9[87✵]"}`).
    Selo,
    /// Liga do ranking (`{"name": "Prata", "symbol": "I✶", "hex_color": "#aaaaaa"}`).
    Ranking,
    /// Valor de um mês (`_AAAA-MM`), que vai para o cartão de histórico.
    Temporada,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tipo {
    Stats,
    /// `play_time`: um cartão por jogo, tudo em segundos.
    Tempo,
    /// `missions`: o cartão é o jogo e a linha junta o período com o valor.
    Missoes,
    /// `general`: um cartão só, "Eventos".
    Eventos,
}

/// Uma seção de `response.stats`.
pub struct SecaoDef {
    pub chave: &'static str,
    /// Vazio: o nome do jogo do overlay da seção (`Jogo.nome`).
    titulo: &'static str,
    /// (prefixo sem o `_`, nome); em Duels somam-se os modos de `jogos::duelos()`.
    modos: &'static [(&'static str, &'static str)],
    subs: &'static [(&'static str, &'static str)],
    tipo: Tipo,
    /// Destaques das seções sem jogo no overlay: (chave, rótulo).
    /// (chave, rótulo, legenda).
    destaques: &'static [(&'static str, &'static str, &'static str)],
}

const fn secao(chave: &'static str, titulo: &'static str, modos: &'static [(&'static str, &'static str)], subs: &'static [(&'static str, &'static str)], tipo: Tipo) -> SecaoDef {
    SecaoDef { chave, titulo, modos, subs, tipo, destaques: &[] }
}

const SOLO_DUPLAS: &[(&str, &str)] = &[("solo", "Solo"), ("doubles", "Duplas")];

/// As seções na ordem do trilho (a do jogo detectado vai para o topo na hora de mostrar).
pub static SECOES: &[SecaoDef] = &[
    secao("bedwars", "", &[("solo", "Solo"), ("doubles", "Duplas"), ("3v3v3v3", "3v3v3v3"), ("4v4v4v4", "4v4v4v4"), ("4v4", "4v4"), ("1v1", "1v1"), ("mega", "Mega")], &[], Tipo::Stats),
    // Os modos da tabela do overlay entram por `jogos::duelos()`; aqui só os que o overlay não tem.
    secao("duels", "Duels", &[("bridge", "Ponte"), ("pearl_fight", "Pearl Fight"), ("uhc", "UHC"), ("combo", "Combo"), ("gapple", "Gapple"), ("hgsim", "HG Simulator"), ("lava", "Lava")], SOLO_DUPLAS, Tipo::Stats),
    secao(
        "pvp",
        "PvP",
        &[
            ("arena", "Arena"),
            ("fps", "FPS"),
            ("mlg", "MLG"),
            ("challenges_easy", "Desafios · Fácil"),
            ("challenges_medium", "Desafios · Médio"),
            ("challenges_hard", "Desafios · Difícil"),
            ("challenges_extreme", "Desafios · Extremo"),
            ("challenges_drops", "Desafios · Drops"),
            ("challenges_varying", "Desafios · Variado"),
        ],
        &[],
        Tipo::Stats,
    ),
    secao("skywars_r1", "", &[], &[], Tipo::Stats),
    secao("hungergames", "", &[("mode_doublekit", "Double Kit"), ("mode_event", "Evento"), ("doublekit", "Double Kit"), ("minimush", "Minimush")], &[], Tipo::Stats),
    secao("buildbattle", "", &[("solo", "Solo")], &[], Tipo::Stats),
    secao(
        "party",
        "",
        &[
            ("block_party", "Block Party"),
            ("fisherman", "Pescador"),
            ("kangaroo_race", "Corrida de canguru"),
            ("lava", "Lava"),
            ("mlg_sumo", "MLG Sumô"),
            ("oitc", "OITC"),
            ("race", "Corrida"),
            ("stomper", "Stomper"),
            ("tnt_run", "TNT Run"),
        ],
        &[],
        Tipo::Stats,
    ),
    secao("nascomandou", "", &[], &[], Tipo::Stats),
    secao("murder", "", &[], &[], Tipo::Stats),
    secao("quickbuilders", "", &[], &[], Tipo::Stats),
    secao("seek", "", &[], &[], Tipo::Stats),
    secao("blockparty", "", &[], &[], Tipo::Stats),
    secao("ctf", "", &[], &[], Tipo::Stats),
    SecaoDef {
        destaques: &[("extra_short_best_time", "RECORDE", "extra curta"), ("extra_short_bridges", "PONTES", "extra curta"), ("extra_short_bridge_attempts", "TENTATIVAS", "extra curta")],
        ..secao("bridgepractice", "Bridge Practice", &[("extra_short", "Extra curta"), ("infinite", "Infinita")], &[], Tipo::Stats)
    },
    SecaoDef {
        destaques: &[("completed", "CONCLUÍDAS", "no total"), ("given", "RECEBIDAS", "no total"), ("daily_completed", "DIÁRIAS", "concluídas"), ("weekly_completed", "SEMANAIS", "concluídas")],
        ..secao(
            "missions",
            "Missões",
            &[
                ("bedwars", "Bed Wars"),
                ("duels", "Duels"),
                ("skywars", "SkyWars"),
                ("buildbattle", "Build Battle"),
                ("lobby_anniteams", "Lobby · Anniteams"),
                ("lobby", "Lobby"),
                ("nascomandou", "Na Mush Mandou"),
                ("anniteams", "Anniteams"),
            ],
            &[("daily", "Diárias"), ("weekly", "Semanais"), ("christmas", "Natal"), ("halloween", "Halloween")],
            Tipo::Missoes,
        )
    },
    secao("play_time", "Tempo de jogo", &[], &[], Tipo::Tempo),
    secao("general", "Eventos", &[], &[], Tipo::Eventos),
];

/// (sufixo exato, rótulo, formato). A ordem da tabela é a ordem das linhas no cartão.
const STATS: &[(&str, &str, Formato)] = &[
    ("level", "Nível", Formato::Inteiro),
    ("level_badge", "Nível", Formato::Selo),
    ("xp", "XP", Formato::Inteiro),
    ("free_xp", "XP livre", Formato::Inteiro),
    ("fkdr", "FKDR", Formato::Razao100),
    ("kd", "K/D", Formato::Razao100),
    ("wins", "Vitórias", Formato::Inteiro),
    ("losses", "Derrotas", Formato::Inteiro),
    ("games_played", "Partidas", Formato::Inteiro),
    ("played", "Partidas", Formato::Inteiro),
    ("plays", "Partidas", Formato::Inteiro),
    ("final_kills", "Abates finais", Formato::Inteiro),
    ("final_deaths", "Mortes finais", Formato::Inteiro),
    ("final_assists", "Assistências finais", Formato::Inteiro),
    ("kills", "Abates", Formato::Inteiro),
    ("deaths", "Mortes", Formato::Inteiro),
    ("assists", "Assistências", Formato::Inteiro),
    ("beds_broken", "Camas quebradas", Formato::Inteiro),
    ("beds_lost", "Camas perdidas", Formato::Inteiro),
    ("winstreak", "Sequência atual", Formato::Inteiro),
    ("max_winstreak", "Maior sequência", Formato::Inteiro),
    ("killstreak", "Sequência de abates", Formato::Inteiro),
    ("max_killstreak", "Recorde de abates", Formato::Inteiro),
    ("points", "Pontos", Formato::Inteiro),
    ("first_place", "1º lugar", Formato::Inteiro),
    ("second_place", "2º lugar", Formato::Inteiro),
    ("third_place", "3º lugar", Formato::Inteiro),
    ("placed", "Pódios", Formato::Inteiro),
    ("stars", "Estrelas", Formato::Inteiro),
    ("votes", "Votos", Formato::Inteiro),
    ("coins", "Moedas", Formato::Inteiro),
    ("christmas_coins", "Moedas de Natal", Formato::Inteiro),
    ("halloween_coins", "Moedas de Halloween", Formato::Inteiro),
    ("hits", "Acertos", Formato::Inteiro),
    ("misses", "Erros", Formato::Inteiro),
    ("total_play_time", "Tempo total", Formato::Segundos),
    ("max_play_time", "Maior tempo", Formato::Segundos),
    ("total_damage_taken", "Dano recebido", Formato::Inteiro),
    ("max_damage_taken", "Maior dano recebido", Formato::Inteiro),
    ("total_soups_used", "Sopas usadas", Formato::Inteiro),
    ("best_time", "Melhor tempo", Formato::Centesimos),
    ("total_time", "Tempo total", Formato::Centesimos),
    ("bridge_attempts", "Tentativas", Formato::Inteiro),
    ("attempts", "Tentativas", Formato::Inteiro),
    ("bridges", "Pontes concluídas", Formato::Inteiro),
    ("returns", "Devoluções", Formato::Inteiro),
    ("rounds", "Rodadas", Formato::Inteiro),
    ("killed_murderer", "Pegou o assassino", Formato::Inteiro),
    ("perfect_builds", "Construções perfeitas", Formato::Inteiro),
    ("given", "Recebidas", Formato::Inteiro),
    ("completed", "Concluídas", Formato::Inteiro),
    ("completed_all", "Dias com todas concluídas", Formato::Inteiro),
    ("credits_given", "Créditos", Formato::Inteiro),
    ("exp", "XP", Formato::Temporada),
    ("rank", "Posição", Formato::Temporada),
    ("ranking", "Ranking", Formato::Ranking),
];

/// `streak_N` (MLG): "Sequência de N".
const SEQUENCIA_DE: &str = "streak_";

/// Razões calculadas quando o grupo tem as duas pontas: (numerador, denominador, rótulo, faixas de cor, a razão ×100
/// da API que ela substitui).
const RAZOES: &[(&str, &str, &str, [f64; 6], &str)] = &[
    ("final_kills", "final_deaths", "FKDR", jogos::RAZAO_FINAL, "fkdr"),
    ("kills", "deaths", "K/D", jogos::RAZAO_KD, "kd"),
    ("wins", "losses", "W/L", jogos::RAZAO_WL, ""),
    ("beds_broken", "beds_lost", "Camas Q/P", jogos::RAZAO_WL, ""),
];

/// Nomes dos jogos no `play_time` que não são uma seção com o mesmo nome.
const JOGOS_TEMPO: &[(&str, &str)] = &[("skywars", "skywars_r1"), ("place", "")];
/// Modos que só aparecem no `play_time` (contados em segundos, sem stats próprias).
const MODOS_TEMPO: &[(&str, &str)] = &[
    ("challenges", "Desafios"),
    ("lava", "Lava"),
    ("4s", "4s"),
    ("pillars", "Pilares"),
    ("soup_simulator", "Sopa · Simulador"),
    ("game_end", "Fim da partida"),
    ("game_select", "Escolha do jogo"),
    ("main", "Principal"),
    ("build", "Build"),
    ("1v1", "1v1"),
];
const MESES: [&str; 12] = ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];

/// Onde uma chave vai parar na ficha.
#[derive(Clone, Debug, PartialEq)]
pub struct Rotulo {
    /// Título do cartão (o modo, com o ano quando o ano vem no meio da chave).
    pub modo: String,
    pub sub: Option<String>,
    /// Rótulo da linha.
    pub stat: String,
    pub fmt: Formato,
    /// Nenhuma tabela conhece a chave: rótulo humanizado, cartão "Outros".
    pub desconhecida: bool,
    /// O sufixo da `STATS` (para as razões calculadas); vazio quando não casou.
    pub sufixo: &'static str,
    /// Ordem do cartão: 0 = Geral, depois os modos na ordem da tabela, `u16::MAX` = Outros.
    pub ordem: u16,
    /// `_AAAA-MM`: ano e mês.
    pub periodo: Option<(i64, u8)>,
}

/// A data na chave: `_AAAA` (no fim ou no meio) ou `_AAAA-MM` (no fim). Devolve a chave sem ela, o ano, o mês e se o
/// ano estava no meio.
fn tirar_data(chave: &str) -> (String, Option<i64>, Option<u8>, bool) {
    let partes: Vec<&str> = chave.split('_').collect();
    for (i, p) in partes.iter().enumerate() {
        let (ano, mes) = match p.split_once('-') {
            Some((a, m)) if i == partes.len() - 1 && m.len() == 2 => (a, m.parse::<u8>().ok().filter(|m| (1..=12).contains(m))),
            Some(_) => continue,
            None => (*p, None),
        };
        if i == 0 || ano.len() != 4 || !ano.bytes().all(|b| b.is_ascii_digit()) || (p.contains('-') && mes.is_none()) {
            continue;
        }
        let Ok(a) = ano.parse::<i64>() else { continue };
        if !(2000..2100).contains(&a) {
            continue;
        }
        let resto: Vec<&str> = partes.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, s)| *s).collect();
        return (resto.join("_"), Some(a), mes, i < partes.len() - 1);
    }
    (chave.to_string(), None, None, false)
}

/// "_ vira espaço, inicial maiúscula".
pub fn humanizar(s: &str) -> String {
    let t = s.replace('_', " ");
    let mut c = t.chars();
    c.next().map(|p| p.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Cada palavra com inicial maiúscula (nome da medalha).
fn titulo_palavras(s: &str) -> String {
    s.split('_').filter(|w| !w.is_empty()).map(humanizar).collect::<Vec<_>>().join(" ")
}

/// O sufixo exato da `STATS` (ou `streak_N`).
fn estatistica(s: &str) -> Option<(&'static str, String, Formato)> {
    if let Some((suf, rot, fmt)) = STATS.iter().find(|(suf, _, _)| *suf == s) {
        return Some((suf, rot.to_string(), *fmt));
    }
    let n = s.strip_prefix(SEQUENCIA_DE).filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))?;
    Some((SEQUENCIA_DE, format!("Sequência de {n}"), Formato::Inteiro))
}

/// Os modos da seção (os de Duels incluem a tabela do overlay), do prefixo mais longo ao mais curto.
fn modos(def: &SecaoDef) -> Vec<(&'static str, &'static str)> {
    let mut m: Vec<(&'static str, &'static str)> = def.modos.to_vec();
    if def.chave == "duels" {
        m.extend(jogos::duelos().map(|j| (j.prefixo.trim_end_matches('_'), j.nome)));
    }
    m.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));
    m
}

/// Ordem do modo na tabela (o Geral é 0): os de `jogos::duelos()` vêm antes dos extras.
fn ordem_modo(def: &SecaoDef, prefixo: &str) -> u16 {
    let base: Vec<&str> = if def.chave == "duels" { jogos::duelos().map(|j| j.prefixo.trim_end_matches('_')).chain(def.modos.iter().map(|m| m.0)).collect() } else { def.modos.iter().map(|m| m.0).collect() };
    base.iter().position(|p| *p == prefixo).map_or(u16::MAX - 1, |i| i as u16 + 1)
}

/// `s` sem o `prefixo_` do começo.
fn depois<'a>(s: &'a str, prefixo: &str) -> Option<&'a str> {
    s.strip_prefix(prefixo)?.strip_prefix('_')
}

/// A estatística depois de um subprefixo opcional (solo, duplas, diárias...), pelo subprefixo mais longo.
fn casar(def: &SecaoDef, resto: &str) -> Option<(Option<&'static str>, (&'static str, String, Formato))> {
    let mut subs: Vec<&(&str, &str)> = def.subs.iter().collect();
    subs.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));
    for (p, nome) in subs {
        if let Some(st) = depois(resto, p).and_then(estatistica) {
            return Some((Some(*nome), st));
        }
    }
    estatistica(resto).map(|st| (None, st))
}

/// Onde a chave `chave` da seção `def` vai parar (modo, subdivisão, rótulo e formato).
pub fn rotular(def: &SecaoDef, chave: &str) -> Rotulo {
    if def.tipo == Tipo::Tempo {
        return rotular_tempo(chave);
    }
    let (base, ano, mes, ano_no_meio) = tirar_data(chave);
    let geral = if def.tipo == Tipo::Eventos { "Eventos" } else { "Geral" };
    let achado = modos(def)
        .into_iter()
        .find_map(|(p, nome)| depois(&base, p).and_then(|r| casar(def, r)).map(|c| (nome, ordem_modo(def, p), c)))
        .or_else(|| casar(def, &base).map(|c| (geral, 0, c)));
    let Some((modo, ordem, (sub, (sufixo, mut stat, fmt)))) = achado else {
        return Rotulo { modo: "Outros".into(), sub: None, stat: humanizar(chave), fmt: Formato::Inteiro, desconhecida: true, sufixo: "", ordem: u16::MAX, periodo: None };
    };
    let mut modo = modo.to_string();
    let mut sub = sub.map(str::to_string);
    match (ano, mes) {
        (Some(a), Some(m)) => return Rotulo { modo, sub, stat, fmt, desconhecida: false, sufixo, ordem, periodo: Some((a, m)) },
        (Some(a), None) if ano_no_meio => {
            let _ = write!(sub.as_mut().unwrap_or(&mut modo), " {a}");
        }
        (Some(a), None) => {
            let _ = write!(stat, " {a}");
        }
        _ => {}
    }
    Rotulo { modo, sub, stat, fmt, desconhecida: false, sufixo, ordem, periodo: None }
}

/// `play_time`: o cartão é o jogo ("all" é o total geral; `lobby_*` fica no cartão Lobby) e a linha é o modo,
/// nomeado pela tabela da seção do jogo.
fn rotular_tempo(chave: &str) -> Rotulo {
    let (base, ano, _, _) = tirar_data(chave);
    let linha = |modo: &str, stat: String, ordem: u16, desconhecida: bool| {
        let stat = match ano {
            Some(a) => format!("{stat} {a}"),
            None => stat,
        };
        Rotulo { modo: modo.into(), sub: None, stat, fmt: Formato::Segundos, desconhecida, sufixo: "", ordem, periodo: None }
    };
    if base == "all" {
        return linha("Geral", "Total geral".into(), 0, false);
    }
    if let Some(resto) = base.strip_prefix("lobby").filter(|r| r.is_empty() || r.starts_with('_')) {
        let r = resto.trim_start_matches('_');
        let nome = if r.is_empty() { Some("Total".to_string()) } else { jogo_tempo(r).map(|(jogo, modo, _)| modo.map_or(jogo.clone(), |m| format!("{jogo} · {m}"))).or_else(|| modo_tempo(None, r)) };
        return match nome {
            Some(n) => linha("Lobby", n, LOBBY, false),
            None => linha("Lobby", humanizar(r), LOBBY, true),
        };
    }
    if let Some((jogo, modo, ordem)) = jogo_tempo(&base) {
        return linha(&jogo, modo.unwrap_or_else(|| "Total".into()), ordem, false);
    }
    // Jogo conhecido com um modo que nenhuma tabela tem: o nome humanizado, no cartão do jogo.
    match jogos_tempo().find_map(|(p, _, titulo, ordem)| depois(&base, p).map(|r| (titulo, ordem, r))) {
        Some((titulo, ordem, r)) => linha(&titulo, humanizar(r), ordem, true),
        None => linha("Outros", humanizar(&base), u16::MAX, true),
    }
}

/// Ordem do cartão Lobby no `play_time` (depois dos jogos).
const LOBBY: u16 = u16::MAX - 1;

/// Os jogos do `play_time`, do prefixo mais longo ao mais curto: (prefixo, seção com os nomes dos modos, título do
/// cartão, ordem do cartão).
fn jogos_tempo() -> impl Iterator<Item = (&'static str, Option<&'static SecaoDef>, String, u16)> {
    let ordem = |def: Option<&SecaoDef>| def.and_then(|d| SECOES.iter().position(|x| x.chave == d.chave)).map_or(LOBBY - 1, |i| i as u16 + 1);
    let extras = JOGOS_TEMPO.iter().map(move |(p, sec)| {
        let def = SECOES.iter().find(|d| d.chave == *sec);
        (*p, def, def.map_or_else(|| humanizar(p), titulo_secao), ordem(def))
    });
    let secoes = SECOES.iter().filter(|d| d.tipo == Tipo::Stats).map(move |d| (d.chave, Some(d), titulo_secao(d), ordem(Some(d))));
    let mut todos: Vec<_> = extras.chain(secoes).collect();
    todos.sort_by_key(|(p, ..)| std::cmp::Reverse(p.len()));
    todos.into_iter()
}

/// O jogo, o modo (se houver) e a ordem do cartão de uma chave do `play_time` sem o "lobby_".
fn jogo_tempo(base: &str) -> Option<(String, Option<String>, u16)> {
    for (p, def, titulo, ordem) in jogos_tempo() {
        if base == p {
            return Some((titulo, None, ordem));
        }
        if let Some(m) = depois(base, p).and_then(|r| modo_tempo(def, r)) {
            return Some((titulo, Some(m), ordem));
        }
    }
    None
}

/// O nome do modo `r` pela tabela da seção (com subdivisão: "Bed Fight · Duplas"), pelo `mode_<r>` dela ou pelos
/// modos que só o `play_time` tem.
fn modo_tempo(def: Option<&SecaoDef>, r: &str) -> Option<String> {
    if let Some(def) = def {
        let ms = modos(def);
        let alvo = format!("mode_{r}");
        if let Some((_, nome)) = ms.iter().find(|(p, _)| *p == r || *p == alvo) {
            return Some(nome.to_string());
        }
        for (p, nome) in &ms {
            if let Some((_, sn)) = depois(r, p).and_then(|s| def.subs.iter().find(|(sp, _)| *sp == s)) {
                return Some(format!("{nome} · {sn}"));
            }
        }
    }
    MODOS_TEMPO.iter().find(|(p, _)| *p == r).map(|(_, n)| n.to_string())
}

/// Nomes curtos do trilho de seções (os nomes inteiros não cabem na largura dele).
const CURTOS: &[(&str, &str)] = &[("hungergames", "HG"), ("bridgepractice", "Bridge"), ("nascomandou", "Mush Mandou"), ("ctf", "CTF"), ("quickbuilders", "Quick Builders"), ("seek", "Esconde")];

/// O título no trilho de seções: o curto, se houver, ou o da seção.
fn titulo_trilho(def: &SecaoDef) -> String {
    CURTOS.iter().find(|(k, _)| *k == def.chave).map_or_else(|| titulo_secao(def), |(_, c)| c.to_string())
}

/// O título da seção (cartões do tempo de jogo).
pub fn titulo_secao(def: &SecaoDef) -> String {
    if !def.titulo.is_empty() {
        return def.titulo.to_string();
    }
    jogos::JOGOS.iter().find(|j| j.secao == def.chave && j.prefixo.is_empty()).map_or_else(|| humanizar(def.chave), |j| j.nome.to_string())
}

// ------------------------------------------------------------------------------------------------- formatos

/// Duração em segundos: "44 d", "8 d 4 h", "3 h 20 min", "12 min", "41 s".
pub fn duracao(s: u64) -> String {
    let (d, h, m) = (s / 86_400, s % 86_400 / 3600, s % 3600 / 60);
    match (d, h, m) {
        (0, 0, 0) => format!("{s} s"),
        (0, 0, m) => format!("{m} min"),
        (0, h, 0) => format!("{h} h"),
        (0, h, m) => format!("{h} h {m} min"),
        (d, 0, _) => format!("{d} d"),
        (d, h, _) => format!("{d} d {h} h"),
    }
}

/// Bridge Practice `best_time` / `total_time`: tratados como centésimos de segundo ("5,09 s"). A unidade não está
/// confirmada pela API: conferir com o Lohan antes de publicar (é a única função a mudar).
pub fn tempo_ponte(v: f64) -> String {
    let s = v / 100.0;
    if s >= 60.0 { duracao(s.round() as u64) } else { format!("{} s", jogos::decimal(s, 2)) }
}

fn formatar(fmt: Formato, v: f64) -> String {
    match fmt {
        Formato::Razao100 => jogos::decimal(v / 100.0, 2),
        Formato::Segundos => duracao(v.max(0.0).round() as u64),
        Formato::Centesimos => tempo_ponte(v),
        _ => jogos::milhar(v.round() as i64),
    }
}

/// "#ff55ff" em ARGB opaco.
/// "#ff55ff" em ARGB opaco: só `#` seguido de 6 dígitos hexadecimais.
fn cor_hex(s: &str) -> Option<u32> {
    let h = s.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    u32::from_str_radix(h, 16).ok().map(|c| 0xFF00_0000 | c)
}

/// Número da API (ou texto com número); NaN e infinito não valem.
fn numero(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).filter(|n: &f64| n.is_finite())
}

/// Texto da API para a tela: sem códigos de controle e com no máximo `max` caracteres (a API é dado externo).
fn limpo(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

/// Tamanhos máximos dos textos da API: nick, nomes (rank, medalha, liga) e selos (com os códigos §).
const NICK_MAX: usize = 16;
const NOME_MAX: usize = 32;
const SELO_MAX: usize = 48;

/// Instante da API (ms desde 1970) que faz sentido: depois de 1970 e antes de 2100.
fn instante(v: Option<&Value>) -> Option<i64> {
    v?.as_i64().filter(|ms| (1..crate::datas::MS_2100).contains(ms))
}

// ------------------------------------------------------------------------------------------------- ficha

/// Um número grande no topo da seção.
#[derive(Clone, Debug, PartialEq)]
pub struct Destaque {
    /// Em maiúsculas (`overline`).
    pub rotulo: String,
    /// Com os códigos § da cor da faixa (ou o selo do nível).
    pub valor: String,
    /// Os componentes da razão ("8.820 / 2.758") ou vazio.
    pub legenda: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Linha {
    pub rotulo: String,
    pub valor: String,
    /// Os valores das outras colunas, quando o cartão tem colunas (`Cartao::colunas`).
    pub extras: Vec<String>,
    /// Cor do valor (faixa da razão, cor da liga); 0 = a cor do texto.
    pub cor: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cartao {
    /// Em maiúsculas (`overline`).
    pub titulo: String,
    /// Selo do nível do modo com códigos § (vazio sem selo).
    pub selo: String,
    /// Títulos das colunas de números (missões: recebidas, concluídas, dias completos); vazio = uma coluna só.
    pub colunas: Vec<&'static str>,
    pub linhas: Vec<Linha>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Secao {
    pub chave: &'static str,
    /// O título curto do trilho.
    pub titulo: String,
    /// Quantos cartões, já em texto (o trilho não formata por quadro).
    pub modos: String,
    pub destaques: Vec<Destaque>,
    pub cartoes: Vec<Cartao>,
}

/// A ficha pronta para desenhar.
#[derive(Clone, Debug, PartialEq)]
pub struct Perfil {
    pub nick: String,
    /// A UUID e o nome da conta que a API devolveu.
    pub conta: Option<(u128, String)>,
    pub original: bool,
    pub rank: String,
    pub rank_cor: u32,
    pub online: bool,
    /// `last_login` (ms desde 1970).
    pub visto_ms: Option<i64>,
    /// O "agora" da resposta (ms desde 1970): o "visto há" conta a partir dele.
    pub agora_ms: i64,
    pub desde: String,
    pub amigos: String,
    pub medalhas: String,
    pub secoes: Vec<Secao>,
}

/// O que a API respondeu.
#[derive(Clone, Debug, PartialEq)]
pub enum Resposta {
    Pronto(Perfil),
    /// `{"success":false,"error_code":404}` (ou 400): ninguém usa esse nick.
    NaoExiste,
    /// Outro erro da API, com o detalhe curto.
    Erro(String),
}

/// Cor do rank sem rank: o cinza do membro.
const MEMBRO_COR: u32 = 0xFFAA_AAAA;

/// Monta a ficha a partir da resposta inteira (uma vez, na thread da API).
pub fn montar(v: &Value, agora_ms: i64) -> Resposta {
    if !v.get("success").and_then(Value::as_bool).unwrap_or(false) {
        return match v.get("error_code").and_then(Value::as_i64) {
            Some(400 | 404) => Resposta::NaoExiste,
            Some(c) => Resposta::Erro(format!("erro {c} da API")),
            None => Resposta::Erro("resposta inválida".into()),
        };
    }
    let r = v.get("response").unwrap_or(&Value::Null);
    let acc = r.get("account");
    fn texto<'a>(a: Option<&'a Value>, k: &str) -> Option<&'a str> {
        a?.get(k)?.as_str()
    }
    let conta = acc.and_then(|a| Some((u128::from_str_radix(&a.get("unique_id")?.as_str()?.replace('-', ""), 16).ok()?, limpo(a.get("username")?.as_str()?, NICK_MAX))));
    let original = match texto(acc, "type") {
        Some("premium") => true,
        Some(_) => false,
        // Sem o tipo: UUID versão 3 é a que o servidor gera para conta pirata.
        None => conta.as_ref().is_some_and(|(u, _)| (u >> 76) & 0xF == 4),
    };
    let tag = ["rank_tag", "best_tag"].iter().find_map(|k| r.get(*k).filter(|t| t.get("name").and_then(Value::as_str).is_some_and(|n| !n.is_empty())));
    let (rank, rank_cor) = match tag {
        Some(t) => (limpo(texto(Some(t), "name").unwrap_or_default(), NOME_MAX), texto(Some(t), "color").and_then(cor_hex).unwrap_or(MEMBRO_COR)),
        None => ("Membro".to_string(), MEMBRO_COR),
    };
    let friends = r.get("friends");
    let n = |a: Option<&Value>, k: &str| a.and_then(|a| a.get(k)).and_then(numero).unwrap_or(0.0) as i64;
    let medalhas = r.get("medals").and_then(Value::as_array).map_or(0, Vec::len);
    let mut med = match medalhas {
        0 => "Sem medalhas".to_string(),
        1 => "1 medalha".to_string(),
        m => format!("{m} medalhas"),
    };
    if let Some(m) = r.get("medal").and_then(Value::as_str).filter(|m| !m.is_empty() && medalhas > 0) {
        let _ = write!(med, " · {}", titulo_palavras(&limpo(m, NOME_MAX)));
    }
    let stats = r.get("stats").unwrap_or(&Value::Null);
    let secoes = SECOES.iter().filter_map(|def| stats.get(def.chave).and_then(Value::as_object).and_then(|s| montar_secao(def, s, stats))).collect();
    Resposta::Pronto(Perfil {
        nick: conta.as_ref().map_or_else(String::new, |c| c.1.clone()),
        conta,
        original,
        rank,
        rank_cor,
        online: r.get("connected").and_then(Value::as_bool).unwrap_or(false),
        visto_ms: instante(r.get("last_login")),
        agora_ms,
        desde: instante(r.get("first_login")).map_or_else(String::new, |ms| format!("Desde {}", datas::data_brt(ms))),
        amigos: format!("{}/{} amigos", n(friends, "count"), n(friends, "limit")),
        medalhas: med,
        secoes,
    })
}

/// Um cartão sendo montado.
struct Grupo {
    ordem: (u16, u8),
    titulo: String,
    selo: String,
    /// (sufixo, valor) dos números, para as razões.
    nums: Vec<(&'static str, f64)>,
    /// (ordem, sufixo, linha).
    linhas: Vec<(u16, &'static str, Linha)>,
    /// ((ano, mês), XP, posição) do histórico.
    meses: Vec<((i64, u8), Option<f64>, Option<f64>)>,
    /// Missões por período: (período, ordem, [recebidas, concluídas, dias completos], créditos).
    periodos: Vec<(String, u16, [Option<f64>; 3], Option<f64>)>,
}

/// As colunas dos cartões de missões.
const COLUNAS_MISSOES: [&str; 3] = ["RECEB.", "CONCL.", "DIAS"];

/// Ordem dos períodos das missões: o total, diárias, semanais e os eventos.
fn ordem_periodo(p: &str) -> u16 {
    match p {
        "Total" => 0,
        "Diárias" => 1,
        "Semanais" => 2,
        _ => 3,
    }
}

fn montar_secao(def: &SecaoDef, sec: &Map<String, Value>, stats: &Value) -> Option<Secao> {
    let mut grupos: Vec<Grupo> = Vec::new();
    let mut algum = false;
    for (k, v) in sec {
        let r = rotular(def, k);
        let num = numero(v);
        algum |= num.is_some_and(|n| n != 0.0);
        // A liga do ranking vai para o Geral ("Liga Double Kit"); o mês vai para o histórico do modo.
        let (titulo, ordem) = match (r.fmt, def.tipo) {
            (Formato::Ranking, _) => ("Geral".to_string(), (0, 0)),
            (Formato::Temporada, _) => (format!("{} · histórico", r.modo), (r.ordem, 9)),
            (_, Tipo::Stats) => (r.sub.as_ref().map_or_else(|| r.modo.clone(), |s| format!("{} · {s}", r.modo)), (r.ordem, if r.sub.is_some() { 1 } else { 0 })),
            _ => (r.modo.clone(), (r.ordem, 0)),
        };
        let i = match grupos.iter().position(|g| g.titulo == titulo) {
            Some(i) => i,
            None => {
                grupos.push(Grupo { ordem, titulo, selo: String::new(), nums: Vec::new(), linhas: Vec::new(), meses: Vec::new(), periodos: Vec::new() });
                grupos.len() - 1
            }
        };
        let g = &mut grupos[i];
        let ordem_stat = STATS.iter().position(|s| s.0 == r.sufixo).map_or(500, |p| p as u16 + 10);
        let rotulo = r.stat.clone();
        match r.fmt {
            Formato::Selo => {
                if let Some(f) = v.get("format").and_then(Value::as_str) {
                    g.selo = limpo(f, SELO_MAX).replace('&', "§");
                }
            }
            Formato::Ranking => {
                let nome = limpo(&[v.get("name"), v.get("symbol")].iter().filter_map(|x| x.and_then(Value::as_str)).collect::<Vec<_>>().join(" "), NOME_MAX);
                let cor = v.get("hex_color").and_then(Value::as_str).and_then(cor_hex).unwrap_or(0);
                g.linhas.push((ordem_stat, r.sufixo, Linha { rotulo: format!("Liga {}", r.modo), valor: nome, extras: Vec::new(), cor }));
            }
            Formato::Temporada => {
                let Some(p) = r.periodo else { continue };
                let j = match g.meses.iter().position(|m| m.0 == p) {
                    Some(j) => j,
                    None => {
                        g.meses.push((p, None, None));
                        g.meses.len() - 1
                    }
                };
                if r.sufixo == "rank" {
                    g.meses[j].2 = num;
                } else {
                    g.meses[j].1 = num;
                }
            }
            fmt => {
                let Some(n) = num else { continue };
                g.nums.push((r.sufixo, n));
                // Missões: uma linha por período, uma coluna por número.
                if def.tipo == Tipo::Missoes {
                    let periodo = r.sub.clone().unwrap_or_else(|| "Total".into());
                    let j = match g.periodos.iter().position(|p| p.0 == periodo) {
                        Some(j) => j,
                        None => {
                            let o = ordem_periodo(&periodo);
                            g.periodos.push((periodo, o, [None; 3], None));
                            g.periodos.len() - 1
                        }
                    };
                    match r.sufixo {
                        "given" => g.periodos[j].2[0] = Some(n),
                        "completed" => g.periodos[j].2[1] = Some(n),
                        "completed_all" => g.periodos[j].2[2] = Some(n),
                        _ => g.periodos[j].3 = Some(n),
                    }
                    continue;
                }
                // Tempo e eventos zerados não dizem nada.
                if matches!(def.tipo, Tipo::Tempo | Tipo::Eventos) && n == 0.0 {
                    continue;
                }
                let ordem = if def.tipo == Tipo::Tempo { if rotulo.starts_with("Total") { 0 } else { u16::MAX - (n.min(65_000.0 * 3600.0) / 3600.0) as u16 } } else { ordem_stat };
                g.linhas.push((ordem, r.sufixo, Linha { rotulo, valor: formatar(fmt, n), extras: Vec::new(), cor: 0 }));
            }
        }
    }
    if !algum {
        return None;
    }
    let mut cartoes: Vec<(u16, u8, Cartao)> = Vec::new();
    for mut g in grupos {
        let val = |s: &str| g.nums.iter().find(|n| n.0 == s).map(|n| n.1);
        let mut extra = Vec::new();
        for (i, (a, b, rot, faixas, api)) in RAZOES.iter().enumerate() {
            let (Some(x), Some(y)) = (val(a), val(b)) else { continue };
            let razao = if y == 0.0 { x } else { x / y };
            extra.push((i as u16 + 1, *api, Linha { rotulo: rot.to_string(), valor: jogos::decimal(razao, 2), extras: Vec::new(), cor: cor_faixa(razao, *faixas) }));
        }
        let partidas = val("played").or(val("games_played")).or(val("plays"));
        if let (Some(w), Some(p)) = (val("wins"), partidas.filter(|p| *p > 0.0)) {
            extra.push((5, "", Linha { rotulo: "Taxa de vitória".into(), valor: format!("{}%", jogos::decimal(w / p * 100.0, 1)), extras: Vec::new(), cor: 0 }));
        }
        if let (Some(h), Some(m)) = (val("hits"), val("misses")) {
            if h + m > 0.0 {
                extra.push((6, "", Linha { rotulo: "Precisão".into(), valor: format!("{}%", jogos::decimal(h / (h + m) * 100.0, 1)), extras: Vec::new(), cor: 0 }));
            }
        }
        // A razão ×100 da API fica escondida quando a calculada existe; o nível, quando há o selo.
        let tem_selo = !g.selo.is_empty();
        g.linhas.retain(|(_, suf, _)| !(extra.iter().any(|(_, api, _)| !api.is_empty() && api == suf) || (tem_selo && *suf == "level")));
        g.linhas.extend(extra);
        g.meses.sort_by(|a, b| b.0.cmp(&a.0));
        for ((ano, mes), xp, pos) in &g.meses {
            let mut valor = xp.map(|x| format!("{} XP", jogos::milhar(x.round() as i64))).unwrap_or_default();
            if let Some(p) = pos {
                let _ = write!(valor, "{}{}º", if valor.is_empty() { "" } else { " · " }, jogos::milhar(p.round() as i64));
            }
            g.linhas.push((0, "", Linha { rotulo: format!("{}/{ano}", MESES[*mes as usize - 1]), valor, extras: Vec::new(), cor: 0 }));
        }
        let mut colunas = Vec::new();
        if !g.periodos.is_empty() {
            let dias = g.periodos.iter().any(|p| p.2[2].is_some());
            colunas.extend(COLUNAS_MISSOES.iter().take(if dias { 3 } else { 2 }));
            g.periodos.sort_by(|a, b| (a.1, &a.0).cmp(&(b.1, &b.0)));
            let n = |v: Option<f64>| v.map_or_else(|| "—".to_string(), |v| jogos::milhar(v.round() as i64));
            for (i, (periodo, _, v, creditos)) in g.periodos.iter().enumerate() {
                let extras = v[1..colunas.len()].iter().map(|x| n(*x)).collect();
                g.linhas.push((i as u16 * 2, "", Linha { rotulo: periodo.clone(), valor: n(v[0]), extras, cor: 0 }));
                if let Some(c) = creditos {
                    let rotulo = if periodo == "Total" { "Créditos".to_string() } else { format!("Créditos {}", periodo.to_lowercase()) };
                    g.linhas.push((i as u16 * 2 + 1, "", Linha { rotulo, valor: n(Some(*c)), extras: vec![String::new(); colunas.len() - 1], cor: 0 }));
                }
            }
        }
        let ranking = g.linhas.iter().any(|l| l.1 == "ranking");
        if g.linhas.is_empty() || !(g.nums.iter().any(|n| n.1 != 0.0) || !g.meses.is_empty() || ranking) {
            continue;
        }
        g.linhas.sort_by_key(|l| l.0);
        cartoes.push((g.ordem.0, g.ordem.1, Cartao { titulo: g.titulo.to_uppercase(), selo: g.selo, colunas, linhas: g.linhas.into_iter().map(|l| l.2).collect() }));
    }
    cartoes.sort_by_key(|c| (c.0, c.1));
    let cartoes: Vec<Cartao> = cartoes.into_iter().map(|c| c.2).collect();
    let destaques = destaques(def, sec, stats);
    Some(Secao { chave: def.chave, titulo: titulo_trilho(def), modos: cartoes.len().to_string(), destaques, cartoes })
}

/// Rótulos dos destaques que não cabem no cartão (o título da coluna do overlay é largo demais).
const ROTULOS_CURTOS: &[(&str, &str)] = &[("MAIOR SEQUÊNCIA", "RECORDE"), ("PEGOU ASSASSINO", "ASSASSINOS")];
/// Legendas dos destaques que não cabem no cartão.
const LEGENDAS_CURTAS: &[(&str, &str)] = &[("max_killstreak", "em sequência")];

/// A cor ARGB da faixa (`jogos::cor` devolve o código §).
fn cor_faixa(v: f64, faixas: [f64; 6]) -> u32 {
    let c = jogos::cor(v, faixas);
    c.chars().nth(1).and_then(|d| d.to_digit(16)).map_or(0, |i| 0xFF00_0000 | crate::mush::CODES[i as usize])
}

/// Até 4 números grandes: nas seções com jogo no overlay, o nível com selo e as colunas da tabela do jogo mais jogado
/// da seção (os números que o overlay mostra); nas outras, a lista fixa da seção.
fn destaques(def: &SecaoDef, sec: &Map<String, Value>, stats: &Value) -> Vec<Destaque> {
    const MAX: usize = 4;
    let partidas = |j: &Jogo| jogos::valor(stats, j, jogos::Valor::Num("played")) + jogos::valor(stats, j, jogos::Valor::Num("games_played"));
    let jogo = jogos::JOGOS.iter().copied().filter(|j| j.secao == def.chave).fold(None::<&Jogo>, |best, j| match best {
        Some(b) if partidas(b) >= partidas(j) => Some(b),
        _ => Some(j),
    });
    let mut out = Vec::new();
    if let Some(j) = jogo {
        if j.nivel.is_some() {
            let rotulo = if j.prefixo.is_empty() { "NÍVEL".to_string() } else { j.nome.to_uppercase() };
            let xp = jogos::valor(stats, j, jogos::Valor::Num("xp"));
            let legenda = if xp > 0.0 { format!("{} XP", jogos::milhar(xp.round() as i64)) } else { "nível".into() };
            out.push(Destaque { rotulo, valor: jogos::nivel(stats, j), legenda });
        }
        for c in jogos::colunas(j, true, true) {
            if out.len() >= MAX {
                break;
            }
            let legenda = match c.valor {
                jogos::Valor::Razao(a, b) => {
                    let n = |k| jogos::milhar(jogos::valor(stats, j, jogos::Valor::Num(k)).round() as i64);
                    format!("{} / {}", n(a), n(b))
                }
                // O nome inteiro da estatística ("FINAIS" → "abates finais").
                jogos::Valor::Num(k) => match LEGENDAS_CURTAS.iter().find(|l| l.0 == k) {
                    Some(l) => l.1.to_string(),
                    None => STATS.iter().find(|s| s.0 == k).map_or_else(|| c.titulo.to_lowercase(), |s| s.1.to_lowercase()),
                },
            };
            let rotulo = ROTULOS_CURTOS.iter().find(|r| r.0 == c.titulo).map_or(c.titulo, |r| r.1);
            out.push(Destaque { rotulo: rotulo.to_string(), valor: jogos::celula(stats, j, c), legenda });
        }
        return out;
    }
    if def.tipo == Tipo::Tempo {
        // O total e os três jogos com mais tempo (o lobby não é jogo).
        let mut totais: Vec<(String, f64)> = sec
            .iter()
            .filter_map(|(k, v)| {
                let r = rotular_tempo(k);
                (r.stat == "Total" && r.modo != "Lobby" && !r.desconhecida).then(|| Some((r.modo.to_uppercase(), numero(v)?))).flatten()
            })
            .collect();
        totais.sort_by(|a, b| b.1.total_cmp(&a.1));
        let all = sec.get("all").and_then(numero);
        if let Some(all) = all {
            out.push(Destaque { rotulo: "TOTAL".into(), valor: duracao(all as u64), legenda: "todos os jogos".into() });
        }
        let livres = MAX - out.len();
        let parte = |s: f64| all.filter(|a| *a > 0.0).map_or_else(|| "de jogo".to_string(), |a| format!("{}% do total", (s / a * 100.0).round() as i64));
        out.extend(totais.into_iter().filter(|t| t.1 > 0.0).take(livres).map(|(rotulo, s)| Destaque { rotulo, valor: duracao(s as u64), legenda: parte(s) }));
        return out;
    }
    for (k, rotulo, legenda) in def.destaques {
        if let Some(n) = sec.get(*k).and_then(numero) {
            let r = rotular(def, k);
            out.push(Destaque { rotulo: rotulo.to_string(), valor: formatar(r.fmt, n), legenda: legenda.to_string() });
        }
    }
    out.truncate(MAX);
    out
}

// ------------------------------------------------------------------------------------------------- consulta

/// A chave da busca: o nick em minúsculas (`mush::valid_name`) ou os 32 dígitos da UUID (com ou sem traços), também
/// em minúsculas. `None`: nem uma coisa nem outra.
pub fn chave(consulta: &str) -> Option<String> {
    let c = consulta.trim();
    if crate::mush::valid_name(c) {
        return Some(c.to_ascii_lowercase());
    }
    let hex: String = c.chars().filter(|ch| *ch != '-').collect();
    (hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit()) && c.len() - hex.len() <= 4).then(|| hex.to_ascii_lowercase())
}

/// A chave é de UUID (32 dígitos hexadecimais).
pub fn chave_uuid(chave: &str) -> Option<u128> {
    (chave.len() == 32).then(|| u128::from_str_radix(chave, 16).ok()).flatten()
}

/// De onde vem uma sugestão do campo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origem {
    Partida,
    Recente,
    Voce,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sugestao {
    pub nick: String,
    pub origem: Origem,
    /// Cor do time (bolinha).
    pub cor: u32,
    pub disfarcado: bool,
}

/// Até `MAX_SUGESTOES` nicks para o texto digitado: os que começam com ele antes dos que só o contêm, disfarçados
/// primeiro dentro de cada grupo, sem repetir nick (vale a primeira origem). `candidatos` vem na ordem do overlay e
/// depois as buscas recentes.
pub fn sugerir<'a>(texto: &str, candidatos: impl IntoIterator<Item = &'a Sugestao>, out: &mut Vec<Sugestao>) {
    out.clear();
    let t = texto.trim();
    if t.is_empty() {
        return;
    }
    let mut achados: Vec<(u8, &Sugestao)> = Vec::new();
    for c in candidatos {
        let n = c.nick.as_bytes();
        let prefixo = n.len() >= t.len() && n[..t.len()].eq_ignore_ascii_case(t.as_bytes());
        let contem = prefixo || n.windows(t.len()).any(|w| w.eq_ignore_ascii_case(t.as_bytes()));
        if !contem || achados.iter().any(|(_, a)| a.nick.eq_ignore_ascii_case(&c.nick)) {
            continue;
        }
        achados.push(((!prefixo as u8) * 2 + (!c.disfarcado as u8), c));
    }
    achados.sort_by_key(|a| a.0);
    out.extend(achados.into_iter().take(MAX_SUGESTOES).map(|a| a.1.clone()));
}

pub const MAX_SUGESTOES: usize = 6;

// ------------------------------------------------------------------------------------------------- demo

/// "Agora" fixo da demo (12/12/2026 15:00 em Brasília): as datas da ficha da demo não mudam entre os prints.
pub const DEMO_AGORA_MS: i64 = 1_797_098_400_000;

/// A resposta real anonimizada (`tests/fixtures/mush_perfil.json`) com o nick e a UUID trocados e os números
/// escalados por um fator estável do nick (vitórias nunca passam das partidas: o mesmo fator em tudo).
pub fn demo_resposta(nick: &str, pirata: bool) -> Value {
    let mut v: Value = serde_json::from_str(include_str!("../tests/fixtures/mush_perfil.json")).unwrap_or(Value::Null);
    let h = crate::mush::java_hash(nick);
    let fator = 0.4 + (h % 1000) as f64 / 1000.0 * 1.4;
    let uuid = format!("{:08x}-0000-{}000-8000-{:012x}", h, if pirata { 3 } else { 4 }, h as u64 * 7919);
    if let Some(r) = v.get_mut("response") {
        r["account"]["username"] = nick.into();
        r["account"]["unique_id"] = uuid.into();
        r["account"]["type"] = if pirata { "cracked" } else { "premium" }.into();
        r["connected"] = (!pirata && h % 3 == 0).into();
        r["last_login"] = (DEMO_AGORA_MS - 3 * 86_400_000 - (h % 7200) as i64 * 1000).into();
        if let Some(stats) = r.get_mut("stats").and_then(Value::as_object_mut) {
            for sec in stats.values_mut().filter_map(Value::as_object_mut) {
                for (k, x) in sec.iter_mut() {
                    // Razões ×100 e níveis ficam como estão (a razão dos componentes escalados é a mesma).
                    let fixo = ["fkdr", "kd", "level"].iter().any(|s| k == s || k.ends_with(&format!("_{s}")));
                    if let (Some(n), false) = (x.as_u64(), fixo) {
                        *x = ((n as f64 * fator).round() as u64).into();
                    }
                }
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../tests/fixtures/mush_perfil.json")).unwrap()
    }

    fn def(chave: &str) -> &'static SecaoDef {
        SECOES.iter().find(|d| d.chave == chave).unwrap()
    }

    fn perfil(v: &Value) -> Perfil {
        match montar(v, DEMO_AGORA_MS) {
            Resposta::Pronto(p) => p,
            r => panic!("{r:?}"),
        }
    }

    fn secao<'a>(p: &'a Perfil, chave: &str) -> &'a Secao {
        p.secoes.iter().find(|s| s.chave == chave).unwrap_or_else(|| panic!("sem a seção {chave}"))
    }

    fn cartao<'a>(s: &'a Secao, titulo: &str) -> &'a Cartao {
        s.cartoes.iter().find(|c| c.titulo == titulo).unwrap_or_else(|| panic!("sem o cartão {titulo}: {:?}", s.cartoes.iter().map(|c| &c.titulo).collect::<Vec<_>>()))
    }

    fn valor<'a>(c: &'a Cartao, rotulo: &str) -> Option<&'a str> {
        c.linhas.iter().find(|l| l.rotulo == rotulo).map(|l| l.valor.as_str())
    }

    /// As 12 seções da resposta real: toda chave vira linha ou selo, nenhuma desconhecida.
    #[test]
    fn toda_chave_da_fixture_tem_rotulo() {
        let v = fixture();
        let stats = v["response"]["stats"].as_object().unwrap();
        assert_eq!(stats.len(), 12);
        let mut novas = Vec::new();
        for (sec, obj) in stats {
            let d = SECOES.iter().find(|d| d.chave == sec).unwrap_or_else(|| panic!("seção nova: {sec}"));
            for k in obj.as_object().unwrap().keys() {
                let r = rotular(d, k);
                if r.desconhecida {
                    novas.push(format!("{sec}.{k} -> {r:?}"));
                }
            }
        }
        assert!(novas.is_empty(), "{} chaves novas:\n{}", novas.len(), novas.join("\n"));
    }

    #[test]
    fn nenhum_rotulo_com_sublinhado() {
        let p = perfil(&fixture());
        for s in &p.secoes {
            assert!(!s.titulo.contains('_'), "{}", s.titulo);
            for d in &s.destaques {
                assert!(!d.rotulo.contains('_'), "{} {}", s.chave, d.rotulo);
            }
            for c in &s.cartoes {
                assert!(!c.titulo.contains('_'), "{} {}", s.chave, c.titulo);
                for l in &c.linhas {
                    assert!(!l.rotulo.contains('_') && !l.rotulo.is_empty(), "{} {} {}", s.chave, c.titulo, l.rotulo);
                }
            }
        }
    }

    #[test]
    fn prefixo_e_sufixo_mais_longos_vencem() {
        let bw = def("bedwars");
        assert_eq!(rotular(bw, "4v4v4v4_final_kills").modo, "4v4v4v4");
        assert_eq!(rotular(bw, "4v4_kills").modo, "4v4");
        let r = rotular(bw, "doubles_max_winstreak");
        assert_eq!((r.modo.as_str(), r.stat.as_str()), ("Duplas", "Maior sequência"));
        assert_eq!(rotular(bw, "winstreak").stat, "Sequência atual");
        let r = rotular(def("duels"), "bed_fight_doubles_wins");
        assert_eq!((r.modo.as_str(), r.sub.as_deref(), r.stat.as_str()), ("Bed Fight", Some("Duplas"), "Vitórias"));
        assert_eq!(rotular(def("duels"), "free_xp").modo, "Geral");
        let r = rotular(def("party"), "kangaroo_race_points");
        assert_eq!(r.modo, "Corrida de canguru", "kangaroo_race antes de race");
        assert_eq!(rotular(def("pvp"), "mlg_streak_3").stat, "Sequência de 3");
    }

    #[test]
    fn razoes_calculadas_e_da_api() {
        let p = perfil(&fixture());
        let bw = secao(&p, "bedwars");
        let duplas = cartao(bw, "DUPLAS");
        let r = rotular(def("bedwars"), "doubles_fkdr");
        assert_eq!((r.modo.as_str(), r.stat.as_str(), r.fmt), ("Duplas", "FKDR", Formato::Razao100));
        assert_eq!(valor(duplas, "FKDR"), Some("5,06"), "4461 / 881");
        assert_eq!(duplas.linhas.iter().filter(|l| l.rotulo == "FKDR").count(), 1, "a da API (506) fica escondida");
        assert_ne!(duplas.linhas.iter().find(|l| l.rotulo == "FKDR").unwrap().cor, 0, "na cor da faixa");
        // Sem os componentes, a da API aparece dividida por 100.
        let so_api = serde_json::json!({"success": true, "response": {"stats": {"bedwars": {"fkdr": 319, "wins": 1}}}});
        let p = perfil(&so_api);
        assert_eq!(valor(cartao(secao(&p, "bedwars"), "GERAL"), "FKDR"), Some("3,19"));
        // K/D com 0 mortes: o próprio número de abates.
        let zero = serde_json::json!({"success": true, "response": {"stats": {"pvp": {"arena_kills": 7, "arena_deaths": 0}}}});
        assert_eq!(valor(cartao(secao(&perfil(&zero), "pvp"), "ARENA"), "K/D"), Some("7,00"));
    }

    #[test]
    fn duracoes_e_unidades() {
        assert_eq!(duracao(3_801_600), "44 d");
        assert_eq!(duracao(12_000), "3 h 20 min");
        assert_eq!((duracao(8 * 86_400 + 4 * 3600 + 59), duracao(720), duracao(41), duracao(7200)), ("8 d 4 h".into(), "12 min".into(), "41 s".into(), "2 h".into()));
        assert_eq!(tempo_ponte(509.0), "5,09 s");
        let p = perfil(&fixture());
        let bp = secao(&p, "bridgepractice");
        assert_eq!(valor(cartao(bp, "EXTRA CURTA"), "Melhor tempo"), Some("5,09 s"));
        let tempo = secao(&p, "play_time");
        assert_eq!(valor(cartao(tempo, "GERAL"), "Total geral"), Some("44 d"));
        assert!(tempo.cartoes.iter().all(|c| c.linhas.iter().all(|l| !l.valor.starts_with("0 "))), "linhas zeradas escondidas");
        let bwt = cartao(tempo, "BED WARS");
        assert_eq!(bwt.linhas[0].rotulo, "Total");
        assert!(valor(bwt, "Duplas").is_some() && valor(bwt, "Pilares").is_none());
        assert_eq!(valor(cartao(tempo, "DUELS"), "Bed Fight · Solo"), Some("1 h"));
        assert_eq!(tempo.destaques[0].rotulo, "TOTAL");
        assert_eq!(tempo.destaques[1].rotulo, "PVP", "o jogo com mais tempo");
    }

    #[test]
    fn historico_ranking_selo_e_eventos() {
        let p = perfil(&fixture());
        let duels = secao(&p, "duels");
        let hist = cartao(duels, "SOPA · HISTÓRICO");
        assert_eq!(valor(hist, "jul/2025"), Some("1.303 XP · 548º"));
        assert_eq!(valor(hist, "out/2026"), Some("25 XP"), "mês sem posição");
        assert_eq!(hist.linhas[0].rotulo, "out/2026", "o mais recente primeiro");
        assert_eq!(cartao(duels, "SOPA").selo, "§d[37§l✿§d]");
        assert!(valor(cartao(duels, "SOPA"), "Nível").is_none(), "o selo já mostra o nível");
        let hg = cartao(secao(&p, "hungergames"), "GERAL");
        let rk = hg.linhas.iter().find(|l| l.rotulo == "Liga Double Kit").unwrap();
        assert_eq!((rk.valor.as_str(), rk.cor), ("Prata I✶", 0xFFAA_AAAA));
        assert_eq!(valor(cartao(secao(&p, "general"), "EVENTOS"), "Moedas de Natal 2025"), Some("1.800"));
        assert_eq!(valor(cartao(secao(&p, "nascomandou"), "GERAL"), "Estrelas 2025"), Some("1.500"));
        let m = secao(&p, "missions");
        // Missões: uma linha por período, com recebidas, concluídas e dias completos em colunas.
        let bw = cartao(m, "BED WARS");
        assert_eq!(bw.colunas, ["RECEB.", "CONCL.", "DIAS"]);
        let natal = bw.linhas.iter().find(|l| l.rotulo == "Natal 2025").unwrap();
        assert_eq!((natal.valor.as_str(), natal.extras.clone()), ("9", vec!["7".to_string(), "—".to_string()]));
        assert_eq!(bw.linhas[0].rotulo, "Total", "o total primeiro, depois diárias e semanais");
        assert_eq!(bw.linhas.iter().map(|l| l.rotulo.as_str()).filter(|r| r.starts_with("Créditos")).collect::<Vec<_>>(), ["Créditos semanais"]);
        assert_eq!(cartao(m, "GERAL").linhas.iter().find(|l| l.rotulo == "Diárias").unwrap().extras[1], "29");
        assert_eq!(valor(cartao(m, "LOBBY · ANNITEAMS"), "Total"), Some("3"));
        assert!(p.secoes.iter().all(|s| s.chave != "skywars_r1"), "só o selo: escondida");
        assert_eq!(cartao(secao(&p, "duels"), "BED FIGHT · DUPLAS").linhas.len() > 3, true);
    }

    #[test]
    fn cabecalho_da_ficha() {
        let p = perfil(&fixture());
        assert_eq!((p.nick.as_str(), p.original, p.rank.as_str(), p.rank_cor, p.online), ("Exemplo", true, "Ultra", 0xFFFF_55FF, false));
        assert_eq!((p.desde.as_str(), p.amigos.as_str(), p.medalhas.as_str()), ("Desde 24/07/2025", "39/150 amigos", "11 medalhas · Medalha Exemplo"));
        let mut v = fixture();
        v["response"]["account"]["type"] = "cracked".into();
        v["response"].as_object_mut().unwrap().remove("rank_tag");
        assert!(!perfil(&v).original, "pirata");
        assert_eq!(perfil(&v).rank, "Ultra", "sem rank_tag vale o best_tag");
        v["response"]["account"].as_object_mut().unwrap().remove("type");
        v["response"]["account"]["unique_id"] = "00000000-0000-3000-8000-000000000001".into();
        assert!(!perfil(&v).original, "sem tipo: UUID v3 é pirata");
        // Seções na ordem da tabela, sem seção vazia.
        let ordem: Vec<_> = perfil(&fixture()).secoes.iter().map(|s| s.chave).collect();
        assert_eq!(ordem, ["bedwars", "duels", "pvp", "hungergames", "buildbattle", "party", "nascomandou", "bridgepractice", "missions", "play_time", "general"]);
        let bw = secao(&p, "bedwars");
        assert_eq!(bw.titulo, "Bed Wars");
        assert_eq!(bw.destaques.iter().map(|d| d.rotulo.as_str()).collect::<Vec<_>>(), ["NÍVEL", "FKDR", "W/L", "FINAIS"]);
        assert_eq!((bw.destaques[1].valor.as_str(), bw.destaques[1].legenda.as_str()), ("§63,20", "8.820 / 2.758"));
        assert_eq!(bw.destaques[0].valor, "§9[87§l✵§9]");
    }

    #[test]
    fn textos_e_numeros_da_api_sao_conferidos() {
        assert_eq!(cor_hex("#ff55FF"), Some(0xFFFF_55FF));
        for ruim in ["#ff55f", "#+f55ff", "ff55ff0", "#ff55ffx", "#-1-1-1"] {
            assert_eq!(cor_hex(ruim), None, "{ruim}");
        }
        assert_eq!(numero(&serde_json::json!("NaN")), None);
        assert_eq!(numero(&serde_json::json!("inf")), None);
        assert_eq!(numero(&serde_json::json!("12")), Some(12.0));
        let mut v = fixture();
        let r = &mut v["response"];
        r["account"]["username"] = "Nome\u{7}Comprido_Demais_123456".into();
        r["rank_tag"]["name"] = "R".repeat(200).into();
        r["first_login"] = (-5).into();
        r["last_login"] = 9_000_000_000_000i64.into();
        let p = perfil(&v);
        assert_eq!(p.nick.chars().count(), NICK_MAX);
        assert!(!p.nick.chars().any(char::is_control));
        assert_eq!(p.rank.chars().count(), NOME_MAX);
        assert_eq!((p.desde.as_str(), p.visto_ms), ("", None), "datas absurdas são desconhecidas");
    }

    #[test]
    fn respostas_de_erro() {
        assert_eq!(montar(&serde_json::json!({"success": false, "error_code": 404}), 0), Resposta::NaoExiste);
        assert_eq!(montar(&serde_json::json!({"success": false, "error_code": 400}), 0), Resposta::NaoExiste);
        assert_eq!(montar(&serde_json::json!({"success": false, "error_code": 500}), 0), Resposta::Erro("erro 500 da API".into()));
        let Resposta::Pronto(p) = montar(&serde_json::json!({"success": true, "response": {}}), 0) else { panic!() };
        assert!(p.secoes.is_empty() && p.rank == "Membro");
    }

    #[test]
    fn chaves_da_consulta() {
        assert_eq!(chave("  Jogador_7 ").as_deref(), Some("jogador_7"));
        let u = "0E585F1C-FA61-4711-9064-91C805BE8EBB";
        assert_eq!(chave(u).as_deref(), Some("0e585f1cfa614711906491c805be8ebb"), "sem traços e minúsculo");
        assert_eq!(chave(u), chave(&u.replace('-', "")), "com e sem traços");
        assert_eq!(chave_uuid(&chave(u).unwrap()), Some(0x0e58_5f1c_fa61_4711_9064_91c8_05be_8ebb_u128));
        for ruim in ["", "a!", "nome-com-17-letras", "abcdefghijklmnopq", "0e585f1c-fa61-4711-9064-91c805be8ebg", "0e58-5f1c-fa61-4711-9064-91c8-05be8ebb"] {
            assert_eq!(chave(ruim), None, "{ruim:?}");
        }
        assert_eq!(chave_uuid("jogador"), None);
    }

    #[test]
    fn sugestoes_por_prefixo_disfarcado_primeiro_e_no_maximo_seis() {
        let s = |nick: &str, disfarcado: bool, origem: Origem| Sugestao { nick: nick.into(), origem, cor: 0, disfarcado };
        let cands = vec![
            s("AmigoJog", false, Origem::Partida),
            s("Jogador1", false, Origem::Partida),
            s("Jogador2", true, Origem::Partida),
            s("jogador1", false, Origem::Recente),
            s("Jogador4", false, Origem::Partida),
            s("Jogador5", false, Origem::Partida),
            s("Jogador6", false, Origem::Partida),
            s("Jogador7", false, Origem::Partida),
            s("Outro", false, Origem::Recente),
        ];
        let mut out = Vec::new();
        sugerir("jog", &cands, &mut out);
        let nicks: Vec<_> = out.iter().map(|x| x.nick.as_str()).collect();
        assert_eq!(nicks, ["Jogador2", "Jogador1", "Jogador4", "Jogador5", "Jogador6", "Jogador7"]);
        sugerir("amigo", &cands, &mut out);
        assert_eq!(out.len(), 1);
        sugerir("og", &cands, &mut out);
        assert_eq!(out[0].nick, "Jogador2", "só contém: disfarçado primeiro");
        sugerir("", &cands, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn demo_estavel_e_coerente() {
        let a = demo_resposta("Jogador7", false);
        assert_eq!(a, demo_resposta("Jogador7", false));
        assert_ne!(a, demo_resposta("Jogador8", false));
        let p = perfil(&a);
        assert_eq!(p.nick, "Jogador7");
        let st = &a["response"]["stats"]["bedwars"];
        assert!(st["wins"].as_u64() <= st["games_played"].as_u64());
        assert_eq!(st["fkdr"], fixture()["response"]["stats"]["bedwars"]["fkdr"], "razão da API não escala");
        let pir = perfil(&demo_resposta("pirata", true));
        assert!(!pir.original && !pir.online);
    }
}
