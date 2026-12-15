//! Arquivos de um shaderpack (pasta ou .zip), com os caminhos relativos à pasta `shaders/`.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

pub enum PackFs {
    Dir(PathBuf),
    /// Conteúdo de `shaders/` lido do zip de uma vez (os packs têm poucos MB).
    Zip(HashMap<String, Vec<u8>>),
}

impl PackFs {
    pub fn open(path: &Path) -> Result<Self, String> {
        if path.is_dir() {
            let dir = path.join("shaders");
            if !dir.is_dir() {
                return Err(format!("{}: sem a pasta shaders/", path.display()));
            }
            return Ok(PackFs::Dir(dir));
        }
        let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))?;
        // O `shaders/` pode estar dentro de uma pasta com o nome do pack.
        let mut prefix = None;
        for i in 0..zip.len() {
            let name = zip.by_index(i).map_err(|e| e.to_string())?.name().to_string();
            if let Some(p) = name.find("shaders/") {
                if p == 0 || name[..p].ends_with('/') {
                    let cand = name[..p + "shaders/".len()].to_string();
                    if prefix.as_ref().map_or(true, |old: &String| cand.len() < old.len()) {
                        prefix = Some(cand);
                    }
                }
            }
        }
        let prefix = prefix.ok_or_else(|| format!("{}: sem a pasta shaders/", path.display()))?;
        let mut files = HashMap::new();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
            if f.is_dir() {
                continue;
            }
            if let Some(rel) = f.name().strip_prefix(prefix.as_str()) {
                let rel = rel.to_string();
                let mut buf = Vec::new();
                f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
                files.insert(rel, buf);
            }
        }
        Ok(PackFs::Zip(files))
    }

    /// `rel` sem barra inicial, separado por `/`.
    pub fn read(&self, rel: &str) -> Option<Vec<u8>> {
        let rel = normalize(rel)?;
        match self {
            PackFs::Dir(d) => std::fs::read(d.join(&rel)).ok(),
            PackFs::Zip(m) => m.get(&rel).cloned(),
        }
    }

    pub fn read_text(&self, rel: &str) -> Option<String> {
        self.read(rel).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// Arquivos diretamente dentro de `dir` ("" = raiz de `shaders/`).
    pub fn list(&self, dir: &str) -> Vec<String> {
        let mut out = Vec::new();
        match self {
            PackFs::Dir(d) => {
                if let Ok(rd) = std::fs::read_dir(d.join(dir)) {
                    for e in rd.flatten() {
                        if e.path().is_file() {
                            out.push(e.file_name().to_string_lossy().into_owned());
                        }
                    }
                }
            }
            PackFs::Zip(m) => {
                let pre = if dir.is_empty() { String::new() } else { format!("{dir}/") };
                for k in m.keys() {
                    if let Some(rest) = k.strip_prefix(pre.as_str()) {
                        if !rest.contains('/') {
                            out.push(rest.to_string());
                        }
                    }
                }
            }
        }
        out.sort();
        out
    }
}

/// Resolve `.` e `..`; `None` se sair de `shaders/`.
pub fn normalize(rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for p in rel.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}
