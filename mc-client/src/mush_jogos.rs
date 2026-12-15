//! Jogos do Mush Overlay: qual minigame está no placar lateral e quais stats da API mostrar para ele.
//!
//! Uma entrada por jogo: os pedaços do título do placar (maiúsculo, sem espaços nem cores) que o reconhecem,
//! a seção de `response.stats` da API (`https://mush.com.br/api/player/<nome>`), o prefixo das chaves dentro
//! dela e as colunas. Os títulos dos jogos além de Bed Wars e Bed Fight são provisórios: saem das gravações
//! em `~/.config/mine-rs/placares/` (ver `GravadorPlacar`).

use serde_json::Value;

/// Cores por faixa de valor (`tier` do overlay): cinza, branco, amarelo, ouro, vermelho, rosa e ciano na mais
/// alta (o roxo escuro do Minecraft some no vidro escuro, e a faixa mais alta é a que mais precisa aparecer).
const CORES: [&str; 7] = ["§7", "§f", "§e", "§6", "§c", "§d", "§b"];

pub(crate) const RAZAO_FINAL: [f64; 6] = [1.0, 2.0, 3.0, 5.0, 8.0, 15.0];
pub(crate) const RAZAO_KD: [f64; 6] = [0.5, 1.0, 1.5, 2.5, 4.0, 6.0];
pub(crate) const RAZAO_WL: [f64; 6] = [0.5, 1.0, 2.0, 3.0, 5.0, 8.0];
const CONTAGEM: [f64; 6] = [500.0, 1500.0, 5000.0, 10000.0, 20000.0, 40000.0];
const CONTAGEM_PEQUENA: [f64; 6] = [10.0, 50.0, 150.0, 500.0, 1500.0, 5000.0];

/// De onde sai o número de uma coluna (chaves relativas ao prefixo do jogo).
#[derive(Clone, Copy, Debug)]
pub enum Valor {
    Num(&'static str),
    /// a / b; sem b, o próprio a (como o FKDR do overlay original).
    Razao(&'static str, &'static str),
}

/// Colunas que as opções do overlay podem esconder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opcional {
    Sempre,
    /// "Finais" no menu (a terceira coluna de contagem).
    Contagem,
    /// "WS" no menu.
    Sequencia,
}

#[derive(Clone, Copy, Debug)]
pub struct Coluna {
    pub titulo: &'static str,
    /// O texto mais largo esperado (largura mínima da coluna).
    pub exemplo: &'static str,
    pub valor: Valor,
    pub faixas: [f64; 6],
    pub opcional: Opcional,
}

#[derive(Debug)]
pub struct Jogo {
    pub nome: &'static str,
    /// Pedaços do título do placar (maiúsculo, sem espaços e sem cores); o primeiro jogo da lista que casa vence.
    pub titulos: &'static [&'static str],
    pub secao: &'static str,
    pub prefixo: &'static str,
    /// Chave do nível e do selo formatado (`{"format": "&6[120✫]"}`), se o jogo tem nível.
    pub nivel: Option<(&'static str, &'static str)>,
    pub colunas: &'static [Coluna],
}

const fn col(titulo: &'static str, exemplo: &'static str, valor: Valor, faixas: [f64; 6], opcional: Opcional) -> Coluna {
    Coluna { titulo, exemplo, valor, faixas, opcional }
}

use Opcional::{Contagem, Sempre, Sequencia};
use Valor::{Num, Razao};

const WS: Coluna = col("WS", "88", Num("winstreak"), [1.0, 1.0, 10.0, 10.0, 10.0, 1e9], Sequencia);
const WL: Coluna = col("W/L", "88,88", Razao("wins", "losses"), RAZAO_WL, Sempre);
const KD: Coluna = col("K/D", "88,88", Razao("kills", "deaths"), RAZAO_KD, Sempre);
const VITORIAS: Coluna = col("VITÓRIAS", "88,8k", Num("wins"), CONTAGEM_PEQUENA, Contagem);
const KILLS: Coluna = col("KILLS", "88,8k", Num("kills"), CONTAGEM, Contagem);

