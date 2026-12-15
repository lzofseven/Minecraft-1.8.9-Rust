//! Interface 2D: atlas da GUI, fonte do jogo e lote de quadros por frame.
//!
//! Coordenadas em "pixels de GUI" (como o jogo: multiplicadas pela escala da GUI).

use std::collections::{HashMap, HashSet};

use bytemuck::{Pod, Zeroable};
use image::RgbaImage;

use crate::assets::Jar;
use crate::container_tex::SGA_FONT;

pub const UI_SIZE: u32 = 2048;
/// Altura do atlas: a metade de baixo (y >= 2048) guarda as telas de container (`container_tex.rs`).
pub const UI_H: u32 = 4096;
pub const WIDGETS: (u32, u32) = (0, 0);
pub const ICONS: (u32, u32) = (256, 0);
pub const CHEST: (u32, u32) = (512, 0);
pub const INVENTORY: (u32, u32) = (768, 0);
pub const BACKGROUND: (u32, u32) = (1024, 0);
/// `gui/server_selection.png` (setas da lista de servidores).
pub const SERVER_SELECTION: (u32, u32) = (1280, 0);
/// `gui/title/minecraft.png` (logotipo do menu principal).
pub const TITLE: (u32, u32) = (1536, 0);
/// `gui/resource_packs.png` (setas da tela de pacotes de recursos).
pub const RESOURCE_PACKS: (u32, u32) = (1792, 256);
/// `misc/unknown_server.png`, guardado em 64x64.
pub const UNKNOWN_SERVER: (u32, u32) = (1792, 0);
/// `gui/title/background/panorama_0.png`, guardado em 256x256.
pub const PANORAMA: (u32, u32) = (512, 256);
/// `misc/pumpkinblur.png` (256x256), tela inteira com a abóbora na cabeça.
pub const PUMPKIN_BLUR: (u32, u32) = (768, 256);
/// `misc/vignette.png` convertida: RGB preto e alfa = brilho do original (o jogo usa
/// `ZERO, ONE_MINUS_SRC_COLOR`; com a mistura normal o resultado em RGB é o mesmo para cor cinza).
pub const VIGNETTE: (u32, u32) = (1024, 256);
/// `misc/underwater.png` (16x16), ladrilhada 4x sobre a tela.
pub const UNDERWATER: (u32, u32) = (1280, 256);
/// Primeiro quadro de `blocks/portal` (16x16) e de `blocks/fire_layer_1`.
pub const PORTAL: (u32, u32) = (1536, 256);
pub const FIRE: (u32, u32) = (1552, 256);
const FONT: (u32, u32) = (0, 256);
const WHITE: (u32, u32) = (130, 258);
/// Ícones de item 32x32 a partir daqui, 64 por linha.
pub const ITEMS: (u32, u32) = (0, 512);
pub const ITEM_PX: u32 = 32;
pub const ITEM_COLS: u32 = 64;
pub const ITEM_SLOTS: u32 = 64 * 16;
/// Páginas unicode 256x256 a partir daqui, 8 por linha (32 vagas).
const PAGES: (u32, u32) = (0, 1024);

/// Ordem dos caracteres em `font/ascii.png` (16x16 células).
const ASCII: &str = "ÀÁÂÈÊËÍÓÔÕÚßãõğİıŒœŞşŴŵžȇ\0\0\0\0\0\0\0 !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~\0ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αβΓπΣσμτΦΘΩδ∞∅∈∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\0";

const COLORS: [u32; 16] = [
    0x000000, 0x0000AA, 0x00AA00, 0x00AAAA, 0xAA0000, 0xAA00AA, 0xFFAA00, 0xAAAAAA, 0x555555, 0x5555FF, 0x55FF55,
    0x55FFFF, 0xFF5555, 0xFF55FF, 0xFFFF55, 0xFFFFFF,
];

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct UiVertex {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}

/// Célula de `font/ascii.png` de cada caractere de `ASCII`, num vetor indexado pelo código (o maior é U+25A0): o
/// texto consulta isso para cada caractere de cada quadro, e um `HashMap<char, _>` com SipHash custava caro.
struct AsciiCells(Box<[u8]>);

impl AsciiCells {
    /// Caractere fora da tabela (a célula 255 é o `\0` do fim de `ASCII`, nunca mapeada).
    const FORA: u8 = 0xFF;

    fn empty() -> Self {
        Self(Box::new([]))
    }

    fn of_table() -> Self {
        let max = ASCII.chars().map(|c| c as usize).max().unwrap_or(0);
        let mut v = vec![Self::FORA; max + 1];
        for (i, c) in ASCII.chars().enumerate().filter(|(_, c)| *c != '\0') {
            v[c as usize] = i as u8;
        }
        Self(v.into_boxed_slice())
    }

    #[inline]
    fn get(&self, c: char) -> Option<u8> {
        self.0.get(c as usize).copied().filter(|&i| i != Self::FORA)
    }
}

pub struct Font {
    ascii: AsciiCells,
    widths: [u8; 256],
    /// Larguras de `font/ascii_sga.png` (fonte das runas do encantamento).
    sga_widths: [u8; 256],
    glyph_sizes: Vec<u8>,
    pages: HashMap<u8, u32>,
    /// Páginas unicode que apareceram no texto e ainda não estão no atlas.
    pub wanted: HashSet<u8>,
}

impl Font {
    /// Fonte vazia (testes de layout sem o jar).
    pub fn empty() -> Self {
        Self { ascii: AsciiCells::empty(), widths: [0; 256], sga_widths: [0; 256], glyph_sizes: Vec::new(), pages: HashMap::new(), wanted: HashSet::new() }
    }

    /// Fonte de testes: toda célula de `ascii.png` com a mesma largura (o espaço fica com 4), sem o jar.
    pub fn fixed_width(width: u8) -> Self {
        let mut f = Self::empty();
        f.ascii = AsciiCells::of_table();
        f.widths = [width; 256];
        f.widths[32] = 4;
        f
    }

    /// Vaga no atlas para uma página recém-carregada.
    pub fn page_slot(&self) -> Option<u32> {
        let n = self.pages.len() as u32;
        (n < 32).then_some(n)
    }

    /// Pede a página unicode só se ela ainda não está no atlas: pedir de novo uma carregada a gravaria numa vaga
    /// nova, que a próxima página pedida também ocuparia (as duas se alternando no mesmo lugar).
    pub fn want(&mut self, page: u8) {
        if !self.pages.contains_key(&page) {
            self.wanted.insert(page);
        }
    }

    pub fn page_loaded(&mut self, page: u8, slot: u32) {
        self.pages.insert(page, slot);
        self.wanted.remove(&page);
    }

    /// Posição (x, y) no atlas onde uma página deve ser gravada.
    pub fn page_origin(slot: u32) -> (u32, u32) {
        (PAGES.0 + (slot % 8) * 256, PAGES.1 + (slot / 8) * 256)
    }
}

/// Fator máximo de ampliação do atlas da GUI: a altura `UI_H` (4096) x 2 = 8192 px, o limite de
/// textura 2D padrão do wgpu. Pacotes de GUI 64x entram reduzidos a 2x.
pub const MAX_UI_SCALE: u32 = 2;

/// Fator de escala (potência de 2) de uma textura de `w` px cuja largura lógica é `logical`.
fn scale_of(w: u32, logical: u32) -> u32 {
    (w.max(1).div_ceil(logical.max(1))).next_power_of_two().min(MAX_UI_SCALE)
}

