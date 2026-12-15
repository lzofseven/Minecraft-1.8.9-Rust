//! O `optionsof.txt` do OptiFine (`GameSettings.loadOfOptions`/`saveOfOptions`): linhas `chave:valor`. O menu grava
//! só as chaves que mudou, no lugar, e mantém as outras linhas (inclusive as que não conhece) e a ordem: o lzofseven
//! Java lê o mesmo arquivo.

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Nome do arquivo do OptiFine.
pub const FILE: &str = "optionsof.txt";

/// Onde o client lê: o da pasta do mine-rs, senão o da instância Java (`<.minecraft>`). Sem nenhum, o do mine-rs (criado na
/// primeira gravação).
pub fn path() -> PathBuf {
    let java = mc_render::resources::minecraft_dir().map(|d| d.join(FILE));
    pick(&[Some(crate::settings::config_dir().join(FILE)), java].into_iter().flatten().collect::<Vec<_>>())
}

/// O primeiro que existe; sem nenhum, o primeiro.
fn pick(candidates: &[PathBuf]) -> PathBuf {
    candidates.iter().find(|p| p.is_file()).unwrap_or(&candidates[0]).clone()
}

/// Uma opção do OptiFine no menu: a chave e os valores do arquivo, um por posição do menu. Nas de liga/desliga
/// (`Kind::Bool`) são `[desligado, ligado]`: qualquer valor diferente do desligado conta como ligado (o "Dinâmica"
/// da água, a névoa "Bonita"), e ligar de novo grava o segundo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OfOpt {
    pub key: &'static str,
    pub vals: &'static [&'static str],
}

impl OfOpt {
    /// Posição no menu do valor `cur` do arquivo. Ausente ou desconhecido: `def` (o padrão do OptiFine), como o
    /// `loadOfOptions`, que ignora a linha que não entende.
    pub fn index(&self, cur: Option<&str>, toggle: bool, def: usize) -> usize {
        match cur.map(str::trim) {
            Some(v) if toggle => usize::from(v != self.vals[0]),
            Some(v) => self.vals.iter().position(|x| *x == v).unwrap_or(def),
            None => def,
        }
    }

    /// O valor a gravar para a posição `idx`; `None` quando o arquivo já diz isso (nada a gravar).
    pub fn value_for(&self, idx: usize, cur: Option<&str>, toggle: bool, def: usize) -> Option<&'static str> {
        let idx = idx.min(self.vals.len() - 1);
        (self.index(cur, toggle, def) != idx || cur.is_none()).then_some(self.vals[idx])
    }
}

/// O arquivo em memória, linha a linha como está no disco.
#[derive(Clone, Debug, Default)]
pub struct OptionsOf {
    pub path: PathBuf,
    lines: Vec<String>,
}

impl OptionsOf {
    pub fn load() -> Self {
        Self::load_from(path())
    }

    /// Arquivo ausente ou ilegível: vazio (a gravação cria).
    pub fn load_from(path: PathBuf) -> Self {
        let lines = std::fs::read_to_string(&path).map(|s| s.lines().map(str::to_string).collect()).unwrap_or_default();
        Self { path, lines }
    }

    pub fn text(&self) -> String {
        let mut s = self.lines.join("\n");
        s.push('\n');
        s
    }

    /// `loadOfOptions`: `split(":")`, a primeira linha com a chave vale.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.lines.iter().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim() == key).map(|(_, v)| v.trim()))
    }

    /// Troca o valor na linha da chave (ou acrescenta uma no fim).
    pub fn set(&mut self, key: &str, value: &str) {
        let line = format!("{key}:{value}");
        match self.lines.iter_mut().find(|l| l.split_once(':').is_some_and(|(k, _)| k.trim() == key)) {
            Some(l) => *l = line,
            None => self.lines.push(line),
        }
    }

    /// Grava de uma vez: arquivo temporário na mesma pasta e `rename` por cima (nunca fica um optionsof.txt pela
    /// metade, nem para o Java).
    pub fn save(&self) -> std::io::Result<()> {
        write_atomic(&self.path, self.text().as_bytes())
    }
}