pub static BED_WARS: Jogo = Jogo {
    nome: "Bed Wars",
    titulos: &["BEDWARS"],
    secao: "bedwars",
    prefixo: "",
    nivel: Some(("level", "level_badge")),
    colunas: &[
        col("FKDR", "88,88", Razao("final_kills", "final_deaths"), RAZAO_FINAL, Sempre),
        WL,
        col("FINAIS", "88,8k", Num("final_kills"), CONTAGEM, Contagem),
        WS,
    ],
};

pub static BED_FIGHT: Jogo = Jogo {
    nome: "Bed Fight",
    titulos: &["BEDFIGHT"],
    secao: "duels",
    prefixo: "bed_fight_",
    nivel: Some(("level", "level_badge")),
    colunas: &[KD, WL, col("VITÓRIAS", "88,8k", Num("wins"), CONTAGEM, Contagem), WS],
};

/// Modo de Duels (seção `duels`, chaves com o prefixo do modo): K/D, W/L, vitórias e WS, com o nível do modo.
const COLUNAS_DUELO: &[Coluna] = &[KD, WL, col("VITÓRIAS", "88,8k", Num("wins"), CONTAGEM, Contagem), WS];

const fn duelo(nome: &'static str, titulos: &'static [&'static str], prefixo: &'static str) -> Jogo {
    Jogo { nome, titulos, secao: "duels", prefixo, nivel: Some(("level", "level_badge")), colunas: COLUNAS_DUELO }
}

/// Ordem importa: o primeiro que casa vence (Bed Fight antes de Bed Wars, Block Sumô antes de Sumô).
/// Títulos conferidos nas gravações de 27/11: BED WARS, BED FIGHT, BED RUSH, SOPA, SUMÔ, PARTY, CTF.
pub static JOGOS: &[&Jogo] = &[
    &BED_FIGHT,
    &BED_WARS,
    &duelo("Bed Rush", &["BEDRUSH"], "bed_rush_"),
    &duelo("Sopa", &["SOPA"], "soup_"),
    &duelo("Block Sumô", &["BLOCKSUMO"], "block_sumo_"),
    &duelo("Sumô", &["SUMO"], "sumo_"),
    &duelo("Fireball Fight", &["FIREBALLFIGHT"], "fireball_fight_"),
    &duelo("Boxing", &["BOXING"], "boxing_"),
    &duelo("Gladiador", &["GLADIADOR", "GLADIATOR"], "gladiator_"),
    &duelo("No Debuff", &["NODEBUFF"], "no_debuff_"),
    &Jogo {
        nome: "Party",
        titulos: &["PARTY"],
        secao: "party",
        prefixo: "",
        nivel: None,
        colunas: &[col("PONTOS", "88,8k", Num("points"), CONTAGEM, Sempre), col("1º LUGAR", "8.888", Num("first_place"), CONTAGEM_PEQUENA, Sempre), col("PARTIDAS", "88,8k", Num("played"), CONTAGEM, Contagem)],
    },
    &Jogo { nome: "SkyWars", titulos: &["SKYWARS"], secao: "skywars_r1", prefixo: "", nivel: None, colunas: &[KD, WL, KILLS, WS] },
    &Jogo {
        nome: "Hunger Games",
        titulos: &["HUNGERGAMES", "HG"],
        secao: "hungergames",
        prefixo: "",
        nivel: None,
        colunas: &[KD, col("KILLS", "88,8k", Num("kills"), CONTAGEM, Sempre), col("RECORDE", "88", Num("max_kills"), [3.0, 6.0, 10.0, 15.0, 20.0, 30.0], Sempre), col("PARTIDAS", "88,8k", Num("games_played"), CONTAGEM, Contagem)],
    },
    &Jogo {
        nome: "Murder",
        titulos: &["MURDER", "ASSASSINO"],
        secao: "murder",
        prefixo: "",
        nivel: None,
        colunas: &[WL, col("KILLS", "88,8k", Num("kills"), CONTAGEM_PEQUENA, Sempre), col("PEGOU ASSASSINO", "8.888", Num("killed_murderer"), CONTAGEM_PEQUENA, Contagem), WS],
    },
    &Jogo {
        nome: "Build Battle",
        titulos: &["BUILDBATTLE"],
        secao: "buildbattle",
        prefixo: "",
        nivel: Some(("level", "")),
        colunas: &[WL, VITORIAS, col("PONTOS", "88,8k", Num("points"), CONTAGEM, Sempre), WS],
    },
    &Jogo {
        nome: "Quick Builders",
        titulos: &["QUICKBUILDERS", "CONSTRUCAORAPIDA"],
        secao: "quickbuilders",
        prefixo: "",
        nivel: None,
        colunas: &[WL, VITORIAS, col("PERFEITAS", "88,8k", Num("perfect_builds"), CONTAGEM_PEQUENA, Sempre), WS],
    },
    &Jogo {
        nome: "Esconde-esconde",
        titulos: &["ESCONDE", "HIDEANDSEEK", "SEEK"],
        secao: "seek",
        prefixo: "",
        nivel: None,
        colunas: &[WL, VITORIAS, col("KILLS", "88,8k", Num("kills"), CONTAGEM_PEQUENA, Sempre), WS],
    },
    &Jogo {
        nome: "Na Mush Mandou",
        titulos: &["MUSHMANDOU", "NAMUSH"],
        secao: "nascomandou",
        prefixo: "",
        nivel: None,
        colunas: &[col("ESTRELAS", "88,8k", Num("stars"), CONTAGEM_PEQUENA, Sempre), VITORIAS, col("PARTIDAS", "88,8k", Num("played"), CONTAGEM, Sempre)],
    },
    &Jogo {
        nome: "Block Party",
        titulos: &["BLOCKPARTY"],
        secao: "blockparty",
        prefixo: "",
        nivel: None,
        colunas: &[VITORIAS, col("RODADAS", "88,8k", Num("rounds"), CONTAGEM, Sempre), col("PARTIDAS", "88,8k", Num("played"), CONTAGEM, Sempre)],
    },
    &Jogo {
        nome: "Capture a Bandeira",
        titulos: &["CTF", "CAPTURE", "BANDEIRA"],
        secao: "ctf",
        prefixo: "",
        nivel: None,
        colunas: &[col("KILLS", "88,8k", Num("kills"), CONTAGEM, Sempre), col("DEVOLVEU", "8.888", Num("returns"), CONTAGEM_PEQUENA, Sempre), col("PARTIDAS", "88,8k", Num("games_played"), CONTAGEM, Contagem)],
    },
    &Jogo {
        nome: "Arena PvP",
        titulos: &["ARENA"],
        secao: "pvp",
        prefixo: "arena_",
        nivel: None,
        colunas: &[KD, col("KILLS", "88,8k", Num("kills"), CONTAGEM, Sempre), col("MAIOR SEQUÊNCIA", "88", Num("max_killstreak"), [5.0, 10.0, 20.0, 40.0, 80.0, 150.0], Sempre)],
    },
];

/// Os modos de Duels da tabela (seção `duels`, cada um com o prefixo das chaves): a fonte única dos nomes dos modos
/// de Duels, no overlay e na ficha da busca.
pub(crate) fn duelos() -> impl Iterator<Item = &'static Jogo> {
    JOGOS.iter().copied().filter(|j| j.secao == "duels")
}