/// Imagem RGBA do atlas da GUI e a fonte.
///
/// O atlas é uma grade lógica de `UI_SIZE` px (as constantes acima). Pacotes HD têm texturas
/// maiores que o lugar lógico: o atlas físico passa a `UI_SIZE * k` x `UI_H * k` px (k = 1 ou 2) e cada
/// textura entra ampliada para `k` px por px lógico. As coordenadas de UV são normalizadas, então
/// o resto da interface não muda.
pub fn build_ui_atlas(jar: &mut Jar) -> (Vec<u8>, Font) {
    // (textura, origem lógica, largura lógica)
    let fixed: [(&str, (u32, u32), u32); 8] = [
        ("gui/widgets", WIDGETS, 256),
        ("gui/icons", ICONS, 256),
        ("gui/container/generic_54", CHEST, 256),
        ("gui/container/inventory", INVENTORY, 256),
        ("gui/options_background", BACKGROUND, 16),
        ("gui/server_selection", SERVER_SELECTION, 256),
        ("gui/title/minecraft", TITLE, 256),
        ("gui/resource_packs", RESOURCE_PACKS, 256),
    ];
    let resized: [(&str, (u32, u32), u32); 2] = [("misc/unknown_server", UNKNOWN_SERVER, 64), ("gui/title/background/panorama_0", PANORAMA, 256)];
    let mut images: Vec<(RgbaImage, (u32, u32), u32)> = Vec::new();
    for (path, at, logical) in fixed {
        if let Some(img) = jar.texture(path) {
            images.push((img, at, logical));
        }
    }
    let mut ascii = jar.texture("font/ascii");
    if let (Some(img), Some(original)) = (ascii.as_mut(), jar.default_bytes("assets/minecraft/textures/font/ascii.png")) {
        if let Ok(original) = image::load_from_memory(&original) {
            corrigir_acentos_antigos(img, &original.to_rgba8());
        }
    }
    if let Some(img) = &ascii {
        images.push((img.clone(), FONT, 128));
    }
    let k = images.iter().map(|(img, _, l)| scale_of(img.width(), *l)).max().unwrap_or(1);
    let (w, h) = (UI_SIZE * k, UI_H * k);
    let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
    // `lx, ly`: origem lógica; a imagem já está na escala `k`.
    let mut put = |img: &RgbaImage, lx: u32, ly: u32| {
        let (ox, oy) = (lx * k, ly * k);
        for (x, y, p) in img.enumerate_pixels() {
            if x + ox < w && y + oy < h {
                let o = (((oy + y) * w + ox + x) * 4) as usize;
                rgba[o..o + 4].copy_from_slice(&p.0);
            }
        }
    };
    let to_scale = |img: &RgbaImage, logical: u32| -> RgbaImage {
        let want = logical * k;
        if img.width() == want {
            return img.clone();
        }
        let h = (img.height() as u64 * want as u64 / img.width().max(1) as u64).max(1) as u32;
        let filter = if img.width() > want { image::imageops::FilterType::Triangle } else { image::imageops::FilterType::Nearest };
        image::imageops::resize(img, want, h, filter)
    };
    for (img, at, logical) in &images {
        put(&to_scale(img, *logical), at.0, at.1);
    }
    for (path, at, size) in resized {
        if let Some(img) = jar.texture(path) {
            put(&image::imageops::resize(&img, size * k, size * k, image::imageops::FilterType::Triangle), at.0, at.1);
        }
    }
    // Texturas dos overlays do HUD (`GuiIngame`): abóbora, vinheta, água e o primeiro quadro de portal/fogo.
    let fit = |img: &RgbaImage, side: u32| image::imageops::resize(img, side * k, side * k, image::imageops::FilterType::Triangle);
    if let Some(img) = jar.texture("misc/pumpkinblur") {
        put(&fit(&img, 256), PUMPKIN_BLUR.0, PUMPKIN_BLUR.1);
    }
    if let Some(img) = jar.texture("misc/vignette") {
        let mut v = fit(&img, 256);
        for p in v.pixels_mut() {
            *p = image::Rgba([0, 0, 0, p.0[0]]);
        }
        put(&v, VIGNETTE.0, VIGNETTE.1);
    }
    if let Some(img) = jar.texture("misc/underwater") {
        put(&fit(&img, 16), UNDERWATER.0, UNDERWATER.1);
    }
    for (path, at) in [("blocks/portal", PORTAL), ("blocks/fire_layer_1", FIRE)] {
        if let Some(img) = jar.texture(path) {
            let side = img.width().min(img.height());
            put(&fit(&image::imageops::crop_imm(&img, 0, 0, side, side).to_image(), 16), at.0, at.1);
        }
    }
    crate::container_tex::put_all(jar, &mut |img: &RgbaImage, x: u32, y: u32, logical: u32| put(&to_scale(img, logical), x, y));
    // `FontRenderer.readFontTexture`: largura de cada célula 8x8 pela última coluna com pixel.
    let cell_widths = |img: &RgbaImage| {
        let mut widths = [0u8; 256];
        let cell = img.width() / 16;
        for (i, w) in widths.iter_mut().enumerate() {
            let (cx, cy) = ((i as u32 % 16) * cell, (i as u32 / 16) * cell);
            let mut last = 0;
            for x in 0..cell {
                if (0..cell).any(|y| img.get_pixel(cx + x, cy + y).0[3] > 0) {
                    last = x + 1;
                }
            }
            // FontRenderer.readFontTexture: (int)(0.5 + colunas * 8 / célula) + 1.
            *w = (0.5 + last as f64 * (8.0 / cell.max(1) as f32) as f64) as u8 + 1;
        }
        widths[32] = 4;
        widths
    };
    let widths = ascii.as_ref().map_or([0u8; 256], &cell_widths);
    let sga_widths = jar.texture("font/ascii_sga").map_or([0u8; 256], |img| cell_widths(&img));
    put(&RgbaImage::from_pixel(4 * k, 4 * k, image::Rgba([255; 4])), WHITE.0 - 1, WHITE.1 - 1);
    let ascii = AsciiCells::of_table();
    let glyph_sizes = jar.bytes("assets/minecraft/font/glyph_sizes.bin").unwrap_or_default();
    (rgba, Font { ascii, widths, sga_widths, glyph_sizes, pages: HashMap::new(), wanted: HashSet::new() })
}

/// Letras acentuadas que o 1.8 pôs na linha 0 do `ascii.png` (À Á Â … ã õ ğ İ ı Œ œ Ş ş Ŵ ŵ ž ȇ).
const ACENTOS_1_8: usize = 25;

/// Pacotes feitos para o 1.6/1.7 (como o FruitFul) trazem na linha 0 do `ascii.png` os símbolos antigos do CP437
/// (☺ ♥ ♦ … ♀ ♪), e o 1.8 desenha o "ã" como ♀ e o "õ" como ♪. Se a linha 0 do pacote não se parece com as letras
/// acentuadas do jogo, essas 25 células passam a ser as do `ascii.png` original, ampliadas sem filtro para a célula
/// do pacote. Pacote com a linha 0 certa (mesmo com outro estilo de letra) fica como está. Devolve se trocou.
fn corrigir_acentos_antigos(pack: &mut RgbaImage, original: &RgbaImage) -> bool {
    let (cp, co) = (pack.width() / 16, original.width() / 16);
    // As 25 células ocupam a linha 0 e parte da 1: imagem mais baixa que duas linhas fica como está.
    if cp == 0 || co == 0 || pack.height() < 2 * cp || original.height() < 2 * co {
        return false;
    }
    // Máscara 8x8 da célula: um bit por pedaço com algum pixel opaco.
    let mascara = |img: &RgbaImage, cell: u32, i: usize| -> u64 {
        let (cx, cy) = ((i as u32 % 16) * cell, (i as u32 / 16) * cell);
        let mut m = 0u64;
        for y in 0..cell {
            for x in 0..cell {
                if img.get_pixel(cx + x, cy + y).0[3] > 0 {
                    m |= 1 << ((y * 8 / cell) * 8 + x * 8 / cell);
                }
            }
        }
        m
    };
    // Semelhança média (interseção / união) entre as células do pacote e as do original.
    let soma: f32 = (0..ACENTOS_1_8)
        .map(|i| {
            let (a, b) = (mascara(pack, cp, i), mascara(original, co, i));
            let uniao = (a | b).count_ones();
            if uniao == 0 { 1.0 } else { (a & b).count_ones() as f32 / uniao as f32 }
        })
        .sum();
    if soma / ACENTOS_1_8 as f32 >= 0.35 {
        return false;
    }
    for i in 0..ACENTOS_1_8 {
        let (px, py) = ((i as u32 % 16) * cp, (i as u32 / 16) * cp);
        let (ox, oy) = ((i as u32 % 16) * co, (i as u32 / 16) * co);
        for y in 0..cp {
            for x in 0..cp {
                let p = *original.get_pixel(ox + x * co / cp, oy + y * co / cp);
                pack.put_pixel(px + x, py + y, p);
            }
        }
    }
    true
}

/// Lê uma página unicode do jar (256x256, glifos de 16 px).
pub fn load_unicode_page(jar: &mut Jar, page: u8) -> Option<RgbaImage> {
    jar.texture(&format!("font/unicode_page_{page:02x}"))
}

/// Pedido de modelo 3D no meio da GUI: o jogo monta a geometria e o renderer a desenha entre os
/// índices `0..at` e `at..` (`GuiModels`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gui3d {
    /// `GuiInventory.drawEntityOnScreen(x, y, scale, mx, my, entidade)`; `entity` -1 é o próprio jogador.
    Entity { at: u32, x: i32, y: i32, scale: i32, mx: f32, my: f32, entity: i32 },
    /// `GuiEnchantment`: o livro, com o canto da tela em (`l`, `t`).
    Book { at: u32, l: i32, t: i32, partial: f32 },
}

/// O tamanho do lote num ponto (`UiBatch::mark`).
#[derive(Clone, Copy, Debug)]
pub struct UiMark {
    vertices: usize,
    indices: usize,
    glass: usize,
}

/// Pontos do contorno arredondado: 4 cantos x 9.
/// Segmentos por canto arredondado e pontos do contorno inteiro (4 cantos).
const ROUND_SEG: usize = 12;
const ROUND_PTS: usize = 4 * (ROUND_SEG + 1);

/// Expoente da superelipse dos cantos (o `shapeRoundness` do Liquid Glass Studio): o mesmo no vidro (shader) e em tudo o
/// que a interface preenche ou contorna (`round_path`). Cantos de duas formas diferentes no mesmo lugar apareciam como
/// uma borda dupla. Raio que fecha a pílula (metade do lado menor) vira semicírculo nos dois ([`corner_exponent`]).
pub const CORNER_ROUNDNESS: f32 = 5.0;

/// Expoente do canto de raio `r` numa caixa de lado menor `side`: a superelipse, ou 2 (círculo) na pílula.
pub fn corner_exponent(r: f32, side: f32) -> f32 {
    if r >= side / 2.0 - 0.5 { 2.0 } else { CORNER_ROUNDNESS }
}

