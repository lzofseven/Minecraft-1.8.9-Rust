//! HUDs do LzTweaks que usam a fonte do cliente (`Ui.Typeface`, Inter SemiBold 9 px): armadura e ping
//! (`ClientHud`). A fonte vem do jar do LzTweaks do jogador; os glifos são rasterizados no tamanho da tela
//! (9 px vezes a escala da GUI) na faixa livre do atlas da GUI (y lógico 3072).

use std::collections::HashMap;

use ab_glyph::{point, Font, FontVec, ScaleFont};
use mc_protocol::nbt::Slot;
use mc_render::ui::UiBatch;

use crate::lzcfg::LzConfig;

/// Faixa do atlas da GUI para os glifos (lógica, abaixo das texturas vivas de `container_tex`): 4 faixas de
/// 256 linhas, uma por fonte.
const ATLAS_Y: u32 = 3072;
const ATLAS_W: u32 = 2048;
const ATLAS_H: u32 = 256;
/// Latin-1 e os símbolos extras do `Typeface` (insígnias dos servidores).
const EXTRA: &str = "❤✫✪✦✯✰✩★☆✔✘•→←↑↓…⚡♥♦♣♠●▲▼⚔⭐♣❀✿⚘⚝☘☢☯☃☀☁☽✈✵✶✷✸✹✺✻✼✽❂❁✬✭✮✱✲✳✴☄☂✧◆◇■□○△▽✓✗✕✖☑☒☐⚠⚑⚐☠⬛⬜►◄▶◀▸◂➤➜✚✪❱❰⏺⌚⌛☎✉✂✎✏⚙⚒⛏🗡⚖♪♫♛♚♜♝♞♟";
/// Fonte do sistema para os símbolos que a Inter não tem (o `Font` do Java2D cai para uma fonte lógica do sistema
/// nesses casos; sem isso o ✔ do placar saía como um quadrado ou "?").
const FALLBACK: [&str; 2] = ["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans.ttf"];
/// Cores dos códigos § (`Typeface.CODES`, as do jogo).
const CODES: [u32; 16] = [0x000000, 0x0000AA, 0x00AA00, 0x00AAAA, 0xAA0000, 0xAA00AA, 0xFFAA00, 0xAAAAAA, 0x555555, 0x5555FF, 0x55FF55, 0x55FFFF, 0xFF5555, 0xFF55FF, 0xFFFF55, 0xFFFFFF];

#[derive(Clone, Copy)]
struct Glyph {
    /// Recorte no atlas (px lógicos) e a caixa desenhada relativa ao lápis e à base (px de GUI).
    uv: [f32; 4],
    rect: [f32; 4],
}

/// `Ui.Typeface(inter(600), 9, 4)`.
pub struct LzFont {
    font: FontVec,
    /// Reserva para os glifos que faltam na fonte principal.
    fallback: Option<FontVec>,
    /// Tamanho lógico e oversample do `Typeface`, e a faixa do atlas.
    size: f32,
    region: u32,
    advance: HashMap<char, f32>,
    line_h: f32,
    /// Da linha de cima do texto até a base (`ascent + 1` da célula, menos o `1 * inv` do quadro).
    baseline: f32,
    /// Topo e pé das maiúsculas (a tinta do "H"), relativos ao `y` do `draw`. Medidos no contorno da fonte, sem
    /// depender do atlas: é a régua de todo texto centrado numa caixa (`cap_mid`).
    cap: (f32, f32),
    glyphs: HashMap<char, Glyph>,
    /// (escala da GUI, fator do atlas, geração do atlas) para que os glifos foram gravados.
    built: Option<(u32, u32, u32)>,
}

fn chars() -> impl Iterator<Item = char> {
    (32u32..256).filter_map(char::from_u32).chain(EXTRA.chars())
}

/// `Typeface.glyph`: travessões viram hífen; o que não está na tabela vira '?'.
fn map_char(c: char) -> char {
    match c {
        '—' | '–' => '-',
        // Seletores de variação (o "️" depois do ✔ de emoji) e o ZWJ não têm desenho nem largura.
        '\u{FE0E}' | '\u{FE0F}' | '\u{200D}' => '\0',
        c if (c as u32) < 256 || EXTRA.contains(c) => c,
        _ => '?',
    }
}

/// Uma fonte de `assets/lzclient/fonts` do jar do LzTweaks em `<.minecraft>/mods/1.8.9`.
pub fn font_file(name: &str) -> Option<Vec<u8>> {
    font_do_jar(name).or_else(|| font_embutida(name).map(<[u8]>::to_vec))
}

/// A fonte de dentro do jar do LzTweaks instalado (o mesmo arquivo que o mod Java usa).
fn font_do_jar(name: &str) -> Option<Vec<u8>> {
    // MINE_RS_LZ_JAR: o jar do lztweaks num lugar fixo (prints na VPS, que não tem a instância do Java).
    let jar = match std::env::var_os("MINE_RS_LZ_JAR") {
        Some(p) => std::path::PathBuf::from(p),
        None => {
            let dir = mc_render::resources::minecraft_dir()?.join("mods/1.8.9");
            std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("lztweaks")))?
        }
    };
    let mut zip = zip::ZipArchive::new(std::fs::File::open(jar).ok()?).ok()?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut zip.by_name(&format!("assets/lzclient/fonts/{name}")).ok()?, &mut bytes).ok()?;
    Some(bytes)
}

/// Sem o jar (Android, ou PC sem o LzTweaks instalado) a HUD, o menu de mods e o overlay do Mush ficavam sem fonte e
/// não apareciam. As duas Inter que eles usam vão no binário (SIL OFL 1.1, `assets/fontes/Inter-LICENSE.txt`).
fn font_embutida(name: &str) -> Option<&'static [u8]> {
    match name {
        "Inter-SemiBold.ttf" => Some(include_bytes!("../assets/fontes/Inter-SemiBold.ttf")),
        "Inter-Regular.ttf" => Some(include_bytes!("../assets/fontes/Inter-Regular.ttf")),
        _ => None,
    }
}

impl LzFont {
    /// `Ui.hud()`: Inter SemiBold 9, oversample 4.
    pub fn load() -> Option<Self> {
        Self::from_bytes(font_file("Inter-SemiBold.ttf")?, 9.0, 4.0, 0)
    }

    /// `new Typeface(base, size, oversample)` na faixa `region` do atlas.
    pub fn from_bytes(bytes: Vec<u8>, size: f32, oversample: f32, region: u32) -> Option<Self> {
        let font = FontVec::try_from_vec(bytes).ok()?;
        let fallback = FALLBACK.iter().find_map(|p| std::fs::read(p).ok()).and_then(|b| FontVec::try_from_vec(b).ok());
        // Métricas do FontMetrics no tamanho ampliado: inteiras, como o Java2D com fractional metrics.
        let scale = font.pt_to_px_scale(size * oversample)?;
        let sf = font.as_scaled(scale);
        let ascent = (sf.ascent() + 0.95) as i32;
        let descent = (-sf.descent() + 0.95) as i32;
        let inv = 1.0 / oversample;
        let baseline = -inv + (ascent + 1) as f32 * inv;
        // O "H" medido 64x maior: o arredondamento do contorno para pixels some na divisão.
        const MEDIDA: f32 = 64.0;
        let cap = font
            .pt_to_px_scale(size * MEDIDA)
            .and_then(|sc| font.outline_glyph(font.glyph_id('H').with_scale_and_position(sc, point(0.0, 0.0))))
            .map(|og| {
                let b = og.px_bounds();
                (baseline + b.min.y / MEDIDA, baseline + b.max.y / MEDIDA)
            })
            .unwrap_or((baseline - size * 0.7, baseline));
        let mut me = Self { advance: HashMap::new(), line_h: (ascent + descent) as f32 * inv, baseline, cap, glyphs: HashMap::new(), built: None, font, fallback, size, region };
        let advance = chars()
            .map(|c| {
                let f = me.face(c);
                let sc = f.pt_to_px_scale(size * oversample).unwrap_or(scale);
                (c, (f.as_scaled(sc).h_advance(f.glyph_id(c)) + 0.5).floor() * inv)
            })
            .collect();
        me.advance = advance;
        Some(me)
    }

    /// A fonte que desenha `c`: a principal, ou a reserva quando a principal não tem o glifo.
    fn face(&self, c: char) -> &FontVec {
        match &self.fallback {
            Some(f) if self.font.glyph_id(c).0 == 0 && f.glyph_id(c).0 != 0 => f,
            _ => &self.font,
        }
    }

    /// `Typeface.width(s, tracking)`.
    pub fn width_t(&self, s: &str, tracking: f32) -> f32 {
        let mut w = 0.0;
        let mut n = 0;
        let mut it = s.chars();
        while let Some(c) = it.next() {
            if c == '§' {
                it.next();
                continue;
            }
            w += self.advance.get(&map_char(c)).copied().unwrap_or(0.0) + tracking;
            n += 1;
        }
        if n == 0 { 0.0 } else { w - tracking }
    }

    /// `Typeface.draw(s, x, y, tint, tracking)`: sem códigos (os pares § são pulados).
    pub fn draw(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, argb: u32, tracking: f32) {
        if ui.registro.is_some() {
            ui.registrar_texto(x, x + self.width_t(s, tracking), y + self.cap.0, y + self.cap.1, s);
        }
        self.paint(ui, s, x, y, argb, tracking);
    }

    /// Os glifos do `draw`, sem registrar (a cópia da sombra).
    fn paint(&self, ui: &mut UiBatch, s: &str, mut x: f32, y: f32, argb: u32, tracking: f32) {
        let mut it = s.chars();
        while let Some(c) = it.next() {
            if c == '§' {
                it.next();
                continue;
            }
            let c = map_char(c);
            if let (Some(g), true) = (self.glyphs.get(&c), c != ' ') {
                ui.sprite_alpha(x + g.rect[0], y + self.baseline + g.rect[1], g.rect[2], g.rect[3], g.uv[0], g.uv[1], g.uv[2], g.uv[3], argb);
            }
            x += self.advance.get(&c).copied().unwrap_or(0.0) + tracking;
        }
    }

