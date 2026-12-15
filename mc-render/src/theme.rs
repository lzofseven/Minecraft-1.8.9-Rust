//! Tokens do tema Vidro, a única aparência das telas do mod (menu do RSHIFT, editor de HUD, HUDs, avisos) e a base
//! do overlay do Mush: cores, raios, tamanhos de texto, espaçamentos, tempos das animações e os estilos do vidro.
//! Tudo o que as telas do mod pintam sai daqui; número de cor ou de medida espalhado pelas telas é bug.
//!
//! Com vidro (a superfície aceita cópia e o "Vidro líquido" está ligado) as telas usam o vidro líquido de antes do
//! redesenho (os estilos `GlassStyle::PANEL`/`CARD`/`hud` do Liquid Glass Studio, nas opções do RSHIFT): o painel
//! com a tinta [`SURFACE`] e, por cima dele, cartões, botões, campos e o trilho das abas também de vidro, na mesma
//! captura do quadro que o painel (o shader compõe a tinta do painel e a do cartão; nada de copiar e desfocar de
//! novo). Sem vidro, as mesmas cores viram superfícies sólidas ([`SURFACE_SOLID`], [`ELEVATED`], [`SUNKEN`]).
//!
//! Contraste: o texto precisa de 4,5:1 sobre o fundo real, que no vidro depende do que está atrás. A tinta do painel
//! escurece só onde o fundo passa do teto [`PANEL_LUMA_MAX`] (no shader do `crate::glass`; no escuro é a do vidro de
//! antes); [`glass_over`] reproduz a conta e os testes varrem do preto ao branco (e cores de céu, grama e areia) atrás
//! do painel e dos cartões.

use crate::ui::{GlassBase, GlassStyle};

// ------------------------------------------------------------------ cores (ARGB)

/// Painel: a tinta do vidro (o alfa vem do estilo) e, sem vidro, a base da superfície sólida.
pub const SURFACE: u32 = 0xFF0E_1016;
/// Painel sem vidro: opaco, para o mundo e os HUDs atrás não brigarem com o texto.
pub const SURFACE_SOLID: u32 = 0xFF17_1C27;
/// Superfície elevada (cartões, linhas de opção, campos de busca): branco por cima do painel.
pub const ELEVATED: u32 = 0x0FFF_FFFF;
/// A elevada sob o mouse.
pub const ELEVATED_HOVER: u32 = 0x1AFF_FFFF;
/// Rebaixada (trilho de controles segmentados, fundo de campo de texto): escurece o painel.
pub const SUNKEN: u32 = 0x3800_0000;
/// Linhas e contornos finos.
pub const LINE: u32 = 0x1FFF_FFFF;
/// Contorno de um cartão sob o mouse.
pub const HOVER_LINE: u32 = 0x59FF_FFFF;
/// Texto principal.
pub const TEXT: u32 = 0xFFF5_F7FA;
/// Texto secundário (descrições, legendas, rótulos fora de foco, marcadores de campo vazio).
pub const TEXT_2: u32 = 0xFFC0_C7D2;
/// O único acento: seleção (aba, segmento, chip), botão principal, preenchimento de slider, foco.
pub const ACCENT: u32 = 0xFF35_6AE6;
/// Texto sobre o acento.
pub const ON_ACCENT: u32 = 0xFFFF_FFFF;
/// Sucesso e perigo: só para liga/desliga (chave ligada) e o erro de uma opção.
pub const SUCCESS: u32 = 0xFF30_D158;
pub const DANGER: u32 = 0xFFFF_9C9C;
/// Chave desligada e botão de chave.
pub const SWITCH_OFF: u32 = 0x3DFF_FFFF;
pub const KNOB: u32 = 0xFFFF_FFFF;
/// Sombra dos painéis sem vidro e escurecimento do mundo atrás do menu.
pub const SHADOW: u32 = 0x5C00_0000;
pub const BACKDROP: u32 = 0x4A00_0000;
/// Com o vidro o mundo fica mais claro atrás (o do vidro de antes): o painel já separa o resto pelo desfoque.
pub const BACKDROP_GLASS: u32 = 0x2600_0000;

