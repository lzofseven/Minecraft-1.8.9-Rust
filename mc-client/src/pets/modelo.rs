//! Modelo de um pet (`modelos/<id>.json`, o formato do AuratoonsMC): caixas agrupadas em ossos.
//!
//! `escala` multiplica centro, tamanho e pivô; `osso` (padrão `corpo`) é com quem a caixa se move, e o osso da
//! PRIMEIRA peça é a raiz; `centro`/`tamanho` ficam no referencial do osso (x = esquerda, y = cima, z = frente);
//! `rot` é o giro próprio da caixa em graus (Y, depois X, depois Z); `pivo` é onde `turn`/`stretch` giram e
//! escalam (padrão: o centro); `visual` é `bloco:<estado>`, `item:<material>` ou o id de uma cabeça desenhada;
//! `brilho` é a luz fixa 0..15 (sem ele vale a luz do mundo); `grupo` é uma etiqueta livre.

use serde_json::Value;

pub const MAX_PARTS: usize = 24;
/// O máximo que um modelo pode declarar em `limite` (a Caixa de Som tem 51 peças).
pub const HARD_MAX_PARTS: usize = 64;
const MAX_SIZE: f64 = 4.0;
const MAX_REACH: f64 = 8.0;

#[derive(Clone, Debug)]
pub struct Part {
    pub name: String,
    pub bone: usize,
    pub visual: String,
    pub centre: [f64; 3],
    pub size: [f64; 3],
    pub rot: [f64; 3],
    pub pivot: [f64; 3],
    /// Luz fixa 0..15, ou -1 para a luz do mundo.
    pub light: i8,
    pub group: String,
}

#[derive(Clone, Debug)]
pub struct Model {
    pub parts: Vec<Part>,
    /// Os ossos na ordem em que aparecem; o índice 0 é a raiz.
    pub bones: Vec<String>,
    /// Raio da sombra sob a raiz (0 = sem sombra).
    pub shadow: f64,
}

fn vetor(o: &Value, chave: &str, peca: &str) -> Result<[f64; 3], String> {
    let a = o.get(chave).and_then(Value::as_array).filter(|a| a.len() == 3).ok_or_else(|| format!("{peca}: '{chave}' precisa de 3 números"))?;
    let mut out = [0.0; 3];
    for (i, v) in a.iter().enumerate() {
        out[i] = v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| format!("{peca}: '{chave}' com número inválido"))?;
    }
    Ok(out)
}

