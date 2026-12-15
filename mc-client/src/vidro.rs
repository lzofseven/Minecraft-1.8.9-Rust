//! Componentes do tema Vidro, num caminho só para todas as telas do mod (menu do RSHIFT, editor de HUD, avisos):
//! painel, cartão, pílula, chave, abas, chip, botão, busca, aviso, ícones e barra de rolagem. As medidas e as cores
//! vêm de [`mc_render::theme`]; aqui só se monta. Nada aloca por quadro: textos cortados com `LzFont::draw_fit`,
//! números num `String` de rascunho reaproveitado e a animação guardada por chave numérica.

use crate::lzhud::LzFont;
use crate::mush::MushFonts;
use mc_render::theme as t;
use mc_render::ui::{GlassStyle, UiBatch};
use std::collections::HashMap;
use std::fmt::Write as _;

pub use mc_render::theme::{fade, mix};

/// Chave de animação de um elemento: o nome (FNV-1a) misturado com o índice. Sem alocação.
pub const fn key(tag: &str, i: usize) -> u64 {
    let b = tag.as_bytes();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut k = 0;
    while k < b.len() {
        h ^= b[k] as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
        k += 1;
    }
    h ^ (i as u64).wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// Aproximações por chave (hover, chaves, abas deslizando), uma por tela. Os tempos são os do tema; com
/// `lz_interface.animacoes` desligado tudo vai direto ao alvo.
#[derive(Default)]
pub struct Anim {
    v: HashMap<u64, f32>,
    pub dt: f32,
    pub on: bool,
}

impl Anim {
    /// Vai de onde está até `target` em `duration` segundos (95%); começa no alvo.
    pub fn ease(&mut self, key: u64, target: f32, duration: f32) -> f32 {
        let k = t::approach(self.dt, duration, self.on);
        let v = self.v.entry(key).or_insert(target);
        *v += (target - *v) * k;
        if (target - *v).abs() < 0.0005 {
            *v = target;
        }
        *v
    }
    /// Hover e estados liga/desliga: 0 ou 1 em [`t::MOTION_HOVER`].
    pub fn hover(&mut self, key: u64, on: bool) -> f32 {
        self.ease(key, if on { 1.0 } else { 0.0 }, t::MOTION_HOVER)
    }
    pub fn set(&mut self, key: u64, value: f32) {
        self.v.insert(key, value);
    }
    pub fn get(&self, key: u64) -> Option<f32> {
        self.v.get(&key).copied()
    }
}

/// Escreve no rascunho e devolve o texto (o `format!` sem alocar depois do primeiro quadro).
pub fn fmt<'b>(buf: &'b mut String, args: std::fmt::Arguments) -> &'b str {
    buf.clear();
    let _ = buf.write_fmt(args);
    buf.as_str()
}

pub fn hit(mx: f32, my: f32, x: f32, y: f32, w: f32, h: f32) -> bool {
    mx >= x && my >= y && mx < x + w && my < y + h
}

/// Tipo de botão: o principal (acento) ou o comum (superfície elevada).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    Primary,
    Secondary,
}

/// O pincel das telas: fontes, transformação base, px físicos por unidade (linhas do GL), a opacidade da entrada e se
/// a tela desenha sobre o painel de vidro (cartões, botões e campos de vidro na mesma captura dele).
pub struct Kit<'a> {
    pub f: &'a MushFonts,
    pub base: [f32; 6],
    pub px: f32,
    pub a: f32,
    pub glass: bool,
}