// ------------------------------------------------------------------ medidas (px do canvas do menu / px da GUI)

/// Raios: pequeno (chips, campos, chaves), médio (cartões, botões) e grande (painéis).
pub const RADIUS_S: f32 = 6.0;
pub const RADIUS_M: f32 = 10.0;
pub const RADIUS_L: f32 = 14.0;

/// Espaçamentos.
pub const SPACE_1: f32 = 4.0;
pub const SPACE_2: f32 = 8.0;
pub const SPACE_3: f32 = 12.0;
pub const SPACE_4: f32 = 16.0;

/// Os três tamanhos de texto sobre a `LzFont` (Inter): título, corpo e legenda. O corpo e a legenda são as fontes
/// rasterizadas nesse tamanho; o título é o corpo (SemiBold) ampliado.
pub const TEXT_TITLE: f32 = 16.0;
pub const TEXT_BODY: f32 = 11.0;
pub const TEXT_CAPTION: f32 = 8.5;

/// Altura das linhas de controle (campos, botões, abas) e do cabeçalho dos painéis.
pub const CONTROL_H: f32 = 26.0;
/// Chave liga/desliga.
pub const SWITCH_W: f32 = 28.0;
pub const SWITCH_H: f32 = 16.0;

// ------------------------------------------------------------------ movimento

/// Hover e mudanças de estado pequenas, em segundos.
pub const MOTION_HOVER: f32 = 0.12;
/// Abertura de telas e entrada de avisos.
pub const MOTION_OPEN: f32 = 0.18;

/// Fração andada em `dt` de uma aproximação exponencial que chega a 95% em `duration` (`lz_interface.animacoes`
/// desligado: tudo instantâneo).
pub fn approach(dt: f32, duration: f32, animations: bool) -> f32 {
    if !animations || duration <= 0.0 {
        return 1.0;
    }
    1.0 - (-dt * 3.0 / duration).exp()
}