    pub fn center(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, argb: u32) {
        self.draw(ui, s, x - self.width(s) / 2.0, y, argb, 0.0);
    }

    pub fn right(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, argb: u32) {
        self.draw(ui, s, x - self.width(s), y, argb, 0.0);
    }

    /// `Typeface.shadow`: a sombra 0.6 abaixo e à direita, depois o texto.
    pub fn shadow(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, argb: u32) {
        self.paint(ui, s, x + 0.6, y + 0.6, shadow_of(argb), 0.0);
        self.draw(ui, s, x, y, argb, 0.0);
    }

    /// `Typeface.fit`: corta com "..." até caber.
    pub fn fit(&self, s: &str, max: f32) -> String {
        match self.fit_end(s, max) {
            None => s.to_string(),
            Some(end) => format!("{}...", &s[..end]),
        }
    }

    /// Onde cortar `s` para caber em `max` com "..." no fim (o `fit` sem montar texto): `None` se cabe inteiro, senão o
    /// fim (em bytes) do pedaço que vai antes do "...".
    pub fn fit_end(&self, s: &str, max: f32) -> Option<usize> {
        if self.width(s) <= max {
            return None;
        }
        let room = max - self.width("...");
        let mut w = 0.0;
        let mut end = 0;
        let mut it = s.char_indices();
        while let Some((i, c)) = it.next() {
            if c == '§' {
                it.next();
                continue;
            }
            w += self.advance.get(&map_char(c)).copied().unwrap_or(0.0);
            if w > room {
                break;
            }
            end = i + c.len_utf8();
        }
        Some(end)
    }

    /// `draw` cortado com "..." para caber em `max` (sem alocar); devolve a largura desenhada.
    pub fn draw_fit(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, max: f32, argb: u32) -> f32 {
        match self.fit_end(s, max) {
            None => {
                self.draw(ui, s, x, y, argb, 0.0);
                self.width(s)
            }
            // Nem as reticências cabem: nada, em vez de "..." solto por cima do vizinho.
            Some(_) if max < self.width("...") => 0.0,
            Some(end) => {
                let head = &s[..end];
                let hw = self.width(head);
                self.draw(ui, head, x, y, argb, 0.0);
                self.draw(ui, "...", x + hw, y, argb, 0.0);
                hw + self.width("...")
            }
        }
    }

    pub fn line_height(&self) -> f32 {
        self.line_h
    }

    /// Escala da GUI em que os glifos foram montados (1 antes do `build`): quantos pixels físicos há num pixel da GUI.
    pub fn gui_scale(&self) -> f32 {
        self.built.map_or(1.0, |b| b.0.max(1) as f32)
    }

    /// Centro da faixa das maiúsculas, relativo ao `y` do `draw`.
    pub fn cap_mid(&self) -> f32 {
        (self.cap.0 + self.cap.1) / 2.0
    }

    /// Altura das maiúsculas.
    pub fn cap_height(&self) -> f32 {
        self.cap.1 - self.cap.0
    }

    /// Topo e pé das maiúsculas, relativos ao `y` do `draw`.
    pub fn cap(&self) -> (f32, f32) {
        self.cap
    }

    /// O `y` do `draw` que põe o centro das maiúsculas em `mid` (sem arredondar).
    pub fn y_for_mid(&self, mid: f32) -> f32 {
        mid - self.cap_mid()
    }

    /// O `y` do `draw` que põe a linha de base em `base` (texto de tamanhos diferentes na mesma linha).
    pub fn y_for_baseline(&self, base: f32) -> f32 {
        base - self.baseline
    }

    /// Da linha de cima do texto até a base, relativo ao `y` do `draw`.
    pub fn baseline(&self) -> f32 {
        self.baseline
    }


    /// `Typeface.width`: soma dos avanços, sem os pares §.
    pub fn width(&self, s: &str) -> f32 {
        let mut w = 0.0;
        let mut it = s.chars();
        while let Some(c) = it.next() {
            if c == '§' {
                it.next();
                continue;
            }
            w += self.advance.get(&map_char(c)).copied().unwrap_or(0.0);
        }
        w
    }

    /// Glifos no tamanho da tela; devolve o RGBA a gravar no atlas (x, y lógicos, w, h físicos).
    pub fn build(&mut self, gui_scale: u32, atlas_k: u32, generation: u32) -> Option<(u32, u32, u32, u32, Vec<u8>)> {
        if self.built == Some((gui_scale, atlas_k, generation)) {
            return None;
        }
        self.built = Some((gui_scale, atlas_k, generation));
        let s = gui_scale.max(1) as f32;
        let k = atlas_k.max(1);
        self.font.pt_to_px_scale(self.size * s)?;
        let top = ATLAS_Y + self.region * ATLAS_H;
        let (aw, ah) = (ATLAS_W * k, ATLAS_H * k);
        // Só o que alguma das fontes desenha: os controles do Latin-1 e os símbolos sem reserva (o Android não tem a
        // DejaVu) saíam como o quadrado do ".notdef" e gastavam a faixa.
        let lista: Vec<char> = chars().filter(|&c| self.face(c).glyph_id(c).0 != 0).collect();
        // Escala do raster: a da GUI, ou menor quando os glifos não cabem na faixa. Com a GUI grande e o atlas 1x (o
        // celular) a faixa enchia antes das letras acentuadas, e "ó", "ç", "ã" sumiam do menu de mods.
        let mut r = s;
        while r > 1.0 && !self.cabe(&lista, r, aw, ah) {
            r = (r * 0.9).max(1.0);
        }
        let mut rgba = vec![0u8; (aw * ah * 4) as usize];
        let (mut x, mut y, mut row) = (1u32, 1u32, 0u32);
        self.glyphs.clear();
        for c in lista {
            let face = self.face(c);
            let Some(scale) = face.pt_to_px_scale(self.size * r) else { continue };
            let g = face.glyph_id(c).with_scale_and_position(scale, point(0.0, 0.0));
            let Some(og) = face.outline_glyph(g) else { continue };
            let b = og.px_bounds();
            let (gw, gh) = (b.width().ceil() as u32, b.height().ceil() as u32);
            if x + gw + 1 > aw {
                x = 1;
                y += row + 1;
                row = 0;
            }
            if y + gh + 1 > ah {
                break;
            }
            og.draw(|px, py, cov| {
                let o = (((y + py) * aw + x + px) * 4) as usize;
                rgba[o..o + 3].copy_from_slice(&[255, 255, 255]);
                rgba[o + 3] = (cov.clamp(0.0, 1.0) * 255.0) as u8;
            });
            let kf = k as f32;
            self.glyphs.insert(c, Glyph {
                uv: [x as f32 / kf, top as f32 + y as f32 / kf, gw as f32 / kf, gh as f32 / kf],
                rect: [b.min.x / r, b.min.y / r, gw as f32 / r, gh as f32 / r],
            });
            x += gw + 1;
            row = row.max(gh);
        }
        // Só a altura usada vai para a GPU.
        let used = (y + row + 1).min(ah);
        rgba.truncate((aw * used * 4) as usize);
        Some((0, top, aw, used, rgba))
    }

    /// Tamanho em px físicos do glifo de `c` rasterizado na escala `r` (`None`: sem desenho, como o espaço).
    fn caixa(&self, c: char, r: f32) -> Option<(u32, u32)> {
        let face = self.face(c);
        let scale = face.pt_to_px_scale(self.size * r)?;
        let og = face.outline_glyph(face.glyph_id(c).with_scale_and_position(scale, point(0.0, 0.0)))?;
        let b = og.px_bounds();
        Some((b.width().ceil() as u32, b.height().ceil() as u32))
    }

    /// Os glifos de `lista` na escala `r` cabem numa faixa `aw` x `ah`, na mesma arrumação do `build`.
    fn cabe(&self, lista: &[char], r: f32, aw: u32, ah: u32) -> bool {
        let (mut x, mut y, mut row) = (1u32, 1u32, 0u32);
        for &c in lista {
            let Some((gw, gh)) = self.caixa(c, r) else { continue };
            if x + gw + 1 > aw {
                x = 1;
                y += row + 1;
                row = 0;
            }
            if y + gh + 1 > ah {
                return false;
            }
            x += gw + 1;
            row = row.max(gh);
        }
        true
    }

    /// Um trecho sem códigos, a partir de (x, y) (topo do texto), com a cor ARGB literal.
    fn run(&self, ui: &mut UiBatch, s: &str, mut x: f32, y: f32, argb: u32) -> f32 {
        for c in s.chars() {
            let c = map_char(c);
            if let (Some(g), true) = (self.glyphs.get(&c), c != ' ') {
                ui.sprite_alpha(x + g.rect[0], y + self.baseline + g.rect[1], g.rect[2], g.rect[3], g.uv[0], g.uv[1], g.uv[2], g.uv[3], argb);
            }
            x += self.advance.get(&c).copied().unwrap_or(0.0);
        }
        x
    }

    /// `Typeface.formatted`: códigos § trocam a cor (o alfa fica o do padrão); a sombra vai 0.6 para baixo e
    /// para a direita com 1/4 do brilho e 90% do alfa.
    pub fn formatted(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, def: u32, shadow: bool) {
        if ui.registro.is_some() {
            ui.registrar_texto(x, x + self.width(s), y + self.cap.0, y + self.cap.1, s);
        }
        if shadow {
            self.pass(ui, s, x + 0.6, y + 0.6, def, true);
        }
        self.pass(ui, s, x, y, def, false);
    }