impl Kit<'_> {
    /// Cor com a opacidade da tela.
    pub fn c(&self, col: u32) -> u32 {
        fade(col, self.a)
    }
    /// O mesmo pincel com outra opacidade (entrada em cascata dos cartões, barras que somem).
    pub fn with_alpha(&self, a: f32) -> Kit<'_> {
        Kit { f: self.f, base: self.base, px: self.px, a, glass: self.glass }
    }
    /// O mesmo pincel sobre uma superfície chapada por cima do painel (popup): os componentes ficam chapados, porque
    /// o vidro da tela é desenhado junto com o painel, por baixo de tudo o que vem depois.
    pub fn solid(&self) -> Kit<'_> {
        Kit { glass: false, ..self.with_alpha(self.a) }
    }

    // -------------------------------------------------------------- texto (3 tamanhos)

    fn title_k() -> f32 {
        t::TEXT_TITLE / t::TEXT_BODY
    }
    pub fn title_w(&self, s: &str) -> f32 {
        self.f.bold.width(s) * Self::title_k()
    }
    /// Desenha `f` com a origem em (`x`, `y`) e escala `k` sobre a transformação atual.
    pub fn scaled(&self, ui: &mut UiBatch, k: f32, x: f32, y: f32, f: impl FnOnce(&mut UiBatch)) {
        let [a, b, c, d, tx, ty] = ui.transform.unwrap_or(self.base);
        let saved = ui.transform;
        ui.transform = Some([a * k, b * k, c * k, d * k, tx + a * x + c * y, ty + b * x + d * y]);
        f(ui);
        ui.transform = saved;
    }
    /// Título: a SemiBold do corpo ampliada para [`t::TEXT_TITLE`].
    pub fn title(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, col: u32) {
        let k = Self::title_k();
        let [a, _, _, d, tx, ty] = ui.transform.unwrap_or(self.base);
        let saved = ui.transform;
        ui.transform = Some([a * k, 0.0, 0.0, d * k, tx + a * x * (1.0 - k), ty + d * y * (1.0 - k)]);
        self.f.bold.draw(ui, s, x, y, self.c(col), 0.0);
        ui.transform = saved;
    }
    /// Rótulo (SemiBold, corpo), cortado em `max`.
    pub fn label(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, max: f32, col: u32) -> f32 {
        self.f.bold.draw_fit(ui, s, x, y, max, self.c(col))
    }
    pub fn label_center(&self, ui: &mut UiBatch, s: &str, cx: f32, y: f32, col: u32) {
        self.f.bold.center(ui, s, cx, y, self.c(col));
    }
    /// Texto corrido (Regular, corpo), cortado em `max`.
    pub fn body(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, max: f32, col: u32) -> f32 {
        self.f.font.draw_fit(ui, s, x, y, max, self.c(col))
    }
    pub fn body_right(&self, ui: &mut UiBatch, s: &str, right: f32, y: f32, max: f32, col: u32) {
        let w = self.f.font.width(s).min(max);
        self.f.font.draw_fit(ui, s, right - w, y, max, self.c(col));
    }
    pub fn body_center(&self, ui: &mut UiBatch, s: &str, cx: f32, y: f32, col: u32) {
        self.f.font.center(ui, s, cx, y, self.c(col));
    }
    /// Legenda (SemiBold pequena), cortada em `max`.
    pub fn caption(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, max: f32, col: u32) -> f32 {
        self.f.small.draw_fit(ui, s, x, y, max, self.c(col))
    }
    /// Legenda em caixa alta espaçada (cabeçalhos de seção); `s` já vem em maiúsculas.
    pub fn overline(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, col: u32) {
        self.f.small.draw(ui, s, x, y, self.c(col), 0.9);
    }
    /// `y` do `draw` de `font` com as maiúsculas centradas na caixa (`y`, `h`), no pixel físico. É a única régua de
    /// texto dentro de caixa: centrar pela altura da linha deixava o texto caído (a linha inclui o espaço dos
    /// acentos em cima e das pernas do g/j embaixo, de tamanhos diferentes).
    pub fn mid(&self, y: f32, h: f32, font: &LzFont) -> f32 {
        self.snap(font.y_for_mid(y + h / 2.0))
    }
    /// Duas linhas (`top` em cima, `bottom` embaixo, separadas pela altura da linha de cima mais `gap`) com o bloco
    /// de tinta (do topo das maiúsculas de cima à base de baixo) centrado na caixa (`y`, `h`). Devolve o `y` de cada
    /// linha.
    pub fn two_lines(&self, y: f32, h: f32, top: &LzFont, gap: f32, bottom: &LzFont) -> (f32, f32) {
        let d = top.line_height() + gap;
        let y1 = self.snap(y + h / 2.0 - (top.cap().0 + d + bottom.cap().1) / 2.0);
        (y1, self.snap(y1 + d))
    }
    /// [`Kit::two_lines`] com o título ([`Kit::title`]) em cima e o corpo embaixo.
    pub fn title_two_lines(&self, y: f32, h: f32, gap: f32) -> (f32, f32) {
        let k = Self::title_k();
        let d = self.f.bold.line_height() * k + gap;
        let y1 = self.snap(y + h / 2.0 - (self.f.bold.cap().0 * k + d + self.f.font.cap().1) / 2.0);
        (y1, self.snap(y1 + d))
    }
    /// Centro das maiúsculas do título desenhado em `y`.
    pub fn title_cap_mid(&self, y: f32) -> f32 {
        y + self.f.bold.cap_mid() * Self::title_k()
    }
    /// `mid` para o título ([`Kit::title`], a SemiBold ampliada).
    pub fn mid_title(&self, y: f32, h: f32) -> f32 {
        self.snap(y + h / 2.0 - self.f.bold.cap_mid() * Self::title_k())
    }
    /// `y` do `draw` de `font` com a linha de base em `base`, no pixel físico (texto de tamanhos diferentes na mesma
    /// linha, como o subtítulo ao lado do título).
    pub fn on_baseline(&self, base: f32, font: &LzFont) -> f32 {
        self.snap(font.y_for_baseline(base))
    }
    /// A linha de base do título desenhado em `y`.
    pub fn title_baseline(&self, y: f32) -> f32 {
        y + self.f.bold.baseline() * Self::title_k()
    }
    /// Arredonda para o pixel físico da tela (texto entre dois pixels fica borrado).
    /// Conta com a translação da transformação base (o painel centrado na janela cai em meio pixel com largura ímpar).
    pub fn snap(&self, v: f32) -> f32 {
        if self.px <= 0.0 {
            return v.round();
        }
        // Na tela, y vira base[5] + base[3]·v (px da GUI) e o pixel físico mede px·base[3] px da GUI.
        let off = if self.base[3] > 0.0 { self.base[5] / (self.px * self.base[3]) } else { 0.0 };
        ((v / self.px + off).round() - off) * self.px
    }

    // -------------------------------------------------------------- formas

    pub fn round(&self, ui: &mut UiBatch, x: f32, y: f32, w: f32, h: f32, r: f32, col: u32) {
        ui.round_rect(x, y, w, h, r, self.c(col));
    }
    pub fn outline(&self, ui: &mut UiBatch, x: f32, y: f32, w: f32, h: f32, r: f32, col: u32) {
        ui.round_outline(x, y, w, h, r, self.c(col));
    }
    pub fn rect(&self, ui: &mut UiBatch, x: f32, y: f32, w: f32, h: f32, col: u32) {
        let c = self.c(col);
        ui.gradient(x, y, w, h, c, c);
    }
    /// Xadrez atrás das cores com transparência (`OptionList.checker`).
    pub fn checker(&self, ui: &mut UiBatch, x: f32, y: f32, w: f32, h: f32) {
        const CELL: f32 = 5.0;
        self.rect(ui, x, y, w, h, 0xFFB0_B0B0);
        let mut i = 0;
        while (i as f32) * CELL < w {
            let mut j = 0;
            while (j as f32) * CELL < h {
                if (i + j) % 2 == 0 {
                    self.rect(ui, x + i as f32 * CELL, y + j as f32 * CELL, CELL.min(w - i as f32 * CELL), CELL.min(h - j as f32 * CELL), 0xFFEE_EEEE);
                }
                j += 1;
            }
            i += 1;
        }
    }
    /// Sombra embaixo de uma superfície sólida: o deslocamento é preenchido (sem faixa clara entre a borda e o halo).
    pub fn shadow(&self, ui: &mut UiBatch, x: f32, y: f32, w: f32, h: f32, r: f32, size: f32) {
        let c = self.c(t::SHADOW);
        // A sombra é a caixa deslocada para baixo: não é caixa de texto e confundiria o teste de alinhamento.
        let registro = ui.registro.take();
        ui.round_rect(x, y + SHADOW_DY, w, h, r, c);
        ui.round_glow(x, y + SHADOW_DY, w, h, r, size, c);
        ui.registro = registro;
    }
    /// Linha divisória fina.
    pub fn divider(&self, ui: &mut UiBatch, x: f32, y: f32, w: f32) {
        self.rect(ui, x, y, w, 1.0, t::LINE);
    }

    // -------------------------------------------------------------- componentes

    /// Painel: o vidro líquido da tela (desfoca o que estiver atrás, HUDs inclusive, com a borda luminosa) ou, sem
    /// vidro, a superfície sólida com sombra e o contorno fino. A captura do quadro é nova (pega os HUDs já
    /// desenhados) e os vidros por cima do painel entram nela ([`Kit::glass_surface`]).
    pub fn panel(&self, ui: &mut UiBatch, x: f32, y: f32, w: f32, h: f32) {
        if ui.glass_enabled {
            ui.glass_layer();
            ui.glass_ex(x, y, w, h, t::GLASS_PANEL, self.a, 0.0);
        } else {
            self.shadow(ui, x, y, w, h, t::RADIUS_L, t::SPACE_4);
            self.round(ui, x, y, w, h, t::RADIUS_L, t::SURFACE_SOLID);
            self.outline(ui, x, y, w, h, t::RADIUS_L, t::LINE);
        }
    }
    /// Vidro sobre o painel (cartão, botão, campo, trilho), com o brilho e o crescimento do hover (`isInteractive`),
    /// quando a tela tem o painel de vidro. Devolve `false` para o chamador desenhar a versão chapada.
    #[allow(clippy::too_many_arguments)]
    fn glass_surface(&self, ui: &mut UiBatch, x: f32, y: f32, w: f32, h: f32, r: f32, st: GlassStyle, hover: f32) -> bool {
        if !(self.glass && ui.glass_enabled) {
            return false;
        }
        let hover = hover.clamp(0.0, 1.0);
        let g = hover * t::GLASS_GROW;
        ui.glass_ex(x - g, y - g, w + g * 2.0, h + g * 2.0, GlassStyle { radius: r, ..st }, self.a, hover * t::GLASS_GLOW);
        true
    }
    /// Cartão (superfície elevada), com o hover de 0 a 1: vidro que acende sob o mouse ou, chapado, a superfície
    /// que clareia (pouco, para o texto secundário manter 4,5:1) com o contorno aceso.
    pub fn card(&self, ui: &mut UiBatch, x: f32, y: f32, w: f32, h: f32, hover: f32) {
        if self.glass_surface(ui, x, y, w, h, t::RADIUS_M, t::GLASS_CARD, hover) {
            return;
        }
        self.round(ui, x, y, w, h, t::RADIUS_M, mix(t::ELEVATED, t::ELEVATED_HOVER, hover));
        if hover > 0.01 {
            self.outline(ui, x, y, w, h, t::RADIUS_M, fade(t::HOVER_LINE, hover));
        }
    }
    /// Pílula: retângulo de pontas redondas.
    pub fn pill(&self, ui: &mut UiBatch, x: f32, y: f32, w: f32, h: f32, col: u32) {
        self.round(ui, x, y, w, h, h / 2.0, col);
    }
    /// Campo rebaixado (busca, texto, tecla, valor do slider), com o contorno de foco no acento.
    pub fn field(&self, ui: &mut UiBatch, x: f32, y: f32, w: f32, h: f32, focus: f32) {
        if !self.glass_surface(ui, x, y, w, h, t::RADIUS_S, t::GLASS_SUNKEN, focus) {
            self.round(ui, x, y, w, h, t::RADIUS_S, t::SUNKEN);
        }
        self.outline(ui, x, y, w, h, t::RADIUS_S, mix(t::LINE, t::ACCENT, focus));
    }
    /// Chave liga/desliga; `on` vai de 0 a 1.
    pub fn switch(&self, ui: &mut UiBatch, x: f32, y: f32, on: f32) {
        let (w, h) = (t::SWITCH_W, t::SWITCH_H);
        self.pill(ui, x, y, w, h, mix(t::SWITCH_OFF, t::SUCCESS, on));
        let d = h - 4.0;
        let kx = x + 2.0 + on * (w - d - 4.0);
        ui.round_glow(kx, y + 2.0, d, d, d / 2.0, 2.0, self.c(0x3000_0000));
        self.round(ui, kx, y + 2.0, d, d, d / 2.0, t::KNOB);
    }
    /// Chip: etiqueta pequena (categoria, nome do HUD selecionado). Devolve a largura.
    pub fn chip(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, selected: bool) -> f32 {
        if selected { self.chip_cor(ui, s, x, y, t::ACCENT, t::ON_ACCENT) } else { self.chip_cor(ui, s, x, y, t::ELEVATED_HOVER, t::TEXT_2) }
    }
    /// Chip com o fundo e o texto em outras cores (rank, "Original", "VOCÊ"). Devolve a largura.
    pub fn chip_cor(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, bg: u32, fg: u32) -> f32 {
        let w = self.chip_w(s);
        let h = Self::chip_h();
        self.round(ui, x, y, w, h, t::RADIUS_S, bg);
        self.f.small.draw(ui, s, x + t::SPACE_3 / 2.0, self.mid(y, h, &self.f.small), self.c(fg), 0.0);
        w
    }
    pub fn chip_w(&self, s: &str) -> f32 {
        self.f.small.width(s) + t::SPACE_3
    }
    pub fn chip_h() -> f32 {
        16.0
    }
    /// Botão com o texto centrado.
    #[allow(clippy::too_many_arguments)]
    pub fn button(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, w: f32, h: f32, hover: f32, kind: Btn) {
        let (bg, fg) = match kind {
            Btn::Primary => (mix(t::ACCENT, mix(t::ACCENT, 0xFFFF_FFFF, 0.14), hover), t::ON_ACCENT),
            Btn::Secondary => (mix(t::ELEVATED, t::ELEVATED_HOVER, 0.5 + 0.5 * hover), t::TEXT),
        };
        // O principal é sempre o acento chapado; o comum é vidro quando a tela tem.
        if kind == Btn::Primary || !self.glass_surface(ui, x, y, w, h, t::RADIUS_S, t::GLASS_CARD, hover) {
            self.round(ui, x, y, w, h, t::RADIUS_S, bg);
        }
        self.label_center(ui, s, x + w / 2.0, self.mid(y, h, &self.f.bold), fg);
    }
    /// Largura de um botão com este texto.
    pub fn button_w(&self, s: &str) -> f32 {
        self.f.bold.width(s) + t::SPACE_4 * 2.0
    }
    /// Botão quadrado só com o ícone.
    #[allow(clippy::too_many_arguments)]
    pub fn icon_button(&self, ui: &mut UiBatch, icon: Icon, x: f32, y: f32, s: f32, hover: f32) {
        if !self.glass_surface(ui, x, y, s, s, t::RADIUS_S, t::GLASS_SUNKEN, hover) {
            self.round(ui, x, y, s, s, t::RADIUS_S, mix(t::ELEVATED, t::ELEVATED_HOVER, 0.5 + 0.5 * hover));
        }
        let k = 0.5;
        self.icon(ui, icon, x + (s - ICON * k) / 2.0, y + (s - ICON * k) / 2.0, k, mix(t::TEXT_2, t::TEXT, hover));
    }
    /// Botão com ícone e texto (navegação do cabeçalho).
    #[allow(clippy::too_many_arguments)]
    pub fn nav_button(&self, ui: &mut UiBatch, icon: Icon, s: &str, x: f32, y: f32, w: f32, h: f32, hover: f32) {
        if !self.glass_surface(ui, x, y, w, h, t::RADIUS_S, t::GLASS_CARD, hover) {
            self.round(ui, x, y, w, h, t::RADIUS_S, mix(t::ELEVATED, t::ELEVATED_HOVER, 0.5 + 0.5 * hover));
        }
        let k = 0.5;
        self.icon(ui, icon, x + t::SPACE_3 - 2.0, y + (h - ICON * k) / 2.0, k, mix(t::TEXT_2, t::TEXT, hover));
        self.label(ui, s, x + t::SPACE_3 + ICON * k + 4.0, self.mid(y, h, &self.f.bold), w, t::TEXT);
    }
    pub fn nav_w(&self, s: &str) -> f32 {
        t::SPACE_3 * 2.0 + ICON * 0.5 + 4.0 + self.f.bold.width(s) - 2.0
    }
    /// Abas (controle segmentado): trilho rebaixado e a aba escolhida no acento, deslizando. `cells` recebe a caixa de
    /// cada aba (para o clique); devolve a largura total. `compact` é a versão das linhas de opção.
    #[allow(clippy::too_many_arguments)]
    pub fn tabs(&self, ui: &mut UiBatch, anim: &mut Anim, id: u64, x: f32, y: f32, labels: &[&str], sel: usize, mx: f32, my: f32, compact: bool, cells: &mut [[f32; 4]]) -> f32 {
        let (h, pad, inset) = if compact { (22.0, t::SPACE_2 + 2.0, 2.0) } else { (t::CONTROL_H, t::SPACE_3, 3.0) };
        let font = if compact { &self.f.font } else { &self.f.bold };
        let mut total = inset * 2.0;
        for l in labels {
            total += font.width(l) + pad * 2.0;
        }
        let r = if compact { t::RADIUS_S } else { t::RADIUS_M };
        if !self.glass_surface(ui, x, y, total, h, r, t::GLASS_SUNKEN, 0.0) {
            self.round(ui, x, y, total, h, r, t::SUNKEN);
        }
        let mut cx = x + inset;
        let mut sel_x = cx;
        let mut sel_w = 0.0;
        for (i, l) in labels.iter().enumerate() {
            let w = font.width(l) + pad * 2.0;
            if let Some(c) = cells.get_mut(i) {
                *c = [cx, y, w, h];
            }
            if i == sel {
                (sel_x, sel_w) = (cx, w);
            }
            cx += w;
        }
        let px = anim.ease(id, sel_x, t::MOTION_OPEN);
        let pw = anim.ease(id ^ 1, sel_w, t::MOTION_OPEN);
        self.round(ui, px, y + inset, pw, h - inset * 2.0, t::RADIUS_S, t::ACCENT);
        for (i, l) in labels.iter().enumerate() {
            let [cx, _, w, _] = cells.get(i).copied().unwrap_or([0.0; 4]);
            let hv = anim.hover(id ^ key("tab", i), i != sel && hit(mx, my, cx, y, w, h));
            let col = if i == sel { t::ON_ACCENT } else { mix(t::TEXT_2, t::TEXT, hv) };
            font.center(ui, l, cx + w / 2.0, self.mid(y, h, font), self.c(col));
        }
        total
    }
    /// Campo de busca: ícone, texto (ou o marcador), cursor piscando e o "x" para limpar. Devolve a caixa do "x".
    #[allow(clippy::too_many_arguments)]
    pub fn search(&self, ui: &mut UiBatch, x: f32, y: f32, w: f32, h: f32, query: &str, placeholder: &str, focus: f32, caret: bool) -> Option<[f32; 4]> {
        self.field(ui, x, y, w, h, focus);
        let k = SEARCH_ICON_K;
        self.icon(ui, Icon::Search, x + t::SPACE_2 + 1.0, y + (h - ICON * k) / 2.0, k, t::TEXT_2);
        let tx = Self::search_text_x(x);
        let ty = self.mid(y, h, &self.f.font);
        let clear = !query.is_empty();
        let max = w - (tx - x) - if clear { 22.0 } else { t::SPACE_2 };
        let tw = if query.is_empty() && focus < 0.5 { self.body(ui, placeholder, tx, ty, max, t::TEXT_2) } else { self.body(ui, query, tx, ty, max, t::TEXT) };
        if caret {
            let cx = tx + if query.is_empty() { 0.0 } else { tw } + 1.0;
            self.rect(ui, cx, y + 6.0, 1.0, h - 12.0, t::TEXT);
        }
        clear.then(|| {
            let k = 0.34;
            self.icon(ui, Icon::Close, x + w - 16.0, y + (h - ICON * k) / 2.0, k, t::TEXT_2);
            [x + w - 22.0, y, 22.0, h]
        })
    }
    /// Onde o texto do campo de busca começa (depois da lupa).
    pub fn search_text_x(x: f32) -> f32 {
        x + t::SPACE_2 + ICON * SEARCH_ICON_K + t::SPACE_2
    }
    /// Aviso (toast): pílula com o ícone de confirmação e o texto, centrada em `cx`; `p` de 0 a 1 é a entrada.
    pub fn toast(&self, ui: &mut UiBatch, s: &str, cx: f32, y: f32, p: f32) {
        if p <= 0.0 {
            return;
        }
        let k = self.with_alpha(self.a * p);
        let h = TOAST_H;
        let w = self.f.bold.width(s) + 30.0 + t::SPACE_4;
        let (x, y) = (cx - w / 2.0, y + (1.0 - p) * t::SPACE_2);
        k.shadow(ui, x, y, w, h, h / 2.0, t::SPACE_3);
        k.pill(ui, x, y, w, h, t::SURFACE_SOLID);
        k.outline(ui, x, y, w, h, h / 2.0, t::LINE);
        let r = 8.0;
        k.round(ui, x + 10.0, y + h / 2.0 - r, r * 2.0, r * 2.0, r, t::ACCENT);
        k.icon(ui, Icon::Check, x + 10.0 + (r * 2.0 - ICON * 0.4) / 2.0, y + h / 2.0 - ICON * 0.4 / 2.0, 0.4, t::ON_ACCENT);
        k.label(ui, s, x + 32.0, self.mid(y, h, &self.f.bold), w, t::TEXT);
    }
    /// Barra de rolagem fina à direita de uma lista.
    pub fn scrollbar(&self, ui: &mut UiBatch, x: f32, y: f32, h: f32, shown: f32, max: f32) {
        if max <= 0.0 {
            return;
        }
        let track = h - 8.0;
        let thumb = (track * h / (h + max)).max(24.0);
        let ty = y + 4.0 + (track - thumb) * (shown / max).clamp(0.0, 1.0);
        self.round(ui, x, y + 4.0, 3.0, track, 1.5, 0x14FF_FFFF);
        self.round(ui, x, ty, 3.0, thumb, 1.5, 0x66FF_FFFF);
    }

    // -------------------------------------------------------------- ícones (grade de 26)

    /// Ícone vetorial na grade de [`ICON`] unidades, na escala `sc`. As linhas do GL têm a largura em pixels.
    pub fn icon(&self, ui: &mut UiBatch, icon: Icon, x: f32, y: f32, sc: f32, col: u32) {
        let col = self.c(col);
        let p = |u: f32| u * sc;
        // As larguras dos traços são em px físicos (como o glLineWidth do original), não escalam com o ícone.
        let lw = |w: f32| w * self.px;
        let line = |ui: &mut UiBatch, a: f32, b: f32, c: f32, d: f32, w: f32| ui.line(x + p(a), y + p(b), x + p(c), y + p(d), lw(w), col);
        let ring = |ui: &mut UiBatch, cx: f32, cy: f32, r: f32, th: f32| ui.arc(x + p(cx), y + p(cy), p(r), p(th), 0.0, std::f64::consts::PI * 2.0 + 0.01, col);
        match icon {
            Icon::Search => {
                ring(ui, 11.0, 11.0, 8.0, 2.4);
                line(ui, 17.0, 17.0, 24.0, 24.0, 2.8);
            }
            Icon::Close => {
                line(ui, 6.0, 6.0, 20.0, 20.0, 2.6);
                line(ui, 20.0, 6.0, 6.0, 20.0, 2.6);
            }
            Icon::Back => {
                line(ui, 16.0, 5.0, 8.0, 13.0, 2.8);
                line(ui, 8.0, 13.0, 16.0, 21.0, 2.8);
            }
            Icon::Gear => {
                for i in 0..8 {
                    let a = i as f32 * std::f32::consts::PI / 4.0;
                    line(ui, 13.0 + a.cos() * 7.0, 13.0 + a.sin() * 7.0, 13.0 + a.cos() * 11.0, 13.0 + a.sin() * 11.0, 3.2);
                }
                ring(ui, 13.0, 13.0, 7.0, 2.6);
            }
            Icon::Layout => {
                ui.round_stroke(x + p(1.0), y + p(3.0), p(24.0), p(20.0), p(4.0), lw(2.2), col);
                ui.round_rect(x + p(5.0), y + p(7.0), p(7.0), p(5.0), p(1.0), col);
                ui.round_rect(x + p(15.0), y + p(16.0), p(7.0), p(3.0), p(1.0), col);
            }
            Icon::Profile => {
                ui.round_stroke(x + p(2.0), y + p(2.0), p(22.0), p(22.0), p(5.0), lw(2.2), col);
                ring(ui, 13.0, 10.0, 3.5, 2.2);
                ui.arc(x + p(13.0), y + p(23.0), p(7.0), p(2.2), std::f64::consts::PI * 1.1, std::f64::consts::PI * 1.9, col);
            }
            Icon::Check => {
                line(ui, 5.0, 14.0, 11.0, 20.0, 3.2);
                line(ui, 11.0, 20.0, 21.0, 7.0, 3.2);
            }
        }
    }
}