/// Título do placar normalizado: sem cores, maiúsculo, só letras e números (acentos viram a letra base).
pub fn normaliza(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '§' {
            it.next();
            continue;
        }
        let base = match c {
            'á' | 'à' | 'â' | 'ã' | 'Á' | 'À' | 'Â' | 'Ã' => 'A',
            'é' | 'ê' | 'É' | 'Ê' => 'E',
            'í' | 'Í' => 'I',
            'ó' | 'ô' | 'õ' | 'Ó' | 'Ô' | 'Õ' => 'O',
            'ú' | 'Ú' => 'U',
            'ç' | 'Ç' => 'C',
            c => c,
        };
        if base.is_ascii_alphanumeric() {
            out.push(base.to_ascii_uppercase());
        }
    }
    out
}

/// O jogo pelo título do placar (já normalizado).
pub fn por_titulo(titulo: &str) -> Option<&'static Jogo> {
    JOGOS.iter().copied().find(|j| j.titulos.iter().any(|t| titulo.contains(t)))
}

fn numero(stats: &Value, jogo: &Jogo, chave: &str) -> f64 {
    let v = stats.get(jogo.secao).and_then(|s| s.get(format!("{}{chave}", jogo.prefixo)));
    v.and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0.0)
}

pub fn valor(stats: &Value, jogo: &Jogo, v: Valor) -> f64 {
    match v {
        Num(k) => numero(stats, jogo, k),
        Razao(a, b) => {
            let (a, b) = (numero(stats, jogo, a), numero(stats, jogo, b));
            if b == 0.0 { a } else { a / b }
        }
    }
}