    /// Uma passada do `formatted`: os trechos entre os códigos § saem como fatias do próprio texto (sem alocar: roda a
    /// cada quadro nos selos e nas células do Mush Overlay).
    fn pass(&self, ui: &mut UiBatch, s: &str, mut x: f32, y: f32, def: u32, shadow: bool) {
        let a = def & 0xFF00_0000;
        let mut col = def;
        let paint = |ui: &mut UiBatch, run: &str, x: f32, col: u32| {
            let c = if shadow { shadow_of(col) } else { col };
            self.run(ui, run, x, y, c)
        };
        let mut start = 0;
        let mut it = s.char_indices();
        while let Some((i, c)) = it.next() {
            if c != '§' {
                continue;
            }
            if start < i {
                x = paint(ui, &s[start..i], x, col);
            }
            // Um § sozinho no fim não desenha nada.
            let Some((j, code)) = it.next() else {
                start = s.len();
                break;
            };
            start = j + code.len_utf8();
            match "0123456789abcdef".find(code.to_ascii_lowercase()) {
                Some(i) => col = a | CODES[i],
                None if code.to_ascii_lowercase() == 'r' => col = def,
                None => {}
            }
        }
        if start < s.len() {
            paint(ui, &s[start..], x, col);
        }
    }
}

/// `alpha(0xFF000000 | (col & 0xFCFCFC) >> 2, alfa * 0.9)`.
pub fn shadow_of(col: u32) -> u32 {
    let a = (255.0 * ((col >> 24) as f32 / 255.0 * 0.9).clamp(0.0, 1.0)).round() as u32;
    (a << 24) | ((col & 0xFCFCFC) >> 2)
}

/// Aparência comum (`ClientModules.textStyle` / `armor`) que estes HUDs usam.
#[derive(Clone, Debug, PartialEq)]
pub struct HudStyle {
    pub x: i32,
    pub y: i32,
    pub scale: f32,
    /// `font`: 0 = a do cliente (Inter), 1 = a do Minecraft.
    pub mc_font: bool,
    pub shadow: bool,
    pub background: bool,
    pub bg: u32,
    pub padding: i32,
    pub radius: f32,
    pub value_color: u32,
    pub colorize: bool,
    pub border: bool,
    pub border_color: u32,
}

impl HudStyle {
    fn from(c: &LzConfig, m: &str, x: i32, y: i32, bg_default: bool) -> Self {
        Self {
            x: c.int(m, "x", x),
            y: c.int(m, "y", y),
            scale: c.float(m, "scale", 1.0),
            mc_font: c.int(m, "font", 0) == 1,
            shadow: c.bool(m, "shadow", true),
            background: c.bool(m, "background", bg_default),
            bg: c.color(m, "bgColor", 0x6E00_0000),
            padding: c.int(m, "padding", 4),
            radius: c.float(m, "radius", 3.0),
            value_color: c.color(m, "valueColor", 0xFFFF_FFFF),
            colorize: c.bool(m, "colorize", true),
            border: c.bool(m, "border", false),
            border_color: c.color(m, "borderColor", 0x40FF_FFFF),
        }
    }
}

/// `mod_armor`: layout vertical, durabilidade (0 %, 1 valor, 2 esconder) e o item da mão.
#[derive(Clone, Debug, PartialEq)]
pub struct ArmorHud {
    pub style: HudStyle,
    pub durability: i32,
    pub held: bool,
    pub horizontal: bool,
}

pub struct LzHuds {
    pub armor: Option<ArmorHud>,
    /// `items` e `resources`, os ligados.
    pub items: Vec<ItemsHud>,
    /// `crosshair`, ligado.
    pub crosshair: Option<Crosshair>,
    /// Os HUDs de texto ligados, na ordem do `ClientModules.ALL`.
    pub text: Vec<TextHud>,
    /// O lztweaks.cfg, para as opções próprias de cada HUD (`m.index`, `m.flag`...).
    cfg: LzConfig,
    /// `ClientHud.CACHE`: linhas de cada HUD, refeitas a cada `lz_desempenho.atualizacaoHudMs`.
    cache: HashMap<&'static str, Vec<Line>>,
    cache_at: Option<std::time::Instant>,
    refresh_ms: u64,
}

impl LzHuds {
    pub fn from(c: &LzConfig) -> Self {
        let on = |m: &str, def: bool| c.present() && c.bool(m, "enabled", def);
        Self {
            armor: on("mod_armor", true).then(|| ArmorHud {
                style: HudStyle::from(c, "mod_armor", -6, 60, false),
                durability: c.int("mod_armor", "durability", 0),
                held: c.bool("mod_armor", "held", true),
                horizontal: c.int("mod_armor", "layout", 0) == 1,
            }),
            crosshair: on("mod_crosshair", false).then(|| Crosshair::from(c)),
            items: ["items", "resources"].into_iter().filter(|id| on(&format!("mod_{id}"), false)).map(|id| ItemsHud::from(c, id)).collect(),
            text: TEXT_HUDS.iter().filter(|t| on(&format!("mod_{}", t.0), t.4)).map(|t| TextHud::from(c, t)).collect(),
            cfg: c.clone(),
            cache: HashMap::new(),
            cache_at: None,
            refresh_ms: c.int("lz_desempenho", "atualizacaoHudMs", 100).clamp(16, 1000) as u64,
        }
    }

    pub fn empty() -> Self {
        Self::from(&LzConfig::default())
    }

    /// Algum HUD desenha com a fonte do cliente.
    pub fn needs_font(&self) -> bool {
        self.armor.as_ref().is_some_and(|m| !m.style.mc_font) || self.items.iter().any(|m| !m.style.mc_font) || self.text.iter().any(|t| !t.style.mc_font)
    }

    pub fn is_empty(&self) -> bool {
        self.armor.is_none() && self.items.is_empty() && self.text.is_empty()
    }

    /// `ClientHud.lines`: o conteúdo do HUD `i`, do cache enquanto não passou o intervalo.
    pub fn lines(&mut self, i: usize, d: &mut HudData) -> Vec<Line> {
        let now = std::time::Instant::now();
        if self.cache_at.is_none_or(|t| now.duration_since(t).as_millis() as u64 >= self.refresh_ms) {
            self.cache.clear();
            self.cache_at = Some(now);
        }
        let id = self.text[i].id;
        if let Some(l) = self.cache.get(id) {
            return l.clone();
        }
        let out = content(&self.cfg, id, &self.text[i].label, d);
        self.cache.insert(id, out.clone());
        out
    }
}

/// `y` "a partir de baixo": `FROM_BOTTOM - m` põe o HUD a `m` px da borda de baixo (o editor grava a posição
/// absoluta depois do primeiro arraste). Entre -1 e `FROM_BOTTOM` o `y` negativo continua centralizando.
pub const FROM_BOTTOM: i32 = -10_000;

/// Margem dos HUDs encostados nos cantos e o espaço de uma linha de HUD de texto empilhada sobre outra.
const EDGE: i32 = 6;
const STACK: i32 = 24;

/// Os HUDs de texto do `ClientModules.init`: (id, rótulo, x, y, ligado de fábrica, tem a opção "Formato"). Os cantos
/// de baixo (pedido do Lohan): Sessão no inferior esquerdo; Alcance e CPS no inferior direito, sem se cobrirem.
pub const TEXT_HUDS: &[(&str, &str, i32, i32, bool, bool)] = &[
    ("fps", "FPS", 6, 6, true, true),
    ("cps", "CPS", -EDGE, FROM_BOTTOM - EDGE - STACK, false, true),
    ("coords", "XYZ", 6, 220, false, true),
    ("direction", "Direção", 110, 6, false, true),
    ("ping", "Ping", 6, 46, true, true),
    ("held", "Item", 6, 350, false, true),
    ("speed", "Velocidade", 6, 385, false, true),
    ("clock", "Hora", 220, 6, false, true),
    ("memory", "RAM", 6, 420, false, true),
    ("server", "Servidor", 6, 455, false, true),
    ("reach", "Alcance", -EDGE, FROM_BOTTOM - EDGE, false, true),
    ("combo", "Combo", 6, 490, false, true),
    ("saturation", "Saturação", 6, 510, false, true),
    ("pack", "Pack", 6, 530, false, true),
    ("day", "Dia", 6, 550, false, true),
    ("stopwatch", "Cronômetro", 6, 570, false, true),
    ("session", "Sessão", EDGE, FROM_BOTTOM - EDGE, false, true),
    ("sprint", "", 6, 490, false, false),
];

/// Um HUD de texto com a aparência do `ClientModules.textStyle`.
#[derive(Clone, Debug, PartialEq)]
pub struct TextHud {
    pub id: &'static str,
    pub style: HudStyle,
    /// 0 esquerda, 1 centro, 2 direita.
    pub align: i32,
    pub label: String,
    /// `format`: 0 "Rótulo: valor", 1 "[Rótulo: valor]", 2 "valor Rótulo", 3 "Só o valor"; sem a opção = 3.
    pub format: i32,
    pub label_color: u32,
    pub chroma: bool,
}

impl TextHud {
    fn from(c: &LzConfig, t: &(&'static str, &'static str, i32, i32, bool, bool)) -> Self {
        let m = format!("mod_{}", t.0);
        Self {
            id: t.0,
            style: HudStyle::from(c, &m, t.2, t.3, true),
            align: c.int(&m, "align", 1),
            label: if t.5 { c.text(&m, "label", t.1) } else { String::new() },
            format: if t.5 { c.int(&m, "format", 0) } else { 3 },
            label_color: c.color(&m, "labelColor", 0xFFB9_B9C2),
            chroma: c.bool(&m, "chroma", false),
        }
    }
}

/// `ClientHud.Line`: rótulo, valor, a cor própria do valor (0 = a do HUD) e um ícone do atlas da GUI antes do texto
/// (o `pack.png` do pacote no HUD de pack).
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub label: String,
    pub value: String,
    pub color: u32,
    pub icon: Option<u32>,
}

fn line(label: &str, value: impl Into<String>) -> Line {
    Line { label: label.to_string(), value: value.into(), color: 0, icon: None }
}

/// O que o jogo sabe neste quadro, para o `ClientHud.content`.
pub struct HudData<'a> {
    pub preview: bool,
    pub fps: u32,
    pub features: &'a mut crate::lzfeatures::LzFeatures,
    pub ping: Option<i32>,
    pub pos: [f64; 3],
    pub prev: [f64; 3],
    pub yaw: f32,
    pub biome: String,
    /// Nome de exibição e o texto de durabilidade ou quantidade do item na mão.
    pub held: Option<(String, String)>,
    pub server: Option<String>,
    pub saturation: f32,
    /// `getRepositoryEntries`: os pacotes de recursos selecionados.
    pub packs: &'a [String],
    /// Casa do atlas com o ícone do pacote de cima.
    pub pack_icon: Option<u32>,
    pub world_time: i64,
    pub sneak_toggled: bool,
}