fn texto(o: &Value, chave: &str) -> String {
    o.get(chave).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

impl Model {
    /// Lê e confere o texto de um modelo.
    pub fn parse(json: &str) -> Result<Self, String> {
        let root: Value = serde_json::from_str(json).map_err(|e| format!("json inválido: {e}"))?;
        let escala = root.get("escala").and_then(Value::as_f64).unwrap_or(1.0);
        if !(escala > 0.0 && escala <= 4.0) {
            return Err(format!("escala fora de (0, 4]: {escala}"));
        }
        let shadow = root.get("sombra").and_then(Value::as_f64).unwrap_or(0.0);
        if !(0.0..=2.0).contains(&shadow) {
            return Err(format!("sombra fora de 0..2: {shadow}"));
        }
        let limite = root.get("limite").and_then(Value::as_u64).map_or(MAX_PARTS, |l| l as usize);
        if !(1..=HARD_MAX_PARTS).contains(&limite) {
            return Err(format!("limite fora de 1..{HARD_MAX_PARTS}: {limite}"));
        }
        let lista = root.get("pecas").and_then(Value::as_array).filter(|l| !l.is_empty()).ok_or("modelo sem peças")?;
        if lista.len() > limite {
            return Err(format!("{} peças: o máximo é {limite}", lista.len()));
        }
        let mut parts: Vec<Part> = Vec::with_capacity(lista.len());
        let mut bones: Vec<String> = Vec::new();
        for o in lista {
            let name = texto(o, "nome");
            if name.is_empty() || parts.iter().any(|p| p.name == name) {
                return Err(format!("peça sem nome ou repetida: '{name}'"));
            }
            let mut bone = texto(o, "osso");
            if bone.is_empty() {
                bone = "corpo".into();
            }
            let visual = texto(o, "visual");
            if visual.is_empty() {
                return Err(format!("{name}: sem visual"));
            }
            let mut centre = vetor(o, "centro", &name)?;
            let mut size = vetor(o, "tamanho", &name)?;
            let rot = if o.get("rot").is_some() { vetor(o, "rot", &name)? } else { [0.0; 3] };
            let mut pivot = if o.get("pivo").is_some() { Some(vetor(o, "pivo", &name)?) } else { None };
            for i in 0..3 {
                centre[i] *= escala;
                size[i] *= escala;
                if let Some(p) = pivot.as_mut() {
                    p[i] *= escala;
                }
            }
            if size.iter().any(|v| !(*v > 0.0 && *v <= MAX_SIZE)) {
                return Err(format!("{name}: tamanho fora de (0, {MAX_SIZE}]"));
            }
            if (0..3).any(|i| centre[i].abs() > MAX_REACH || pivot.is_some_and(|p| p[i].abs() > MAX_REACH)) {
                return Err(format!("{name}: longe demais do osso (máximo {MAX_REACH})"));
            }
            let light = o.get("brilho").and_then(Value::as_i64).unwrap_or(-1);
            if !(-1..=15).contains(&light) {
                return Err(format!("{name}: brilho fora de 0..15"));
            }
            let bone = match bones.iter().position(|b| *b == bone) {
                Some(i) => i,
                None => {
                    bones.push(bone);
                    bones.len() - 1
                }
            };
            parts.push(Part { name, bone, visual, centre, size, rot, pivot: pivot.unwrap_or(centre), light: light as i8, group: texto(o, "grupo") });
        }
        Ok(Self { parts, bones, shadow })
    }

    /// Índice de um osso (0 = a raiz). O nome vem do código do pet: um nome errado é erro de programação.
    pub fn bone(&self, nome: &str) -> usize {
        self.bones.iter().position(|b| b == nome).unwrap_or_else(|| panic!("osso desconhecido: {nome}"))
    }

    /// Índice de uma peça pelo nome.
    pub fn part(&self, nome: &str) -> usize {
        self.parts.iter().position(|p| p.name == nome).unwrap_or_else(|| panic!("peça desconhecida: {nome}"))
    }

    /// As peças de um grupo, na ordem do modelo (vazio quando não há).
    pub fn group(&self, grupo: &str) -> Vec<usize> {
        (0..self.parts.len()).filter(|&i| self.parts[i].group == grupo).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_escala_ossos_e_pivo_padrao() {
        let m = Model::parse(r#"{"escala": 0.5, "sombra": 0.3, "pecas": [
            {"nome": "a", "visual": "bloco:minecraft:white_wool", "centro": [0, 1, 0], "tamanho": [1, 2, 1]},
            {"nome": "b", "osso": "cabeca", "visual": "bloco:minecraft:white_wool", "centro": [0, 0, 0], "tamanho": [1, 1, 1], "pivo": [0, 2, 0], "brilho": 15, "grupo": "g"}
        ]}"#).unwrap();
        assert_eq!(m.bones, ["corpo", "cabeca"]);
        assert_eq!(m.parts[0].centre, [0.0, 0.5, 0.0]);
        assert_eq!(m.parts[0].size, [0.5, 1.0, 0.5]);
        assert_eq!(m.parts[0].pivot, m.parts[0].centre);
        assert_eq!(m.parts[1].pivot, [0.0, 1.0, 0.0]);
        assert_eq!(m.parts[1].light, 15);
        assert_eq!(m.parts[0].light, -1);
        assert_eq!(m.group("g"), [1]);
        assert_eq!(m.bone("cabeca"), 1);
        assert_eq!(m.part("b"), 1);
    }

    #[test]
    fn recusa_modelo_invalido() {
        assert!(Model::parse("{}").is_err());
        assert!(Model::parse(r#"{"pecas": [{"nome": "a", "visual": "x", "centro": [0, 0, 0], "tamanho": [0, 1, 1]}]}"#).is_err());
        assert!(Model::parse(r#"{"pecas": [{"nome": "a", "centro": [0, 0, 0], "tamanho": [1, 1, 1]}]}"#).is_err());
        assert!(Model::parse(r#"{"pecas": [{"nome": "a", "visual": "x", "centro": [0, 0, 0], "tamanho": [1, 1, 1]}, {"nome": "a", "visual": "x", "centro": [0, 0, 0], "tamanho": [1, 1, 1]}]}"#).is_err());
        assert!(Model::parse(r#"{"escala": 9, "pecas": [{"nome": "a", "visual": "x", "centro": [0, 0, 0], "tamanho": [1, 1, 1]}]}"#).is_err());
    }
}
