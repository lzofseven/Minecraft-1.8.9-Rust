//! Configuração dos buffers e dos programas lida do fonte (`const ...` e `DRAWBUFFERS`), como o
//! `Shaders.java` do OptiFine.

/// Nomes antigos dos colortex (OptiFine 1.8.9): índice = colortexN.
pub const BUFFER_ALIASES: [&str; 8] = ["gcolor", "gdepth", "gnormal", "composite", "gaux1", "gaux2", "gaux3", "gaux4"];

/// Índice do colortex de um nome de sampler/const (`colortex3`, `gnormal`...).
pub fn buffer_index(name: &str) -> Option<usize> {
    if let Some(n) = name.strip_prefix("colortex") {
        return n.parse().ok().filter(|&n: &usize| n < 8);
    }
    BUFFER_ALIASES.iter().position(|a| *a == name)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BufferConfig {
    pub format: wgpu::TextureFormat,
    pub clear: bool,
    pub clear_color: [f32; 4],
    pub mipmap: bool,
}

#[derive(Clone, Debug)]
pub struct PackConfig {
    pub buffers: [BufferConfig; 8],
    /// `const int noiseTextureResolution` (padrão 256).
    pub noise_resolution: u32,
    /// `const float sunPathRotation`: inclinação da trajetória do sol, em graus.
    pub sun_path_rotation: f32,
    /// Sombra: `shadowMapResolution` (px), `shadowDistance` (meia largura do ortográfico, blocos) e
    /// `shadowIntervalSize` (passo com que a câmera da sombra acompanha o jogador).
    pub shadow_resolution: u32,
    pub shadow_distance: f32,
    pub shadow_interval: f32,
}

impl Default for PackConfig {
    fn default() -> Self {
        let b = BufferConfig { format: wgpu::TextureFormat::Rgba8Unorm, clear: true, clear_color: [0.0; 4], mipmap: false };
        let mut buffers = [b; 8];
        // O OptiFine limpa o gdepth com branco (profundidade "longe" dos packs antigos).
        buffers[1].clear_color = [1.0; 4];
        Self { buffers, noise_resolution: 256, sun_path_rotation: 0.0, shadow_resolution: 1024, shadow_distance: 160.0, shadow_interval: 2.0 }
    }
}

/// Formato GL → wgpu. Os sem par direto caem no mais próximo com pelo menos a mesma precisão.
pub fn format_from_gl(name: &str, rg11b10: bool) -> Option<wgpu::TextureFormat> {
    use wgpu::TextureFormat as F;
    Some(match name {
        "R8" => F::R8Unorm,
        "RG8" => F::Rg8Unorm,
        "RGB8" | "RGBA8" | "RGBA" | "RGB" => F::Rgba8Unorm,
        "R8_SNORM" => F::R8Snorm,
        "RG8_SNORM" => F::Rg8Snorm,
        "RGB8_SNORM" | "RGBA8_SNORM" => F::Rgba8Snorm,
        "R16" | "RG16" | "RGB16" | "RGBA16" | "R16_SNORM" | "RG16_SNORM" | "RGB16_SNORM" | "RGBA16_SNORM" => F::Rgba16Float,
        "R16F" => F::R16Float,
        "RG16F" => F::Rg16Float,
        "RGB16F" | "RGBA16F" => F::Rgba16Float,
        "R32F" => F::R32Float,
        "RG32F" => F::Rg32Float,
        "RGB32F" | "RGBA32F" => F::Rgba32Float,
        "R11F_G11F_B10F" if rg11b10 => F::Rg11b10Ufloat,
        "R11F_G11F_B10F" => F::Rgba16Float,
        "RGB10_A2" | "RGB5_A1" => F::Rgb10a2Unorm,
        "R8I" => F::R8Sint,
        "R8UI" => F::R8Uint,
        "R16I" => F::R16Sint,
        "R16UI" => F::R16Uint,
        "R32I" => F::R32Sint,
        "R32UI" => F::R32Uint,
        "RG8I" => F::Rg8Sint,
        "RG8UI" => F::Rg8Uint,
        "RGBA8I" | "RGB8I" => F::Rgba8Sint,
        "RGBA8UI" | "RGB8UI" => F::Rgba8Uint,
        "RGBA16I" => F::Rgba16Sint,
        "RGBA16UI" => F::Rgba16Uint,
        "RGBA32I" => F::Rgba32Sint,
        "RGBA32UI" => F::Rgba32Uint,
        _ => return None,
    })
}

/// `const <tipo> <nome> = <valor>;` → (nome, valor).
fn parse_const(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("const")?.trim_start();
    let (_ty, rest) = rest.split_once(char::is_whitespace)?;
    let (name, val) = rest.split_once('=')?;
    Some((name.trim(), val.trim().trim_end_matches(';').trim()))
}

fn parse_vec4(v: &str) -> Option<[f32; 4]> {
    let inner = v.strip_prefix("vec4")?.trim().strip_prefix('(')?.strip_suffix(')')?;
    let n: Vec<f32> = inner.split(',').filter_map(|x| x.trim().trim_end_matches('f').parse().ok()).collect();
    match n[..] {
        [a] => Some([a; 4]),
        [a, b, c, d] => Some([a, b, c, d]),
        _ => None,
    }
}

impl PackConfig {
    /// Aplica as `const` de um programa (o OptiFine junta as de todos).
    pub fn apply(&mut self, lines: &[String], rg11b10: bool) {
        for l in lines {
            let Some((name, val)) = parse_const(l) else { continue };
            let num = val.trim_end_matches('f').parse::<f32>().ok();
            match (name, num) {
                ("shadowMapResolution", Some(v)) => self.shadow_resolution = (v as u32).clamp(16, 8192),
                ("shadowDistance", Some(v)) => self.shadow_distance = v.max(1.0),
                ("shadowIntervalSize", Some(v)) => self.shadow_interval = v.max(0.0),
                _ => {}
            }
            if name == "sunPathRotation" {
                if let Ok(v) = val.trim_end_matches('f').parse() {
                    self.sun_path_rotation = v;
                }
                continue;
            }
            if name == "noiseTextureResolution" {
                if let Ok(n) = val.parse() {
                    self.noise_resolution = n;
                }
                continue;
            }
            for (suffix, kind) in [("Format", 0), ("Clear", 1), ("ClearColor", 2), ("MipmapEnabled", 3)] {
                let Some(buf) = name.strip_suffix(suffix) else { continue };
                // `colortex1ClearColor` termina em "Clear"? Não: o sufixo é testado inteiro.
                let Some(i) = buffer_index(buf) else { continue };
                let b = &mut self.buffers[i];
                match kind {
                    0 => {
                        if let Some(f) = format_from_gl(val, rg11b10) {
                            b.format = f;
                        }
                    }
                    1 => b.clear = val != "false",
                    2 => {
                        if let Some(c) = parse_vec4(val) {
                            b.clear_color = c;
                        }
                    }
                    _ => b.mipmap = val == "true",
                }
            }
        }
    }
}

/// Buffers que o .fsh grava, na ordem das saídas: `RENDERTARGETS: 0,3` ou `DRAWBUFFERS:03`.
/// Sem nenhum dos dois, o OptiFine usa 0..n das saídas escritas.
pub fn draw_buffers(lines: &[String], outputs: &[u32]) -> Vec<u32> {
    for l in lines.iter().rev() {
        if let Some(r) = l.strip_prefix("RENDERTARGETS:") {
            return r.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        }
        if let Some(d) = l.strip_prefix("DRAWBUFFERS:") {
            return d.trim().chars().filter_map(|c| c.to_digit(10)).collect();
        }
    }
    // Sem saída nenhuma (sombra só de profundidade), nenhum buffer.
    let n = outputs.iter().max().map_or(0, |m| m + 1);
    (0..n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_config_do_optifine() {
        let mut c = PackConfig::default();
        let lines: Vec<String> = [
            "const int colortex0Format = R11F_G11F_B10F;",
            "const int gaux3Format = R16F;",
            "const bool colortex1Clear = false;",
            "const vec4 colortex2ClearColor = vec4(1.0, 0.5, 0.0, 1.0);",
            "const bool gnormalMipmapEnabled = true;",
            "DRAWBUFFERS:04",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        c.apply(&lines, false);
        assert_eq!(c.buffers[0].format, wgpu::TextureFormat::Rgba16Float);
        assert_eq!(c.buffers[6].format, wgpu::TextureFormat::R16Float);
        assert!(!c.buffers[1].clear);
        assert_eq!(c.buffers[2].clear_color, [1.0, 0.5, 0.0, 1.0]);
        assert!(c.buffers[2].mipmap);
        assert_eq!(draw_buffers(&lines, &[0, 1]), vec![0, 4]);
        assert_eq!(draw_buffers(&["RENDERTARGETS: 1,3".into()], &[0, 1]), vec![1, 3]);
        assert_eq!(draw_buffers(&[], &[0, 2]), vec![0, 1, 2]);
    }
}