/// `ClientHud.content`.
pub fn content(c: &LzConfig, id: &str, label: &str, d: &mut HudData) -> Vec<Line> {
    let m = format!("mod_{id}");
    let m = m.as_str();
    let fmt = jfmt;
    let mut out = Vec::new();
    match id {
        "fps" => out.push(line(label, d.fps.to_string())),
        "cps" => {
            let (l, r) = (d.features.cps(true), d.features.cps(false));
            out.push(line(label, match c.int(m, "mode", 1) {
                0 => l.to_string(),
                2 => (l + r).to_string(),
                _ => format!("{l} | {r}"),
            }));
        }
        "ping" => {
            let mut l = line(label, d.ping.map_or("--".to_string(), |ms| format!("{ms} ms")));
            if let (true, Some(ms)) = (c.bool(m, "colorize", true), d.ping) {
                l.color = if ms < 60 { 0xFF55FF55 } else if ms < 120 { 0xFFFFFF55 } else if ms < 200 { 0xFFFFAA00 } else { 0xFFFF5555 };
            }
            out.push(l);
        }
        "coords" => {
            let [x, y, z] = d.pos;
            let dec = c.int(m, "decimals", 0);
            let only_y = c.int(m, "axes", 0) == 1;
            if only_y {
                out.push(line(if label == "XYZ" { "Y" } else { label }, fmt(dec, y)));
            } else if c.int(m, "layout", 0) == 0 {
                out.push(line(label, format!("{}, {}, {}", fmt(dec, x), fmt(dec, y), fmt(dec, z))));
            } else {
                out.push(line("X", fmt(dec, x)));
                out.push(line("Y", fmt(dec, y)));
                out.push(line("Z", fmt(dec, z)));
            }
            if !only_y && c.bool(m, "showDir", true) {
                out.push(line("Direção", facing(d.yaw, 2)));
            }
            if !only_y && c.bool(m, "showBiome", false) {
                out.push(line("Bioma", d.biome.clone()));
            }
        }
        "direction" => out.push(line(label, facing(d.yaw, c.int(m, "style", 2)))),
        "held" => out.push(line(label, match &d.held {
            None => "Mão vazia".to_string(),
            Some((name, v)) => format!("{name}  {v}"),
        })),
        "speed" => {
            let mut v = (d.pos[0] - d.prev[0]).hypot(d.pos[2] - d.prev[2]) * 20.0;
            let kmh = c.int(m, "unit", 0) == 1;
            if kmh {
                v *= 3.6;
            }
            out.push(line(label, format!("{}{}", fmt(c.int(m, "decimals", 1), v), if kmh { " km/h" } else { " b/s" })));
        }
        "clock" => out.push(line(label, clock(local_time(), c.int(m, "hours", 0) == 1, c.bool(m, "seconds", false), c.bool(m, "date", false)))),
        "memory" => {
            // A JVM mostra o heap usado e o -Xmx; aqui é a memória residente do processo e a RAM da máquina.
            let (rss, _, total) = crate::debug_overlay::memory();
            let (used, max) = (rss / 1_048_576, total / 1_048_576);
            out.push(line(label, if c.int(m, "display", 0) == 1 { format!("{}%", used * 100 / max.max(1)) } else { format!("{used} / {max} MB") }));
        }
        "server" => out.push(line(label, d.server.clone().unwrap_or_else(|| "Um jogador".to_string()))),
        "reach" => {
            let r = d.features.reach(c.float(m, "reset", 3.0) as f64);
            out.push(line(label, if r < 0.0 { "--".to_string() } else { format!("{} blocos", fmt(c.int(m, "decimals", 2), r)) }));
        }
        "combo" => out.push(line(label, d.features.combo(c.float(m, "reset", 2.0) as f64).to_string())),
        "saturation" => out.push(line(label, jfmt(1, d.saturation as f64))),
        "pack" => {
            let mut l = line(label, match d.packs.last() {
                None => "Padrão".to_string(),
                Some(p) => p.strip_suffix(".zip").unwrap_or(p).to_string(),
            });
            l.icon = d.pack_icon;
            out.push(l);
        }
        "day" => out.push(line(label, (d.world_time / 24000 + 1).to_string())),
        "stopwatch" => out.push(line(label, time(d.features.stopwatch(), c.bool(m, "tenths", true)))),
        "session" => out.push(line(label, time(d.features.session(c.bool(m, "perServer", false)), false))),
        "sprint" => {
            if d.features.sprint {
                out.push(line("", c.text(m, "sprintText", "Correndo (alternado)")));
            }
            if d.sneak_toggled {
                out.push(line("", c.text(m, "sneakText", "Agachado (alternado)")));
            }
            if out.is_empty() && d.preview {
                out.push(line("", c.text(m, "sprintText", "Correndo (alternado)")));
            }
            if !c.bool(m, "hud", true) && !d.preview {
                out.clear();
            }
        }
        _ => {}
    }
    out
}

/// `String.format(Locale.ROOT, "%.Nf", v)`: os dígitos curtos do `Double.toString` arredondados para cima no meio
/// (`HALF_UP`), não o valor binário exato.
fn jfmt(decimals: i32, v: f64) -> String {
    let n = decimals.max(0) as usize;
    if !v.is_finite() {
        return format!("{v}");
    }
    let s = format!("{}", v.abs());
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let mut digits: Vec<u8> = int.bytes().chain(frac.bytes().chain(std::iter::repeat(b'0')).take(n)).map(|b| b - b'0').collect();
    if frac.as_bytes().get(n).is_some_and(|&b| b >= b'5') {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, 1);
                break;
            }
            i -= 1;
            if digits[i] == 9 {
                digits[i] = 0;
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let split = digits.len() - n;
    let txt: String = digits.iter().map(|d| (b'0' + d) as char).collect();
    let sign = if v.is_sign_negative() { "-" } else { "" };
    if n == 0 { format!("{sign}{txt}") } else { format!("{sign}{}.{}", &txt[..split], &txt[split..]) }
}

/// `ClientHud.time`: mm:ss ou h:mm:ss, com o décimo.
fn time(ms: u64, tenths: bool) -> String {
    let s = ms / 1000;
    let t = if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) };
    if tenths { format!("{t}.{}", ms / 100 % 10) } else { t }
}

/// `ClientHud.facing`: letra (S, SO, O, NO, N, NE, L, SE), graus (`wrapAngleTo180`, arredondado) ou os dois.
pub fn facing(yaw: f32, style: i32) -> String {
    const DIRS: [&str; 8] = ["S", "SO", "O", "NO", "N", "NE", "L", "SE"];
    let d = DIRS[((yaw / 45.0 + 0.5) as f64).floor() as i64 as usize & 7];
    let mut w = yaw % 360.0;
    if w >= 180.0 {
        w -= 360.0;
    }
    if w < -180.0 {
        w += 360.0;
    }
    let deg = (w + 0.5).floor() as i32;
    match style {
        0 => d.to_string(),
        1 => format!("{deg}°"),
        _ => format!("{d}  {deg}°"),
    }
}