pub struct UiBatch {
    pub vertices: Vec<UiVertex>,
    pub indices: Vec<u32>,
    pub font: Font,
    /// Transformação afim (a, b, c, d, tx, ty) aplicada às posições: x' = a*x + c*y + tx,
    /// y' = b*x + d*y + ty (como o pushMatrix/rotate/scale do GlStateManager).
    pub transform: Option<[f32; 6]>,
    /// Estado do sorteio do texto ofuscado (`§k`).
    rng: u64,
    pub gui3d: Option<Gui3d>,
    /// Índices do quadro da vinheta (`renderVignette`), desenhado com a mistura ZERO, ONE_MINUS_SRC_COLOR.
    pub vignette: Option<std::ops::Range<u32>>,
    /// Faixa vertical em coordenadas locais (antes do `transform`) fora da qual nada aparece: o `glScissor`
    /// da grade de módulos do LzTweaks.
    pub clip_y: Option<(f32, f32)>,
    /// Formas de vidro (`crate::glass`), em px lógicos da GUI, com o índice do lote em que entram.
    pub glass: Vec<crate::glass::GlassItem>,
    glass_layer: u32,
    /// O renderer consegue desenhar o vidro (a superfície aceita cópia); sem isso as telas usam o visual antigo.
    pub glass_enabled: bool,
    /// Multiplicadores das opções do RSHIFT: espessura, refração, desfoque e brilho da borda.
    pub glass_tune: [f32; 4],
    /// Teste de alinhamento: com `Some`, as caixas e os textos desenhados entram aqui ([`desalinhados`]). `None` no
    /// jogo (nada a mais por quadro).
    pub registro: Option<Vec<Registro>>,
}

/// Peça registrada para o teste de alinhamento ([`UiBatch::registro`]), em coordenadas da tela (depois do `transform`).
#[derive(Clone, Debug, PartialEq)]
pub enum Registro {
    /// Caixa preenchida, contornada ou de vidro: x, y, largura, altura.
    Caixa([f32; 4]),
    /// Texto: x inicial e final e a faixa das maiúsculas (topo e pé).
    Texto { x0: f32, x1: f32, topo: f32, pe: f32, texto: String },
}

/// Texto que não está no centro vertical da caixa mais justa em volta dele.
#[derive(Clone, Debug, PartialEq)]
pub struct Desvio {
    pub texto: String,
    pub caixa: [f32; 4],
    /// Centro das maiúsculas (do bloco, com várias linhas) menos o centro da caixa: positivo = caído.
    pub desvio: f32,
}

/// O teste de alinhamento: cada texto vai para a caixa mais justa que o contém (de altura até `max_h`, para os
/// painéis e listas ficarem de fora) e o centro das maiúsculas tem que bater com o centro da caixa, com folga `tol`.
/// Com várias linhas na mesma caixa (título e descrição), vale o bloco do topo da primeira ao pé da última.
pub fn desalinhados(reg: &[Registro], max_h: f32, tol: f32) -> Vec<Desvio> {
    let mut caixas: Vec<[f32; 4]> = Vec::new();
    for r in reg {
        if let Registro::Caixa(c) = r {
            let dup = caixas.iter().any(|d| d.iter().zip(c).all(|(a, b)| (a - b).abs() < 0.01));
            if c[3] >= 4.0 && c[3] <= max_h && !dup {
                caixas.push(*c);
            }
        }
    }
    // (caixa, textos dela)
    let mut grupos: Vec<(usize, Vec<(f32, f32, &str)>)> = Vec::new();
    for r in reg {
        let Registro::Texto { x0, x1, topo, pe, texto } = r else { continue };
        // Pelo centro das maiúsculas: o texto que escorregou para fora da caixa (o pé passou da borda) continua sendo
        // medido contra ela, em vez de sumir do teste ou cair na caixa maior em volta.
        let meio = (*topo + *pe) / 2.0;
        let dentro = |c: &[f32; 4]| c[0] - 0.5 <= *x0 && *x1 <= c[0] + c[2] + 0.5 && c[1] < meio && meio < c[1] + c[3];
        let Some(i) = (0..caixas.len()).filter(|&i| dentro(&caixas[i])).min_by(|&a, &b| (caixas[a][2] * caixas[a][3]).total_cmp(&(caixas[b][2] * caixas[b][3]))) else { continue };
        match grupos.iter_mut().find(|g| g.0 == i) {
            Some(g) => g.1.push((*topo, *pe, texto)),
            None => grupos.push((i, vec![(*topo, *pe, texto)])),
        }
    }
    let mut out = Vec::new();
    for (i, textos) in grupos {
        let c = caixas[i];
        let meio = c[1] + c[3] / 2.0;
        // Linhas: textos cujas faixas se cruzam ficam na mesma linha (rótulo e valor lado a lado).
        let mut linhas: Vec<(f32, f32)> = Vec::new();
        for &(t, p, _) in &textos {
            match linhas.iter_mut().find(|(a, b)| t < *b && *a < p) {
                Some(l) => *l = (l.0.min(t), l.1.max(p)),
                None => linhas.push((t, p)),
            }
        }
        if linhas.len() == 1 {
            for &(t, p, s) in &textos {
                let d = (t + p) / 2.0 - meio;
                if d.abs() > tol {
                    out.push(Desvio { texto: s.to_string(), caixa: c, desvio: d });
                }
            }
        } else {
            let (t, p) = linhas.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), l| (a.min(l.0), b.max(l.1)));
            let d = (t + p) / 2.0 - meio;
            if d.abs() > tol {
                let s = textos.iter().map(|x| x.2).collect::<Vec<_>>().join(" / ");
                out.push(Desvio { texto: s, caixa: c, desvio: d });
            }
        }
    }
    out
}

/// Estilo de uma forma de vidro (parâmetros do Liquid Glass Studio, em px lógicos da GUI): tinta ARGB (o alfa é quanto
/// da cor entra), raio e `shapeRoundness` dos cantos, `refThickness`, deslocamento da refração, quanto do fundo
/// desfocado entra (`blur`, 0..1) e a sombra (`shadowExpand`, `shadowFactor`; 0 desliga).
#[derive(Clone, Copy, Debug)]
pub struct GlassStyle {
    pub tint: u32,
    pub radius: f32,
    pub thickness: f32,
    pub refract: f32,
    pub blur: f32,
    pub shadow: f32,
    pub shadow_factor: f32,
    /// Tinta adaptativa: o teto da luma (sRGB, 0..1) do fundo sob a tinta. Onde o fundo é mais claro, a tinta
    /// escurece só o necessário para chegar nele (texto por cima com 4,5:1 no céu e na neve, `crate::theme`); no
    /// escuro fica o alfa da tinta. 0 deixa a tinta fixa.
    pub luma_max: f32,
    /// O vidro de baixo quando esta forma fica por cima dele na mesma captura (cartão sobre o painel do menu): o
    /// shader aplica a tinta dele antes da desta, como se o fundo já viesse por ele. Sai a cor de um vidro sobre o
    /// outro sem copiar e desfocar o quadro de novo.
    pub base: Option<GlassBase>,
}

/// O vidro de baixo (`GlassStyle::base`): a tinta, o desfoque e se ele já está desenhado embaixo desta forma.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassBase {
    pub tint: u32,
    pub luma_max: f32,
    pub blur: f32,
    /// Desenhado embaixo, na mesma camada (cartão sobre o painel): o desfoque é o dele (sem degrau entre a borda e
    /// o miolo) e o miolo parado é só a tinta desta forma misturada por cima do que ele pintou, sem ler o fundo de
    /// novo. Falso: o vidro de baixo não existe na tela e entra só na conta (o véu do Mush dentro do vidro).
    pub drawn: bool,
}

impl GlassBase {
    /// O vidro `st`, desenhado embaixo.
    pub const fn of(st: &GlassStyle) -> Self {
        Self { tint: st.tint, luma_max: st.luma_max, blur: st.blur, drawn: true }
    }
}

impl GlassStyle {
    /// Painel grande (menus): tinta escura e fundo bem desfocado para o texto branco ler bem.
    pub const PANEL: Self = Self { tint: 0x5C10_1016, radius: 18.0, thickness: 14.0, refract: 26.0, blur: 0.9, shadow: 14.0, shadow_factor: 0.25, luma_max: 0.0, base: None };
    /// HUDs com fundo (placar, CPS, armadura...): o vidro do painel do RSHIFT em tamanho de HUD. A cor do fundo do
    /// HUD vira a tinta, com o alfa limitado ao do painel para o desfoque e a refração aparecerem como no menu.
    /// Sem a sombra do painel: numa caixa pequena ela vira um halo escuro em volta do HUD.
    pub fn hud(bg: u32, radius: f32) -> Self {
        let a = (bg >> 24).min(Self::PANEL.tint >> 24);
        Self { tint: a << 24 | (bg & 0xFF_FFFF), radius: radius.max(5.0), thickness: 9.0, refract: 18.0, shadow: 0.0, shadow_factor: 0.0, ..Self::PANEL }
    }

    /// Cartões e botões dentro de um painel.
    pub const CARD: Self = Self { tint: 0x14FF_FFFF, radius: 8.0, thickness: 5.0, refract: 6.0, blur: 0.5, shadow: 0.0, shadow_factor: 0.0, luma_max: 0.0, base: None };
}