/// Grava `bytes` em `path` pelo temporário + `rename`, criando a pasta se faltar.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| FILE.into());
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKY: OfOpt = OfOpt { key: "ofSky", vals: &["false", "true"] };
    const WATER: OfOpt = OfOpt { key: "ofAnimatedWater", vals: &["2", "0"] };
    const CLOUDS: OfOpt = OfOpt { key: "ofClouds", vals: &["0", "1", "2", "3"] };

    fn tmp_dir(nome: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mine-rs-optionsof-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn grava_so_a_chave_e_preserva_o_resto_e_a_ordem() {
        let d = tmp_dir("preserva");
        let p = d.join(FILE);
        let original = "ofFogType:3\nofFogStart:0.8\nlinha estranha sem chave\nofSky:true\nofStars:false\nkey_of.key.zoom:0\nofChaveNova:xyz\n";
        std::fs::write(&p, original).unwrap();
        let mut of = OptionsOf::load_from(p.clone());
        assert_eq!(of.get("ofSky"), Some("true"));
        assert_eq!(of.get("ofChaveNova"), Some("xyz"));
        of.set("ofSky", "false");
        of.save().unwrap();
        let novo = std::fs::read_to_string(&p).unwrap();
        assert_eq!(novo, original.replace("ofSky:true", "ofSky:false"));
        // Nenhum temporário sobrando na pasta.
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn arquivo_ausente_e_criado_com_a_chave() {
        let d = tmp_dir("ausente");
        let p = d.join("sub").join(FILE);
        let mut of = OptionsOf::load_from(p.clone());
        assert_eq!(of.get("ofSky"), None);
        of.set("ofCustomSky", "false");
        of.save().unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "ofCustomSky:false\n");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn caminho_prefere_o_que_existe() {
        let d = tmp_dir("caminho");
        let (a, b) = (d.join("a").join(FILE), d.join("b").join(FILE));
        assert_eq!(pick(&[a.clone(), b.clone()]), a, "sem nenhum: o do mine-rs");
        std::fs::create_dir_all(b.parent().unwrap()).unwrap();
        std::fs::write(&b, "ofSky:true\n").unwrap();
        assert_eq!(pick(&[a.clone(), b.clone()]), b, "o do lzofseven quando só ele existe");
        std::fs::create_dir_all(a.parent().unwrap()).unwrap();
        std::fs::write(&a, "").unwrap();
        assert_eq!(pick(&[a.clone(), b]), a);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn valor_invalido_cai_no_padrao_e_liga_desliga_preserva_a_variante() {
        assert_eq!(SKY.index(Some("banana"), true, 1), 1, "só o valor de desligado desliga");
        assert_eq!(SKY.index(Some("false"), true, 1), 0);
        assert_eq!(CLOUDS.index(Some("7"), false, 0), 0, "fora da lista: o padrão");
        assert_eq!(CLOUDS.index(Some(" 2 "), false, 0), 2);
        // Água "Dinâmica" (1) é ligada; ligar de novo não troca para "Ligada" (0).
        assert_eq!(WATER.index(Some("1"), true, 1), 1);
        assert_eq!(WATER.value_for(1, Some("1"), true, 1), None);
        assert_eq!(WATER.value_for(0, Some("1"), true, 1), Some("2"));
        assert_eq!(WATER.value_for(1, Some("2"), true, 1), Some("0"));
        // Ausente: grava mesmo igual ao padrão (o arquivo passa a dizer).
        assert_eq!(SKY.value_for(1, None, true, 1), Some("true"));
        assert_eq!(CLOUDS.value_for(9, Some("0"), false, 0), Some("3"), "posição além do fim: a última");
    }

    #[test]
    fn primeira_linha_vale_e_espacos_sao_ignorados() {
        let mut of = OptionsOf { path: PathBuf::new(), lines: vec!["ofSky : false".into(), "ofSky:true".into()] };
        assert_eq!(of.get("ofSky"), Some("false"));
        of.set("ofSky", "true");
        assert_eq!(of.lines, ["ofSky:true", "ofSky:true"]);
    }

    #[test]
    fn gravacao_falha_nao_deixa_lixo() {
        let d = tmp_dir("falha");
        // O destino é uma pasta: o rename falha e o temporário some.
        let p = d.join(FILE);
        std::fs::create_dir_all(p.join("x")).unwrap();
        assert!(write_atomic(&p, b"ofSky:true\n").is_err());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