/// Hora local: (dia, mês, hora, minuto, segundo).
pub fn local_time() -> (i32, i32, i32, i32, i32) {
    // SAFETY: localtime_r (localtime_s no Windows) só escreve no `tm` passado.
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        #[cfg(unix)]
        libc::localtime_r(&t, &mut tm);
        #[cfg(windows)]
        libc::localtime_s(&mut tm, &t);
        (tm.tm_mday, tm.tm_mon + 1, tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

/// `SimpleDateFormat` com "[dd/MM  ]HH:mm[:ss]" ou "hh:mm[:ss] a".
fn clock((day, month, h, min, sec): (i32, i32, i32, i32, i32), twelve: bool, seconds: bool, date: bool) -> String {
    let hh = if twelve { if h % 12 == 0 { 12 } else { h % 12 } } else { h };
    let mut s = format!("{hh:02}:{min:02}");
    if seconds {
        s += &format!(":{sec:02}");
    }
    if twelve {
        s += if h < 12 { " AM" } else { " PM" };
    }
    if date { format!("{day:02}/{month:02}  {s}") } else { s }
}

/// `java.awt.Color.HSBtoRGB`.
fn hsb_to_rgb(hue: f32, saturation: f32, brightness: f32) -> u32 {
    let (mut r, mut g, mut b) = (0, 0, 0);
    if saturation == 0.0 {
        let v = (brightness * 255.0 + 0.5) as u32;
        (r, g, b) = (v, v, v);
    } else {
        let h = (hue - hue.floor()) * 6.0;
        let f = h - h.floor();
        let p = brightness * (1.0 - saturation);
        let q = brightness * (1.0 - saturation * f);
        let t = brightness * (1.0 - saturation * (1.0 - f));
        let c = |v: f32| (v * 255.0 + 0.5) as u32;
        match h as i32 {
            0 => (r, g, b) = (c(brightness), c(t), c(p)),
            1 => (r, g, b) = (c(q), c(brightness), c(p)),
            2 => (r, g, b) = (c(p), c(brightness), c(t)),
            3 => (r, g, b) = (c(p), c(q), c(brightness)),
            4 => (r, g, b) = (c(t), c(p), c(brightness)),
            5 => (r, g, b) = (c(brightness), c(p), c(q)),
            _ => {}
        }
    }
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

/// `Ui.chroma`: arco-íris que anda com o tempo (4 s por volta) e com a posição.
fn chroma(offset: f32, alpha: u32) -> u32 {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let h = (ms % 4000) as f32 / 4000.0 + offset;
    (alpha << 24) | (hsb_to_rgb(h - h.floor(), 0.55, 1.0) & 0xFF_FFFF)
}

/// Um texto do HUD: a fonte do cliente ou a do Minecraft.
pub struct Text<'a> {
    pub font: Option<&'a LzFont>,
}

impl Text<'_> {
    pub fn line_h(&self) -> f32 {
        self.font.map_or(9.0, LzFont::line_height)
    }

    pub fn width(&self, ui: &mut UiBatch, s: &str) -> f32 {
        match self.font {
            Some(f) => f.width(s),
            None => ui.text_width(s),
        }
    }

    pub fn draw(&self, ui: &mut UiBatch, s: &str, x: f32, y: f32, color: u32, shadow: bool) {
        match self.font {
            Some(f) => f.formatted(ui, s, x, y, color, shadow),
            None => {
                ui.text(x, y, s, color, shadow);
            }
        }
    }
}

/// Prévia no editor de um HUD ainda sem conteúdo (armadura sem peças, contador zerado): o nome dele, apagado, no
/// fundo e na fonte do HUD, como a dos HUDs de texto.
pub fn draw_preview(ui: &mut UiBatch, font: Option<&LzFont>, st: &HudStyle, name: &str, sw: i32, sh: i32, placed: &[(&str, [f32; 4], f32)]) -> [f32; 4] {
    let text = Text { font: font.filter(|_| !st.mc_font) };
    let pad = st.padding as f32;
    let d = (text.width(ui, name).ceil() + pad * 2.0, text.line_h().ceil() + pad * 2.0);
    let (bx, by) = place(st, d, sw, sh, placed);
    let saved = ui.transform;
    ui.transform = Some([st.scale, 0.0, 0.0, st.scale, bx, by]);
    backdrop(ui, st, 0.0, 0.0, d.0, d.1);
    text.draw(ui, name, pad, pad, PREVIEW_TEXT, st.shadow);
    ui.transform = saved;
    [bx, by, (d.0 * st.scale).ceil(), (d.1 * st.scale).ceil()]
}

/// `ClientHud.bounds`: x negativo conta da direita, y negativo centraliza (de `FROM_BOTTOM` para baixo ancora na borda
/// de baixo); preso dentro da tela.
fn bounds(st: &HudStyle, d: (f32, f32), sw: i32, sh: i32) -> (f32, f32) {
    let (w, h) = ((d.0 * st.scale).ceil() as i32, (d.1 * st.scale).ceil() as i32);
    let px = if st.x < 0 { sw - w + st.x } else { st.x };
    let py = if st.y <= FROM_BOTTOM {
        sh - h - (FROM_BOTTOM - st.y)
    } else if st.y < 0 {
        (sh - h) / 2
    } else {
        st.y
    };
    (px.min(sw - w).max(0) as f32, py.min(sh - h).max(0) as f32)
}

/// O HUD está na âncora padrão "a partir de baixo" (o jogador ainda não o arrastou).
pub fn anchored_bottom(st: &HudStyle) -> bool {
    st.y <= FROM_BOTTOM
}

/// Cor do nome na prévia de um HUD sem valor (editor de HUD).
const PREVIEW_TEXT: u32 = 0x99FF_FFFF;

/// Espaço entre um HUD acomodado e o que está embaixo dele.
const SETTLE_GAP: f32 = 4.0;

/// Onde o HUD fica: a posição do jogador; na âncora de baixo, ou presa na borda porque não coube nesta tela (posição
/// gravada numa tela maior), sobe até não encostar no que já está desenhado.
fn place(st: &HudStyle, d: (f32, f32), sw: i32, sh: i32, placed: &[(&str, [f32; 4], f32)]) -> (f32, f32) {
    let (bx, by) = bounds(st, d, sw, sh);
    let (w, h) = ((d.0 * st.scale).ceil(), (d.1 * st.scale).ceil());
    let clamped = (st.x >= 0 && st.x as f32 + w > sw as f32) || (st.y >= 0 && st.y as f32 + h > sh as f32);
    if anchored_bottom(st) || clamped {
        (bx, settle([bx, by, w, h], placed.iter().map(|p| p.1)))
    } else {
        (bx, by)
    }
}

/// O `y` de uma caixa que sobe até não encostar em nenhuma das `placed` (nunca acima do topo da tela).
fn settle(b: [f32; 4], placed: impl Iterator<Item = [f32; 4]> + Clone) -> f32 {
    let [x, mut y, w, h] = b;
    // Cada volta passa por cima de uma caixa; o número de voltas é limitado pelo de caixas.
    for _ in 0..=placed.clone().count() {
        let hit = placed.clone().filter(|p| x < p[0] + p[2] && p[0] < x + w && y < p[1] + p[3] + SETTLE_GAP && p[1] - SETTLE_GAP < y + h).map(|p| p[1]).fold(f32::NAN, f32::min);
        if hit.is_nan() {
            break;
        }
        y = (hit - SETTLE_GAP - h).max(0.0);
        if y <= 0.0 {
            break;
        }
    }
    y
}

/// Fundo e borda do HUD (`ClientHud.box`: `Ui.round` e `Ui.outline`). Com o vidro ligado o fundo vira uma pílula de
/// vidro líquido com a cor do fundo como tinta (fundo transparente continua sem nada).
fn backdrop(ui: &mut UiBatch, st: &HudStyle, x: f32, y: f32, w: f32, h: f32) {
    if st.background && ui.glass_enabled && st.bg >> 24 > 0 {
        // A lente dos HUDs de antes (a refração forte na borda, nas opções do RSHIFT); a tinta escurece no céu claro
        // como a do painel.
        ui.glass(x, y, w, h, mc_render::theme::glass_hud_tinted(st.bg, st.radius));
    } else if st.background {
        ui.round_rect(x, y, w, h, st.radius, st.bg);
    }
    if st.border {
        ui.round_outline(x, y, w, h, st.radius, st.border_color);
    }
}

/// Cor pela durabilidade que sobra (`armorLines`).
fn durability_color(left: f32) -> u32 {
    if left > 0.6 {
        0xFF55FF55
    } else if left > 0.3 {
        0xFFFFFF55
    } else if left > 0.15 {
        0xFFFFAA00
    } else {
        0xFFFF5555
    }
}

/// `ClientHud.armorLines` + `icons`: mão, capacete, peito, calças e botas, cada um com o ícone e a durabilidade.
/// `stacks` = [mão, capacete, peito, calças, botas]; `draw_icon` desenha o ícone 16x16 do item.
/// Devolve a caixa desenhada (x, y, largura e altura já com o tamanho), para o editor de HUD.
#[allow(clippy::too_many_arguments)]
pub fn draw_armor(ui: &mut UiBatch, font: Option<&LzFont>, m: &ArmorHud, stacks: [Option<&Slot>; 5], sw: i32, sh: i32, placed: &[(&str, [f32; 4], f32)], draw_icon: impl FnMut(&mut UiBatch, &Slot, f32, f32)) -> Option<[f32; 4]> {
    let st = &m.style;
    let mut lines: Vec<(Slot, String, u32)> = Vec::new();
    for s in stacks.iter().skip(if m.held { 0 } else { 1 }).flatten() {
        let max = crate::containers::max_damage(s.id);
        let damageable = crate::containers::is_damageable(s);
        let value = if m.durability == 2 {
            String::new()
        } else if damageable {
            if max <= 0 {
                String::new()
            } else {
                let left = max - s.damage as i32;
                if m.durability == 1 { left.to_string() } else { format!("{}%", ((100.0 * left as f32 / max as f32) + 0.5).floor().max(0.0) as i32) }
            }
        } else if s.count > 1 {
            format!("x{}", s.count)
        } else {
            String::new()
        };
        let color = if st.colorize && damageable && max > 0 { durability_color(1.0 - s.damage as f32 / max as f32) } else { 0 };
        lines.push(((*s).clone(), value, color));
    }
    draw_icons(ui, font, st, m.horizontal, &lines, sw, sh, placed, draw_icon)
}

/// `ClientHud.iconBox` + `icons`: cada linha é um ícone 16x16 e o valor ao lado; vertical (18 px por linha) ou
/// horizontal (6 px entre os itens). Sem linhas não desenha nada.
#[allow(clippy::too_many_arguments)]
pub fn draw_icons(ui: &mut UiBatch, font: Option<&LzFont>, st: &HudStyle, horizontal: bool, lines: &[(Slot, String, u32)], sw: i32, sh: i32, placed: &[(&str, [f32; 4], f32)], mut draw_icon: impl FnMut(&mut UiBatch, &Slot, f32, f32)) -> Option<[f32; 4]> {
    let text = Text { font: font.filter(|_| !st.mc_font) };
    if lines.is_empty() {
        return None;
    }
    let pad = st.padding as f32;
    let (mut w, mut h) = (0.0f32, 0.0f32);
    for (_, v, _) in lines {
        let lw = 16.0 + if v.is_empty() { 0.0 } else { 3.0 + text.width(ui, v) };
        if horizontal {
            w += lw + 6.0;
            h = 16.0;
        } else {
            w = w.max(lw);
            h += 18.0;
        }
    }
    if horizontal {
        w -= 6.0;
    } else {
        h -= 2.0;
    }
    let d = (w.ceil() + pad * 2.0, h.ceil() + pad * 2.0);
    let (bx, by) = place(st, d, sw, sh, placed);
    let saved = ui.transform;
    ui.transform = Some([st.scale, 0.0, 0.0, st.scale, bx, by]);
    backdrop(ui, st, 0.0, 0.0, d.0, d.1);
    let th = text.line_h();
    let (mut x, mut y) = (pad, pad);
    for (s, v, c) in lines {
        draw_icon(ui, s, x, y);
        if !v.is_empty() {
            let mc = if st.mc_font || font.is_none() { 1.0 } else { 0.0 };
            text.draw(ui, v, x + 19.0, y + (16.0 - th) / 2.0 + mc, if *c != 0 { *c } else { st.value_color }, st.shadow);
        }
        if horizontal {
            x += 16.0 + if v.is_empty() { 0.0 } else { 3.0 + text.width(ui, v) } + 6.0;
        } else {
            y += 18.0;
        }
    }
    ui.transform = saved;
    Some([bx, by, (d.0 * st.scale).ceil(), (d.1 * st.scale).ceil()])
}

/// Mira desenhada à mão (estilo "Desenho" do `mod_crosshair`, como o editor de mira do Lunar): grade de
/// [`Desenho::LADO`]² pixels, o do meio no centro da tela. No cfg é uma linha por fileira em 4 dígitos hex (bit `i` =
/// coluna `i`), 60 caracteres.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desenho(pub [u16; Desenho::LADO]);

impl Desenho {
    pub const LADO: usize = 15;
    const MEIO: i32 = 7;
    /// Os modelos do editor: nome e desenho.
    pub const MODELOS: [&'static str; 5] = ["Limpar", "Cruz", "Círculo", "X", "Ponto"];

    pub fn get(&self, x: usize, y: usize) -> bool {
        x < Self::LADO && y < Self::LADO && self.0[y] >> x & 1 == 1
    }
    pub fn set(&mut self, x: usize, y: usize, on: bool) {
        if x < Self::LADO && y < Self::LADO {
            if on {
                self.0[y] |= 1 << x;
            } else {
                self.0[y] &= !(1 << x);
            }
        }
    }
    pub fn vazio(&self) -> bool {
        self.0.iter().all(|&r| r == 0)
    }

    /// Lê do cfg; texto estragado ou curto vira a cruz padrão (a mira nunca some por um cfg ruim).
    pub fn parse(s: &str) -> Self {
        let s = s.trim();
        let mut d = Self([0; Self::LADO]);
        if s.len() != Self::LADO * 4 || !s.is_ascii() {
            return Self::modelo(1);
        }
        for (y, r) in d.0.iter_mut().enumerate() {
            match u16::from_str_radix(&s[y * 4..y * 4 + 4], 16) {
                Ok(v) => *r = v & 0x7FFF,
                Err(_) => return Self::modelo(1),
            }
        }
        d
    }

    pub fn texto(&self) -> String {
        self.0.iter().map(|r| format!("{r:04X}")).collect()
    }

    /// Os modelos de [`Self::MODELOS`] (fora da faixa: vazio).
    pub fn modelo(i: usize) -> Self {
        let mut d = Self([0; Self::LADO]);
        let m = Self::MEIO;
        let mut p = |x: i32, y: i32| d.set((m + x) as usize, (m + y) as usize, true);
        match i {
            1 => {
                for k in 2..=5 {
                    p(k, 0);
                    p(-k, 0);
                    p(0, k);
                    p(0, -k);
                }
            }
            2 => {
                // Anel de raio 5 (os pixels a ~meio pixel do raio).
                for y in -6..=6i32 {
                    for x in -6..=6i32 {
                        let r = ((x * x + y * y) as f32).sqrt();
                        if (r - 5.0).abs() < 0.5 {
                            p(x, y);
                        }
                    }
                }
                p(0, 0);
            }
            3 => {
                for k in 2..=5 {
                    p(k, k);
                    p(-k, k);
                    p(k, -k);
                    p(-k, -k);
                }
            }
            4 => {
                // Ponto redondo: 3x3 sem os cantos.
                for (x, y) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                    p(x, y);
                }
            }
            _ => {}
        }
        d
    }

    /// Desenha com o pixel `px` (unidades da tela) e o meio da grade em `(cx, cy)`; `contorno` vai 1 unidade em volta.
    pub fn draw(&self, ui: &mut UiBatch, cx: f32, cy: f32, px: f32, cor: u32, contorno: Option<u32>) {
        let x0 = cx - px * (Self::MEIO as f32 + 0.5);
        let y0 = cy - px * (Self::MEIO as f32 + 0.5);
        for pass in if contorno.is_some() { 0 } else { 1 }..2 {
            let (col, o) = if pass == 0 { (contorno.unwrap_or(0), 1.0) } else { (cor, 0.0) };
            for y in 0..Self::LADO {
                for x in 0..Self::LADO {
                    if self.get(x, y) {
                        ui.rect(x0 + x as f32 * px - o, y0 + y as f32 * px - o, px + o * 2.0, px + o * 2.0, col);
                    }
                }
            }
        }
    }
}

/// `mod_crosshair` (`ClientHud.crosshair`): a mira desenhada no lugar da vanilla.
#[derive(Clone, Debug, PartialEq)]
pub struct Crosshair {
    /// 0 cruz, 1 cruz + ponto, 2 ponto, 3 círculo, 4 T, 5 desenho ([`Desenho`]).
    pub style: i32,
    pub desenho: Desenho,
    /// Tamanho do pixel do desenho, em pixels da GUI.
    pub pixel: i32,
    pub length: i32,
    pub gap: i32,
    pub thickness: i32,
    pub color: u32,
    pub outline: bool,
    pub outline_color: u32,
    pub dynamic: bool,
    pub target_color: u32,
    pub third: bool,
    pub debug: bool,
}

impl Crosshair {
    fn from(c: &LzConfig) -> Self {
        let m = "mod_crosshair";
        Self {
            style: c.int(m, "style", 0),
            desenho: Desenho::parse(c.raw(m, "desenho").unwrap_or("")),
            pixel: (c.float(m, "pixel", 1.0) as i32).clamp(1, 4),
            length: c.float(m, "length", 4.0) as i32,
            gap: c.float(m, "gap", 2.0) as i32,
            thickness: c.float(m, "thickness", 1.0) as i32,
            color: c.color(m, "cor", 0xFFFF_FFFF),
            outline: c.bool(m, "outline", true),
            outline_color: c.color(m, "outlineColor", 0xB400_0000),
            dynamic: c.bool(m, "dynamic", false),
            target_color: c.color(m, "targetColor", 0xFFFF_5555),
            third: c.bool(m, "third", false),
            debug: c.bool(m, "debug", false),
        }
    }

    /// O `crosshair(Pre)` cancela a mira vanilla (e desenha a dele) nesta situação; senão a vanilla segue.
    pub fn replaces(&self, third_person: bool, show_debug: bool, hide_gui: bool, spectator: bool) -> bool {
        !(third_person && !self.third || show_debug && !self.debug || hide_gui || spectator)
    }

    /// `ClientHud.crosshair`: as barras (`Ui.rect`) ou o círculo (`Ui.arc`) no centro da tela, com o contorno
    /// 1 px maior desenhado antes. `on_player`: o `objectMouseOver` é um `EntityPlayer`.
    pub fn draw(&self, ui: &mut UiBatch, sw: f32, sh: f32, on_player: bool) {
        let (x, y) = (sw / 2.0, sh / 2.0);
        let (len, gap, th) = (self.length as f32, self.gap as f32, self.thickness as f32);
        let style = self.style;
        let c = if self.dynamic && on_player { self.target_color } else { self.color };
        if style == 5 {
            // O pixel do meio fica no pixel do centro da tela, como a mira vanilla (15 px a partir de w/2 - 7).
            let px = self.pixel as f32;
            let (cx, cy) = ((sw / 2.0).floor() + px / 2.0, (sh / 2.0).floor() + px / 2.0);
            self.desenho.draw(ui, cx, cy, px, c, self.outline.then_some(self.outline_color));
            return;
        }
        for pass in if self.outline { 0 } else { 1 }..2 {
            let col = if pass == 0 { self.outline_color } else { c };
            let o = if pass == 0 { 1.0 } else { 0.0 };
            let half = th / 2.0;
            if style == 0 || style == 1 || style == 4 {
                ui.rect(x - gap - len - o, y - half - o, len + o * 2.0, th + o * 2.0, col);
                ui.rect(x + gap - o, y - half - o, len + o * 2.0, th + o * 2.0, col);
                if style != 4 {
                    ui.rect(x - half - o, y - gap - len - o, th + o * 2.0, len + o * 2.0, col);
                }
                ui.rect(x - half - o, y + gap - o, th + o * 2.0, len + o * 2.0, col);
            }
            if style == 1 || style == 2 {
                ui.rect(x - half - o, y - half - o, th + o * 2.0, th + o * 2.0, col);
            }
            if style == 3 {
                ui.arc(x, y, gap + len / 2.0, th + o * 2.0, 0.0, std::f64::consts::PI * 2.0 + 0.01, col);
            }
        }
    }
}

/// `ClientHud.items` (Contador de itens) e `resources` (Recursos Bed Wars): os itens marcados, a soma de cada um
/// no `mainInventory`, `hideZero` e o layout.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemsHud {
    pub id: &'static str,
    pub style: HudStyle,
    pub horizontal: bool,
    pub hide_zero: bool,
    /// Os itens ligados, na ordem do `itemLines`.
    pub kinds: Vec<ItemKind>,
}