/// ARGB em rgb 0..1 e o alfa.
fn argb_f4(c: u32) -> [f32; 4] {
    let ch = |sh: u32| ((c >> sh) & 0xFF) as f32 / 255.0;
    [ch(16), ch(8), ch(0), ch(24)]
}

fn uv(x: f32, y: f32) -> [f32; 2] {
    [x / UI_SIZE as f32, y / UI_H as f32]
}

fn rgba(argb: u32) -> [u8; 4] {
    let a = (argb >> 24) as u8;
    [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8, if a == 0 { 255 } else { a }]
}

impl UiBatch {
    pub fn new(font: Font) -> Self {
        Self { vertices: Vec::new(), indices: Vec::new(), font, transform: None, rng: 0x9E37_79B9_7F4A_7C15, gui3d: None, vignette: None, clip_y: None, glass: Vec::new(), glass_layer: 0, glass_enabled: false, glass_tune: [1.0; 4], registro: None }
    }

    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.gui3d = None;
        self.vignette = None;
        self.glass.clear();
        self.glass_layer = 0;
    }

    /// Marca o tamanho do lote (vértices, índices e vidro) para medir ou desfazer o que vier depois.
    pub fn mark(&self) -> UiMark {
        UiMark { vertices: self.vertices.len(), indices: self.indices.len(), glass: self.glass.len() }
    }

    /// A caixa (x, y, largura, altura, em px da GUI) de tudo o que entrou desde a marca, vidro incluído.
    pub fn bbox_since(&self, m: UiMark) -> Option<[f32; 4]> {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for v in &self.vertices[m.vertices.min(self.vertices.len())..] {
            (x0, y0, x1, y1) = (x0.min(v.pos[0]), y0.min(v.pos[1]), x1.max(v.pos[0]), y1.max(v.pos[1]));
        }
        for g in &self.glass[m.glass.min(self.glass.len())..] {
            let [x, y, w, h] = g.shape.rect;
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + w), y1.max(y + h));
        }
        (x1 >= x0 && y1 >= y0).then(|| [x0, y0, x1 - x0, y1 - y0])
    }

    /// Ponto local na tela (o `transform` atual).
    fn na_tela(&self, x: f32, y: f32) -> [f32; 2] {
        match self.transform {
            Some([a, b, c, d, tx, ty]) => [a * x + c * y + tx, b * x + d * y + ty],
            None => [x, y],
        }
    }

    /// Parte da faixa `a..b` (coordenadas locais) fica fora do `clip_y`: o que aparece cortado (uma linha rolada atrás
    /// do rodapé) não entra no teste de alinhamento, que só julga o que está inteiro na tela.
    fn cortado(&self, a: f32, b: f32) -> bool {
        self.clip_y.is_some_and(|(c0, c1)| a < c0 - 0.01 || b > c1 + 0.01)
    }

    /// Registra uma caixa para o teste de alinhamento (só com `registro` ligado).
    fn registrar_caixa(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if self.registro.is_none() || self.cortado(y, y + h) {
            return;
        }
        let ([x0, y0], [x1, y1]) = (self.na_tela(x, y), self.na_tela(x + w, y + h));
        if let Some(r) = &mut self.registro {
            r.push(Registro::Caixa([x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs()]));
        }
    }

    /// Registra um texto (de `x0` a `x1`, maiúsculas de `topo` a `pe`, em coordenadas locais) para o teste de
    /// alinhamento. Sem `registro` não faz nada nem aloca.
    pub fn registrar_texto(&mut self, x0: f32, x1: f32, topo: f32, pe: f32, texto: &str) {
        if self.registro.is_none() || texto.trim().is_empty() || self.cortado(topo, pe) {
            return;
        }
        let ([a, t], [b, p]) = (self.na_tela(x0, topo), self.na_tela(x1, pe));
        if let Some(r) = &mut self.registro {
            r.push(Registro::Texto { x0: a.min(b), x1: a.max(b), topo: t.min(p), pe: t.max(p), texto: texto.to_string() });
        }
    }

    /// Desfaz o que entrou desde a marca.
    pub fn rollback(&mut self, m: UiMark) {
        self.vertices.truncate(m.vertices);
        self.indices.truncate(m.indices);
        self.glass.truncate(m.glass);
    }

    /// Uma forma de vidro líquido atrás do que vier depois no lote (com o `transform` de escala e translação).
    pub fn glass(&mut self, x: f32, y: f32, w: f32, h: f32, st: GlassStyle) {
        self.glass_ex(x, y, w, h, st, 1.0, 0.0);
    }

    /// `glass` com opacidade (animação de entrada) e brilho de toque (`isInteractive`: quanto o vidro acende, somado
    /// à cor; `crate::theme::GLASS_GLOW` no hover).
    #[allow(clippy::too_many_arguments)]
    pub fn glass_ex(&mut self, x: f32, y: f32, w: f32, h: f32, st: GlassStyle, opacity: f32, glow: f32) {
        if w <= 0.0 || h <= 0.0 || opacity <= 0.003 {
            return;
        }
        self.registrar_caixa(x, y, w, h);
        let (k, tx, ty) = match self.transform {
            Some(t) => (t[0], t[4], t[5]),
            None => (1.0, 0.0, 0.0),
        };
        // O desfoque é o do estilo vezes a opção "Desfoque". Sobre um vidro desenhado embaixo é o dele; sobre um que
        // só entra na conta, o fundo passa pelos dois (nítido só o que atravessa os dois: 1 - (1 - a)(1 - b)).
        let blur = |b: f32| (b * self.glass_tune[2]).clamp(0.0, 1.0);
        let (base, base_luma, mix_blur, drawn) = match st.base {
            Some(b) if b.drawn => (argb_f4(b.tint), b.luma_max, blur(b.blur), 1.0),
            Some(b) => (argb_f4(b.tint), b.luma_max, 1.0 - (1.0 - blur(st.blur)) * (1.0 - blur(b.blur)), 0.0),
            None => ([0.0; 4], 0.0, blur(st.blur), 0.0),
        };
        let d = match self.transform {
            Some(t) => t[3],
            None => 1.0,
        };
        let (c0, c1) = match self.clip_y {
            Some((a, b)) => (a * d + ty, b * d + ty),
            None => (-1.0e9, 1.0e9),
        };
        self.glass.push(crate::glass::GlassItem {
            at: self.indices.len() as u32,
            layer: self.glass_layer,
            shape: crate::glass::GlassShape {
                rect: [x * k + tx, y * k + ty, w * k, h * k],
                tint: argb_f4(st.tint),
                shape: [st.radius * k, CORNER_ROUNDNESS, st.shadow * k, st.shadow_factor],
                lens: [st.thickness * k * self.glass_tune[0], st.refract * k * self.glass_tune[1], mix_blur, k],
                extra: [opacity.clamp(0.0, 1.0), glow.clamp(0.0, 1.0), c0, c1],
                tune: [self.glass_tune[3], st.luma_max, base_luma, drawn],
                base,
            },
        });
    }

    /// O vidro que vier depois desfoca também o que a GUI já desenhou (um menu sobre os HUDs): o quadro é copiado
    /// de novo no próximo vidro.
    pub fn glass_layer(&mut self) {
        self.glass_layer += 1;
    }

    /// `GuiIngame.renderVignette`: o fundo vezes (1 - luminância da textura x cor); a cor é (brilho, brilho,
    /// brilho) ou (0, f, f) perto da borda do mundo.
    pub fn vignette(&mut self, w: f32, h: f32, rgb: [f32; 3]) {
        let c = rgb.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        let start = self.indices.len() as u32;
        self.quad([0.0, 0.0, w, h], [VIGNETTE.0 as f32, VIGNETTE.1 as f32, VIGNETTE.0 as f32 + 256.0, VIGNETTE.1 as f32 + 256.0], [[c[0], c[1], c[2], 255]; 2]);
        self.vignette = Some(start..self.indices.len() as u32);
    }

    /// Recorte do atlas (`sx, sy, sw, sh` em pixels do atlas) desenhado em `x, y, w, h`.
    /// Cor em 0xAARRGGBB (alfa 0 = opaco).
    #[allow(clippy::too_many_arguments)]
    pub fn sprite(&mut self, x: f32, y: f32, w: f32, h: f32, sx: f32, sy: f32, sw: f32, sh: f32, argb: u32) {
        let c = rgba(argb);
        self.quad([x, y, x + w, y + h], [sx, sy, sx + sw, sy + sh], [c, c]);
    }

    /// Quadro com cor de cima e de baixo; uv em pixels do atlas.
    fn quad(&mut self, [x0, mut y0, x1, mut y1]: [f32; 4], [u0, mut v0, u1, mut v1]: [f32; 4], [top, bottom]: [[u8; 4]; 2]) {
        if let Some((c0, c1)) = self.clip_y {
            if y1 <= c0 || y0 >= c1 || y1 <= y0 {
                return;
            }
            let (oy0, oy1, ov0, ov1) = (y0, y1, v0, v1);
            let v_at = |y: f32| ov0 + (ov1 - ov0) * (y - oy0) / (oy1 - oy0);
            if y0 < c0 {
                y0 = c0;
                v0 = v_at(c0);
            }
            if y1 > c1 {
                y1 = c1;
                v1 = v_at(c1);
            }
        }
        let t = self.transform;
        let p = |x: f32, y: f32| match t {
            Some([a, b, c, d, tx, ty]) => [a * x + c * y + tx, b * x + d * y + ty],
            None => [x, y],
        };
        let b = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&[
            UiVertex { pos: p(x0, y0), uv: uv(u0, v0), color: top },
            UiVertex { pos: p(x1, y0), uv: uv(u1, v0), color: top },
            UiVertex { pos: p(x1, y1), uv: uv(u1, v1), color: bottom },
            UiVertex { pos: p(x0, y1), uv: uv(u0, v1), color: bottom },
        ]);
        self.indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }

    /// `Ui.round` do LzTweaks (`roundGradient` de uma cor): leque do centro pelo contorno com os cantos
    /// arredondados, 8 segmentos por canto (1 com raio < 2); alfa literal.
    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, argb: u32) {
        if w <= 0.0 || h <= 0.0 || argb >> 24 == 0 {
            return;
        }
        self.registrar_caixa(x, y, w, h);
        let (pts, n) = Self::round_path(x, y, w, h, r, w.min(h));
        let t = self.transform;
        let clip = self.clip_y;
        let p = |x: f32, y: f32| {
            let y = clip.map_or(y, |(c0, c1)| y.clamp(c0, c1));
            match t {
                Some([a, b, c, d, tx, ty]) => [a * x + c * y + tx, b * x + d * y + ty],
                None => [x, y],
            }
        };
        let c = [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8, (argb >> 24) as u8];
        let white = uv(WHITE.0 as f32 + 0.5, WHITE.1 as f32 + 0.5);
        let base = self.vertices.len() as u32;
        self.vertices.push(UiVertex { pos: p(x + w / 2.0, y + h / 2.0), uv: white, color: c });
        for &(px, py, _, _) in &pts[..n] {
            self.vertices.push(UiVertex { pos: p(px, py), uv: white, color: c });
        }
        let n = n as u32;
        for i in 0..n {
            self.indices.extend_from_slice(&[base, base + 1 + i, base + 1 + (i + 1) % n]);
        }
    }

    /// Contorno arredondado do `Ui.path` (sentido horário a partir do canto de cima à esquerda): pontos e normais,
    /// [`ROUND_SEG`] segmentos por canto (1 com raio < 2), numa tabela fixa (nada de alocação por chamada). O canto é
    /// a superelipse do vidro ([`corner_exponent`]): contorno, preenchimento e vidro coincidem. `forma` é o lado menor
    /// da forma desenhada, que decide entre superelipse e pílula (o contorno anda meio px para dentro, mas segue a
    /// forma do preenchimento).
    fn round_path(x: f32, y: f32, w: f32, h: f32, r: f32, forma: f32) -> ([(f32, f32, f32, f32); ROUND_PTS], usize) {
        let side = w.min(h);
        let n_canto = corner_exponent(r.max(0.0).min(forma / 2.0), forma);
        let r = r.max(0.0).min(side / 2.0);
        let seg = if r < 2.0 { 1 } else { ROUND_SEG };
        let e = 2.0 / n_canto as f64;
        let n_exp = n_canto as f64 - 1.0;
        let mut pts = [(0.0, 0.0, 0.0, 0.0); ROUND_PTS];
        let mut n = 0;
        for corner in 0..4 {
            let cx = if corner == 0 || corner == 3 { x + r } else { x + w - r };
            let cy = if corner < 2 { y + r } else { y + h - r };
            for i in 0..=seg {
                let a = (180.0 + corner as f64 * 90.0 + 90.0 * i as f64 / seg as f64).to_radians();
                let (c, s) = (a.cos(), a.sin());
                // Superelipse |x|^n + |y|^n = 1 pelo ângulo; a normal é o gradiente (sinal(x)|x|^(n-1), ...).
                let (ux, uy) = (c.signum() * c.abs().powf(e), s.signum() * s.abs().powf(e));
                let (gx, gy) = (ux.signum() * ux.abs().powf(n_exp), uy.signum() * uy.abs().powf(n_exp));
                let gl = (gx * gx + gy * gy).sqrt().max(1e-9);
                pts[n] = (cx + ux as f32 * r, cy + uy as f32 * r, (gx / gl) as f32, (gy / gl) as f32);
                n += 1;
            }
        }
        (pts, n)
    }

    fn push_colored(&mut self, x: f32, y: f32, argb: u32) -> u32 {
        let y = self.clip_y.map_or(y, |(c0, c1)| y.clamp(c0, c1));
        let t = self.transform;
        let pos = match t {
            Some([a, b, c, d, tx, ty]) => [a * x + c * y + tx, b * x + d * y + ty],
            None => [x, y],
        };
        let color = [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8, (argb >> 24) as u8];
        let i = self.vertices.len() as u32;
        self.vertices.push(UiVertex { pos, uv: uv(WHITE.0 as f32 + 0.5, WHITE.1 as f32 + 0.5), color });
        i
    }

    /// `Ui.glow`: halo de `size` px em volta do retângulo arredondado, da cor até transparente.
    pub fn round_glow(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, size: f32, argb: u32) {
        if w <= 0.0 || h <= 0.0 || argb >> 24 == 0 {
            return;
        }
        let (pts, n) = Self::round_path(x, y, w, h, r, w.min(h));
        let outer = argb & 0xFFFFFF;
        let mut ids = [(0u32, 0u32); ROUND_PTS];
        for (i, &(px, py, nx, ny)) in pts[..n].iter().enumerate() {
            ids[i] = (self.push_colored(px, py, argb), self.push_colored(px + nx * size, py + ny * size, outer));
        }
        for i in 0..n {
            let (a0, b0) = ids[i];
            let (a1, b1) = ids[(i + 1) % n];
            self.indices.extend_from_slice(&[a0, b0, b1, a0, b1, a1]);
        }
    }

    /// `Ui.outline`: linha de 1 px do contorno arredondado (o `GL_LINE_LOOP` meio px para dentro).
    pub fn round_outline(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, argb: u32) {
        if w <= 0.0 || h <= 0.0 || argb >> 24 == 0 {
            return;
        }
        self.registrar_caixa(x, y, w, h);
        let (pts, n) = Self::round_path(x + 0.5, y + 0.5, w - 1.0, h - 1.0, r, w.min(h));
        let mut ids = [(0u32, 0u32); ROUND_PTS];
        for (i, &(px, py, nx, ny)) in pts[..n].iter().enumerate() {
            ids[i] = (self.push_colored(px - nx * 0.5, py - ny * 0.5, argb), self.push_colored(px + nx * 0.5, py + ny * 0.5, argb));
        }
        for i in 0..n {
            let (a0, b0) = ids[i];
            let (a1, b1) = ids[(i + 1) % n];
            self.indices.extend_from_slice(&[a0, b0, b1, a0, b1, a1]);
        }
    }

    /// `Ui.line`: segmento de `width` (em unidades locais) com a cor literal.
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, argb: u32) {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len = (dx * dx + dy * dy).sqrt();
        if len <= 0.0 || argb >> 24 == 0 {
            return;
        }
        let (nx, ny) = (-dy / len * width / 2.0, dx / len * width / 2.0);
        let a = self.push_colored(x0 + nx, y0 + ny, argb);
        let b = self.push_colored(x1 + nx, y1 + ny, argb);
        let c = self.push_colored(x1 - nx, y1 - ny, argb);
        let d = self.push_colored(x0 - nx, y0 - ny, argb);
        self.indices.extend_from_slice(&[a, b, c, a, c, d]);
    }

    /// `Ui.arc`: faixa de espessura `th` no raio `r` de `a0` a `a1` (radianos), `max(4, |a1-a0|*14)` passos.
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, th: f32, a0: f64, a1: f64, argb: u32) {
        let steps = ((a1 - a0).abs() * 14.0).max(4.0) as u32;
        let mut prev: Option<(u32, u32)> = None;
        for i in 0..=steps {
            let a = a0 + (a1 - a0) * i as f64 / steps as f64;
            let (cos, sin) = (a.cos() as f32, a.sin() as f32);
            let inner = self.push_colored(cx + cos * (r - th / 2.0), cy + sin * (r - th / 2.0), argb);
            let outer = self.push_colored(cx + cos * (r + th / 2.0), cy + sin * (r + th / 2.0), argb);
            if let Some((pi, po)) = prev {
                self.indices.extend_from_slice(&[pi, po, outer, pi, outer, inner]);
            }
            prev = Some((inner, outer));
        }
    }

    /// `Ui.outlineStroke`: o contorno arredondado com uma linha de `width`.
    pub fn round_stroke(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, argb: u32) {
        let (pts, n) = Self::round_path(x, y, w, h, r, w.min(h));
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            self.line(a.0, a.1, b.0, b.1, width, argb);
        }
    }

    /// `Ui.circle`: leque de 28 segmentos.
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, argb: u32) {
        let c = self.push_colored(cx, cy, argb);
        let first = self.vertices.len() as u32;
        for i in 0..=28 {
            let a = i as f64 * std::f64::consts::PI * 2.0 / 28.0;
            self.push_colored(cx + (a.cos() * r as f64) as f32, cy + (a.sin() * r as f64) as f32, argb);
        }
        for i in 0..28 {
            self.indices.extend_from_slice(&[c, first + i, first + i + 1]);
        }
    }

    /// `Ui.hgradient`: degradê da esquerda para a direita, alfa literal.
    pub fn hgradient(&mut self, x: f32, y: f32, w: f32, h: f32, left: u32, right: u32) {
        let a = self.push_colored(x, y, left);
        let b = self.push_colored(x, y + h, left);
        let c = self.push_colored(x + w, y + h, right);
        let d = self.push_colored(x + w, y, right);
        self.indices.extend_from_slice(&[a, b, c, a, c, d]);
    }

    /// `Gui.drawGradientRect`: degradê vertical com alfa literal (0 = transparente).
    pub fn gradient(&mut self, x: f32, y: f32, w: f32, h: f32, top: u32, bottom: u32) {
        if (top | bottom) >> 24 != 0 {
            self.registrar_caixa(x, y, w, h);
        }
        let c = |argb: u32| [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8, (argb >> 24) as u8];
        let (u, v) = (WHITE.0 as f32, WHITE.1 as f32);
        self.quad([x, y, x + w, y + h], [u, v, u + 1.0, v + 1.0], [c(top), c(bottom)]);
    }

    /// Recorte do atlas com cor de alfa literal (para fundos com transparência).
    #[allow(clippy::too_many_arguments)]
    pub fn sprite_alpha(&mut self, x: f32, y: f32, w: f32, h: f32, sx: f32, sy: f32, sw: f32, sh: f32, argb: u32) {
        let c = [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8, (argb >> 24) as u8];
        self.quad([x, y, x + w, y + h], [sx, sy, sx + sw, sy + sh], [c, c]);
    }

    /// Recorte de uma das texturas da GUI com origem `at` (coordenadas da textura de 256 px).
    #[allow(clippy::too_many_arguments)]
    pub fn gui(&mut self, at: (u32, u32), x: f32, y: f32, u: f32, v: f32, w: f32, h: f32) {
        self.sprite(x, y, w, h, at.0 as f32 + u, at.1 as f32 + v, w, h, 0xFFFFFF);
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, argb: u32) {
        self.sprite(x, y, w, h, WHITE.0 as f32, WHITE.1 as f32, 1.0, 1.0, argb);
    }

    /// Ícone de item na vaga `slot` (16x16 GUI px).
    pub fn item_icon(&mut self, slot: u32, x: f32, y: f32, size: f32) {
        let (sx, sy) = item_origin(slot);
        self.sprite(x, y, size, size, sx as f32, sy as f32, ITEM_PX as f32, ITEM_PX as f32, 0xFFFFFF);
    }

    /// Glifo: (origem no atlas, tamanho da célula em px do atlas, largura de avanço em GUI px, largura desenhada).
    fn glyph(&mut self, c: char) -> Option<(f32, f32, f32, f32, f32)> {
        if let Some(i) = self.font.ascii.get(c) {
            let (cx, cy) = (FONT.0 as f32 + (i % 16) as f32 * 8.0, FONT.1 as f32 + (i / 16) as f32 * 8.0);
            let w = self.font.widths[i as usize] as f32;
            return Some((cx, cy, 8.0, w, w - 1.0));
        }
        let code = c as u32;
        if code > 0xFFFF {
            return None;
        }
        let page = (code >> 8) as u8;
        let Some(&slot) = self.font.pages.get(&page) else {
            self.font.wanted.insert(page);
            return None;
        };
        let size = *self.font.glyph_sizes.get(code as usize)?;
        let (start, end) = ((size >> 4) as f32, (size & 15) as f32 + 1.0);
        let (ox, oy) = Font::page_origin(slot);
        let cx = ox as f32 + (code & 15) as f32 * 16.0 + start;
        let cy = oy as f32 + ((code >> 4) & 15) as f32 * 16.0;
        let w = (end - start) / 2.0;
        Some((cx, cy, 16.0, w + 1.0, w))
    }

    /// Largura de `s` na fonte "standard galactic" (`ascii_sga.png`).
    pub fn sga_width(&self, s: &str) -> f32 {
        s.chars().filter_map(|c| self.font.ascii.get(c)).map(|i| self.font.sga_widths[i as usize] as f32).sum()
    }

    /// Texto na fonte "standard galactic" (sem sombra, como `FontRenderer.drawString` do `standardGalacticFontRenderer`).
    pub fn text_sga(&mut self, x: f32, y: f32, s: &str, argb: u32) -> f32 {
        let mut x = x;
        for c in s.chars() {
            if let Some(i) = self.font.ascii.get(c) {
                let w = self.font.sga_widths[i as usize] as f32;
                let (sx, sy) = (SGA_FONT.0 as f32 + (i % 16) as f32 * 8.0, SGA_FONT.1 as f32 + (i / 16) as f32 * 8.0);
                self.sprite(x, y, w - 1.0, 8.0, sx, sy, w - 1.0, 8.0, argb);
                x += w;
            }
        }
        x
    }

    /// `getCharWidth` da fonte galáctica (`standardGalacticFontRenderer`, `ascii_sga.png`); fora da tabela
    /// ascii as páginas unicode são as mesmas.
    pub fn sga_char_width(&mut self, c: char) -> i32 {
        match c {
            '§' => -1,
            ' ' => 4,
            _ => match self.font.ascii.get(c) {
                Some(i) => self.font.sga_widths[i as usize] as i32,
                None => self.char_width(c),
            },
        }
    }

    /// `FontRenderer.getCharWidth`: `-1` para `§`, 4 para o espaço, a largura da célula do
    /// `ascii.png` e, fora dela, a do `glyph_sizes.bin` (divisão inteira, como no Java).
    pub fn char_width(&mut self, c: char) -> i32 {
        if c == '§' {
            return -1;
        }
        if c == ' ' {
            return 4;
        }
        if let Some(i) = self.font.ascii.get(c) {
            return self.font.widths[i as usize] as i32;
        }
        let code = c as u32;
        if code > 0xFFFF {
            return 0;
        }
        self.font.want((code >> 8) as u8);
        match self.font.glyph_sizes.get(code as usize) {
            Some(&size) if size != 0 => {
                let (j, k) = ((size >> 4) as i32, (size & 15) as i32 + 1);
                (k - j) / 2 + 1
            }
            _ => 0,
        }
    }

    /// `FontRenderer.getStringWidth`: o negrito (`§l`) soma 1 por caractere até o `§r`.
    pub fn string_width(&mut self, s: &str) -> i32 {
        let (mut total, mut bold) = (0, false);
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            let mut k = self.char_width(c);
            // `§` com um caractere depois: o código liga ou desliga o negrito e não ocupa espaço.
            if k < 0 {
                if let Some(code) = chars.next() {
                    match code {
                        'l' | 'L' => bold = true,
                        'r' | 'R' => bold = false,
                        _ => {}
                    }
                    k = 0;
                }
            }
            total += k;
            if bold && k > 0 {
                total += 1;
            }
        }
        total
    }

    pub fn text_width(&mut self, s: &str) -> f32 {
        self.string_width(s) as f32
    }

    /// Texto com códigos `§`. Devolve a largura.
    pub fn text(&mut self, x: f32, y: f32, s: &str, argb: u32, shadow: bool) -> f32 {
        self.text_scaled(x, y, s, argb, shadow, 1.0)
    }

    /// Texto ampliado `k` vezes a partir de `x, y` (títulos usam 4 e 2).
    pub fn text_scaled(&mut self, x: f32, y: f32, s: &str, argb: u32, shadow: bool, k: f32) -> f32 {
        if shadow {
            let base = argb & 0xFFFFFF;
            let dark = (argb & 0xFF000000) | ((base & 0xFCFCFC) >> 2);
            self.text_pass(x + k, y + k, s, dark, true, k);
        }
        self.text_pass(x, y, s, argb, false, k)
    }

    /// Sorteio do `fontRandom` do texto ofuscado (xorshift; o jogo também sorteia a cada quadro).
    fn next_random(&mut self, bound: usize) -> usize {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        (x % bound as u64) as usize
    }

    /// `FontRenderer.renderStringAtPos`: cores, negrito, itálico, sublinhado, tachado e ofuscado.
    fn text_pass(&mut self, x: f32, y: f32, s: &str, argb: u32, shadow: bool, k: f32) -> f32 {
        const CODES: &str = "0123456789abcdefklmnor";
        let alpha = argb & 0xFF000000;
        let mut color = argb;
        let (mut bold, mut italic, mut underline, mut strike, mut random) = (false, false, false, false, false);
        let mut cx = x;
        let table: Vec<char> = if s.contains("§k") || s.contains("§K") { ASCII.chars().collect() } else { Vec::new() };
        let mut chars = s.chars();
        while let Some(mut c) = chars.next() {
            // `§` no fim do texto é desenhado como um caractere (`c0 == 167 && i + 1 < text.length()`).
            if let Some(code) = if c == '§' { chars.next() } else { None } {
                let code = code.to_ascii_lowercase();
                match CODES.find(code) {
                    Some(n) if n >= 16 => match n {
                        16 => random = true,
                        17 => bold = true,
                        18 => strike = true,
                        19 => underline = true,
                        20 => italic = true,
                        _ => {
                            (random, bold, strike, underline, italic) = (false, false, false, false, false);
                            color = argb;
                        }
                    },
                    n => {
                        // Código desconhecido (índice -1 no Java) cai na cor 15: branco.
                        (random, bold, strike, underline, italic) = (false, false, false, false, false);
                        let rgb = COLORS[n.unwrap_or(15)];
                        color = alpha | if shadow { (rgb & 0xFCFCFC) >> 2 } else { rgb };
                    }
                }
                continue;
            }
            if random && self.font.ascii.get(c).is_some() {
                let w = self.char_width(c);
                loop {
                    let r = table[self.next_random(table.len())];
                    if self.char_width(r) == w {
                        c = r;
                        break;
                    }
                }
            }
            let f1 = if self.font.ascii.get(c).is_some() { 1.0 } else { 0.5 };
            let mut adv = 0.0;
            if c == ' ' {
                adv = 4.0;
            } else if let Some((sx, sy, cell, a, draw_w)) = self.glyph(c) {
                adv = a;
                let src = cell / 8.0;
                let skew = if italic { k } else { 0.0 };
                let (cw, cs) = (draw_w * k, draw_w * src);
                self.skewed(cx, y, cw, 8.0 * k, [sx, sy, cs, cell], skew, color);
                if bold {
                    self.skewed(cx + f1 * k, y, cw, 8.0 * k, [sx, sy, cs, cell], skew, color);
                    adv += 1.0;
                }
            }
            // `doDraw`: tachado e sublinhado cobrem o avanço (inclusive no espaço) e o cursor anda `(int) f`.
            if strike {
                self.rect(cx, y + 4.0 * k - k, adv * k, k, color);
            }
            if underline {
                self.rect(cx - k, y + 9.0 * k - k, (adv + 1.0) * k, k, color);
            }
            cx += adv.floor() * k;
        }
        cx - x
    }

    /// Glifo `w x h` em `x, y` com a borda de cima deslocada `skew` para a direita e a de baixo
    /// para a esquerda (`renderChar(c, italic)`). `uv` = origem, largura e altura no atlas.
    fn skewed(&mut self, x: f32, y: f32, w: f32, h: f32, [sx, sy, sw, sh]: [f32; 4], skew: f32, argb: u32) {
        let c = rgba(argb);
        let t = self.transform;
        let p = |px: f32, py: f32| match t {
            Some([a, b, cc, d, tx, ty]) => [a * px + cc * py + tx, b * px + d * py + ty],
            None => [px, py],
        };
        let b = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&[
            UiVertex { pos: p(x + skew, y), uv: uv(sx, sy), color: c },
            UiVertex { pos: p(x + w + skew, y), uv: uv(sx + sw, sy), color: c },
            UiVertex { pos: p(x + w - skew, y + h), uv: uv(sx + sw, sy + sh), color: c },
            UiVertex { pos: p(x - skew, y + h), uv: uv(sx, sy + sh), color: c },
        ]);
        self.indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
}

