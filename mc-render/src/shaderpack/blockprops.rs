//! `block.properties`: `block.<valor>=<blocos>` dá o `mc_Entity.x` de cada bloco (`BlockAliases` do OptiFine).
//! Os blocos vêm por nome (`minecraft:water`, `water`), id numérico (`8`) ou com meta/propriedades
//! (`stone:1`, `double_plant:half=lower`); como o vértice só leva o id, o primeiro valor de cada id vale.

use super::pack::PackFs;
use super::pre;

/// Tabela id (0..255) → `mc_Entity.x`. Blocos fora do arquivo ficam com o próprio id, como no OptiFine 1.8.9.
pub fn load(fs: &PackFs, dim_dir: &str, names: &[(u16, &str)], errors: &mut Vec<String>) -> Option<Vec<f32>> {
    let src = fs.read_text(&format!("{dim_dir}/block.properties")).or_else(|| fs.read_text("block.properties"))?;
    let filtered: String = super::props::join_continuations(&src)
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            // `# texto` é comentário de properties; só as diretivas passam.
            !t.starts_with('#') || ["#if", "#ifdef", "#ifndef", "#elif", "#else", "#endif", "#define", "#undef"].iter().any(|k| t.starts_with(k) && t[k.len()..].chars().next().map_or(true, |c| !c.is_alphanumeric()))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let active = match pre::conditionals(&filtered, &pre::optifine_defines()) {
        Ok((a, _)) => a,
        Err(e) => {
            errors.push(format!("block.properties: {e}"));
            return None;
        }
    };
    Some(parse(&active, names))
}

pub fn parse(src: &str, names: &[(u16, &str)]) -> Vec<f32> {
    let mut map: Vec<f32> = (0..256).map(|i| i as f32).collect();
    let mut set = [false; 256];
    let id_of = |n: &str| -> Option<u16> {
        if let Ok(id) = n.parse::<u16>() {
            return Some(id);
        }
        let full = if n.contains(':') { n.to_string() } else { format!("minecraft:{n}") };
        names.iter().find(|(_, b)| *b == full).map(|(id, _)| *id)
    };
    for line in src.lines() {
        let Some(rest) = line.trim().strip_prefix("block.") else { continue };
        let Some((val, blocks)) = rest.split_once('=') else { continue };
        let Ok(val) = val.trim().parse::<f32>() else { continue };
        for tok in blocks.split_whitespace() {
            // `dominio:nome[:meta|:prop=valor...]`; sem domínio é minecraft.
            let parts: Vec<&str> = tok.split(':').collect();
            let name = match parts.as_slice() {
                [n] => n.to_string(),
                [a, b, ..] if a.parse::<u16>().is_err() && !b.contains('=') && b.parse::<u16>().is_err() => format!("{a}:{b}"),
                [n, ..] => n.to_string(),
                [] => continue,
            };
            if let Some(id) = id_of(&name).filter(|&id| id < 256) {
                if !set[id as usize] {
                    set[id as usize] = true;
                    map[id as usize] = val;
                }
            }
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nomes_ids_e_propriedades() {
        let names = [(8, "minecraft:flowing_water"), (9, "minecraft:water"), (18, "minecraft:leaves"), (175, "minecraft:double_plant"), (95, "minecraft:stained_glass")];
        let src = "block.10008 = minecraft:water minecraft:flowing_water mod:coisa\nblock.10018 = minecraft:leaves 31\n\
                   block.10175 = minecraft:double_plant:half=lower\nblock.10176 = minecraft:double_plant:half=upper\nblock.10079 = stained_glass";
        let m = parse(src, &names);
        assert_eq!(m[8], 10008.0);
        assert_eq!(m[9], 10008.0);
        assert_eq!(m[18], 10018.0);
        assert_eq!(m[31], 10018.0);
        assert_eq!(m[175], 10175.0, "o primeiro valor do id vale");
        assert_eq!(m[95], 10079.0);
        assert_eq!(m[1], 1.0, "fora do arquivo: o próprio id");
    }
}