/// Um contador do `itemLines`: o ícone (`new ItemStack(...)`), o que conta e a quantidade de mentira do editor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemKind {
    pub icon: (i16, i16),
    /// `Some(id)`: `s.getItem() == item`; `None`: `s.getItem() instanceof ItemBlock`.
    pub item: Option<i16>,
    pub fake: i32,
}

type ItemDef = (&'static str, (i16, i16), Option<i16>, i32, bool);

/// (opção, ícone (id, dano), item contado, quantidade do preview, padrão) do `ClientHud.itemLines`.
const ITEMS: &[ItemDef] = &[
    ("arrows", (262, 0), Some(262), 64, true),
    ("pearls", (368, 0), Some(368), 3, true),
    ("gapples", (322, 0), Some(322), 5, true),
    ("blocks", (35, 14), None, 128, true),
    ("tnt", (46, 0), Some(46), 2, false),
    ("potions", (373, 16421), Some(373), 4, false),
];
const RESOURCES: &[ItemDef] = &[
    ("iron", (265, 0), Some(265), 48, true),
    ("gold", (266, 0), Some(266), 12, true),
    ("diamond", (264, 0), Some(264), 4, true),
    ("emerald", (388, 0), Some(388), 2, true),
];

/// `ItemBlock`: os itens dos blocos (id < 256) e o estandarte (`ItemBanner extends ItemBlock`).
fn is_item_block(id: i16) -> bool {
    (0..256).contains(&id) || id == 425
}

impl ItemsHud {
    fn from(c: &LzConfig, id: &'static str) -> Self {
        let m = format!("mod_{id}");
        let (list, x) = if id == "items" { (ITEMS, -6) } else { (RESOURCES, -70) };
        Self {
            id,
            style: HudStyle::from(c, &m, x, 140, true),
            horizontal: c.int(&m, "layout", 0) == 1,
            hide_zero: c.bool(&m, "hideZero", false),
            kinds: list.iter().filter(|k| c.bool(&m, k.0, k.4)).map(|k| ItemKind { icon: k.1, item: k.2, fake: k.3 }).collect(),
        }
    }

    /// `ClientHud.itemLines` + `count`: `inv` = o `mainInventory` (None sem jogador: as quantidades de mentira).
    pub fn lines(&self, inv: Option<&[Option<Slot>]>) -> Vec<(Slot, String, u32)> {
        let mut out = Vec::new();
        for k in &self.kinds {
            let n: i32 = match inv {
                None => k.fake,
                Some(inv) => inv.iter().flatten().filter(|s| match k.item { Some(i) => s.id == i, None => is_item_block(s.id) }).map(|s| s.count as i32).sum(),
            };
            if n == 0 && self.hide_zero && inv.is_some() {
                continue;
            }
            let icon = Slot { id: k.icon.0, count: 1, damage: k.icon.1, nbt: None, raw_nbt: Vec::new() };
            out.push((icon, n.to_string(), 0));
        }
        out
    }
}

/// `ClientHud.segments`: pedaços da linha, os de índice par na cor do rótulo e o do meio na do valor.
fn segments(m: &TextHud, l: &Line) -> [String; 3] {
    let f = if l.label.is_empty() { 3 } else { m.format };
    match f {
        1 => [format!("[{}: ", l.label), l.value.clone(), "]".to_string()],
        2 => [String::new(), l.value.clone(), format!(" {}", l.label)],
        3 => [String::new(), l.value.clone(), String::new()],
        _ => [format!("{}: ", l.label), l.value.clone(), String::new()],
    }
}

/// `ClientHud.bounds` + `textHud`: as linhas uma embaixo da outra (2 px entre elas), cada uma alinhada na caixa.
/// Sem linhas não desenha nada; no editor (`preview`) a caixa tem no mínimo 20x12. Devolve a caixa na tela.
/// `draw_text`: `placed` são as caixas já na tela (placar, outros HUDs); um HUD na âncora "a partir de baixo" sobe até
/// não encostar em nenhuma (os HUDs dos cantos de baixo não se cobrem nem cobrem o placar).
#[allow(clippy::too_many_arguments)]
pub fn draw_text(ui: &mut UiBatch, font: Option<&LzFont>, m: &TextHud, lines: &[Line], preview: bool, sw: i32, sh: i32, placed: &[(&str, [f32; 4], f32)]) -> Option<[f32; 4]> {
    let st = &m.style;
    let text = Text { font: font.filter(|_| !st.mc_font) };
    let pad = st.padding as f32;
    let lh = text.line_h();
    let segs: Vec<[String; 3]> = lines.iter().map(|l| segments(m, l)).collect();
    // Ícone: um quadrado da altura da linha mais 2, com 3 de folga até o texto.
    let ih = (lh + 2.0).round();
    let widths: Vec<f32> = segs.iter().zip(lines).map(|(s, l)| text.width(ui, &format!("{}{}{}", s[0], s[1], s[2])) + if l.icon.is_some() { ih + 3.0 } else { 0.0 }).collect();
    // Prévia no editor de um HUD ainda sem valor: o nome dele, apagado, no tamanho de uma linha.
    let name = if m.label.is_empty() { m.id } else { m.label.as_str() };
    let d = if lines.is_empty() {
        if preview { (text.width(ui, name).ceil() + pad * 2.0, lh.ceil() + pad * 2.0) } else { (0.0, 0.0) }
    } else {
        let w = widths.iter().copied().fold(0.0f32, f32::max);
        let n = lines.len() as f32;
        (w.ceil() + pad * 2.0, (n * lh + (n - 1.0) * 2.0).ceil() + pad * 2.0)
    };
    if lines.is_empty() && !preview {
        return None;
    }
    let d = (d.0.max(if preview { 20.0 } else { 0.0 }), d.1.max(if preview { 12.0 } else { 0.0 }));
    let (bx, by) = place(st, d, sw, sh, placed);
    let (bw, bh) = ((d.0 * st.scale).ceil(), (d.1 * st.scale).ceil());
    if lines.is_empty() {
        let saved = ui.transform;
        ui.transform = Some([st.scale, 0.0, 0.0, st.scale, bx, by]);
        backdrop(ui, st, 0.0, 0.0, d.0, d.1);
        text.draw(ui, name, pad, pad, PREVIEW_TEXT, st.shadow);
        ui.transform = saved;
        return Some([bx, by, bw, bh]);
    }
    let saved = ui.transform;
    ui.transform = Some([st.scale, 0.0, 0.0, st.scale, bx, by]);
    backdrop(ui, st, 0.0, 0.0, d.0, d.1);
    let (mut lc, mut vc) = (m.label_color, st.value_color);
    let mut y = pad;
    for ((l, s), w) in lines.iter().zip(&segs).zip(&widths) {
        let mut x = match m.align {
            0 => pad,
            2 => d.0 - pad - w,
            _ => (d.0 - w) / 2.0,
        };
        if m.chroma {
            lc = chroma((bx + x) / 300.0, lc >> 24);
            vc = chroma((bx + x + 40.0) / 300.0, vc >> 24);
        }
        if let Some(slot) = l.icon {
            ui.item_icon(slot, x, y + (lh - ih) / 2.0, ih);
            x += ih + 3.0;
        }
        if !s[0].is_empty() {
            text.draw(ui, &s[0], x, y, lc, st.shadow);
            x += text.width(ui, &s[0]);
        }
        text.draw(ui, &s[1], x, y, if l.color != 0 { l.color } else { vc }, st.shadow);
        x += text.width(ui, &s[1]);
        if !s[2].is_empty() {
            text.draw(ui, &s[2], x, y, lc, st.shadow);
        }
        y += lh + 2.0;
    }
    ui.transform = saved;
    Some([bx, by, bw, bh])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn huds_da_config_do_jogador() {
        let c = LzConfig::parse("mod_armor {\n B:enabled=true\n S:bgColor=00000000\n I:x=732\n I:y=484\n}\nmod_ping {\n B:enabled=true\n S:label=\n I:x=680\n I:y=468\n}\nmod_fps {\n B:enabled=false\n}\n");
        let h = LzHuds::from(&c);
        let a = h.armor.unwrap();
        assert_eq!((a.style.x, a.style.y, a.style.bg, a.held, a.durability), (732, 484, 0, true, 0));
        let ids: Vec<&str> = h.text.iter().map(|t| t.id).collect();
        assert_eq!(ids, ["ping"]);
        let p = &h.text[0];
        assert_eq!((p.style.x, p.label.as_str(), p.align), (680, "", 1));
        // Preso dentro da tela: 732 + largura não cabe em 640.
        assert_eq!(bounds(&a.style, (40.0, 90.0), 640, 360), (600.0, 270.0));
        assert_eq!(shadow_of(0xFFFFFFFF) >> 24, 230);
    }

    /// GUI 6x num atlas 1x (celular de tela grande): os acentos do português têm glifo e todos cabem na faixa.
    #[test]
    fn acentos_na_gui_grande() {
        let semi = font_embutida("Inter-SemiBold.ttf").unwrap().to_vec();
        for (size, over) in [(9.0, 4.0), (11.0, 3.0), (16.0, 3.0)] {
            let mut f = LzFont::from_bytes(semi.clone(), size, over, 1).unwrap();
            for gui in [1, 2, 4, 6, 8] {
                let (_, _, w, h, rgba) = f.build(gui, 1, 0).unwrap();
                assert_eq!(rgba.len() as u32, w * h * 4);
                assert!(h <= ATLAS_H, "{size} {gui}: {h}");
                for c in "ÁÉÍÓÚÂÊÔÃÕÇáéíóúâêôãõçàÀüÜ?A".chars() {
                    assert!(f.glyphs.contains_key(&c), "{size} pt, GUI {gui}: '{c}' sem glifo");
                }
                // Na GUI pequena nada encolhe: o glifo do "M" tem o tamanho da GUI (px físicos = px de GUI x escala).
                let m = f.glyphs[&'M'];
                assert!(m.rect[2] > 0.0 && m.uv[2] > 0.0);
            }
        }
        // Na escala 2 a faixa sobra: o raster é o da GUI (rect em px de GUI = físicos / 2).
        let mut f = LzFont::from_bytes(semi, 9.0, 4.0, 0).unwrap();
        f.build(2, 1, 0).unwrap();
        let m = f.glyphs[&'M'];
        assert!((m.rect[2] - m.uv[2] / 2.0).abs() < 1e-4);
        // Mesma chave, nada a refazer.
        assert!(f.build(2, 1, 0).is_none());
    }

    #[test]
    fn mira_desenhada_ida_e_volta_e_cfg_ruim() {
        let cruz = Desenho::modelo(1);
        assert!(cruz.get(9, 7) && cruz.get(7, 12) && !cruz.get(7, 7) && !cruz.get(8, 7));
        assert_eq!(Desenho::parse(&cruz.texto()), cruz);
        assert_eq!(cruz.texto().len(), 60);
        let mut d = Desenho::modelo(0);
        assert!(d.vazio());
        d.set(0, 0, true);
        d.set(14, 14, true);
        d.set(15, 3, true); // fora da grade: nada
        assert_eq!(Desenho::parse(&d.texto()), d);
        assert!(d.get(14, 14) && !d.get(15, 3) && !d.get(3, 15));
        d.set(0, 0, false);
        assert!(!d.get(0, 0));
        // Texto estragado, curto ou com acento: a cruz padrão (a mira nunca some).
        for ruim in ["", "xyz", "ZZZZ00000000000000000000000000000000000000000000000000000000", "çççç"] {
            assert_eq!(Desenho::parse(ruim), cruz);
        }
        // O bit 15 de cada fileira não existe na grade.
        assert_eq!(Desenho::parse(&"FFFF".repeat(15)).0, [0x7FFF; 15]);
        for i in 0..Desenho::MODELOS.len() {
            assert_eq!(Desenho::parse(&Desenho::modelo(i).texto()), Desenho::modelo(i));
        }
        assert!(Desenho::modelo(2).get(12, 7) && Desenho::modelo(2).get(7, 7));
        assert!(Desenho::modelo(3).get(9, 9) && Desenho::modelo(4).get(7, 7) && !Desenho::modelo(4).get(8, 8));
        let c = LzConfig::parse(&format!("mod_crosshair {{\n B:enabled=true\n I:style=5\n S:desenho={}\n D:pixel=9.0\n}}\n", Desenho::modelo(3).texto()));
        let m = LzHuds::from(&c).crosshair.unwrap();
        assert_eq!((m.style, m.desenho, m.pixel), (5, Desenho::modelo(3), 4));
    }

    #[test]
    fn mira() {
        let c = LzConfig::parse("mod_crosshair {\n B:enabled=true\n I:style=3\n D:length=6.0\n B:third=true\n}\n");
        let m = LzHuds::from(&c).crosshair.unwrap();
        assert_eq!((m.style, m.length, m.gap, m.thickness, m.outline, m.color, m.outline_color), (3, 6, 2, 1, true, 0xFFFF_FFFF, 0xB400_0000));
        assert!(m.replaces(true, false, false, false));
        assert!(!m.replaces(false, true, false, false));
        assert!(!m.replaces(false, false, false, true));
        assert!(LzHuds::from(&LzConfig::parse("mod_crosshair {\n B:enabled=false\n}\n")).crosshair.is_none());
    }

    #[test]
    fn contador_de_itens() {
        let c = LzConfig::parse("mod_items {\n B:enabled=true\n B:tnt=true\n B:gapples=false\n B:hideZero=true\n}\nmod_resources {\n B:enabled=true\n B:gold=false\n}\n");
        let h = LzHuds::from(&c);
        assert_eq!(h.items.iter().map(|m| m.id).collect::<Vec<_>>(), ["items", "resources"]);
        let slot = |id: i16, n: u8| Some(Slot { id, count: n, damage: 0, nbt: None, raw_nbt: Vec::new() });
        let inv = vec![slot(262, 20), None, slot(262, 5), slot(35, 64), slot(5, 10), slot(425, 1), slot(265, 7), slot(264, 2)];
        let v = |m: &ItemsHud, inv: Option<&[Option<Slot>]>| m.lines(inv).into_iter().map(|(s, v, _)| (s.id, v)).collect::<Vec<_>>();
        // Pérolas e TNT zeradas somem com hideZero; blocos somam lã, tábuas e o estandarte.
        assert_eq!(v(&h.items[0], Some(&inv)), [(262, "25".to_string()), (35, "75".to_string())]);
        assert_eq!(v(&h.items[1], Some(&inv)), [(265, "7".to_string()), (264, "2".to_string()), (388, "0".to_string())]);
        assert_eq!(v(&h.items[1], None)[0].1, "48");
        assert_eq!((h.items[1].style.x, h.items[1].style.y, h.items[1].style.background), (-70, 140, true));
    }

    #[test]
    fn textos_iguais_ao_client_hud() {
        assert_eq!(facing(0.0, 2), "S  0°");
        assert_eq!(facing(180.0, 2), "N  -180°");
        assert_eq!((jfmt(1, 1.25), jfmt(1, 0.15), jfmt(2, 9.995), jfmt(0, -3.5), jfmt(2, 64.0)), ("1.3".into(), "0.2".into(), "10.00".into(), "-4".into(), "64.00".into()));
        assert_eq!(facing(90.0, 0), "O");
        assert_eq!(facing(-135.0, 2), "NE  -135°");
        assert_eq!(facing(200.0, 1), "-160°");
        assert_eq!(time(65_432, true), "01:05.4");
        assert_eq!(time(3_725_000, false), "1:02:05");
        assert_eq!(clock((3, 11, 0, 7, 9), true, true, true), "03/11  12:07:09 AM");
        assert_eq!(clock((3, 11, 15, 7, 9), false, false, false), "15:07");
        assert_eq!(hsb_to_rgb(0.0, 0.55, 1.0), 0xFFFF7373);
        let m = TextHud::from(&LzConfig::default(), &TEXT_HUDS[0]);
        let l = line("FPS", "144");
        assert_eq!(segments(&m, &l), ["FPS: ".to_string(), "144".to_string(), String::new()]);
        let m = TextHud { format: 1, ..m };
        assert_eq!(segments(&m, &l)[0], "[FPS: ");
        assert_eq!(segments(&m, &line("", "x"))[0], "");
    }

    #[test]
    fn conteudo_dos_huds() {
        let c = LzConfig::parse("mod_coords {\n I:layout=1\n I:decimals=1\n}\nmod_speed {\n I:unit=1\n}\n");
        let mut f = crate::lzfeatures::LzFeatures::default();
        let packs = vec!["FruitFul_32x.zip".to_string()];
        let mut d = HudData { preview: false, fps: 144, features: &mut f, ping: Some(130), pos: [1.25, 64.0, -3.5], prev: [1.0, 64.0, -3.5], yaw: 180.0, biome: "Plains".into(), held: None, server: None, saturation: 5.0, packs: &packs, pack_icon: Some(3), world_time: 30000, sneak_toggled: false };
        let v = |c: &LzConfig, id: &str, d: &mut HudData| content(c, id, "R", d).into_iter().map(|l| (l.label, l.value)).collect::<Vec<_>>();
        assert_eq!(v(&c, "coords", &mut d), [("X".into(), "1.3".into()), ("Y".into(), "64.0".into()), ("Z".into(), "-3.5".into()), ("Direção".into(), "N  -180°".into())]);
        assert_eq!(v(&c, "speed", &mut d)[0].1, "18.0 km/h");
        assert_eq!(v(&c, "day", &mut d)[0].1, "2");
        assert_eq!(v(&c, "pack", &mut d)[0].1, "FruitFul_32x");
        assert_eq!(content(&c, "pack", "Pack", &mut d)[0].icon, Some(3));
        assert_eq!(v(&c, "held", &mut d)[0].1, "Mão vazia");
        assert_eq!(v(&c, "server", &mut d)[0].1, "Um jogador");
        assert_eq!(v(&c, "reach", &mut d)[0].1, "--");
        assert_eq!(content(&c, "ping", "Ping", &mut d)[0].color, 0xFFFFAA00);
        assert!(v(&c, "sprint", &mut d).is_empty());
        d.preview = true;
        assert_eq!(v(&c, "sprint", &mut d)[0].1, "Correndo (alternado)");
    }

    /// Sessão no canto inferior esquerdo; Alcance e CPS no inferior direito, um sobre o outro sem se cobrirem; nas
    /// escalas 2 e 3 de 1280x720 e na 2 de 1080p.
    #[test]
    fn cantos_de_baixo_sem_sobrepor() {
        let c = LzConfig::default();
        let hud = |id: &str| TextHud::from(&c, TEXT_HUDS.iter().find(|t| t.0 == id).unwrap());
        let (session, reach, cps) = (hud("session"), hud("reach"), hud("cps"));
        for (sw, sh) in [(427, 240), (640, 360), (960, 540)] {
            let size = (70.0, 17.0);
            let b = |h: &TextHud| {
                let (x, y) = bounds(&h.style, size, sw, sh);
                [x, y, size.0, size.1]
            };
            let (s, r, p) = (b(&session), b(&reach), b(&cps));
            assert_eq!((s[0], s[1] + s[3]), (6.0, sh as f32 - 6.0), "Sessão no canto inferior esquerdo");
            assert_eq!((r[0] + r[2], r[1] + r[3]), (sw as f32 - 6.0, sh as f32 - 6.0), "Alcance no inferior direito");
            assert_eq!(p[0] + p[2], sw as f32 - 6.0, "CPS à direita");
            assert!(p[1] + p[3] <= r[1], "CPS acima do Alcance, sem cobrir: {p:?} {r:?}");
        }
        // y negativo entre -1 e FROM_BOTTOM continua centralizando.
        let mut st = session.style.clone();
        st.y = -1;
        assert_eq!(bounds(&st, (10.0, 10.0), 100, 100).1, 45.0);
    }

    /// Um HUD na âncora de baixo sobe até não encostar no que já está na tela (o ping no canto, o placar); livre, fica.
    #[test]
    fn hud_da_ancora_de_baixo_desvia_do_que_ja_esta_la() {
        let ping = [560.0, 330.0, 70.0, 20.0];
        let placar = [520.0, 200.0, 115.0, 110.0];
        // Livre: não mexe.
        assert_eq!(settle([10.0, 330.0, 60.0, 20.0], [ping, placar].into_iter()), 330.0);
        // Em cima do ping: sobe acima dele (com folga); e se aí bate no placar, sobe acima do placar.
        let y = settle([570.0, 334.0, 60.0, 20.0], [ping].into_iter());
        assert_eq!(y, 330.0 - SETTLE_GAP - 20.0);
        let y = settle([570.0, 334.0, 60.0, 20.0], [ping, placar].into_iter());
        assert_eq!(y, 200.0 - SETTLE_GAP - 20.0);
        // Sem espaço: para no topo.
        assert_eq!(settle([570.0, 334.0, 60.0, 20.0], [[500.0, 0.0, 200.0, 360.0]].into_iter()), 0.0);
        // O desenho passa as caixas: o Alcance padrão fica acima do ping de outro HUD e não o cobre.
        let mut st = TextHud::from(&LzConfig::default(), TEXT_HUDS.iter().find(|t| t.0 == "reach").unwrap()).style;
        assert!(anchored_bottom(&st));
        st.y = 100;
        assert!(!anchored_bottom(&st), "arrastado, fica onde o jogador pôs");
    }
}
