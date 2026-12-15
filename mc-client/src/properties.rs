//! Arquivos `.properties` dos pacotes (CTM e céu do OptiFine/MCPatcher), lidos como o `java.util.Properties`:
//! linhas com `#` ou `!` no começo são comentário; a chave termina no primeiro `=`, `:` ou espaço; o valor
//! perde os espaços da frente. A última ocorrência de uma chave vale.

use std::collections::HashMap;

pub fn parse(text: &str) -> HashMap<&str, &str> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let line = line.trim_start();
        if line.is_empty() || line.starts_with('#') || line.starts_with('!') {
            continue;
        }
        let end = line.find(['=', ':', ' ', '\t']).unwrap_or(line.len());
        let (key, rest) = line.split_at(end);
        let rest = rest.trim_start_matches([' ', '\t']);
        let rest = rest.strip_prefix(['=', ':']).unwrap_or(rest);
        out.insert(key, rest.trim());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn separadores_comentarios_e_espacos_como_o_java() {
        let p = parse("# céu\n! outro comentário\nstartFadeIn=4:50\nblend = add\naxis: 0.0 -0.2 0.0\nsource ./sky2.png\n\n  rotate=true  \nmatchBlocks=minecraft:stone\n");
        assert_eq!(p["startFadeIn"], "4:50");
        assert_eq!(p["blend"], "add");
        assert_eq!(p["axis"], "0.0 -0.2 0.0");
        assert_eq!(p["source"], "./sky2.png");
        assert_eq!(p["rotate"], "true");
        assert_eq!(p["matchBlocks"], "minecraft:stone");
        assert_eq!(p.len(), 6);
    }

    #[test]
    fn chave_sem_valor_e_repetida() {
        let p = parse("vazio=\nsolto\nk=1\nk=2\r\n");
        assert_eq!((p["vazio"], p["solto"], p["k"]), ("", "", "2"));
    }
}
