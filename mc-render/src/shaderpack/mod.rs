//! Shaderpacks no formato do OptiFine (GLSL de compatibilidade), traduzidos para o wgpu via naga.

pub mod config;
pub mod glsl;
pub mod pack;
pub mod post;
pub mod pre;
pub mod props;
pub mod blockprops;
pub mod uniforms;

pub use post::{load_pack, GbCmd, Kind, LoadedPack, PipeKey, PostGpu};
pub use uniforms::ShaderInputs;

/// Programas do OptiFine 1.8.9 (mais os que packs novos trazem e o OptiFine ignora sem erro).
pub const PROGRAMS: &[&str] = &[
    "shadow", "shadow_solid", "shadow_cutout",
    "gbuffers_basic", "gbuffers_textured", "gbuffers_textured_lit", "gbuffers_skybasic", "gbuffers_skytextured",
    "gbuffers_clouds", "gbuffers_terrain", "gbuffers_terrain_solid", "gbuffers_terrain_cutout_mip",
    "gbuffers_terrain_cutout", "gbuffers_damagedblock", "gbuffers_water", "gbuffers_block", "gbuffers_beaconbeam",
    "gbuffers_item", "gbuffers_entities", "gbuffers_entities_glowing", "gbuffers_armor_glint", "gbuffers_spidereyes",
    "gbuffers_hand", "gbuffers_hand_water", "gbuffers_weather", "gbuffers_line",
    "prepare", "deferred", "deferred1", "deferred2", "deferred3", "deferred4", "deferred5", "deferred6", "deferred7",
    "composite", "composite1", "composite2", "composite3", "composite4", "composite5", "composite6", "composite7",
    "final",
];

#[cfg(test)]
mod tests {
    use super::glsl::{compile, Stage, Varyings, VertexIn};
    use super::pack::PackFs;
    use super::pre;

    /// Sonda: traduz e valida todos os programas de um pack. `MINE_RS_SHADERPACK=/caminho/pack.zip`
    /// (opções em `<pack>.txt` ao lado, como no OptiFine). Imprime o primeiro erro de cada arquivo.
    #[test]
    #[ignore]
    fn sonda_shaderpack() {
        let Some(path) = std::env::var_os("MINE_RS_SHADERPACK") else { return };
        let path = std::path::PathBuf::from(path);
        let fs = PackFs::open(&path).expect("abrir pack");
        let opts = std::fs::read_to_string(format!("{}.txt", path.display())).map(|t| pre::parse_options_txt(&t)).unwrap_or_default();
        let (mut ok, mut fail) = (0, 0);
        for dir in ["", "world0", "world-1", "world1"] {
            let files = fs.list(dir);
            for prog in super::PROGRAMS {
                // Modo de vértice com que cada programa é usado no jogo.
                let vin = if super::post::POST_PROGRAMS.contains(prog) {
                    VertexIn::Quad
                } else if prog.contains("sky") || prog.contains("clouds") || prog.contains("weather") {
                    VertexIn::Sky
                } else if prog.contains("terrain") || prog.contains("water") || prog.starts_with("shadow") {
                    VertexIn::Terrain
                } else {
                    VertexIn::Entity
                };
                let mut vary = Varyings::default();
                for (ext, stage) in [("vsh", Stage::Vertex), ("fsh", Stage::Fragment)] {
                    let name = format!("{prog}.{ext}");
                    if !files.contains(&name) {
                        continue;
                    }
                    let rel = if dir.is_empty() { name } else { format!("{dir}/{name}") };
                    match compile(&fs, &rel, stage, vin, None, &opts, &mut vary) {
                        Ok((tr, _)) => {
                            ok += 1;
                            println!("OK   {rel} (samplers {}, saídas {:?})", tr.samplers.len(), tr.outputs);
                            if std::env::var_os("MINE_RS_SHADERPACK_DUMP").is_some_and(|v| v == "tudo") {
                                std::fs::write(format!("/tmp/sonda-{}.glsl", rel.replace('/', "_")), &tr.source).unwrap();
                            }
                        }
                        Err(e) => {
                            fail += 1;
                            let short: String = e.lines().take(12).collect::<Vec<_>>().join("\n     ");
                            println!("ERRO {rel}\n     {short}");
                            if std::env::var_os("MINE_RS_SHADERPACK_DUMP").is_some() {
                                let raw = pre::load(&fs, &rel, &opts).unwrap();
                                let (a, d) = pre::conditionals(&pre::strip_comments(&raw), &pre::optifine_defines()).unwrap();
                                if let Ok(t) = super::glsl::translate(&a, &d, stage, vin, None, &mut Varyings::default()) {
                                    let out = format!("/tmp/sonda-{}.glsl", rel.replace('/', "_"));
                                    std::fs::write(&out, t.source).unwrap();
                                }
                            }
                        }
                    }
                }
            }
        }
        println!("\nsonda: {ok} ok, {fail} com erro");
    }
}
