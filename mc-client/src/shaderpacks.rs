//! Pastas de shaderpacks e a escolha nas opções de vídeo (`GuiShaders` do OptiFine, numa opção que alterna).

use std::path::PathBuf;

/// Onde procurar: a pasta do mine-rs e a `shaderpacks` da instância Java (`<.minecraft>`).
pub fn dirs() -> Vec<PathBuf> {
    let java = mc_render::resources::minecraft_dir().map(|d| d.join("shaderpacks"));
    [Some(crate::settings::config_dir().join("shaderpacks")), java].into_iter().flatten().collect()
}

/// Packs disponíveis (zip ou pasta com `shaders/`), por nome, sem repetir.
pub fn list() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for d in dirs() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let ok = (p.is_file() && name.to_ascii_lowercase().ends_with(".zip")) || p.join("shaders").is_dir();
            if ok && !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out.sort_by_key(|n| n.to_ascii_lowercase());
    out
}

pub fn path_of(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    dirs().into_iter().map(|d| d.join(name)).find(|p| p.exists())
}

/// Próximo da lista ("" = desligado, depois cada pack, depois desligado de novo).
pub fn next(cur: &str) -> String {
    let l = list();
    match l.iter().position(|n| n == cur) {
        Some(i) if i + 1 < l.len() => l[i + 1].clone(),
        Some(_) => String::new(),
        None => l.first().cloned().unwrap_or_default(),
    }
}

/// Nome para o botão: sem `.zip` e curto.
pub fn short_name(name: &str) -> String {
    let n = name.strip_suffix(".zip").unwrap_or(name);
    if n.chars().count() > 18 {
        format!("{}…", n.chars().take(17).collect::<String>())
    } else {
        n.to_string()
    }
}