/// UV de um texel branco do atlas da GUI (para linhas e fundos em 3D).
pub fn white_uv() -> [f32; 2] {
    uv(WHITE.0 as f32 + 0.5, WHITE.1 as f32 + 0.5)
}

pub fn item_origin(slot: u32) -> (u32, u32) {
    (ITEMS.0 + (slot % ITEM_COLS) * ITEM_PX, ITEMS.1 + (slot / ITEM_COLS) * ITEM_PX)
}

/// Tira os códigos `§` (para o terminal).
pub fn strip_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut skip = false;
    for c in s.chars() {
        if skip {
            skip = false;
        } else if c == '§' {
            skip = true;
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alinhamento_acha_o_texto_caido_e_aceita_o_centrado() {
        let caixa = Registro::Caixa([0.0, 0.0, 100.0, 20.0]);
        let texto = |topo: f32, s: &str| Registro::Texto { x0: 5.0, x1: 50.0, topo, pe: topo + 7.0, texto: s.into() };
        // Maiúsculas de 6,5 a 13,5: centro 10, o da caixa.
        assert!(desalinhados(&[caixa.clone(), texto(6.5, "ok")], 48.0, 0.75).is_empty());
        let d = desalinhados(&[caixa.clone(), texto(8.0, "caído")], 48.0, 0.75);
        assert_eq!(d.len(), 1);
        assert!((d[0].desvio - 1.5).abs() < 1e-4 && d[0].texto == "caído");
        // Duas linhas: vale o bloco (6 a 14 = centro 10), não cada linha.
        let l1 = Registro::Texto { x0: 5.0, x1: 50.0, topo: 4.0, pe: 9.0, texto: "título".into() };
        let l2 = Registro::Texto { x0: 5.0, x1: 50.0, topo: 11.0, pe: 16.0, texto: "descrição".into() };
        assert!(desalinhados(&[caixa.clone(), l1, l2], 48.0, 0.75).is_empty());
        // A caixa mais justa ganha; caixa alta demais (painel) fica de fora.
        let painel = Registro::Caixa([0.0, 0.0, 300.0, 200.0]);
        let pilula = Registro::Caixa([4.0, 6.0, 60.0, 10.0]);
        let d = desalinhados(&[painel, caixa, pilula, texto(6.5, "na pílula")], 48.0, 0.75);
        assert_eq!(d.len(), 1, "a pílula (centro 11) é a mais justa, não a caixa (centro 10): {d:?}");
        assert!((d[0].desvio + 1.0).abs() < 1e-4, "{d:?}");
        // Texto que escorregou e passou da borda de baixo do botão continua medido contra o botão.
        let botao = Registro::Caixa([0.0, 0.0, 100.0, 12.0]);
        let d = desalinhados(&[botao, texto(7.0, "escorregou")], 48.0, 0.75);
        assert_eq!(d.len(), 1, "{d:?}");
        assert!((d[0].desvio - 4.5).abs() < 1e-4, "{d:?}");
    }

    #[test]
    fn registro_com_transform_e_desligado_por_padrao() {
        let mut ui = UiBatch::new(Font::empty());
        ui.round_rect(1.0, 1.0, 10.0, 10.0, 2.0, 0xFFFF_FFFF);
        assert!(ui.registro.is_none());
        ui.registro = Some(Vec::new());
        ui.transform = Some([2.0, 0.0, 0.0, 2.0, 10.0, 20.0]);
        ui.round_rect(1.0, 1.0, 10.0, 10.0, 2.0, 0xFFFF_FFFF);
        ui.registrar_texto(2.0, 5.0, 3.0, 6.0, "a");
        assert_eq!(ui.registro.as_ref().unwrap()[0], Registro::Caixa([12.0, 22.0, 20.0, 20.0]));
        assert_eq!(ui.registro.as_ref().unwrap()[1], Registro::Texto { x0: 14.0, x1: 20.0, topo: 26.0, pe: 32.0, texto: "a".into() });
    }

    #[test]
    fn registro_ignora_o_que_o_clip_corta() {
        let mut ui = UiBatch::new(Font::empty());
        ui.registro = Some(Vec::new());
        ui.clip_y = Some((0.0, 50.0));
        ui.round_rect(0.0, 45.0, 10.0, 10.0, 2.0, 0xFFFF_FFFF);
        ui.registrar_texto(1.0, 5.0, 46.0, 52.0, "cortado");
        ui.round_rect(0.0, 10.0, 10.0, 10.0, 2.0, 0xFFFF_FFFF);
        ui.registrar_texto(1.0, 5.0, 12.0, 18.0, "inteiro");
        let reg = ui.registro.as_ref().unwrap();
        assert_eq!(reg.len(), 2);
        assert_eq!(reg[0], Registro::Caixa([0.0, 10.0, 10.0, 10.0]));
    }

    #[test]
    fn canto_da_interface_e_o_do_vidro() {
        // Superelipse no canto (raio menor que meia altura) e semicírculo na pílula.
        assert_eq!(corner_exponent(6.0, 40.0), CORNER_ROUNDNESS);
        assert_eq!(corner_exponent(10.0, 20.0), 2.0);
        let (pts, n) = UiBatch::round_path(0.0, 0.0, 40.0, 30.0, 10.0, 30.0);
        assert_eq!(n, ROUND_PTS);
        for &(x, y, nx, ny) in &pts[..n] {
            // Cada ponto do canto de cima à esquerda está na superelipse |dx|^5 + |dy|^5 = r^5 de centro (10, 10).
            if x <= 10.0 && y <= 10.0 {
                let v = ((10.0 - x).abs().powf(5.0) + (10.0 - y).abs().powf(5.0)).powf(0.2);
                assert!((v - 10.0).abs() < 1e-3, "({x}, {y}) fora da superelipse: {v}");
            }
            assert!(((nx * nx + ny * ny).sqrt() - 1.0).abs() < 1e-4, "normal unitária");
        }
        // O meio do canto da superelipse fica mais para fora que o do círculo (o "squircle").
        let meio = pts[ROUND_SEG / 2];
        assert!(meio.0 < 10.0 - 10.0 * std::f32::consts::FRAC_1_SQRT_2 - 0.5, "{meio:?}");
    }

    /// `ascii.png` de teste com célula `cell`: em cada uma das 25 primeiras, um traço no lugar de `desenho(i)`.
    fn fonte(cell: u32, desenho: impl Fn(usize, u32, u32) -> bool) -> RgbaImage {
        let mut img = RgbaImage::new(cell * 16, cell * 16);
        for i in 0..ACENTOS_1_8 {
            let (cx, cy) = ((i as u32 % 16) * cell, (i as u32 / 16) * cell);
            for y in 0..cell {
                for x in 0..cell {
                    if desenho(i, x * 8 / cell, y * 8 / cell) {
                        img.put_pixel(cx + x, cy + y, image::Rgba([255; 4]));
                    }
                }
            }
        }
        img
    }

    /// Letra "acentuada" do original: coluna à esquerda + acento no topo (muda um pouco por célula).
    fn letra(i: usize, x: u32, y: u32) -> bool {
        (x == 0 && y >= 2) || (y == 0 && x == (i as u32 % 5))
    }

    #[test]
    fn simbolos_antigos_na_linha_0_viram_as_letras_acentuadas() {
        let original = fonte(8, letra);
        // Pacote 32x (célula de 16 px) com um bloco no canto direito de baixo: nada a ver com as letras.
        let mut pack = fonte(16, |_, x, y| x >= 5 && y >= 5);
        // Célula 25 (linha 1, coluna 9) com um pixel: fora das letras acentuadas, tem que continuar igual.
        let (c25x, c25y) = (9 * 16 + 10, 16 + 10);
        pack.put_pixel(c25x, c25y, image::Rgba([1, 2, 3, 255]));
        assert!(corrigir_acentos_antigos(&mut pack, &original));
        // Célula 13 ("õ") agora é a do original ampliada 2x, sem filtro.
        let (cx, cy) = (13 * 16, 0);
        for y in 0..16 {
            for x in 0..16 {
                let esperado = original.get_pixel(13 * 8 + x / 2, y / 2);
                assert_eq!(pack.get_pixel(cx + x, cy + y), esperado, "pixel {x},{y}");
            }
        }
        // A célula 25 em diante não é tocada.
        assert_eq!(pack.get_pixel(c25x, c25y).0, [1, 2, 3, 255]);
    }

    #[test]
    fn pacote_com_a_linha_0_certa_fica_como_esta() {
        let original = fonte(8, letra);
        // Mesmas letras com um pixel a mais por célula (outro estilo).
        let mut pack = fonte(16, |i, x, y| letra(i, x, y) || (x == 1 && y == 7));
        let antes = pack.clone();
        assert!(!corrigir_acentos_antigos(&mut pack, &original));
        assert_eq!(pack, antes);
        let mut igual = original.clone();
        assert!(!corrigir_acentos_antigos(&mut igual, &original));
    }

    #[test]
    fn imagem_pequena_demais_nao_quebra() {
        let original = fonte(8, letra);
        let mut vazia = RgbaImage::new(8, 8);
        assert!(!corrigir_acentos_antigos(&mut vazia, &original));
        // Só uma linha de células (256x16): as letras 16..24 ficariam fora da imagem.
        let mut uma_linha = RgbaImage::from_pixel(256, 16, image::Rgba([255; 4]));
        assert!(!corrigir_acentos_antigos(&mut uma_linha, &original));
    }

    #[test]
    fn vidro_sobre_vidro_soma_o_desfoque_e_leva_a_tinta_de_baixo() {
        let mut ui = UiBatch::new(Font::empty());
        ui.glass_tune = [1.0, 1.0, 0.4, 1.0];
        let panel = GlassStyle { luma_max: 0.5, ..GlassStyle::PANEL };
        ui.glass(0.0, 0.0, 10.0, 10.0, panel);
        ui.glass_ex(1.0, 1.0, 4.0, 4.0, GlassStyle { base: Some(GlassBase::of(&panel)), ..GlassStyle::CARD }, 1.0, 0.04);
        let (p, c) = (ui.glass[0].shape, ui.glass[1].shape);
        assert!((p.lens[2] - 0.36).abs() < 1e-6, "o desfoque é o do estilo vezes a opção: {}", p.lens[2]);
        assert_eq!((p.base[3], p.tune[3]), (0.0, 0.0), "o painel não tem vidro embaixo");
        // Sobre o painel desenhado: o desfoque é o dele e o miolo pode ser só a tinta por cima.
        assert!((c.lens[2] - 0.36).abs() < 1e-6, "{}", c.lens[2]);
        assert_eq!(c.tune[3], 1.0);
        assert!((c.base[3] - 0x5C as f32 / 255.0).abs() < 1e-6);
        assert_eq!((c.tune[1], c.tune[2]), (0.0, 0.5), "teto da tinta e da de baixo");
        assert_eq!(c.extra[1], 0.04);
        assert_eq!(ui.glass[0].layer, ui.glass[1].layer, "mesma captura do quadro");
        // Vidro de baixo só na conta (não desenhado): nítido só o que passa pelos dois, 1 - (1 - 0,5 × 0,4)(1 - 0,9 × 0,4).
        ui.glass_ex(1.0, 1.0, 4.0, 4.0, GlassStyle { base: Some(GlassBase { drawn: false, ..GlassBase::of(&panel) }), ..GlassStyle::CARD }, 1.0, 0.0);
        let v = ui.glass[2].shape;
        assert!((v.lens[2] - (1.0 - 0.8 * 0.64)).abs() < 1e-6, "{}", v.lens[2]);
        assert_eq!(v.tune[3], 0.0);
        // Desfoque 0% respeitado (sem piso escondido).
        ui.glass_tune[2] = 0.0;
        ui.glass(0.0, 0.0, 10.0, 10.0, panel);
        assert_eq!(ui.glass[3].shape.lens[2], 0.0);
    }

    #[test]
    fn marca_mede_e_desfaz() {
        let mut ui = UiBatch::new(Font::empty());
        ui.round_rect(0.0, 0.0, 5.0, 5.0, 1.0, 0xFF00_0000);
        let m = ui.mark();
        assert!(ui.bbox_since(m).is_none(), "nada novo, sem caixa");
        ui.transform = Some([2.0, 0.0, 0.0, 2.0, 10.0, 20.0]);
        ui.round_rect(1.0, 1.0, 4.0, 3.0, 0.0, 0xFFFF_FFFF);
        ui.glass(0.0, 0.0, 10.0, 2.0, GlassStyle::PANEL);
        ui.transform = None;
        let b = ui.bbox_since(m).unwrap();
        assert_eq!(b, [10.0, 20.0, 20.0, 8.0]);
        ui.rollback(m);
        assert!(ui.bbox_since(m).is_none());
        assert!(ui.glass.is_empty());
        assert!(!ui.vertices.is_empty(), "o que veio antes fica");
    }

    #[test]
    fn celulas_ascii_batem_com_a_tabela() {
        let t = AsciiCells::of_table();
        // O mesmo que o `HashMap` montado de `ASCII` dava: a última célula de cada caractere.
        let mut esperado = std::collections::HashMap::new();
        for (i, c) in ASCII.chars().enumerate().filter(|(_, c)| *c != '\0') {
            esperado.insert(c, i as u8);
        }
        for (&c, &i) in &esperado {
            assert_eq!(t.get(c), Some(i), "{c:?}");
            assert_ne!(i, AsciiCells::FORA);
        }
        for c in ['\0', '§', '✔', '★', 'ꙮ', '\u{1F600}'] {
            assert_eq!(t.get(c), None, "{c:?}");
        }
        assert_eq!(AsciiCells::empty().get('a'), None);
    }

    #[test]
    fn larguras_e_desenho_com_codigos_como_o_java() {
        let mut ui = UiBatch::new(Font::fixed_width(6));
        // getStringWidth: negrito soma 1 por caractere; "§" no fim conta -1.
        for (s, w) in [("", 0), ("ab", 12), ("§lab", 14), ("§la§rb", 13), ("a§", 5), ("§", -1), ("a b", 16), ("§cab", 12)] {
            assert_eq!(ui.string_width(s), w, "{s:?}");
        }
        let v0 = ui.vertices.len();
        assert_eq!(ui.text(0.0, 0.0, "ab", 0xFFFFFFFF, false), 12.0);
        let um = ui.vertices.len() - v0;
        assert!(um > 0);
        // Cor no meio não desenha nada; o negrito desenha cada glifo duas vezes e anda 1 a mais.
        let v1 = ui.vertices.len();
        assert_eq!(ui.text(0.0, 0.0, "a§cb", 0xFFFFFFFF, false), 12.0);
        assert_eq!(ui.vertices.len() - v1, um);
        let v2 = ui.vertices.len();
        assert_eq!(ui.text(0.0, 0.0, "§lab", 0xFFFFFFFF, false), 14.0);
        assert_eq!(ui.vertices.len() - v2, 2 * um);
    }

    #[test]
    fn pagina_carregada_nao_e_pedida_de_novo() {
        let mut font = Font::empty();
        font.glyph_sizes = vec![0x0F; 65536];
        let mut ui = UiBatch::new(font);
        // ✔ (página 0x27) e ★ (0x26): o mesmo holograma com duas páginas.
        ui.text_width("✔ ★");
        assert_eq!(ui.font.wanted, HashSet::from([0x27, 0x26]));
        let (a, b) = (ui.font.page_slot().unwrap(), 1);
        ui.font.page_loaded(0x27, a);
        ui.font.page_loaded(0x26, b);
        // Medir o nome a cada quadro não pode pedir as páginas de novo (cada pedido regravava numa vaga nova).
        ui.text_width("✔ ★");
        ui.text(0.0, 0.0, "✔ ★", 0xFFFFFFFF, false);
        assert!(ui.font.wanted.is_empty());
        assert_eq!(ui.font.pages[&0x27], 0);
        assert_eq!(ui.font.pages[&0x26], 1);
    }
}