/// As colunas visíveis com as opções do overlay.
pub fn colunas(jogo: &Jogo, contagem: bool, sequencia: bool) -> impl Iterator<Item = &'static Coluna> + '_ {
    jogo.colunas.iter().filter(move |c| match c.opcional {
        Sempre => true,
        Contagem => contagem,
        Sequencia => sequencia,
    })
}

pub(crate) fn cor(v: f64, faixas: [f64; 6]) -> &'static str {
    faixas.iter().position(|l| v < *l).map_or(CORES[6], |i| CORES[i])
}

/// Número com vírgula decimal, como no resto da interface em português.
pub(crate) fn decimal(v: f64, casas: usize) -> String {
    format!("{v:.casas$}").replace('.', ",")
}

/// Inteiro com ponto de milhar, como o placar do Mush ("Vitórias: 3.337").
pub(crate) fn milhar(v: i64) -> String {
    let digitos = v.unsigned_abs().to_string();
    let mut out = String::with_capacity(digitos.len() + digitos.len() / 3 + 1);
    if v < 0 {
        out.push('-');
    }
    for (i, c) in digitos.chars().enumerate() {
        if i > 0 && (digitos.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// O texto de uma coluna, com a cor da faixa: razões com 2 casas, contagens com "k" a partir de 10 mil.
pub fn celula(stats: &Value, jogo: &Jogo, c: &Coluna) -> String {
    let v = valor(stats, jogo, c.valor);
    match (c.opcional, c.valor) {
        (Sequencia, _) => format!("{}{}", if v >= 10.0 { "§6" } else if v > 0.0 { "§f" } else { "§7" }, v as i64),
        (_, Razao(..)) => format!("{}{}", cor(v, c.faixas), decimal(v, 2)),
        (_, Num(_)) if v >= 10000.0 => format!("{}{}k", cor(v, c.faixas), decimal(v / 1000.0, 1)),
        (_, Num(_)) => format!("{}{}", cor(v, c.faixas), milhar(v as i64)),
    }
}

/// O nível com o selo do Mush (`&` vira `§`), ou `[N✫]` cinza; jogo sem nível mostra um traço.
pub fn nivel(stats: &Value, jogo: &Jogo) -> String {
    let Some((chave, selo)) = jogo.nivel else { return "§8—".into() };
    let secao = stats.get(jogo.secao);
    let formato = (!selo.is_empty())
        .then(|| secao.and_then(|s| s.get(format!("{}{selo}", jogo.prefixo))).and_then(|b| b.get("format")).and_then(Value::as_str))
        .flatten();
    match formato {
        Some(f) => f.replace('&', "§"),
        None => format!("§7[{}✫]", numero(stats, jogo, chave) as i64),
    }
}

/// Chave de ordem da tabela: a primeira coluna do jogo.
pub fn ordem(stats: &Value, jogo: &Jogo) -> f64 {
    jogo.colunas.first().map_or(0.0, |c| valor(stats, jogo, c.valor))
}

/// Grava cada título novo do placar lateral do Mush (com as linhas) em `~/.config/mine-rs/placares/`,
/// para montar a tabela `JOGOS` com os nomes reais dos minigames.
pub struct GravadorPlacar {
    ultimo: String,
    arquivo: Option<std::path::PathBuf>,
}

impl Default for GravadorPlacar {
    fn default() -> Self {
        let arquivo = std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config/mine-rs/placares/placares.txt"));
        Self { ultimo: String::new(), arquivo }
    }
}

impl GravadorPlacar {
    /// Chamado no máximo 1x por segundo (junto do `detect`); só escreve quando o título muda.
    pub fn ver(&mut self, sb: &crate::hud::Scoreboard) {
        let Some(obj) = sb.sidebar_objective() else { return };
        let Some(titulo) = sb.objectives.get(obj) else { return };
        if *titulo == self.ultimo {
            return;
        }
        self.ultimo = titulo.clone();
        let Some(arquivo) = &self.arquivo else { return };
        let mut linhas: Vec<(i32, String)> = sb.scores.get(obj).map_or_else(Vec::new, |s| s.iter().map(|(p, v)| (*v, sb.format_name(p))).collect());
        linhas.sort_by(|a, b| b.0.cmp(&a.0));
        let jogo = por_titulo(&normaliza(titulo)).map_or("(não reconhecido)", |j| j.nome);
        let quando = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let mut texto = format!("== {quando} título {titulo:?} normalizado {} jogo {jogo}\n", normaliza(titulo));
        for (v, l) in linhas {
            texto.push_str(&format!("  {v:>3} {l:?}\n"));
        }
        use std::io::Write;
        let _ = std::fs::create_dir_all(arquivo.parent().unwrap_or(arquivo));
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(arquivo) {
            let _ = f.write_all(texto.as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats() -> Value {
        serde_json::json!({
            "bedwars": {"level": 120, "level_badge": {"format": "&6[120✫]"}, "final_kills": 30, "final_deaths": 10, "wins": 5, "losses": 0, "winstreak": 12},
            "duels": {"bed_fight_kills": 4, "bed_fight_deaths": 0, "bed_fight_wins": 15000, "bed_fight_losses": 5},
            "hungergames": {"kills": "7", "deaths": 2}
        })
    }

    #[test]
    fn reconhece_pelo_titulo() {
        assert_eq!(por_titulo(&normaliza("§e§lBED WARS")).unwrap().nome, "Bed Wars");
        assert_eq!(por_titulo(&normaliza("§b§lBED FIGHT")).unwrap().nome, "Bed Fight");
        assert_eq!(por_titulo(&normaliza("§a§lSky Wars")).unwrap().nome, "SkyWars");
        // Títulos reais gravados no Mush.
        assert_eq!(por_titulo(&normaliza("§b§lBED RUSH")).unwrap().prefixo, "bed_rush_");
        assert_eq!(por_titulo(&normaliza("§b§lSUMÔ")).unwrap().prefixo, "sumo_");
        assert_eq!(por_titulo(&normaliza("§b§lBLOCK SUMÔ")).unwrap().prefixo, "block_sumo_");
        assert_eq!(por_titulo(&normaliza("§b§lSOPA")).unwrap().nome, "Sopa");
        assert_eq!(por_titulo(&normaliza("§b§lPARTY")).unwrap().nome, "Party");
        assert!(por_titulo(&normaliza("§b§lDUELS")).is_none() && por_titulo(&normaliza("§b§lMUSH")).is_none());
        assert_eq!(normaliza("§6§lConstrução Rápida"), "CONSTRUCAORAPIDA");
        assert!(por_titulo(&normaliza("§e§lMUSH")).is_none());
    }

    #[test]
    fn colunas_e_celulas_do_bed_wars_como_antes() {
        let s = stats();
        let heads: Vec<_> = colunas(&BED_WARS, true, true).map(|c| c.titulo).collect();
        assert_eq!(heads, ["FKDR", "W/L", "FINAIS", "WS"]);
        let cells: Vec<_> = colunas(&BED_WARS, true, true).map(|c| celula(&s, &BED_WARS, c)).collect();
        assert_eq!(cells, ["§63,00", "§d5,00", "§730", "§612"]);
        assert_eq!(colunas(&BED_WARS, false, false).count(), 2);
        assert_eq!(nivel(&s, &BED_WARS), "§6[120✫]");
        assert_eq!(ordem(&s, &BED_WARS), 3.0);
    }

    #[test]
    fn prefixo_razao_sem_divisor_e_milhar() {
        let s = stats();
        assert_eq!(celula(&s, &BED_FIGHT, &BED_FIGHT.colunas[0]), "§d4,00");
        assert_eq!(celula(&s, &BED_FIGHT, &BED_FIGHT.colunas[2]), "§c15,0k");
        assert_eq!((milhar(5602), milhar(999), milhar(1000), milhar(0), milhar(-1234)), ("5.602".into(), "999".into(), "1.000".into(), "0".into(), "-1.234".into()));
        assert_eq!(nivel(&s, &BED_FIGHT), "§7[0✫]");
        let hg = por_titulo("HUNGERGAMES").unwrap();
        assert_eq!(valor(&s, hg, Razao("kills", "deaths")), 3.5, "número em texto também vale");
        assert_eq!(nivel(&s, hg), "§8—");
        assert_eq!(valor(&serde_json::Value::Null, hg, Num("kills")), 0.0);
    }

    /// As colunas de cada modo, com todas as opções ligadas e com "Finais" e "WS" desligadas.
    #[test]
    fn colunas_por_modo() {
        let titulos = |nome: &str, contagem: bool, sequencia: bool| -> Vec<&str> { colunas(JOGOS.iter().find(|j| j.nome == nome).unwrap(), contagem, sequencia).map(|c| c.titulo).collect() };
        for (nome, todas, enxutas) in [
            ("Bed Wars", &["FKDR", "W/L", "FINAIS", "WS"][..], &["FKDR", "W/L"][..]),
            ("Bed Fight", &["K/D", "W/L", "VITÓRIAS", "WS"][..], &["K/D", "W/L"][..]),
            ("Sumô", &["K/D", "W/L", "VITÓRIAS", "WS"][..], &["K/D", "W/L"][..]),
            ("Party", &["PONTOS", "1º LUGAR", "PARTIDAS"][..], &["PONTOS", "1º LUGAR"][..]),
            ("SkyWars", &["K/D", "W/L", "KILLS", "WS"][..], &["K/D", "W/L"][..]),
            ("Hunger Games", &["K/D", "KILLS", "RECORDE", "PARTIDAS"][..], &["K/D", "KILLS", "RECORDE"][..]),
            ("Capture a Bandeira", &["KILLS", "DEVOLVEU", "PARTIDAS"][..], &["KILLS", "DEVOLVEU"][..]),
        ] {
            assert_eq!(titulos(nome, true, true), todas, "{nome}");
            assert_eq!(titulos(nome, false, false), enxutas, "{nome}");
        }
        // Os modos de Duels leem a seção "duels" com o prefixo do modo.
        for (titulo, prefixo) in [("BED RUSH", "bed_rush_"), ("SOPA", "soup_"), ("SUMÔ", "sumo_"), ("BLOCK SUMÔ", "block_sumo_"), ("BOXING", "boxing_")] {
            let j = por_titulo(&normaliza(titulo)).unwrap();
            assert_eq!((j.secao, j.prefixo), ("duels", prefixo), "{titulo}");
        }
    }

    #[test]
    fn todo_jogo_tem_coluna_titulo_e_exemplo() {
        for j in JOGOS {
            assert!(!j.colunas.is_empty() && !j.titulos.is_empty(), "{}", j.nome);
            assert!(j.titulos.iter().all(|t| normaliza(t) == *t), "{}", j.nome);
        }
    }
}