/// Quanto a sombra desce em relação à superfície.
const SHADOW_DY: f32 = 3.0;

/// Escala da lupa do campo de busca.
const SEARCH_ICON_K: f32 = 0.46;

/// Altura do aviso (`Kit::toast`).
pub const TOAST_H: f32 = 30.0;

/// Lado da grade dos ícones.
pub const ICON: f32 = 26.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Search,
    Close,
    Back,
    Gear,
    Layout,
    Profile,
    Check,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaves_distintas_e_estaveis() {
        assert_eq!(key("row", 3), key("row", 3));
        assert_ne!(key("row", 3), key("row", 4));
        assert_ne!(key("row", 0), key("tab", 0));
        const K: u64 = key("x", 0);
        assert_eq!(K, key("x", 0));
    }

    #[test]
    fn animacao_por_chave() {
        let mut a = Anim { dt: 1.0 / 60.0, on: true, ..Default::default() };
        let k = key("h", 0);
        assert_eq!(a.hover(k, false), 0.0);
        let v = a.hover(k, true);
        assert!(v > 0.0 && v < 1.0, "{v}");
        a.on = false;
        assert_eq!(a.hover(k, true), 1.0);
        assert_eq!(a.hover(k, false), 0.0);
    }

    #[test]
    fn rascunho_sem_alocar_de_novo() {
        let mut b = String::with_capacity(64);
        let p = b.as_ptr();
        assert_eq!(fmt(&mut b, format_args!("{} de {}", 3, 59)), "3 de 59");
        assert_eq!(fmt(&mut b, format_args!("{}", 12)), "12");
        assert_eq!(b.as_ptr(), p);
    }
}