/// `easeOutCubic`.
pub fn ease_out(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

// ------------------------------------------------------------------ vidro

/// Alfa da tinta do painel (o do vidro líquido de antes: 0x5C, vezes o 0,8 do shader) e o teto da luma do fundo sob
/// ela: no céu e na neve a tinta escurece só até ali, para o texto seguir com 4,5:1; no escuro fica a de antes.
pub const PANEL_TINT_A: f32 = 0x5C as f32 / 255.0 * 0.8;
pub const PANEL_LUMA_MAX: f32 = 0.24;

/// O painel de vidro das telas do mod e do overlay do Mush: o `GlassStyle::PANEL` do vidro líquido de antes (lente
/// 14/26, desfoque 0,9 vezes a opção "Desfoque", sombra), com a tinta do tema e adaptativa.
pub const GLASS_PANEL: GlassStyle = GlassStyle { tint: 0x5C00_0000 | (SURFACE & 0xFF_FFFF), radius: RADIUS_L, luma_max: PANEL_LUMA_MAX, ..GlassStyle::PANEL };

/// Cartões, linhas de opção e botões comuns sobre o painel: o vidro dos cartões de antes (`GlassStyle::CARD`: lente
/// 5/6 e a tinta branca do cartão pela metade), na mesma captura do painel desenhado embaixo (o desfoque é o dele e
/// o miolo parado é só a tinta por cima).
pub const GLASS_CARD: GlassStyle = GlassStyle { tint: 0x0BFF_FFFF, radius: RADIUS_M, base: Some(GlassBase::of(&GLASS_PANEL)), ..GlassStyle::CARD };

/// Campos, botões de ícone e o trilho das abas: o vidro rebaixado (a tinta escura dos campos de antes, pela metade).
pub const GLASS_SUNKEN: GlassStyle = GlassStyle { tint: 0x1900_0000, radius: RADIUS_S, ..GLASS_CARD };

/// Quanto o vidro acende sob o mouse (`isInteractive`, somado à cor): o texto secundário segue com 4,5:1.
pub const GLASS_GLOW: f32 = 0.04;
/// Quanto um vidro sob o mouse cresce de cada lado (o `isInteractive` de antes).
pub const GLASS_GROW: f32 = 0.8;

/// Vidro de um HUD com fundo (a cor dele como tinta): a lente dos HUDs de antes (`GlassStyle::hud`) com a tinta
/// adaptativa do painel.
pub fn glass_hud_tinted(bg: u32, radius: f32) -> GlassStyle {
    GlassStyle { luma_max: PANEL_LUMA_MAX, ..GlassStyle::hud(bg, radius) }
}

/// Vidro dos painéis do jogo (lista do TAB, placar lateral): o dos HUDs, com a tinta do painel.
pub fn glass_hud(radius: f32) -> GlassStyle {
    glass_hud_tinted(GLASS_PANEL.tint, radius)
}

// ------------------------------------------------------------------ cores: contas

/// A cor com o alfa multiplicado por `f`.
pub fn fade(c: u32, f: f32) -> u32 {
    let a = ((c >> 24) as f32 * f.clamp(0.0, 1.0)).round() as u32;
    a << 24 | (c & 0xFF_FFFF)
}

/// Mistura canal a canal (alfa incluído).
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| {
        let (x, y) = ((a >> s) & 255, (b >> s) & 255);
        ((x as f32 + (y as f32 - x as f32) * t).round() as u32) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

fn rgb(c: u32) -> [f32; 3] {
    [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0]
}

fn pack(c: [f32; 3]) -> u32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    0xFF00_0000 | b(c[0]) << 16 | b(c[1]) << 8 | b(c[2])
}

/// `fg` (com alfa) por cima de `bg` opaco, como a mistura da GUI (no espaço sRGB, a vista sem sRGB da superfície).
pub fn over(fg: u32, bg: u32) -> u32 {
    let a = (fg >> 24) as f32 / 255.0;
    let (f, b) = (rgb(fg), rgb(bg));
    pack([b[0] + (f[0] - b[0]) * a, b[1] + (f[1] - b[1]) * a, b[2] + (f[2] - b[2]) * a])
}

/// O centro de um vidro sobre um fundo `bg` (já desfocado), com o brilho de toque `glow`: a conta do `fs_glass`
/// (a tinta do vidro de baixo, se houver, depois a dele, as duas adaptativas, e o brilho somado).
pub fn glass_over(bg: u32, st: &GlassStyle, glow: f32) -> u32 {
    let tint = |b: [f32; 3], c: u32, luma_max: f32| {
        let t = rgb(c);
        let a = adapt_alpha(b, (c >> 24) as f32 / 255.0 * 0.8, luma_max, t);
        [b[0] + (t[0] - b[0]) * a, b[1] + (t[1] - b[1]) * a, b[2] + (t[2] - b[2]) * a]
    };
    let mut b = rgb(bg);
    if let Some(base) = st.base {
        b = tint(b, base.tint, base.luma_max);
    }
    pack(tint(b, st.tint, st.luma_max).map(|v| v + glow))
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// O alfa da tinta `t` sobre o fundo `bg` (o mesmo `adaptAlpha` do shader): o da tinta ou, com o fundo acima do teto
/// `luma_max`, o que basta para a mistura chegar nele (0 = tinta fixa). Tinta tão clara quanto o teto não escurece.
pub fn adapt_alpha(bg: [f32; 3], a: f32, luma_max: f32, t: [f32; 3]) -> f32 {
    let lt = luma(t);
    if luma_max <= 0.0 || lt >= luma_max {
        return a;
    }
    let l = luma(bg);
    a.max((l - luma_max) / (l - lt).max(0.001)).clamp(0.0, 1.0)
}

/// Luminância relativa (WCAG 2.x).
pub fn luminance(c: u32) -> f32 {
    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let [r, g, b] = rgb(c);
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// Razão de contraste WCAG entre duas cores opacas.
pub fn contrast(a: u32, b: u32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fundos atrás do painel: cinzas do preto ao branco e as cores típicas do jogo (céu, grama, areia, neve).
    fn backdrops() -> Vec<u32> {
        let mut v: Vec<u32> = (0..=255u32).step_by(5).map(|g| 0xFF00_0000 | g << 16 | g << 8 | g).collect();
        v.extend([0xFF78_A7FF, 0xFF8C_BEFF, 0xFFD2_C896, 0xFF5A_8C3C, 0xFFFF_FFB4, 0xFFFF_F0C8, 0xFFF0_F4FF]);
        v
    }

    /// O fundo de cada componente chapado sobre o painel, com e sem vidro, no pior caso de cada fundo.
    fn surfaces(on: u32) -> Vec<u32> {
        let mut v = Vec::new();
        for bg in backdrops() {
            v.push(over(on, glass_over(bg, &GLASS_PANEL, 0.0)));
            v.push(over(on, over(SURFACE_SOLID, bg)));
        }
        v
    }

    fn worst(fg: u32, on: u32) -> f32 {
        surfaces(on).into_iter().map(|bg| contrast(fg, bg)).fold(f32::INFINITY, f32::min)
    }

    /// O pior contraste de `fg` sobre um vidro (com o de baixo, se tiver) em todos os fundos.
    fn worst_glass(fg: u32, st: &GlassStyle, glow: f32) -> f32 {
        backdrops().into_iter().map(|bg| contrast(fg, glass_over(bg, st, glow))).fold(f32::INFINITY, f32::min)
    }

    #[test]
    fn contraste_do_texto_no_painel_e_nos_cartoes() {
        // Sem nada por cima (0 de alfa) é o próprio painel; as chapadas por cima do vidro são o chip, os quadrinhos
        // dos ícones e, sem vidro, os cartões.
        for (nome, on) in [("painel", 0u32), ("elevada", ELEVATED), ("elevada com hover", ELEVATED_HOVER), ("rebaixada", SUNKEN)] {
            for (txt, c) in [("texto", TEXT), ("secundário", TEXT_2)] {
                let w = worst(c, on);
                assert!(w >= 4.5, "{txt} sobre {nome}: {w:.2}:1 < 4,5:1");
            }
        }
        // O erro de uma opção aparece no rodapé, sobre o painel.
        let w = worst(DANGER, 0);
        assert!(w >= 4.5, "erro sobre o painel: {w:.2}:1");
    }

    #[test]
    fn contraste_nos_cartoes_de_vidro() {
        // Cartões, linhas de opção, botões e campos de vidro sobre o painel, parados e sob o mouse (acesos).
        for (nome, st) in [("cartão de vidro", GLASS_CARD), ("campo de vidro", GLASS_SUNKEN)] {
            for glow in [0.0, GLASS_GLOW] {
                for (txt, c) in [("texto", TEXT), ("secundário", TEXT_2)] {
                    let w = worst_glass(c, &st, glow);
                    assert!(w >= 4.5, "{txt} sobre {nome} (brilho {glow}): {w:.2}:1 < 4,5:1");
                }
            }
        }
        // O cartão de vidro sobre o painel é o painel com a tinta do cartão por cima (a mesma conta do shader).
        for bg in backdrops() {
            let panel = glass_over(bg, &GLASS_PANEL, 0.0);
            let card = glass_over(bg, &GLASS_CARD, 0.0);
            let flat = glass_over(panel, &GlassStyle { base: None, ..GLASS_CARD }, 0.0);
            let d = |s: u32| ((card >> s) & 255).abs_diff((flat >> s) & 255);
            assert!(d(16) <= 1 && d(8) <= 1 && d(0) <= 1, "{bg:08X}: {card:08X} x {flat:08X}");
        }
    }

    #[test]
    fn vidro_e_o_de_antes() {
        // Os parâmetros do vidro líquido de antes do redesenho (2a5ed2d), que as opções do RSHIFT multiplicam.
        let p = GLASS_PANEL;
        assert_eq!((p.thickness, p.refract, p.blur, p.shadow, p.shadow_factor), (14.0, 26.0, 0.9, 14.0, 0.25));
        assert_eq!(p.tint >> 24, 0x5C);
        let c = GLASS_CARD;
        assert_eq!((c.thickness, c.refract), (5.0, 6.0));
        assert_eq!(c.base, Some(GlassBase::of(&GLASS_PANEL)));
        let h = glass_hud(RADIUS_S);
        assert_eq!((h.thickness, h.refract, h.shadow_factor, h.luma_max), (9.0, 18.0, 0.0, PANEL_LUMA_MAX));
        // HUD com fundo: a cor dele vira a tinta, com o alfa no máximo o do painel.
        assert_eq!(glass_hud_tinted(0xFF33_2211, 4.0).tint, 0x5C33_2211);
        assert_eq!(glass_hud_tinted(0x2033_2211, 6.0).tint, 0x2033_2211);
    }

    #[test]
    fn contraste_sobre_o_acento() {
        // Texto da aba escolhida, do botão principal, do chip e o ícone do aviso.
        assert!(contrast(ON_ACCENT, ACCENT) >= 4.5, "{:.2}", contrast(ON_ACCENT, ACCENT));
    }

    #[test]
    fn tinta_adaptativa_escurece_so_o_necessario() {
        let a = (GLASS_PANEL.tint >> 24) as f32 / 255.0 * 0.8;
        assert!((a - PANEL_TINT_A).abs() < 0.01);
        let t = rgb(GLASS_PANEL.tint);
        let fixed = GlassStyle { luma_max: 0.0, ..GLASS_PANEL };
        // Do preto até onde a tinta de antes já basta, o painel é o de antes.
        for g in [0.0, 0.1, 0.2, 0.3] {
            assert_eq!(adapt_alpha([g; 3], a, PANEL_LUMA_MAX, t), a, "{g}");
        }
        let grey = |g: f32| pack([g; 3]);
        assert_eq!(glass_over(grey(0.2), &GLASS_PANEL, 0.0), glass_over(grey(0.2), &fixed, 0.0));
        // Mais claro: a mistura para no teto (o branco não passa dele) e fica mais escura que a tinta fixa.
        for g in [0.4, 0.6, 0.8, 1.0] {
            let al = adapt_alpha([g; 3], a, PANEL_LUMA_MAX, t);
            assert!(al > a, "{g}: {al}");
            let l = luma([g + (t[0] - g) * al, g + (t[1] - g) * al, g + (t[2] - g) * al]);
            assert!((l - PANEL_LUMA_MAX).abs() < 1e-4, "{g}: luma {l}");
        }
        assert!(luminance(glass_over(0xFFFF_FFFF, &GLASS_PANEL, 0.0)) < luminance(glass_over(0xFFFF_FFFF, &fixed, 0.0)));
        // Sem teto (0), o alfa é o da tinta; fundo mais escuro que a própria tinta não divide por zero.
        assert_eq!(adapt_alpha([1.0; 3], a, 0.0, t), a);
        assert_eq!(adapt_alpha(t, a, PANEL_LUMA_MAX, t), a);
        // HUD com fundo claro (a cor do jogador como tinta): não vira um bloco opaco no céu, fica a tinta dele.
        let light = glass_hud_tinted(0x80E0_E0E0, 6.0);
        let la = (light.tint >> 24) as f32 / 255.0 * 0.8;
        for g in [0.3, 0.7, 1.0] {
            assert_eq!(adapt_alpha([g; 3], la, light.luma_max, rgb(light.tint)), la, "{g}");
        }
    }

    #[test]
    fn animacao_respeita_a_opcao() {
        assert_eq!(approach(0.016, MOTION_HOVER, false), 1.0);
        let mut v = 0.0;
        for _ in 0..((MOTION_HOVER / 0.004) as usize) {
            v += (1.0 - v) * approach(0.004, MOTION_HOVER, true);
        }
        assert!((0.93..0.97).contains(&v), "{v}");
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(0.0), 0.0);
    }

    #[test]
    fn contas_de_cor() {
        assert_eq!(over(0x8000_0000, 0xFFFF_FFFF), 0xFF7F_7F7F);
        assert_eq!(fade(0xFF11_2233, 0.5), 0x8011_2233);
        assert_eq!(mix(0xFF00_0000, 0xFFFF_FFFF, 1.0), 0xFFFF_FFFF);
        assert!((contrast(0xFFFF_FFFF, 0xFF00_0000) - 21.0).abs() < 0.01);
    }
}
