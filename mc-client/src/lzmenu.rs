//! Menus do Lz Client (RSHIFT) no tema Vidro, o único, sobre um canvas lógico de 720x430 escalado e centrado na tela:
//! a biblioteca de módulos, as opções de um módulo (`OptionList`), as Configurações, os Perfis e o Editor de HUD.
//! Tudo grava no lztweaks.cfg como o `Property.set` + `Configuration.save`; o jogo relê a configuração a cada mudança.
//! As cores, medidas e tempos vêm de `mc_render::theme` e os componentes de `crate::vidro`. Cada página registra as
//! áreas clicáveis no próprio desenho (o clique usa as mesmas caixas). Com o menu parado nada aloca por quadro.

use crate::lzcfg::LzConfig;
use crate::lzhud::Desenho;
use crate::lzopts::{self, Buttons, GameOpt, Info, Kind, Opt, Src};
use crate::mush::MushFonts;
use crate::vidro::{fmt, hit, key, Anim, Btn, Icon, Kit};
use mc_render::theme as t;
use mc_render::theme::{fade, mix};
use mc_render::ui::UiBatch;
use std::collections::HashMap;
use std::time::Instant;
use winit::keyboard::KeyCode;

/// `ClientModules.Module`: id, título, descrição, categoria, ícone (item, dano), onde fica o `enabled`
/// (categoria, chave, padrão), se tem opções e se é um HUD que o editor move.
pub struct Module {
    pub id: &'static str,
    pub title: &'static str,
    pub desc: &'static str,
    pub cat: &'static str,
    pub icon: (i16, i16),
    pub cfg: (&'static str, &'static str, bool),
    pub options: bool,
    pub hud: bool,
}

#[allow(clippy::too_many_arguments)]
const fn m(id: &'static str, title: &'static str, desc: &'static str, cat: &'static str, icon: (i16, i16), cfg: (&'static str, &'static str, bool), options: bool, hud: bool) -> Module {
    Module { id, title, desc, cat, icon, cfg, options, hud }
}

/// `ClientModules.init`, na ordem de `ALL`. Os ícones são as texturas `items/<nome>` do `Ui.item`.
pub const MODULES: &[Module] = &[
    m("fps", "FPS", "Quadros por segundo", "HUD", (404, 0), ("mod_fps", "enabled", true), true, true),
    m("cps", "CPS", "Cliques por segundo", "HUD", (280, 0), ("mod_cps", "enabled", false), true, true),
    m("keys", "Keystrokes", "Teclas e cliques na tela", "HUD", (339, 0), ("mod_keys", "enabled", true), true, true),
    m("coords", "Coordenadas", "Posição X, Y, Z", "HUD", (358, 0), ("mod_coords", "enabled", false), true, true),
    m("direction", "Direção", "Para onde você olha", "HUD", (345, 0), ("mod_direction", "enabled", false), true, true),
    m("ping", "Ping", "Latência da conexão", "HUD", (356, 0), ("mod_ping", "enabled", true), true, true),
    m("armor", "Armadura", "Equipamento e durabilidade", "HUD", (307, 0), ("mod_armor", "enabled", true), true, true),
    m("held", "Item na mão", "Quantidade e durabilidade", "HUD", (276, 0), ("mod_held", "enabled", false), true, true),
    m("speed", "Velocidade", "Velocidade horizontal", "HUD", (353, 0), ("mod_speed", "enabled", false), true, true),
    m("clock", "Relógio", "Hora local", "HUD", (347, 0), ("mod_clock", "enabled", false), true, true),
    m("memory", "Memória", "Uso de RAM do jogo", "HUD", (331, 0), ("mod_memory", "enabled", false), true, true),
    m("server", "Servidor", "Endereço do servidor atual", "HUD", (421, 0), ("mod_server", "enabled", false), true, true),
    m("reach", "Alcance", "Distância do último golpe", "HUD", (261, 0), ("mod_reach", "enabled", false), true, true),
    m("combo", "Combo", "Golpes seguidos sem apanhar", "HUD", (369, 0), ("mod_combo", "enabled", false), true, true),
    m("saturation", "Saturação", "Saturação da fome", "HUD", (396, 0), ("mod_saturation", "enabled", false), true, true),
    m("items", "Contador de itens", "Flechas, pérolas, maçãs e blocos", "HUD", (262, 0), ("mod_items", "enabled", false), true, true),
    m("resources", "Recursos (Bed Wars)", "Ferro, ouro, diamante e esmeralda", "HUD", (388, 0), ("mod_resources", "enabled", false), true, true),
    m("pack", "Resource pack", "Pacote de texturas em uso", "HUD", (321, 0), ("mod_pack", "enabled", false), true, true),
    m("day", "Dias", "Dia do mundo", "HUD", (355, 0), ("mod_day", "enabled", false), true, true),
    m("stopwatch", "Cronômetro", "Marca tempo com uma tecla", "HUD", (347, 0), ("mod_stopwatch", "enabled", false), true, true),
    m("session", "Tempo de sessão", "Tempo com o jogo aberto", "HUD", (384, 0), ("mod_session", "enabled", false), true, true),
    m("sprint", "Toggle Sprint", "Corrida alternável por uma tecla", "Controles", (301, 0), ("mod_sprint", "enabled", false), true, true),
    m("scoreboard", "Scoreboard", "Placar lateral: posição, tamanho, cores", "HUD", (323, 0), ("mod_scoreboard", "enabled", true), true, true),
    m("potions", "Poções", "Efeitos ativos e duração", "HUD", (373, 0), ("pocoes", "mostrar", true), true, false),
    m("titulos", "Títulos", "Título, subtítulo e action bar: posição, tamanho, sombra e fundo", "HUD", (421, 0), ("mod_titulos", "enabled", true), true, false),
    m("crosshair", "Mira", "Formato, tamanho e cor", "PvP", (261, 0), ("mod_crosshair", "enabled", false), true, false),
    m("hitbox", "Hitboxes", "Caixas de colisão coloridas", "PvP", (341, 0), ("mod_hitbox", "enabled", false), true, false),
    m("tnttimer", "TNT Timer", "Tempo estimado até a explosão da TNT", "PvP", (388, 0), ("mod_tnttimer", "enabled", false), false, false),
    m("hitcolor", "Cor do dano", "Ajusta a intensidade do vermelho ao acertar uma entidade", "PvP", (367, 0), ("mod_hitcolor", "enabled", false), true, false),
    m("itemlock", "Trava de item", "Protege o slot da hotbar contra a tecla de largar", "Controles", (276, 0), ("mod_itemlock", "enabled", false), true, false),
    m("waypoints", "Marcadores", "Salva posições no servidor e na dimensão atuais", "Mundo", (358, 0), ("mod_waypoints", "enabled", false), true, false),
    m("replay", "Gravar replay", "Da próxima conexão em diante, salva arquivos MCPR na pasta replay_recordings", "Visual", (421, 0), ("mod_replay", "enabled", false), false, false),
    m("particles", "Partículas de golpe", "Mais partículas de crítico", "PvP", (399, 0), ("mod_particles", "enabled", false), true, false),
    m("hurtcam", "Sem Hurt Cam", "Remove o tremor da câmera ao levar dano", "PvP", (367, 0), ("mod_hurtcam", "enabled", false), false, false),
    m("blockoverlay", "Contorno de bloco", "Cor e preenchimento do bloco mirado", "Visual", (278, 0), ("mod_blockoverlay", "enabled", false), true, false),
    m("aura", "Aura", "Clássicas e novas em volta do corpo; só você vê", "Visual", (377, 0), ("mod_aura", "enabled", false), true, false),
    m("trilha", "Trilha", "Rastro por onde você passa; só você vê", "Visual", (401, 0), ("mod_trilha", "enabled", false), true, false),
    m("pet", "Pet", "Um bichinho que segue você; só você vê", "Visual", (420, 0), ("mod_pet", "enabled", false), true, false),
    m("buraconegro", "Buraco negro", "Quem você mata vira um buraco negro que entorta o espaço; só você vê", "Visual", (351, 0), (crate::buraco_negro::CAT, "enabled", true), true, false),
    m("explosoes", "Explosões", "Efeito próprio na explosão da fireball e da TNT; só você vê", "Visual", (385, 0), (crate::explosao::CAT, "enabled", true), true, false),
    m("abates", "Abates", "Animação própria quando você mata alguém: vidro, poeira, glitch ou supernova; só você vê", "Visual", (397, 1), (crate::abate::CAT, "enabled", true), true, false),
    m("ownnametag", "Meu nick em 3ª pessoa", "Mostra seu nome em F5 e no Perspective", "Visual", (421, 0), ("mod_ownnametag", "enabled", true), true, false),
    m("rearview", "Retrovisor", "Visão traseira em tempo real", "Visual", (345, 0), ("mod_rearview", "enabled", false), true, true),
    m("nametags", "Nametags", "Nomes dos jogadores: tamanho e aparência", "Visual", (421, 0), ("mod_nametags", "enabled", false), true, false),
    m("animacoes", "Animações", "Troca de item e agachar no estilo 1.7, como o OverflowAnimations", "Visual", (267, 0), ("mod_animacoes", "enabled", true), true, false),
    m("labelbg", "Fundo dos nomes", "Fundo preto das nametags e dos hologramas", "Visual", (421, 0), ("mod_labelbg", "enabled", false), true, false),
    m("blur", "Blur", "Desfoca o jogo atrás dos menus", "Visual", (374, 0), ("mod_blur", "enabled", false), true, false),
    m("fullbright", "Fullbright", "Tudo iluminado, sem escuro", "Visual", (348, 0), ("mod_fullbright", "enabled", false), true, false),
    m("fog", "Névoa", "Remove névoa da água, lava e distância", "Visual", (326, 0), ("mod_fog", "enabled", false), true, false),
    m("overlays", "Overlays", "Abóbora, fogo e água na tela", "Visual", (400, 0), ("mod_overlays", "enabled", false), true, false),
    m("vanillahud", "HUD do Minecraft", "Mova, redimensione ou esconda a HUD original", "Visual", (340, 0), ("mod_vanillahud", "enabled", true), true, false),
    m("zoom", "Zoom", "Aproximação suave", "Visual", (381, 0), ("zoom", "ativo", true), true, false),
    m("perspective", "Perspective", "Gira a câmera em volta sem virar o personagem", "Visual", (368, 0), ("mod_perspective", "enabled", true), true, false),
    m("perspectivefov", "Perspective FOV", "Scroll ajusta o FOV; C usa zoom separado", "Visual", (368, 0), ("mod_perspectivefov", "enabled", true), true, false),
    m("chat", "Chat", "Animação, cores e mensagens", "Visual", (386, 0), ("chat", "ativo", true), true, false),
    m("time", "Horário fixo", "Muda a hora do dia só para você", "Mundo", (347, 0), ("mod_time", "enabled", false), true, false),
    m("weather", "Clima limpo", "Remove chuva e neve só para você", "Mundo", (332, 0), ("mod_weather", "enabled", false), false, false),
    m("sneak", "Toggle Sneak", "Agachar alternável por uma tecla", "Controles", (300, 0), ("mod_sneak", "enabled", false), true, false),
    m("inventory", "Inventário", "Centralizado mesmo com poções", "Controles", (342, 0), ("inventario", "centralizar", true), false, false),
    m("mousehotbar", "Mouse na hotbar", "Botões laterais no inventário", "Controles", (288, 0), ("inventario", "mouseNaHotbar", true), false, false),
    m("mush", "Mush Overlay", "Stats do minigame e quem está disfarçado", "Servidor", (355, 0), ("mod_mush", "enabled", true), true, false),
    m("autogg", "Auto GG", "Manda gg quando a partida acaba", "Servidor", (354, 0), ("mod_autogg", "enabled", false), true, false),
    m("autotext", "Auto Text", "Atalhos que mandam mensagens no chat", "Servidor", (339, 0), ("mod_autotext", "enabled", false), true, false),
    m("nickhider", "Ocultar nick", "Troca seu nome no chat", "Servidor", (421, 0), ("mod_nickhider", "enabled", false), true, false),
    m("sairctrl", "Sair com Ctrl", "Desconectar no menu de pausa só com Ctrl segurado", "Servidor", (324, 0), crate::menu::SAIR_CTRL_CFG, false, false),
    m("chatpersistente", "Chat persistente", "Guarda o rascunho e mantém o chat aberto", "Servidor", (386, 0), (crate::chat_persist::CAT, "enabled", true), true, false),
];

const FILTERS: [&str; 8] = ["Todos", "Ativos", "HUD", "PvP", "Visual", "Mundo", "Controles", "Servidor"];

// ------------------------------------------------------------------ layout (canvas de 720x430)

/// Canvas lógico das telas (`ClientScreen`): escalado (até 1,6x) e centrado na tela.
const CANVAS_W: f32 = 720.0;
const CANVAS_H: f32 = 430.0;
/// O painel de todas as páginas e a área de conteúdo dentro dele.
const PANEL: [f32; 4] = [24.0, 14.0, 672.0, 402.0];
const X0: f32 = PANEL[0] + t::SPACE_4;
const X1: f32 = PANEL[0] + PANEL[2] - t::SPACE_4;
const CONTENT_W: f32 = X1 - X0;
/// Linha do cabeçalho (título, busca e botões), linha das abas e começo do corpo.
const HEAD_Y: f32 = PANEL[1] + t::SPACE_4;
const TABS_Y: f32 = HEAD_Y + t::CONTROL_H + t::SPACE_3;
const BODY_Y: f32 = TABS_Y + t::CONTROL_H + t::SPACE_3;
/// Rodapé: botões e o texto de status.
const FOOT_H: f32 = 24.0;
const FOOT_Y: f32 = PANEL[1] + PANEL[3] - t::SPACE_3 - FOOT_H;
const BODY_END: f32 = FOOT_Y - t::SPACE_2;
/// Grade da biblioteca: colunas, fileiras inteiras visíveis (sem cartão cortado parado), altura e espaço.
const COLS: usize = 2;
const ROWS: usize = 5;
const GAP: f32 = t::SPACE_2;
const CARD_H: f32 = ((BODY_END - BODY_Y - GAP * (ROWS as f32 - 1.0)) / ROWS as f32) as i32 as f32;
const CARD_W: f32 = (CONTENT_W - GAP * (COLS as f32 - 1.0)) / COLS as f32;
/// Lado do quadrinho do ícone do módulo.
const TILE: f32 = 32.0;
/// Começo da lista da página do módulo: abaixo do título, da descrição e da divisória.
const MODULE_LIST_Y: f32 = HEAD_Y + 62.0;
/// Altura da pílula "Ativado/Desativado" da página do módulo.
const MOD_SWITCH_H: f32 = 34.0;
/// Rolagem por clique da roda.
const WHEEL_STEP: f32 = 48.0;
use crate::vidro::TOAST_H;
/// Quanto um aviso fica na tela, em segundos.
const TOAST_S: f32 = 2.2;

/// O que o jogo fornece a cada quadro: opções de vídeo, teclas, FPS, benchmark, memória e os HUDs na tela. O jogo
/// atualiza no lugar (`LzMenu::host_mut`), sem montar um novo por quadro.
#[derive(Default, Clone)]
pub struct Host {
    pub game: HashMap<GameOpt, f64>,
    pub keys: HashMap<String, i32>,
    pub fps: i32,
    pub bench: String,
    pub mem: String,
    pub huds: Vec<HudTarget>,
    pub mouse_down: bool,
    pub in_world: bool,
    /// O optionsof.txt do OptiFine (lido na abertura do menu; o jogo não mexe).
    pub of: crate::optionsof::OptionsOf,
}

/// Um HUD que o editor move: id do módulo, nome, caixa na tela (px da GUI) e tamanho.
#[derive(Clone)]
pub struct HudTarget {
    pub id: &'static str,
    pub label: &'static str,
    pub b: [f32; 4],
    pub scale: f32,
    /// Nada desenhado agora (peça da HUD do Minecraft escondida no criativo): o editor mostra o nome na caixa.
    pub empty: bool,
}

pub enum Out {
    None,
    Close,
    /// O lztweaks.cfg em memória (`LzMenu::cfg`) mudou.
    Config,
    Game(GameOpt, f64),
    /// `KeyBinding.setKeyCode` + `saveOptions` (descrição, código LWJGL).
    Key(String, i32),
    /// Opção do optionsof.txt na posição do menu: o `LzMenu` grava e devolve `Config` ao jogo.
    Of(lzopts::Opt, f64),
    Preset(u8),
    Benchmark,
    GameOptions,
    Controls,
}

/// `Ui.parseColor`.
fn parse_color(s: &str, fallback: u32) -> u32 {
    let s = s.trim().trim_start_matches('#');
    match u64::from_str_radix(s, 16) {
        Ok(v) if s.len() <= 6 => 0xFF00_0000 | v as u32,
        Ok(v) => v as u32,
        Err(_) => fallback,
    }
}

/// `java.awt.Color.RGBtoHSB`.
fn rgb_to_hsb(c: u32) -> (f32, f32, f32) {
    let (r, g, b) = (((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let v = max / 255.0;
    let s = if max != 0.0 { (max - min) / max } else { 0.0 };
    let h = if s == 0.0 {
        0.0
    } else {
        let (rc, gc, bc) = ((max - r) / (max - min), (max - g) / (max - min), (max - b) / (max - min));
        let h = if r == max {
            bc - gc
        } else if g == max {
            2.0 + rc - bc
        } else {
            4.0 + gc - rc
        } / 6.0;
        if h < 0.0 { h + 1.0 } else { h }
    };
    (h, s, v)
}

/// `java.awt.Color.HSBtoRGB` (sem o alfa).
fn hsb_to_rgb(h: f32, s: f32, v: f32) -> u32 {
    let to = |x: f32| (x * 255.0 + 0.5) as u32;
    if s == 0.0 {
        let c = to(v);
        return c << 16 | c << 8 | c;
    }
    let h = (h - h.floor()) * 6.0;
    let f = h - h.floor();
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match h as i32 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    to(r) << 16 | to(g) << 8 | to(b)
}

/// Valor numérico de uma opção (`Option.value.get`).
fn value(o: &Opt, cfg: &LzConfig, host: &Host) -> f64 {
    match &o.src {
        Src::Cfg { cat, key, ty } => match ty {
            'B' => {
                if cfg.raw(cat, key).map_or(o.def == "true", |v| v == "true") {
                    1.0
                } else {
                    0.0
                }
            }
            _ => cfg.raw(cat, key).and_then(|v| v.trim().parse().ok()).unwrap_or_else(|| o.def.parse().unwrap_or(0.0)),
        },
        Src::Game(g) => host.game.get(g).copied().unwrap_or(0.0),
        Src::Key(d) => host.keys.get(*d).copied().unwrap_or_else(|| o.def.parse().unwrap_or(0)) as f64,
        Src::Of(of) => of.index(host.of.get(of.key), o.kind == Kind::Bool, of_def(o)) as f64,
        _ => 0.0,
    }
}

/// A posição padrão de uma opção do optionsof.txt (o `def` da lista: `true`/`false` ou o índice).
fn of_def(o: &Opt) -> usize {
    match o.def.as_str() {
        "true" => 1,
        "false" => 0,
        d => d.parse().unwrap_or(0),
    }
}

/// `Out::Of`: grava a linha no optionsof.txt (só se mudou) e avisa o jogo para reler.
fn apply_of(of: &mut crate::optionsof::OptionsOf, o: &Opt, v: f64) -> Out {
    let Src::Of(oo) = &o.src else { return Out::None };
    let idx = v.round().max(0.0) as usize;
    let Some(new) = oo.value_for(idx, of.get(oo.key), o.kind == Kind::Bool, of_def(o)) else { return Out::None };
    of.set(oo.key, new);
    if let Err(e) = of.save() {
        eprintln!("optionsof.txt: não deu para gravar {}: {e}", of.path.display());
    }
    Out::Config
}

fn text_of<'a>(o: &'a Opt, cfg: &'a LzConfig) -> &'a str {
    match &o.src {
        Src::Cfg { cat, key, .. } => cfg.raw(cat, key).unwrap_or(&o.def),
        _ => "",
    }
}

/// `PropValue.set`: grava no cfg em memória (e no arquivo com `write`).
fn set_value(o: &Opt, v: f64, cfg: &mut LzConfig, write: bool) -> Out {
    match &o.src {
        Src::Cfg { cat, key, ty } => {
            let s = match ty {
                'B' => (v >= 0.5).to_string(),
                'I' => (v.round() as i64).to_string(),
                _ => lzopts::fmt_double(v),
            };
            cfg.set(cat, key, &s);
            if write {
                let _ = LzConfig::write_prop(cat, key, *ty, &s);
            }
            Out::Config
        }
        Src::Game(g) => Out::Game(*g, v),
        Src::Key(d) => Out::Key(d.to_string(), v as i32),
        Src::Of(_) if write => Out::Of(o.clone(), v),
        _ => Out::None,
    }
}

fn set_text(o: &Opt, s: &str, cfg: &mut LzConfig) -> Out {
    if let Src::Cfg { cat, key, ty } = &o.src {
        cfg.set(cat, key, s);
        let _ = LzConfig::write_prop(cat, key, *ty, s);
        return Out::Config;
    }
    Out::None
}

/// `Ui.hex`.
fn hex(c: u32) -> String {
    format!("{c:08X}")
}

const PRESETS: [u32; 10] = [0xFFFF_FFFF, 0xFF00_0000, 0xFFFF_5555, 0xFFFF_AA00, 0xFFFF_FF55, 0xFF55_FF55, 0xFF55_FFFF, 0xFF55_55FF, 0xFF35_6AE6, 0xFFFF_55FF];
/// Linhas da lista de opções: altura da linha, do cabeçalho de seção e o espaço entre elas.
const ROW: f32 = 40.0;
/// Recuo do texto nas linhas e nos cabeçalhos de seção.
const ROW_PAD: f32 = 14.0;
const HEAD: f32 = 28.0;
const RGAP: f32 = 6.0;
/// Larguras dos controles à direita das linhas.
const SLIDER_W: f32 = 180.0;
const VALUE_W: f32 = 58.0;
const TEXT_W: f32 = 200.0;
const KEY_W: f32 = 130.0;
const SWATCH_W: f32 = 44.0;
const CTRL_H: f32 = 22.0;
/// Escolhas mais largas que isto viram segmentos iguais (o texto é cortado).
const CHOICE_MAX: f32 = 380.0;
/// Seletor de cor.
const PICK_W: f32 = 222.0;
const PICK_H: f32 = 178.0;
/// Grade da mira desenhada: lado de cada pixel, altura da linha e da prévia.
const CELL: f32 = 11.0;
const GRADE_W: f32 = CELL * Desenho::LADO as f32;
const GRADE_ROW: f32 = GRADE_W + 20.0;
const PREVIA: f32 = 52.0;

/// Abas compactas das escolhas, encostadas em `right`: a caixa de cada uma (largura pelo texto, ou iguais quando não
/// cabem em [`CHOICE_MAX`]). Devolve quantas.
fn choice_cells(f: &MushFonts, o: &Opt, right: f32, cells: &mut [[f32; 4]], y: f32) -> usize {
    let n = o.choices.len().min(cells.len());
    let (pad, inset) = (t::SPACE_2 + 2.0, 2.0);
    let natural: f32 = o.choices.iter().take(n).map(|c| f.font.width(c) + pad * 2.0).sum();
    let equal = natural > CHOICE_MAX;
    let total = if equal { CHOICE_MAX } else { natural } + inset * 2.0;
    let mut x = right - total + inset;
    for (i, c) in o.choices.iter().take(n).enumerate() {
        let w = if equal { CHOICE_MAX / n as f32 } else { f.font.width(c) + pad * 2.0 };
        cells[i] = [x, y, w, CTRL_H];
        x += w;
    }
    n
}

/// Rascunhos da lista (texto do valor, nomes das teclas) para desenhar sem alocar.
#[derive(Default)]
struct Scratch {
    s: String,
    keys: HashMap<i32, String>,
}
/// Seletor "< Nome >" das escolhas com descrição: largura e a área de cada seta.
const STEPPER_W: f32 = 200.0;
const STEPPER_SETA: f32 = 26.0;
/// Espaço da posição "4/12" à esquerda do seletor; com grupos ("Clássicas 2/7"), o maior.
const STEPPER_GRUPO_W: f32 = 110.0;
/// Espaço da posição "4/12" à esquerda do seletor.
const STEPPER_POS_W: f32 = 40.0;

/// `OptionList`: lista rolável de opções (tela do módulo e Configurações).
struct OptionList {
    opts: Vec<Opt>,
    /// Os cabeçalhos em caixa alta (montados uma vez).
    upper: Vec<String>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    scroll: f32,
    dragging: Option<usize>,
    /// Pintando a grade arrastando: (opção, pinta ou apaga).
    grade_drag: Option<(usize, bool)>,
    editing: Option<usize>,
    capturing: Option<usize>,
    picking: Option<usize>,
    input: String,
    error: String,
    // seletor de cor
    ph: f32,
    ps: f32,
    pv: f32,
    pa: f32,
    pick_drag: u8,
    px: f32,
    py: f32,
    hex_edit: bool,
    hex_input: String,
    scratch: Scratch,
}

const MAX_CHOICES: usize = 16;

impl OptionList {
    fn new(opts: Vec<Opt>, x: f32, y: f32, w: f32, h: f32) -> Self {
        let upper = opts.iter().map(|o| if o.kind == Kind::Header { o.title.to_uppercase() } else { String::new() }).collect();
        Self {
            opts,
            upper,
            x,
            y,
            w,
            h,
            scroll: 0.0,
            dragging: None,
            grade_drag: None,
            editing: None,
            capturing: None,
            picking: None,
            input: String::new(),
            error: String::new(),
            ph: 0.0,
            ps: 0.0,
            pv: 0.0,
            pa: 1.0,
            pick_drag: 0,
            px: 0.0,
            py: 0.0,
            hex_edit: false,
            hex_input: String::new(),
            scratch: Scratch { s: String::with_capacity(64), keys: HashMap::new() },
        }
    }
    fn row_h(o: &Opt) -> f32 {
        match o.kind {
            Kind::Header => HEAD,
            Kind::Grade => GRADE_ROW,
            _ => ROW,
        }
    }
    /// Topo da linha `i` com a rolagem mostrada.
    fn row_y(&self, i: usize, shown: f32) -> f32 {
        self.y - shown + self.opts[..i].iter().map(|o| Self::row_h(o) + RGAP).sum::<f32>()
    }
    /// Canto da grade da linha que começa em `yy`.
    fn grade_xy(&self, yy: f32) -> (f32, f32) {
        (self.right() - GRADE_W, yy + (GRADE_ROW - GRADE_W) / 2.0)
    }
    /// Pixel da grade sob `(mx, my)`.
    fn grade_cell(&self, yy: f32, mx: f32, my: f32) -> Option<(usize, usize)> {
        let (gx, gy) = self.grade_xy(yy);
        let (cx, cy) = (((mx - gx) / CELL).floor(), ((my - gy) / CELL).floor());
        let n = Desenho::LADO as f32;
        (cx >= 0.0 && cy >= 0.0 && cx < n && cy < n).then_some((cx as usize, cy as usize))
    }
    /// Botões dos modelos, embaixo do título: (x, largura) de cada um.
    fn grade_botoes(&self, f: &MushFonts, out: &mut [(f32, f32); Desenho::MODELOS.len()]) {
        let mut bx = self.x + ROW_PAD;
        for (j, nome) in Desenho::MODELOS.iter().enumerate() {
            // A mesma conta de `Kit::button_w`.
            let bw = f.bold.width(nome) + t::SPACE_4 * 2.0;
            out[j] = (bx, bw);
            bx += bw + t::SPACE_2;
        }
    }
    fn grade_botoes_y(yy: f32) -> f32 {
        yy + 52.0
    }
    fn content_h(&self) -> f32 {
        self.opts.iter().map(|o| Self::row_h(o) + RGAP).sum()
    }
    fn max_scroll(&self) -> f32 {
        (self.content_h() - self.h + 4.0).max(0.0)
    }
    fn right(&self) -> f32 {
        self.x + self.w - t::SPACE_3
    }
    fn slider_x(&self) -> f32 {
        self.right() - VALUE_W - t::SPACE_3 - SLIDER_W
    }
    fn status(&self) -> &str {
        if self.capturing.is_some() {
            return "Pressione uma tecla ou botão do mouse  •  ESC cancela  •  Backspace remove";
        }
        if !self.error.is_empty() {
            return &self.error;
        }
        "Salvo automaticamente  •  Roda do mouse: rolar  •  ESC: voltar"
    }
    fn has_error(&self) -> bool {
        !self.error.is_empty() && self.capturing.is_none()
    }
    /// Seletor "< Nome >" das escolhas com descrição: (x, largura).
    fn stepper_layout(&self) -> (f32, f32) {
        (self.right() - STEPPER_W, STEPPER_W)
    }
    fn picked(&self) -> u32 {
        ((self.pa * 255.0).round() as u32) << 24 | hsb_to_rgb(self.ph, self.ps, self.pv)
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(&mut self, ui: &mut UiBatch, k: &Kit, anim: &mut Anim, cfg: &mut LzConfig, host: &Host, mx: f32, my: f32, time: f32) -> Out {
        let mut out = Out::None;
        if let Some(i) = self.dragging {
            if host.mouse_down {
                let o = &self.opts[i];
                let v = o.snap(o.min + ((mx - self.slider_x()) / SLIDER_W).clamp(0.0, 1.0) as f64 * (o.max - o.min));
                if (v - value(o, cfg, host)).abs() > 1e-9 {
                    out = set_value(o, v, cfg, false);
                }
            } else {
                self.dragging = None;
                let o = &self.opts[i];
                let v = value(o, cfg, host);
                out = set_value(o, v, cfg, true);
            }
        }
        if let Some((i, pinta)) = self.grade_drag {
            let yy = self.row_y(i, anim.get(key("scroll", 0)).unwrap_or(self.scroll));
            if host.mouse_down {
                if let Some((cx, cy)) = self.grade_cell(yy, mx, my) {
                    let mut d = Desenho::parse(text_of(&self.opts[i], cfg));
                    if d.get(cx, cy) != pinta {
                        d.set(cx, cy, pinta);
                        if let Src::Cfg { cat, key, .. } = &self.opts[i].src {
                            cfg.set(cat, key, &d.texto());
                            out = Out::Config;
                        }
                    }
                }
            } else {
                self.grade_drag = None;
                let s = text_of(&self.opts[i], cfg).to_string();
                out = set_text(&self.opts[i], &s, cfg);
            }
        }
        let max = self.max_scroll();
        self.scroll = self.scroll.clamp(0.0, max);
        let shown = anim.ease(key("scroll", 0), self.scroll, t::MOTION_OPEN);
        ui.clip_y = Some((self.y, self.y + self.h));
        let mut yy = self.y - shown;
        let inside = my >= self.y && my < self.y + self.h && self.picking.is_none();
        let mut scratch = std::mem::take(&mut self.scratch);
        for i in 0..self.opts.len() {
            let rh = Self::row_h(&self.opts[i]);
            if yy + rh >= self.y - 4.0 && yy <= self.y + self.h + 4.0 {
                self.row(ui, k, anim, cfg, host, i, yy, mx, my, inside, time, &mut scratch);
            }
            yy += rh + RGAP;
        }
        self.scratch = scratch;
        ui.clip_y = None;
        k.scrollbar(ui, self.x + self.w + 4.0, self.y, self.h, shown, max);
        if self.picking.is_some() {
            if let Out::Config = self.picker(ui, k, cfg, host, mx, my, time) {
                out = Out::Config;
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&self, ui: &mut UiBatch, k: &Kit, anim: &mut Anim, cfg: &LzConfig, host: &Host, i: usize, yy: f32, mx: f32, my: f32, inside: bool, time: f32, sc: &mut Scratch) {
        let o = &self.opts[i];
        let f = k.f;
        if o.kind == Kind::Header {
            k.overline(ui, &self.upper[i], self.x + ROW_PAD, yy + HEAD - 12.0, t::TEXT_2);
            return;
        }
        let (x, w) = (self.x, self.w);
        if o.kind == Kind::Grade {
            self.row_grade(ui, k, anim, cfg, i, yy, mx, my, inside);
            return;
        }
        let hov = anim.hover(key("row", i), inside && hit(mx, my, x, yy, w, ROW));
        k.card(ui, x, yy, w, ROW, hov);
        let (rr, cy) = (self.right(), yy + ROW / 2.0);
        // Escolha com descrição: a linha de ajuda mostra a da escolha atual.
        let stepper = o.kind == Kind::Choice && !o.choice_help.is_empty();
        let help_txt = if stepper { o.choice_help.get(value(o, cfg, host).round().max(0.0) as usize).map_or("", String::as_str) } else { o.help.as_str() };
        // O texto da esquerda vai até o controle da direita.
        let ctrl = match o.kind {
            Kind::Bool => t::SWITCH_W,
            Kind::Slider => SLIDER_W + VALUE_W + t::SPACE_3,
            Kind::Text => TEXT_W,
            Kind::Key => KEY_W,
            Kind::Color => SWATCH_W + 70.0,
            Kind::Choice if stepper => STEPPER_W + if o.choice_groups.is_empty() { STEPPER_POS_W } else { STEPPER_GRUPO_W },
            // A largura real do seletor (a mesma conta do desenho e do clique), não uma estimativa.
            Kind::Choice => {
                let mut cells = [[0.0f32; 4]; MAX_CHOICES];
                let n = choice_cells(f, o, rr, &mut cells, 0.0);
                if n == 0 { 0.0 } else { rr - cells[0][0] }
            }
            // Os botões de verdade (a mesma conta do desenho): a ajuda passava por baixo do primeiro.
            Kind::Buttons => o.choices.iter().map(|c| k.button_w(c)).sum::<f32>() + t::SPACE_2 * o.choices.len().saturating_sub(1) as f32,
            _ => w * 0.45,
        };
        let text_max = (rr - ctrl - t::SPACE_4) - (x + ROW_PAD);
        let help = !help_txt.is_empty();
        let (ty, hy) = if help { k.two_lines(yy, ROW, &f.bold, t::SPACE_1 / 2.0, &f.small) } else { (k.mid(yy, ROW, &f.bold), 0.0) };
        k.label(ui, &o.title, x + ROW_PAD, ty, text_max, t::TEXT);
        if help {
            k.caption(ui, help_txt, x + ROW_PAD, hy, text_max, t::TEXT_2);
        }
        match o.kind {
            Kind::Bool => {
                let on = anim.hover(key("b", i), value(o, cfg, host) >= 0.5);
                k.switch(ui, rr - t::SWITCH_W, cy - t::SWITCH_H / 2.0, on);
            }
            Kind::Slider => {
                let sx = self.slider_x();
                let v = ((value(o, cfg, host) - o.min) / (o.max - o.min)).clamp(0.0, 1.0) as f32;
                let dragging = self.dragging == Some(i);
                let fv = anim.ease(key("v", i), v, if dragging { 0.04 } else { t::MOTION_HOVER });
                let kh = anim.hover(key("k", i), dragging || hit(mx, my, sx - 6.0, yy, SLIDER_W + 12.0, ROW));
                k.round(ui, sx, cy - 1.5, SLIDER_W, 3.0, 1.5, 0x26FF_FFFF);
                k.round(ui, sx, cy - 1.5, SLIDER_W * fv, 3.0, 1.5, t::ACCENT);
                let r = 5.0 + kh;
                ui.round_glow(sx + SLIDER_W * fv - r, cy - r, r * 2.0, r * 2.0, r, 2.0, k.c(0x3000_0000));
                ui.circle(sx + SLIDER_W * fv, cy, r, k.c(t::KNOB));
                k.field(ui, rr - VALUE_W, cy - CTRL_H / 2.0 + 1.0, VALUE_W, CTRL_H - 2.0, 0.0);
                o.display_into(value(o, cfg, host), &mut sc.s);
                f.bold.center(ui, f.bold.fit_end(&sc.s, VALUE_W - 6.0).map_or(sc.s.as_str(), |e| &sc.s[..e]), rr - VALUE_W / 2.0, k.mid(cy - CTRL_H / 2.0 + 1.0, CTRL_H - 2.0, &f.bold), k.c(t::TEXT));
            }
            Kind::Choice if stepper => {
                let (sx, sw) = self.stepper_layout();
                let fy = cy - CTRL_H / 2.0;
                k.field(ui, sx, fy, sw, CTRL_H, 0.0);
                let idx = (value(o, cfg, host).round().max(0.0) as usize).min(o.choices.len().saturating_sub(1));
                let over = inside && hit(mx, my, sx, fy, sw, CTRL_H);
                let ty = k.mid(fy, CTRL_H, &f.bold);
                for (lado, seta) in [(0usize, "<"), (1, ">")] {
                    let ax = sx + STEPPER_SETA / 2.0 + lado as f32 * (sw - STEPPER_SETA);
                    let h = anim.hover(key("st", i * 2 + lado), over && (mx >= sx + sw / 2.0) == (lado == 1));
                    f.bold.center(ui, seta, ax, ty, k.c(mix(t::TEXT_2, t::ACCENT, h)));
                }
                let nome = o.choices[idx].as_str();
                let nome = f.bold.fit_end(nome, sw - 2.0 * STEPPER_SETA).map_or(nome, |e| &nome[..e]);
                f.bold.center(ui, nome, sx + sw / 2.0, ty, k.c(t::TEXT));
                let s = match o.choice_group(idx) {
                    Some((g, pos, n)) => fmt(&mut sc.s, format_args!("{g} {pos}/{n}")),
                    None => fmt(&mut sc.s, format_args!("{}/{}", idx + 1, o.choices.len())),
                };
                f.font.right(ui, s, sx - t::SPACE_2, k.mid(fy, CTRL_H, &f.font), k.c(t::TEXT_2));
            }
            Kind::Choice => {
                let mut cells = [[0.0f32; 4]; MAX_CHOICES];
                let n = choice_cells(f, o, rr, &mut cells, cy - CTRL_H / 2.0);
                if n == 0 {
                    return;
                }
                let (x0, x1) = (cells[0][0] - 2.0, cells[n - 1][0] + cells[n - 1][2] + 2.0);
                k.round(ui, x0, cy - CTRL_H / 2.0, x1 - x0, CTRL_H, t::RADIUS_S, t::SUNKEN);
                let idx = (value(o, cfg, host).round().max(0.0) as usize).min(n - 1);
                let px = anim.ease(key("c", i), cells[idx][0], t::MOTION_OPEN);
                let pw = anim.ease(key("cw", i), cells[idx][2], t::MOTION_OPEN);
                k.round(ui, px, cy - CTRL_H / 2.0 + 2.0, pw, CTRL_H - 4.0, t::RADIUS_S - 1.0, t::ACCENT);
                for (j, c) in o.choices.iter().take(n).enumerate() {
                    let [cx, _, cw, _] = cells[j];
                    let col = if j == idx { t::ON_ACCENT } else { mix(t::TEXT_2, t::TEXT, anim.hover(key("ch", i * MAX_CHOICES + j), j != idx && hit(mx, my, cx, cy - CTRL_H / 2.0, cw, CTRL_H))) };
                    let tw = f.font.width(c).min(cw - 6.0);
                    f.font.draw_fit(ui, c, cx + (cw - tw) / 2.0, k.mid(cy - CTRL_H / 2.0, CTRL_H, &f.font), cw - 6.0, k.c(col));
                }
            }
            Kind::Color => {
                let c = parse_color(text_of(o, cfg), 0xFFFF_FFFF);
                let (sx, sy) = (rr - SWATCH_W, cy - 10.0);
                // Metade com a cor sólida e metade com o alfa sobre o xadrez: a cor aparece mesmo bem transparente.
                k.checker(ui, sx + SWATCH_W / 2.0, sy, SWATCH_W / 2.0, 20.0);
                k.rect(ui, sx + SWATCH_W / 2.0, sy, SWATCH_W / 2.0, 20.0, c);
                k.rect(ui, sx, sy, SWATCH_W / 2.0, 20.0, c | 0xFF00_0000);
                k.outline(ui, sx, sy, SWATCH_W, 20.0, 0.0, 0x40FF_FFFF);
                let s = fmt(&mut sc.s, format_args!("#{c:08X}"));
                f.font.right(ui, s, sx - t::SPACE_2, k.mid(cy - 10.0, 20.0, &f.font), k.c(t::TEXT_2));
            }
            Kind::Text => {
                let ed = self.editing == Some(i);
                let (fx, fy) = (rr - TEXT_W, cy - CTRL_H / 2.0);
                k.field(ui, fx, fy, TEXT_W, CTRL_H, if ed { 1.0 } else { 0.0 });
                let v: &str = if ed { &self.input } else { text_of(o, cfg) };
                let ty = k.mid(fy, CTRL_H, &f.font);
                let tw = if v.is_empty() && !ed { k.body(ui, "Vazio", fx + 7.0, ty, TEXT_W - 14.0, t::TEXT_2) } else { k.body(ui, v, fx + 7.0, ty, TEXT_W - 16.0, t::TEXT) };
                if ed && (time * 2.0) as i64 % 2 == 0 {
                    k.rect(ui, fx + 8.0 + if v.is_empty() { 0.0 } else { tw }, fy + 5.0, 1.0, CTRL_H - 10.0, t::TEXT);
                }
            }
            Kind::Key => {
                let cap = self.capturing == Some(i);
                let pulse = if cap { 0.5 + 0.5 * (time * 8.0).sin() } else { 0.0 };
                let (fx, fy) = (rr - KEY_W, cy - CTRL_H / 2.0);
                k.field(ui, fx, fy, KEY_W, CTRL_H, if cap { 0.6 + 0.4 * pulse } else { 0.0 });
                let code = value(o, cfg, host) as i32;
                let s: &str = if cap {
                    "Pressione..."
                } else if code == 0 {
                    "Nenhuma"
                } else {
                    sc.keys.entry(code).or_insert_with(|| crate::settings::key_name(code))
                };
                f.bold.center(ui, s, rr - KEY_W / 2.0, k.mid(fy, CTRL_H, &f.bold), k.c(if cap { t::TEXT_2 } else { t::TEXT }));
            }
            Kind::Buttons => {
                let mut bx = rr;
                for j in (0..o.choices.len()).rev() {
                    let bw = k.button_w(&o.choices[j]);
                    bx -= bw;
                    let h = anim.hover(key("bt", i * MAX_CHOICES + j), hit(mx, my, bx, cy - CTRL_H / 2.0, bw, CTRL_H));
                    k.button(ui, &o.choices[j], bx, cy - CTRL_H / 2.0, bw, CTRL_H, h, if j == 0 && o.choices.len() > 1 { Btn::Primary } else { Btn::Secondary });
                    bx -= t::SPACE_2;
                }
            }
            Kind::Info => {
                let v: &str = match &o.src {
                    Src::Info(Info::Fixed(s)) => s,
                    Src::Info(Info::Bench) => &host.bench,
                    Src::Info(Info::Memory) => &host.mem,
                    Src::Info(Info::Modules) => {
                        let on = (0..MODULES.len()).filter(|&i| module_on(i, cfg)).count();
                        fmt(&mut sc.s, format_args!("{} módulos, {on} ativos", MODULES.len()))
                    }
                    _ => "",
                };
                k.body_right(ui, v, rr, k.mid(yy, ROW, &f.font), w * 0.55, t::TEXT_2);
            }
            Kind::Header | Kind::Grade => {}
        }
    }

    /// A linha da mira desenhada: título, modelos e prévia à esquerda, a grade à direita.
    #[allow(clippy::too_many_arguments)]
    fn row_grade(&self, ui: &mut UiBatch, k: &Kit, anim: &mut Anim, cfg: &LzConfig, i: usize, yy: f32, mx: f32, my: f32, inside: bool) {
        let o = &self.opts[i];
        let f = k.f;
        let (x, w) = (self.x, self.w);
        let hov = anim.hover(key("row", i), inside && hit(mx, my, x, yy, w, GRADE_ROW));
        k.card(ui, x, yy, w, GRADE_ROW, hov);
        let (gx, gy) = self.grade_xy(yy);
        let text_max = gx - t::SPACE_4 - (x + ROW_PAD);
        k.label(ui, &o.title, x + ROW_PAD, yy + 10.0, text_max, t::TEXT);
        if !o.help.is_empty() {
            k.caption(ui, &o.help, x + ROW_PAD, yy + 28.0, text_max, t::TEXT_2);
        }
        let mut bt = [(0.0, 0.0); Desenho::MODELOS.len()];
        self.grade_botoes(f, &mut bt);
        let by = Self::grade_botoes_y(yy);
        for (j, &(bx, bw)) in bt.iter().enumerate() {
            let h = anim.hover(key("gb", i * MAX_CHOICES + j), inside && hit(mx, my, bx, by, bw, CTRL_H));
            k.button(ui, Desenho::MODELOS[j], bx, by, bw, CTRL_H, h, Btn::Secondary);
        }
        let d = Desenho::parse(text_of(o, cfg));
        let cor = parse_color(cfg.raw("mod_crosshair", "cor").unwrap_or(""), 0xFFFF_FFFF);
        // Prévia no tamanho de verdade (pixel 2 da GUI) sobre um quadrado escuro, como no meio da tela.
        let (px, py) = (x + ROW_PAD, by + CTRL_H + t::SPACE_3);
        k.round(ui, px, py, PREVIA, PREVIA, 6.0, k.c(0xFF3A_5A7A));
        let contorno = (cfg.raw("mod_crosshair", "outline") == Some("true")).then(|| parse_color(cfg.raw("mod_crosshair", "outlineColor").unwrap_or(""), 0xB400_0000));
        d.draw(ui, px + PREVIA / 2.0, py + PREVIA / 2.0, 2.0, k.c(cor), contorno.map(|c| k.c(c)));
        k.caption(ui, "Prévia", px + PREVIA + t::SPACE_3, py + PREVIA / 2.0 - 5.0, text_max - PREVIA, t::TEXT_2);
        // A grade: fundo, pixels acesos, linhas finas e o meio marcado.
        k.round(ui, gx - 2.0, gy - 2.0, GRADE_W + 4.0, GRADE_W + 4.0, 4.0, k.c(0xFF10_1218));
        let n = Desenho::LADO;
        let sob = if inside { self.grade_cell(yy, mx, my) } else { None };
        for cy in 0..n {
            for cx in 0..n {
                let (rx, ry) = (gx + cx as f32 * CELL, gy + cy as f32 * CELL);
                let meio = cx == n / 2 && cy == n / 2;
                let base = if d.get(cx, cy) {
                    cor | 0xFF00_0000
                } else if meio {
                    0xFF2C_3040
                } else if (cx + cy) % 2 == 0 {
                    0xFF1C_1F28
                } else {
                    0xFF22_2632
                };
                let col = if sob == Some((cx, cy)) { mix(base, t::ACCENT, 0.45) } else { base };
                ui.rect(rx + 0.5, ry + 0.5, CELL - 1.0, CELL - 1.0, k.c(col));
            }
        }
        if d.vazio() {
            k.caption(ui, "Vazia: a mira não aparece", x + ROW_PAD, py + PREVIA + t::SPACE_2, text_max, t::DANGER);
        }
    }

    /// Clique na linha da grade: um modelo, ou o começo da pintura (começar num pixel aceso apaga; arrastar continua).
    fn click_grade(&mut self, f: &MushFonts, cfg: &mut LzConfig, i: usize, yy: f32, mx: f32, my: f32) -> Out {
        let mut bt = [(0.0, 0.0); Desenho::MODELOS.len()];
        self.grade_botoes(f, &mut bt);
        let by = Self::grade_botoes_y(yy);
        if let Some(j) = bt.iter().position(|&(bx, bw)| hit(mx, my, bx, by, bw, CTRL_H)) {
            return set_text(&self.opts[i], &Desenho::modelo(j).texto(), cfg);
        }
        let Some((cx, cy)) = self.grade_cell(yy, mx, my) else { return Out::None };
        let mut d = Desenho::parse(text_of(&self.opts[i], cfg));
        let pinta = !d.get(cx, cy);
        d.set(cx, cy, pinta);
        self.grade_drag = Some((i, pinta));
        // Grava no arquivo ao soltar (em `paint`); aqui só em memória, para o HUD mudar na hora.
        if let Src::Cfg { cat, key, .. } = &self.opts[i].src {
            cfg.set(cat, key, &d.texto());
            return Out::Config;
        }
        Out::None
    }

    fn open_picker(&mut self, i: usize, row_y: f32, cfg: &LzConfig) {
        self.picking = Some(i);
        self.hex_edit = false;
        let c = parse_color(text_of(&self.opts[i], cfg), 0xFFFF_FFFF);
        let (h, s, v) = rgb_to_hsb(c);
        (self.ph, self.ps, self.pv, self.pa) = (h, s, v, (c >> 24) as f32 / 255.0);
        self.px = self.right() - PICK_W;
        self.py = row_y + ROW + 4.0;
        if self.py + PICK_H > self.y + self.h + 40.0 {
            self.py = row_y - PICK_H - 4.0;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn picker(&mut self, ui: &mut UiBatch, k: &Kit, cfg: &mut LzConfig, host: &Host, mx: f32, my: f32, time: f32) -> Out {
        let mut out = Out::None;
        if self.pick_drag != 0 && host.mouse_down {
            out = self.pick_at(mx, my, self.pick_drag, cfg, false);
        } else if self.pick_drag != 0 {
            self.pick_drag = 0;
            out = self.commit_pick(cfg);
        }
        let (x0, y0, w, h) = (self.px, self.py, PICK_W, PICK_H);
        // Popup chapado por cima dos cartões: o campo dentro dele também é chapado.
        let k = &k.solid();
        k.shadow(ui, x0, y0, w, h, t::RADIUS_M, t::SPACE_4);
        k.round(ui, x0, y0, w, h, t::RADIUS_M, t::SURFACE_SOLID);
        k.outline(ui, x0, y0, w, h, t::RADIUS_M, t::LINE);
        let hue = 0xFF00_0000 | hsb_to_rgb(self.ph, 1.0, 1.0);
        let (sx, sy, sw, sh) = (x0 + 10.0, y0 + 10.0, 170.0, 110.0);
        ui.hgradient(sx, sy, sw, sh, k.c(0xFFFF_FFFF), k.c(hue));
        ui.gradient(sx, sy, sw, sh, 0, k.c(0xFF00_0000));
        ui.circle(sx + self.ps * sw, sy + (1.0 - self.pv) * sh, 4.0, k.c(0xFFFF_FFFF));
        ui.circle(sx + self.ps * sw, sy + (1.0 - self.pv) * sh, 2.5, k.c(0xFF00_0000 | hsb_to_rgb(self.ph, self.ps, self.pv)));
        let (hx, hy) = (x0 + 190.0, sy);
        for i in 0..6 {
            let (a, b) = (0xFF00_0000 | hsb_to_rgb(i as f32 / 6.0, 1.0, 1.0), 0xFF00_0000 | hsb_to_rgb((i + 1) as f32 / 6.0, 1.0, 1.0));
            ui.gradient(hx, hy + i as f32 * sh / 6.0, 20.0, sh / 6.0, k.c(a), k.c(b));
        }
        k.rect(ui, hx - 2.0, hy + self.ph * sh - 1.0, 24.0, 2.0, 0xFFFF_FFFF);
        let (ax, ay) = (sx, y0 + 128.0);
        k.checker(ui, ax, ay, 200.0, 10.0);
        let pc = self.picked();
        ui.hgradient(ax, ay, 200.0, 10.0, k.c(pc & 0xFF_FFFF), k.c(pc | 0xFF00_0000));
        k.rect(ui, ax + self.pa * 200.0 - 1.0, ay - 2.0, 2.0, 14.0, 0xFFFF_FFFF);
        let by = y0 + 148.0;
        for (i, c) in PRESETS.iter().enumerate() {
            k.round(ui, sx + i as f32 * 12.5, by + 5.0, 10.0, 10.0, 5.0, *c);
            k.outline(ui, sx + i as f32 * 12.5, by + 5.0, 10.0, 10.0, 5.0, 0x30FF_FFFF);
        }
        k.field(ui, x0 + w - 80.0, by, 70.0, 20.0, if self.hex_edit { 1.0 } else { 0.0 });
        let s: &str = if self.hex_edit { &self.hex_input } else { fmt(&mut self.scratch.s, format_args!("{pc:08X}")) };
        let tw = k.f.small.width(s);
        k.f.small.draw(ui, s, x0 + w - 45.0 - tw / 2.0, by + 6.0, k.c(t::TEXT), 0.0);
        if self.hex_edit && (time * 2.0) as i64 % 2 == 0 {
            k.rect(ui, x0 + w - 45.0 + tw / 2.0 + 1.0, by + 5.0, 1.0, 10.0, t::TEXT);
        }
        out
    }

    fn pick_at(&mut self, mx: f32, my: f32, part: u8, cfg: &mut LzConfig, write: bool) -> Out {
        let (sx, sy, sw, sh) = (self.px + 10.0, self.py + 10.0, 170.0, 110.0);
        let clamp = |v: f32| v.clamp(0.0, 0.999);
        match part {
            1 => {
                self.ps = clamp((mx - sx) / sw);
                self.pv = 1.0 - clamp((my - sy) / sh);
            }
            2 => self.ph = clamp((my - sy) / sh),
            _ => self.pa = clamp((mx - sx) / 200.0),
        }
        let Some(i) = self.picking else { return Out::None };
        if let Src::Cfg { cat, key, ty } = &self.opts[i].src {
            let s = hex(self.picked());
            cfg.set(cat, key, &s);
            if write {
                let _ = LzConfig::write_prop(cat, key, *ty, &s);
            }
        }
        Out::Config
    }

    /// `ClientModules.save` do valor do seletor.
    fn commit_pick(&mut self, cfg: &mut LzConfig) -> Out {
        let Some(i) = self.picking else { return Out::None };
        set_text(&self.opts[i], &hex(self.picked()), cfg)
    }

    fn commit_hex(&mut self, cfg: &mut LzConfig) -> Out {
        if !self.hex_edit || self.picking.is_none() {
            return Out::None;
        }
        self.hex_edit = false;
        let s = self.hex_input.trim_start_matches('#');
        if (s.len() == 6 || s.len() == 8) && s.chars().all(|c| c.is_ascii_hexdigit()) {
            let c = parse_color(&self.hex_input, self.picked());
            let (h, sat, v) = rgb_to_hsb(c);
            (self.ph, self.ps, self.pv, self.pa) = (h, sat, v, (c >> 24) as f32 / 255.0);
            return self.commit_pick(cfg);
        }
        Out::None
    }

    fn picker_click(&mut self, mx: f32, my: f32, cfg: &mut LzConfig) -> Out {
        let (x0, y0) = (self.px, self.py);
        if !hit(mx, my, x0, y0, PICK_W, PICK_H) {
            let a = self.commit_hex(cfg);
            let b = self.commit_pick(cfg);
            self.picking = None;
            return if matches!(a, Out::Config) { a } else { b };
        }
        if hit(mx, my, x0 + 10.0, y0 + 10.0, 170.0, 110.0) {
            self.pick_drag = 1;
        } else if hit(mx, my, x0 + 186.0, y0 + 8.0, 28.0, 114.0) {
            self.pick_drag = 2;
        } else if hit(mx, my, x0 + 8.0, y0 + 124.0, 204.0, 18.0) {
            self.pick_drag = 3;
        } else if hit(mx, my, x0 + PICK_W - 80.0, y0 + 148.0, 70.0, 20.0) {
            self.hex_edit = true;
            self.hex_input = hex(self.picked());
            return Out::None;
        } else {
            for (i, c) in PRESETS.iter().enumerate() {
                if hit(mx, my, x0 + 10.0 + i as f32 * 12.5, y0 + 150.0, 12.0, 14.0) {
                    let (h, s, v) = rgb_to_hsb(*c);
                    (self.ph, self.ps, self.pv, self.pa) = (h, s, v, 1.0);
                    return self.commit_pick(cfg);
                }
            }
        }
        if self.pick_drag != 0 {
            return self.pick_at(mx, my, self.pick_drag, cfg, false);
        }
        Out::None
    }

    fn commit_text(&mut self, cfg: &mut LzConfig) -> Out {
        let Some(i) = self.editing.take() else { return Out::None };
        self.error.clear();
        set_text(&self.opts[i], &self.input, cfg)
    }

    /// `OptionList.click`: `Some` quando a lista ficou com o clique.
    #[allow(clippy::too_many_arguments)]
    fn click(&mut self, f: &MushFonts, anim: &Anim, cfg: &mut LzConfig, host: &Host, mx: f32, my: f32, button: u8) -> Option<Out> {
        if let Some(i) = self.capturing.take() {
            // Botões do mouse a partir do do meio viram a tecla (-100 + índice).
            if button >= 2 {
                return Some(Out::Key(key_desc(&self.opts[i]), button as i32 - 100));
            }
            return Some(Out::None);
        }
        if self.picking.is_some() {
            return Some(self.picker_click(mx, my, cfg));
        }
        if button != 0 {
            return None;
        }
        let committed = self.commit_text(cfg);
        if my < self.y || my >= self.y + self.h || mx < self.x || mx > self.x + self.w {
            return if matches!(committed, Out::Config) { Some(committed) } else { None };
        }
        let mut yy = self.y - anim.get(key("scroll", 0)).unwrap_or(self.scroll);
        let rr = self.right();
        for i in 0..self.opts.len() {
            let rh = Self::row_h(&self.opts[i]);
            if self.opts[i].kind != Kind::Header && hit(mx, my, self.x, yy, self.w, rh) {
                let cy = yy + ROW / 2.0;
                let o = &self.opts[i];
                if o.kind == Kind::Grade {
                    return Some(self.click_grade(f, cfg, i, yy, mx, my));
                }
                return Some(match o.kind {
                    Kind::Bool => {
                        let v = if value(o, cfg, host) >= 0.5 { 0.0 } else { 1.0 };
                        set_value(o, v, cfg, true)
                    }
                    Kind::Slider => {
                        let sx = self.slider_x();
                        if mx >= sx - 10.0 && mx <= sx + SLIDER_W + 10.0 {
                            self.dragging = Some(i);
                        }
                        Out::None
                    }
                    Kind::Choice if !o.choice_help.is_empty() => {
                        // "< Nome >": metade esquerda volta, metade direita avança (dá a volta nas pontas); com grupos,
                        // o "Grupo 2/7" à esquerda pula para o começo do grupo seguinte.
                        let (sx, sw) = self.stepper_layout();
                        let cur = value(o, cfg, host).round().max(0.0) as usize;
                        let k = if !o.choice_groups.is_empty() && mx < sx && mx >= sx - STEPPER_GRUPO_W {
                            o.choice_next_group(cur)
                        } else if mx >= sx && mx < sx + sw / 2.0 {
                            o.choice_step(cur, -1)
                        } else {
                            o.choice_step(cur, 1)
                        };
                        set_value(o, k as f64, cfg, true)
                    }
                    Kind::Choice => {
                        let mut cells = [[0.0f32; 4]; MAX_CHOICES];
                        let n = choice_cells(f, o, rr, &mut cells, cy - CTRL_H / 2.0);
                        let cur = value(o, cfg, host).round().max(0.0) as usize;
                        let k = cells[..n].iter().position(|c| mx >= c[0] && mx < c[0] + c[2]).unwrap_or((cur + 1) % n.max(1));
                        set_value(o, k as f64, cfg, true)
                    }
                    Kind::Color => {
                        self.open_picker(i, yy, cfg);
                        Out::None
                    }
                    Kind::Text => {
                        self.input = text_of(o, cfg).to_string();
                        self.editing = Some(i);
                        Out::None
                    }
                    Kind::Key => {
                        self.capturing = Some(i);
                        Out::None
                    }
                    Kind::Buttons => {
                        let mut bx = rr;
                        let mut res = Out::None;
                        for j in (0..o.choices.len()).rev() {
                            let bw = f.bold.width(&o.choices[j]) + t::SPACE_4 * 2.0;
                            bx -= bw;
                            if hit(mx, my, bx, cy - CTRL_H / 2.0, bw, CTRL_H) {
                                res = match o.src {
                                    Src::Buttons(Buttons::Presets) => Out::Preset(j as u8),
                                    Src::Buttons(Buttons::Benchmark) => Out::Benchmark,
                                    Src::Buttons(Buttons::Shortcuts) if j == 0 => Out::GameOptions,
                                    Src::Buttons(Buttons::Shortcuts) => Out::Controls,
                                    _ => Out::None,
                                };
                                break;
                            }
                            bx -= t::SPACE_2;
                        }
                        res
                    }
                    _ => Out::None,
                });
            }
            yy += rh + RGAP;
        }
        if matches!(committed, Out::Config) { Some(committed) } else { None }
    }

    /// `OptionList.key`: `Some` quando a tecla foi consumida (o ESC também).
    fn key(&mut self, cfg: &mut LzConfig, code: KeyCode, text: Option<&str>) -> Option<Out> {
        let c = text.and_then(|t| t.chars().next());
        if let Some(i) = self.capturing.take() {
            if code != KeyCode::Escape {
                let lw = if matches!(code, KeyCode::Backspace | KeyCode::Delete) { 0 } else { crate::settings::lwjgl_code(code) };
                return Some(Out::Key(key_desc(&self.opts[i]), lw));
            }
            return Some(Out::None);
        }
        if self.picking.is_some() {
            if self.hex_edit {
                match code {
                    KeyCode::Enter | KeyCode::NumpadEnter => return Some(self.commit_hex(cfg)),
                    KeyCode::Escape => self.hex_edit = false,
                    KeyCode::Backspace => {
                        self.hex_input.pop();
                    }
                    _ => {
                        if let Some(c) = c.filter(|c| c.is_ascii_hexdigit()) {
                            if self.hex_input.len() < 8 {
                                self.hex_input.push(c.to_ascii_uppercase());
                            }
                        }
                    }
                }
                return Some(Out::None);
            }
            if matches!(code, KeyCode::Escape | KeyCode::Enter | KeyCode::NumpadEnter) {
                let o = self.commit_pick(cfg);
                self.picking = None;
                return Some(o);
            }
            return Some(Out::None);
        }
        if self.editing.is_some() {
            match code {
                KeyCode::Escape => self.editing = None,
                KeyCode::Enter | KeyCode::NumpadEnter => return Some(self.commit_text(cfg)),
                KeyCode::Backspace => {
                    self.input.pop();
                }
                _ => {
                    if let Some(c) = c.filter(|c| *c as u32 >= 32 && *c as u32 != 127) {
                        if self.input.chars().count() < 120 {
                            self.input.push(c);
                        }
                    }
                }
            }
            return Some(Out::None);
        }
        None
    }

    fn wheel(&mut self, cfg: &mut LzConfig, up: bool) -> Out {
        if self.picking.is_some() {
            return Out::None;
        }
        let o = self.commit_text(cfg);
        self.scroll = (self.scroll + if up { -WHEEL_STEP } else { WHEEL_STEP }).clamp(0.0, self.max_scroll());
        o
    }

    fn close(&mut self, cfg: &mut LzConfig) {
        self.commit_text(cfg);
        if self.picking.is_some() {
            self.commit_pick(cfg);
        }
        self.picking = None;
    }
}

fn key_desc(o: &Opt) -> String {
    match &o.src {
        Src::Key(d) => d.to_string(),
        _ => String::new(),
    }
}

fn module_on(i: usize, cfg: &LzConfig) -> bool {
    let c = MODULES[i].cfg;
    cfg.bool(c.0, c.1, c.2)
}

/// Título, descrição e categoria de cada módulo em minúsculas, para a busca (montado uma vez).
fn haystack() -> &'static [String] {
    static H: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    H.get_or_init(|| MODULES.iter().map(|m| format!("{} {} {}", m.title, m.desc, m.cat).to_lowercase()).collect())
}

/// `HudEditor`: arrastar, mudar o tamanho com a roda e abrir as opções dos HUDs.
struct HudEd {
    selected: Option<&'static str>,
    dragging: bool,
    offset: (f32, f32),
    snap: bool,
    help: bool,
    /// A barra (x, y, largura, altura) no último quadro e onde ficam os dois botões dela.
    toolbar: [f32; 4],
    grid_btn: [f32; 4],
    done_btn: [f32; 4],
    moved: bool,
}

enum Page {
    Library { query: String, query_lc: String, searching: bool, scroll: f32, changed: Instant, list: Vec<usize> },
    Module { idx: usize, list: OptionList, armed: bool },
    Settings { list: OptionList },
    /// `saved`: quais perfis existem no disco (lido ao abrir e depois de salvar; nada de disco por quadro).
    Profiles { armed: Option<usize>, saved: [bool; 3] },
    Hud(HudEd),
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Close,
    Back,
    Search,
    Clear,
    Filter(usize),
    Toggle(usize),
    Open(usize),
    Hud,
    Profiles,
    Settings,
    ModSwitch,
    Reset,
    Section(usize),
    Save(usize),
    Load(usize),
}

struct Screen {
    page: Page,
    anim: Anim,
    opened: Instant,
    /// As caixas clicáveis do último quadro (a de cima por último).
    areas: Vec<([f32; 4], Act)>,
}

impl Screen {
    fn new(page: Page) -> Self {
        Self { page, anim: Anim::default(), opened: Instant::now(), areas: Vec::with_capacity(96) }
    }
}

pub struct LzMenu {
    /// `static String filter` da biblioteca e `static int section` das Configurações: ficam entre aberturas.
    pub filter: usize,
    pub section: usize,
    /// O lztweaks.cfg em memória.
    pub cfg: LzConfig,
    stack: Vec<Screen>,
    last: Option<Instant>,
    host: Host,
    size: (f32, f32),
    gui_scale: f32,
    /// Texto de rascunho do quadro (números, rótulos montados).
    scratch: String,
    /// Aviso na tela: texto, quando apareceu e quanto fica (s).
    toast: Option<(String, Instant, f32)>,
}

const SECTIONS: [&str; 5] = ["Interface", "Desempenho", "Detalhes", "Animações", "Sobre"];

fn settings_options(section: usize) -> Vec<Opt> {
    match section {
        0 => lzopts::interface_options(),
        1 => lzopts::performance_options(),
        2 => lzopts::detail_options(),
        3 => lzopts::animation_options(),
        _ => lzopts::about_options(),
    }
}

/// A lista de opções das páginas (módulo e Configurações) ocupa o corpo do painel.
fn module_list(idx: usize) -> OptionList {
    let y = MODULE_LIST_Y;
    OptionList::new(lzopts::module_options(MODULES[idx].id), X0, y, CONTENT_W, BODY_END - y)
}

fn settings_list(section: usize) -> OptionList {
    OptionList::new(settings_options(section), X0, BODY_Y, CONTENT_W, BODY_END - BODY_Y)
}

impl LzMenu {
    pub fn open(filter: usize, section: usize) -> Self {
        let lib = Page::Library { query: String::new(), query_lc: String::new(), searching: false, scroll: 0.0, changed: Instant::now(), list: Vec::with_capacity(MODULES.len()) };
        Self {
            filter,
            section,
            cfg: LzConfig::load(),
            stack: vec![Screen::new(lib)],
            last: None,
            host: Host { of: crate::optionsof::OptionsOf::load(), ..Host::default() },
            size: (1.0, 1.0),
            gui_scale: 1.0,
            scratch: String::with_capacity(128),
            toast: None,
        }
    }

    /// O que o jogo atualiza no lugar a cada quadro (sem montar um `Host` novo).
    pub fn host_mut(&mut self) -> &mut Host {
        &mut self.host
    }

    fn animations(&self) -> bool {
        self.cfg.bool("lz_interface", "animacoes", true)
    }

    fn show_toast(&mut self, s: &str) {
        self.toast = Some((s.to_string(), Instant::now(), TOAST_S));
    }

    /// `ClientScreen.layout`: o canvas escalado (até 1,6x) e centrado na tela.
    fn layout(&self) -> (f32, f32, f32) {
        let (w, h) = self.size;
        let f = 1.6f32.min((w / (CANVAS_W + 20.0)).min(h / (CANVAS_H + 20.0)));
        (f, (w - CANVAS_W * f) / 2.0, (h - CANVAS_H * f) / 2.0)
    }

    fn canvas(&self, mouse: (f32, f32)) -> (f32, f32) {
        let (f, ox, oy) = self.layout();
        ((mouse.0 - ox) / f, (mouse.1 - oy) / f)
    }

    /// Quadro: a tela do topo da pilha. Devolve o que mudou durante o desenho (arrastes).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, ui: &mut UiBatch, fonts: &MushFonts, w: f32, h: f32, gui_scale: f32, mouse: (f32, f32), item: impl FnMut(&mut UiBatch, (i16, i16), f32, f32, f32, f32)) -> Out {
        let out = self.draw_raw(ui, fonts, w, h, gui_scale, mouse, item);
        self.settle(out)
    }

    /// O que sai para o jogo: as opções do optionsof.txt são gravadas aqui (o arquivo é do menu) e viram `Config`.
    fn settle(&mut self, out: Out) -> Out {
        match out {
            Out::Of(o, v) => apply_of(&mut self.host.of, &o, v),
            o => o,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_raw(&mut self, ui: &mut UiBatch, fonts: &MushFonts, w: f32, h: f32, gui_scale: f32, mouse: (f32, f32), mut item: impl FnMut(&mut UiBatch, (i16, i16), f32, f32, f32, f32)) -> Out {
        let now = Instant::now();
        let dt = self.last.map_or(1.0 / 60.0, |l| now.duration_since(l).as_secs_f32().min(0.1));
        self.last = Some(now);
        self.size = (w, h);
        self.gui_scale = gui_scale.max(1.0);
        let animations = self.animations();
        let (f, ox, oy) = self.layout();
        let (mx, my) = self.canvas(mouse);
        let Some(mut scr) = self.stack.pop() else { return Out::Close };
        scr.anim.dt = dt;
        scr.anim.on = animations;
        scr.areas.clear();
        let time = now.duration_since(scr.opened).as_secs_f32();
        let intro = if animations { t::ease_out(time / t::MOTION_OPEN) } else { 1.0 };
        let saved = ui.transform;
        let mut scratch = std::mem::take(&mut self.scratch);
        let out = if let Page::Hud(ed) = &mut scr.page {
            // O editor não tem painel: a barra e os botões são chapados.
            let k = Kit { f: fonts, base: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], px: 1.0 / self.gui_scale, a: intro, glass: false };
            self.hud_editor(ui, &k, &mut scr.anim, ed, mouse, &mut scratch)
        } else {
            // O mundo atrás um pouco mais escuro (menos com o vidro, como antes); o painel separa o resto.
            if self.host.in_world {
                let c = fade(if ui.glass_enabled { t::BACKDROP_GLASS } else { t::BACKDROP }, intro);
                ui.gradient(0.0, 0.0, w, h, c, c);
            }
            let s = 0.985 + 0.015 * intro;
            let base = [f * s, 0.0, 0.0, f * s, ox + f * CANVAS_W / 2.0 * (1.0 - s), oy + f * CANVAS_H / 2.0 * (1.0 - s)];
            ui.transform = Some(base);
            let k = Kit { f: fonts, base, px: 1.0 / (f * self.gui_scale), a: intro, glass: true };
            let anim = &mut scr.anim;
            let areas = &mut scr.areas;
            let out = match &mut scr.page {
                Page::Library { query, query_lc, searching, scroll, changed, list } => {
                    self.filtered_into(query_lc, list);
                    self.library(ui, &k, anim, mx, my, query, *searching, scroll, *changed, list, areas, time, &mut scratch, &mut item);
                    Out::None
                }
                Page::Module { idx, list, armed } => self.module_page(ui, &k, anim, *idx, list, *armed, mx, my, time, areas, &mut item),
                Page::Settings { list } => self.settings_page(ui, &k, anim, list, mx, my, time, areas, &mut scratch),
                Page::Profiles { armed, saved } => {
                    self.profiles_page(ui, &k, anim, *armed, saved, mx, my, areas);
                    Out::None
                }
                Page::Hud(_) => Out::None,
            };
            self.draw_toast(ui, &k, now);
            out
        };
        self.scratch = scratch;
        ui.transform = saved;
        ui.clip_y = None;
        self.stack.push(scr);
        out
    }

    /// Quanto o aviso está na tela agora (0 a 1, com a entrada e a saída).
    fn toast_p(&self, now: Instant) -> f32 {
        let Some((_, at, life)) = &self.toast else { return 0.0 };
        let age = now.duration_since(*at).as_secs_f32();
        if age > *life {
            return 0.0;
        }
        if self.animations() { t::ease_out(age / t::MOTION_OPEN).min(t::ease_out((life - age) / t::MOTION_OPEN)) } else { 1.0 }
    }

    /// O rodapé de cada página some enquanto o aviso ocupa o lugar dele.
    fn footer<'k>(&self, k: &'k Kit) -> Kit<'k> {
        k.with_alpha(k.a * (1.0 - self.toast_p(Instant::now())))
    }

    fn draw_toast(&mut self, ui: &mut UiBatch, k: &Kit, now: Instant) {
        let p = self.toast_p(now);
        if p <= 0.0 {
            if self.toast.as_ref().is_some_and(|(_, at, life)| now.duration_since(*at).as_secs_f32() > *life) {
                self.toast = None;
            }
            return;
        }
        // No lugar do rodapé (que some enquanto o aviso está na tela): dentro do painel, sem cobrir cartão nem texto.
        if let Some((s, ..)) = &self.toast {
            k.toast(ui, s, CANVAS_W / 2.0, FOOT_Y + (FOOT_H - TOAST_H) / 2.0, p);
        }
    }

    // ------------------------------------------------------------------ biblioteca

    fn matches(&self, i: usize, f: usize) -> bool {
        match FILTERS[f] {
            "Todos" => true,
            "Ativos" => module_on(i, &self.cfg),
            c => MODULES[i].cat == c,
        }
    }

    /// Os módulos do filtro e da busca (já em minúsculas), na lista reaproveitada.
    fn filtered_into(&self, query_lc: &str, out: &mut Vec<usize>) {
        out.clear();
        let hay = haystack();
        out.extend((0..MODULES.len()).filter(|&i| self.matches(i, self.filter) && hay[i].contains(query_lc)));
    }

    fn lib_max_scroll(n: usize) -> f32 {
        let rows = n.div_ceil(COLS);
        (rows as f32 * (CARD_H + GAP) - GAP - (BODY_END - BODY_Y) + 2.0).max(0.0)
    }

    fn count(&self, f: usize) -> usize {
        (0..MODULES.len()).filter(|&i| self.matches(i, f)).count()
    }

    /// Cabeçalho da biblioteca: marca, título, contagem, busca, navegação e fechar.
    #[allow(clippy::too_many_arguments)]
    fn library_header(&self, ui: &mut UiBatch, k: &Kit, anim: &mut Anim, mx: f32, my: f32, query: &str, searching: bool, time: f32, areas: &mut Vec<([f32; 4], Act)>) {
        let fo = k.f;
        let ch = t::CONTROL_H;
        // Marca: o quadrado do acento com "LZ".
        k.round(ui, X0, HEAD_Y, ch, ch, t::RADIUS_S, t::ACCENT);
        fo.small.draw(ui, "LZ", X0 + (ch - fo.small.width("LZ")) / 2.0, k.mid(HEAD_Y, ch, &fo.small), k.c(t::ON_ACCENT), 0.0);
        let tx = X0 + ch + t::SPACE_3;
        k.title(ui, "Módulos", tx, k.mid_title(HEAD_Y, ch), t::TEXT);
        // Da direita para a esquerda: fechar, navegação (com texto se a busca ainda tiver 160) e a busca no resto.
        let close_x = X1 - ch;
        let close_hv = anim.hover(key("close", 0), hit(mx, my, close_x, HEAD_Y, ch, ch));
        k.icon_button(ui, Icon::Close, close_x, HEAD_Y, ch, close_hv);
        areas.push(([close_x, HEAD_Y, ch, ch], Act::Close));
        let nav = [(Icon::Gear, "Configurações", Act::Settings), (Icon::Profile, "Perfis", Act::Profiles), (Icon::Layout, "Editar HUD", Act::Hud)];
        // Dica com o nome embaixo dos botões só com ícone (desenhada por último, por cima das abas).
        let mut tips = [(0.0f32, 0.0f32, ""); 3];
        let search_x = tx + k.title_w("Módulos") + t::SPACE_4 + t::SPACE_2;
        let full: f32 = nav.iter().map(|(_, s, _)| k.nav_w(s) + t::SPACE_2).sum();
        let compact = close_x - t::SPACE_3 - full - search_x < 160.0;
        let mut bx = close_x - t::SPACE_3;
        for (i, (icon, s, act)) in nav.iter().enumerate() {
            let w = if compact { ch } else { k.nav_w(s) };
            bx -= w;
            let hv = anim.hover(key("nav", i), hit(mx, my, bx, HEAD_Y, w, ch));
            if compact {
                k.icon_button(ui, *icon, bx, HEAD_Y, ch, hv);
                tips[i] = (bx + w / 2.0, hv, s);
            } else {
                k.nav_button(ui, *icon, s, bx, HEAD_Y, w, ch, hv);
            }
            areas.push(([bx, HEAD_Y, w, ch], *act));
            bx -= t::SPACE_2;
        }
        let sw = (bx - t::SPACE_2 - search_x).max(100.0);
        let focus = anim.hover(key("search", 0), searching);
        let caret = searching && (time * 2.0) as i64 % 2 == 0;
        let clear = k.search(ui, search_x, HEAD_Y, sw, ch, query, "Buscar módulo...", focus, caret);
        areas.push(([search_x, HEAD_Y, sw, ch], Act::Search));
        if let Some(c) = clear {
            areas.push((c, Act::Clear));
        }
        tips_draw(ui, k, &tips, (close_x + ch / 2.0, close_hv, "Fechar"));
    }

    #[allow(clippy::too_many_arguments)]
    fn library(&self, ui: &mut UiBatch, k: &Kit, anim: &mut Anim, mx: f32, my: f32, query: &str, searching: bool, scroll: &mut f32, changed: Instant, list: &[usize], areas: &mut Vec<([f32; 4], Act)>, time: f32, sc: &mut String, item: &mut impl FnMut(&mut UiBatch, (i16, i16), f32, f32, f32, f32)) {
        k.panel(ui, PANEL[0], PANEL[1], PANEL[2], PANEL[3]);
        // Abas das categorias.
        let mut cells = [[0.0f32; 4]; FILTERS.len()];
        k.tabs(ui, anim, key("filters", 0), X0, TABS_Y, &FILTERS, self.filter, mx, my, false, &mut cells);
        for (i, c) in cells.iter().enumerate() {
            areas.push((*c, Act::Filter(i)));
        }
        self.grid_cards(ui, k, anim, mx, my, scroll, changed, list, areas, time, item);
        // O cabeçalho por último: as dicas dos botões ficam por cima das abas.
        self.library_header(ui, k, anim, mx, my, query, searching, time, areas);
        // Rodapé.
        let fk = self.footer(k);
        let fy = k.mid(FOOT_Y, FOOT_H, &k.f.font);
        let s = fmt(sc, format_args!("{} de {} ativos  •  clique no cartão para as opções", self.count(1), MODULES.len()));
        fk.body(ui, s, X0, fy, CONTENT_W * 0.6, t::TEXT_2);
        fk.body_right(ui, "RSHIFT abre  •  ESC fecha", X1, fy, CONTENT_W * 0.38, t::TEXT_2);
    }

    /// A grade de cartões dos módulos.
    #[allow(clippy::too_many_arguments)]
    fn grid_cards(&self, ui: &mut UiBatch, k: &Kit, anim: &mut Anim, mx: f32, my: f32, scroll: &mut f32, changed: Instant, list: &[usize], areas: &mut Vec<([f32; 4], Act)>, time: f32, item: &mut impl FnMut(&mut UiBatch, (i16, i16), f32, f32, f32, f32)) {
        let (gy, gh) = (BODY_Y, BODY_END - BODY_Y);
        let max = Self::lib_max_scroll(list.len());
        *scroll = scroll.clamp(0.0, max);
        let shown = anim.ease(key("scroll", 0), *scroll, t::MOTION_OPEN);
        let tt = time.min(Instant::now().duration_since(changed).as_secs_f32());
        ui.clip_y = Some((gy, gy + gh));
        let inside = my >= gy && my < gy + gh;
        for (n, &i) in list.iter().enumerate() {
            let x = X0 + (n % COLS) as f32 * (CARD_W + GAP);
            let y = gy + (n / COLS) as f32 * (CARD_H + GAP) - shown;
            if y + CARD_H < gy - 4.0 || y > gy + gh + 4.0 {
                continue;
            }
            // Entrada em cascata ao trocar de aba.
            let e = if anim.on { t::ease_out(((tt - n as f32 * 0.012) / t::MOTION_OPEN).clamp(0.0, 1.0)) } else { 1.0 };
            let c = k.with_alpha(k.a * e);
            let md = &MODULES[i];
            let on_now = module_on(i, &self.cfg);
            let hov = anim.hover(key("h", i), inside && hit(mx, my, x, y, CARD_W, CARD_H));
            let on = anim.hover(key("o", i), on_now);
            c.card(ui, x, y, CARD_W, CARD_H, hov);
            let ty = y + (CARD_H - TILE) / 2.0;
            let pad = (CARD_H - TILE) / 2.0;
            c.round(ui, x + pad, ty, TILE, TILE, t::RADIUS_S, t::SUNKEN);
            item(ui, md.icon, x + pad + (TILE - 20.0) / 2.0, ty + (TILE - 20.0) / 2.0, 20.0, c.a);
            let lx = x + pad + TILE + t::SPACE_3;
            let right = x + CARD_W - (CARD_H - TILE) / 2.0 - t::SWITCH_W - if md.options { 26.0 } else { 0.0 } - t::SPACE_2;
            let (ty, dy) = c.two_lines(y, CARD_H, &c.f.bold, 2.0, &c.f.small);
            c.label(ui, md.title, lx, ty, right - lx, t::TEXT);
            c.caption(ui, md.desc, lx, dy, right - lx, t::TEXT_2);
            if md.options {
                let ik = 0.5;
                c.icon(ui, Icon::Gear, x + CARD_W - pad - t::SWITCH_W - 10.0 - vidro_icon(ik), y + (CARD_H - vidro_icon(ik)) / 2.0, ik, mix(t::TEXT_2, t::TEXT, hov));
            }
            c.switch(ui, x + CARD_W - pad - t::SWITCH_W, y + (CARD_H - t::SWITCH_H) / 2.0, on);
            if inside {
                let top = y.max(gy);
                let bottom = (y + CARD_H).min(gy + gh);
                areas.push(([x, top, CARD_W, bottom - top], Act::Open(i)));
                let tg = [x + CARD_W - 54.0, y, 54.0, CARD_H];
                let (t0, t1) = (tg[1].max(gy), (tg[1] + tg[3]).min(gy + gh));
                if t1 > t0 {
                    areas.push(([tg[0], t0, tg[2], t1 - t0], Act::Toggle(i)));
                }
            }
        }
        ui.clip_y = None;
        if list.is_empty() {
            k.label_center(ui, "Nenhum módulo encontrado", X0 + CONTENT_W / 2.0, gy + 110.0, t::TEXT);
            k.body_center(ui, "Tente outro nome ou categoria.", X0 + CONTENT_W / 2.0, gy + 128.0, t::TEXT_2);
        }
        k.scrollbar(ui, X1 + 4.0, gy, gh, shown, max);
    }

    fn toggle_module(&mut self, i: usize) -> Out {
        let c = MODULES[i].cfg;
        let v = !module_on(i, &self.cfg);
        self.cfg.set(c.0, c.1, &v.to_string());
        let _ = LzConfig::set_bool(c.0, c.1, v);
        Out::Config
    }

    fn open_module(&mut self, i: usize) {
        self.stack.push(Screen::new(Page::Module { idx: i, list: module_list(i), armed: false }));
    }

    fn open_settings(&mut self) {
        self.stack.push(Screen::new(Page::Settings { list: settings_list(self.section) }));
    }

    fn open_hud(&mut self) {
        let z = [0.0; 4];
        self.stack.push(Screen::new(Page::Hud(HudEd { selected: None, dragging: false, offset: (0.0, 0.0), snap: true, help: true, toolbar: z, grid_btn: z, done_btn: z, moved: false })));
    }

    /// Volta à tela de baixo (`displayGuiScreen(parent)`); sem nenhuma, fecha.
    fn back(&mut self) -> Out {
        if let Some(mut s) = self.stack.pop() {
            match &mut s.page {
                Page::Module { list, .. } | Page::Settings { list } => list.close(&mut self.cfg),
                Page::Hud(ed) => {
                    if ed.moved {
                        self.save_huds();
                    }
                }
                _ => {}
            }
        }
        if self.stack.is_empty() { Out::Close } else { Out::Config }
    }

    /// Cabeçalho das páginas internas: voltar, título e o subtítulo embaixo dele.
    #[allow(clippy::too_many_arguments)]
    fn page_header(&self, ui: &mut UiBatch, k: &Kit, anim: &mut Anim, mx: f32, my: f32, title: &str, subtitle: &str, sub_max: f32, areas: &mut Vec<([f32; 4], Act)>) -> f32 {
        let ch = t::CONTROL_H;
        let hv = anim.hover(key("back", 0), hit(mx, my, X0, HEAD_Y, ch, ch));
        k.icon_button(ui, Icon::Back, X0, HEAD_Y, ch, hv);
        areas.push(([X0, HEAD_Y, ch, ch], Act::Back));
        let tx = X0 + ch + t::SPACE_3;
        let ty = k.mid_title(HEAD_Y, ch);
        k.title(ui, title, tx, ty, t::TEXT);
        let sx = tx + k.title_w(title) + t::SPACE_3;
        // Subtítulo na linha de base do título.
        k.body(ui, subtitle, sx, k.on_baseline(k.title_baseline(ty), &k.f.font), sub_max - sx, t::TEXT_2);
        tx
    }

    // ------------------------------------------------------------------ opções do módulo

    /// Pílula "Ativado/Desativado" do topo da página do módulo, encostada à direita.
    fn mod_switch_rect(fo: &MushFonts) -> [f32; 4] {
        let tw = fo.bold.width("Ativado").max(fo.bold.width("Desativado"));
        let w = t::SPACE_3 + tw + t::SPACE_3 + t::SWITCH_W + t::SPACE_3;
        [X1 - w, HEAD_Y + (t::CONTROL_H - MOD_SWITCH_H) / 2.0, w, MOD_SWITCH_H]
    }

    /// Botões do rodapé da página do módulo (Editar HUD, Restaurar padrão), da direita para a esquerda.
    fn mod_footer(k: &Kit, md: &Module, has_opts: bool) -> (Option<[f32; 4]>, Option<[f32; 4]>) {
        let mut bx = X1;
        let mut hud = None;
        if md.hud || md.id == "potions" || md.id == "titulos" {
            let w = k.button_w("Editar HUD");
            bx -= w;
            hud = Some([bx, FOOT_Y, w, FOOT_H]);
            bx -= t::SPACE_2;
        }
        let reset = has_opts.then(|| {
            let w = k.button_w("Restaurar padrão").max(k.button_w("Confirmar"));
            [bx - w, FOOT_Y, w, FOOT_H]
        });
        (hud, reset)
    }

    #[allow(clippy::too_many_arguments)]
    fn module_page(&mut self, ui: &mut UiBatch, k: &Kit, anim: &mut Anim, idx: usize, list: &mut OptionList, armed: bool, mx: f32, my: f32, time: f32, areas: &mut Vec<([f32; 4], Act)>, item: &mut impl FnMut(&mut UiBatch, (i16, i16), f32, f32, f32, f32)) -> Out {
        let md = &MODULES[idx];
        let fo = k.f;
        k.panel(ui, PANEL[0], PANEL[1], PANEL[2], PANEL[3]);
        let ch = t::CONTROL_H;
        let hv = anim.hover(key("back", 0), hit(mx, my, X0, HEAD_Y, ch, ch));
        k.icon_button(ui, Icon::Back, X0, HEAD_Y, ch, hv);
        areas.push(([X0, HEAD_Y, ch, ch], Act::Back));
        let on_now = module_on(idx, &self.cfg);
        let on = anim.hover(key("on", 0), on_now);
        // Ícone, título, chip da categoria e a descrição embaixo.
        let tile_x = X0 + ch + t::SPACE_3;
        let tile_y = HEAD_Y + (ch - TILE - 4.0) / 2.0;
        k.round(ui, tile_x, tile_y, TILE + 4.0, TILE + 4.0, t::RADIUS_M, t::SUNKEN);
        item(ui, md.icon, tile_x + (TILE + 4.0 - 22.0) / 2.0, tile_y + (TILE + 4.0 - 22.0) / 2.0, 22.0, k.a);
        let tx = tile_x + TILE + 4.0 + t::SPACE_3;
        let [swx, swy, sww, swh] = Self::mod_switch_rect(fo);
        // Título e descrição: o bloco das duas linhas centrado no ícone; o chip no centro das maiúsculas do título.
        let (ty, dy) = k.title_two_lines(tile_y, TILE + 4.0, 2.0);
        k.title(ui, md.title, tx, ty, t::TEXT);
        let chip_x = tx + k.title_w(md.title) + t::SPACE_2;
        if chip_x + 60.0 < swx {
            k.chip(ui, md.cat, chip_x, k.snap(k.title_cap_mid(ty) - vidro::Kit::chip_h() / 2.0), false);
        }
        k.body(ui, md.desc, tx, dy, swx - t::SPACE_3 - tx, t::TEXT_2);
        // Pílula liga/desliga.
        let h = anim.hover(key("sw", 0), hit(mx, my, swx, swy, sww, swh));
        k.card(ui, swx, swy, sww, swh, h);
        k.label(ui, if on_now { "Ativado" } else { "Desativado" }, swx + t::SPACE_3, k.mid(swy, swh, &fo.bold), sww, t::TEXT);
        k.switch(ui, swx + sww - t::SPACE_3 - t::SWITCH_W, swy + (swh - t::SWITCH_H) / 2.0, on);
        areas.push(([swx, swy, sww, swh], Act::ModSwitch));
        k.divider(ui, X0, list.y - t::SPACE_2 + 2.0, CONTENT_W);
        let mut out = Out::None;
        if list.opts.is_empty() {
            let cy = (list.y + list.y + list.h) / 2.0;
            k.label_center(ui, "Este módulo não tem opções.", CANVAS_W / 2.0, cy - 12.0, t::TEXT);
            k.body_center(ui, "Use a chave acima para ligar ou desligar.", CANVAS_W / 2.0, cy + 6.0, t::TEXT_2);
        } else {
            out = list.paint(ui, k, anim, &mut self.cfg, &self.host, mx, my, time);
        }
        let (hud_b, reset_b) = Self::mod_footer(k, md, !list.opts.is_empty());
        let status = if armed { "Clique de novo para restaurar os padrões." } else { list.status() };
        let left = reset_b.or(hud_b).map_or(X1, |b| b[0]) - t::SPACE_3;
        self.footer(k).body(ui, status, X0, k.mid(FOOT_Y, FOOT_H, &fo.font), left - X0, if list.has_error() { t::DANGER } else { t::TEXT_2 });
        if let Some([bx, by, bw, bh]) = hud_b {
            let h = anim.hover(key("hud", 0), hit(mx, my, bx, by, bw, bh));
            k.button(ui, "Editar HUD", bx, by, bw, bh, h, Btn::Primary);
            areas.push(([bx, by, bw, bh], Act::Hud));
        }
        if let Some([bx, by, bw, bh]) = reset_b {
            let h = anim.hover(key("rs", 0), hit(mx, my, bx, by, bw, bh));
            k.button(ui, if armed { "Confirmar" } else { "Restaurar padrão" }, bx, by, bw, bh, h, if armed { Btn::Primary } else { Btn::Secondary });
            areas.push(([bx, by, bw, bh], Act::Reset));
        }
        out
    }

    /// `ModuleScreen.reset`: tudo da categoria `mod_<id>` volta ao padrão, menos ligado e posição.
    fn reset_module(&mut self, idx: usize) -> Out {
        let md = &MODULES[idx];
        let cat = format!("mod_{}", md.id);
        for (key, ty, def) in lzopts::module_defaults(md.id, md.hud) {
            if self.cfg.raw(&cat, &key).is_some() {
                self.cfg.set(&cat, &key, &def);
                let _ = LzConfig::write_prop(&cat, &key, ty, &def);
            }
        }
        Out::Config
    }

    // ------------------------------------------------------------------ configurações

    #[allow(clippy::too_many_arguments)]
    fn settings_page(&mut self, ui: &mut UiBatch, k: &Kit, anim: &mut Anim, list: &mut OptionList, mx: f32, my: f32, time: f32, areas: &mut Vec<([f32; 4], Act)>, sc: &mut String) -> Out {
        k.panel(ui, PANEL[0], PANEL[1], PANEL[2], PANEL[3]);
        let sub = match self.section {
            0 => "Aparência do menu, dos HUDs e do vidro",
            1 => fmt(sc, format_args!("FPS agora: {}", self.host.fps)),
            2 => "Céu, nuvens, névoa e clima do OptiFine",
            3 => "Texturas animadas e partículas do OptiFine",
            _ => "Lz Client 2.0 para Minecraft 1.8.9",
        };
        self.page_header(ui, k, anim, mx, my, "Configurações", sub, X1, areas);
        let mut cells = [[0.0f32; 4]; SECTIONS.len()];
        k.tabs(ui, anim, key("sections", 0), X0, TABS_Y, &SECTIONS, self.section, mx, my, false, &mut cells);
        for (i, c) in cells.iter().enumerate() {
            areas.push((*c, Act::Section(i)));
        }
        let out = list.paint(ui, k, anim, &mut self.cfg, &self.host, mx, my, time);
        self.footer(k).body(ui, list.status(), X0, k.mid(FOOT_Y, FOOT_H, &k.f.font), CONTENT_W, if list.has_error() { t::DANGER } else { t::TEXT_2 });
        out
    }

    // ------------------------------------------------------------------ perfis

    fn profile_slot(i: usize) -> std::path::PathBuf {
        let cfg = LzConfig::path();
        cfg.parent().unwrap_or(std::path::Path::new(".")).join("lzclient-profiles").join(format!("perfil-{}.cfg", i + 1))
    }

    const PROFILE_H: f32 = 64.0;

    fn profile_y(i: usize) -> f32 {
        BODY_Y - t::SPACE_4 + i as f32 * (Self::PROFILE_H + t::SPACE_3)
    }

    #[allow(clippy::too_many_arguments)]
    fn profiles_page(&self, ui: &mut UiBatch, k: &Kit, anim: &mut Anim, armed: Option<usize>, saved_slots: &[bool; 3], mx: f32, my: f32, areas: &mut Vec<([f32; 4], Act)>) {
        let fo = k.f;
        k.panel(ui, PANEL[0], PANEL[1], PANEL[2], PANEL[3]);
        self.page_header(ui, k, anim, mx, my, "Perfis", "Módulos, cores, tamanhos e posições para cada ocasião", X1, areas);
        k.divider(ui, X0, TABS_Y + 2.0, CONTENT_W);
        const NUMS: [&str; 3] = ["1", "2", "3"];
        const NAMES: [&str; 3] = ["Perfil 1", "Perfil 2", "Perfil 3"];
        for i in 0..3 {
            let yy = Self::profile_y(i);
            let ph = Self::PROFILE_H;
            let saved = saved_slots[i];
            let h = anim.hover(key("p", i), hit(mx, my, X0, yy, CONTENT_W, ph));
            k.card(ui, X0, yy, CONTENT_W, ph, h);
            let b = 36.0;
            k.round(ui, X0 + t::SPACE_4, yy + (ph - b) / 2.0, b, b, t::RADIUS_M, if saved { t::ACCENT } else { t::SUNKEN });
            k.title(ui, NUMS[i], X0 + t::SPACE_4 + (b - k.title_w(NUMS[i])) / 2.0, k.mid_title(yy + (ph - b) / 2.0, b), if saved { t::ON_ACCENT } else { t::TEXT_2 });
            let lx = X0 + t::SPACE_4 + b + t::SPACE_3;
            let (ny, sy) = k.two_lines(yy, ph, &k.f.bold, t::SPACE_1, &k.f.small);
            k.label(ui, NAMES[i], lx, ny, 200.0, t::TEXT);
            k.caption(ui, if saved { "Salvo neste computador" } else { "Vazio" }, lx, sy, 200.0, t::TEXT_2);
            let load_w = k.button_w("Carregar");
            let save_w = k.button_w("Salvar atual").max(k.button_w("Confirmar"));
            let (lx2, by) = (X1 - t::SPACE_4 - load_w, yy + (ph - FOOT_H) / 2.0);
            let sx2 = lx2 - t::SPACE_2 - save_w;
            let hs = anim.hover(key("s", i), hit(mx, my, sx2, by, save_w, FOOT_H));
            k.button(ui, if armed == Some(i) { "Confirmar" } else { "Salvar atual" }, sx2, by, save_w, FOOT_H, hs, if armed == Some(i) { Btn::Primary } else { Btn::Secondary });
            areas.push(([sx2, by, save_w, FOOT_H], Act::Save(i)));
            let hl = anim.hover(key("l", i), hit(mx, my, lx2, by, load_w, FOOT_H));
            // Sem perfil salvo o Carregar fica apagado (o clique só avisa que está vazio).
            k.with_alpha(k.a * if saved { 1.0 } else { DISABLED_ALPHA }).button(ui, "Carregar", lx2, by, load_w, FOOT_H, if saved { hl } else { 0.0 }, if saved { Btn::Primary } else { Btn::Secondary });
            areas.push(([lx2, by, load_w, FOOT_H], Act::Load(i)));
        }
        let note = if armed.is_some() { "Clique em Confirmar para substituir este perfil.  •  ESC: voltar" } else { "Ficam em config/lzclient-profiles; carregar troca todas as opções do cliente  •  ESC: voltar" };
        self.footer(k).body(ui, note, X0, k.mid(FOOT_Y, FOOT_H, &fo.font), CONTENT_W, t::TEXT_2);
    }

    fn open_profiles(&mut self) {
        self.stack.push(Screen::new(Page::Profiles { armed: None, saved: Self::profiles_saved() }));
    }

    fn profiles_saved() -> [bool; 3] {
        [0, 1, 2].map(|i| Self::profile_slot(i).is_file())
    }

    fn profile_save(&mut self, i: usize, armed: &mut Option<usize>, saved: &mut [bool; 3]) -> Out {
        let slot = Self::profile_slot(i);
        if slot.exists() && *armed != Some(i) {
            *armed = Some(i);
            return Out::None;
        }
        let ok = slot.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) && std::fs::copy(LzConfig::path(), &slot).is_ok();
        *saved = Self::profiles_saved();
        self.show_toast(if ok { ["Perfil 1 salvo", "Perfil 2 salvo", "Perfil 3 salvo"][i] } else { "Não foi possível salvar o perfil" });
        *armed = None;
        Out::None
    }

    fn profile_load(&mut self, i: usize, armed: &mut Option<usize>) -> Out {
        let slot = Self::profile_slot(i);
        *armed = None;
        if !slot.is_file() {
            self.show_toast("Este perfil ainda está vazio");
            return Out::None;
        }
        let _ = LzConfig::load_profile(&slot);
        self.cfg = LzConfig::load();
        self.show_toast(["Perfil 1 carregado", "Perfil 2 carregado", "Perfil 3 carregado"][i]);
        Out::Config
    }

    // ------------------------------------------------------------------ editor de HUD

    /// Onde fica o tamanho de cada HUD no cfg.
    fn hud_keys(id: &str) -> (String, String) {
        if let Some(i) = crate::lzcfg::VANILLA_TARGETS.iter().position(|t| *t == id) {
            return ("mod_vanillahud".to_string(), format!("{}Scale", crate::lzcfg::VANILLA_IDS[i]));
        }
        if let Some(i) = crate::lzcfg::TITULO_TARGETS.iter().position(|t| *t == id) {
            return ("mod_titulos".to_string(), format!("{}Scale", crate::lzcfg::TITULO_IDS[i]));
        }
        if id == "potions" { ("pocoes".to_string(), "escala".to_string()) } else { (format!("mod_{id}"), "scale".to_string()) }
    }

    /// As chaves da posição (x, y) e a origem a descontar: as peças da HUD do Minecraft guardam o deslocamento a partir
    /// do lugar original (`VanillaHud.move`).
    fn pos_keys(&self, id: &str) -> (String, String, (i32, i32)) {
        if let Some(i) = crate::lzcfg::VANILLA_TARGETS.iter().position(|t| *t == id) {
            let k = crate::lzcfg::VANILLA_IDS[i];
            let (w, h) = (self.size.0.ceil() as i32, self.size.1.ceil() as i32);
            // A origem da moldura do editor (a da XP é só a barra): o deslocamento gravado é o mesmo da peça.
            let o = crate::lzcfg::VanillaHud::from(&self.cfg).map_or_else(|| {
                let b = crate::lzcfg::VanillaHud::base(i, w, h);
                (b[0], b[1])
            }, |v| v.frame_origin(i, w, h));
            return (format!("{k}X"), format!("{k}Y"), o);
        }
        // Título, subtítulo e action bar ficam centrados: a origem depende da largura do texto, a da caixa no editor.
        if let Some(i) = crate::lzcfg::TITULO_TARGETS.iter().position(|t| *t == id) {
            let k = crate::lzcfg::TITULO_IDS[i];
            let (w, h) = (self.size.0.ceil() as i32, self.size.1.ceil() as i32);
            let larg = self.host.huds.iter().find(|t| t.id == id).map_or(0.0, |t| t.b[2]);
            return (format!("{k}X"), format!("{k}Y"), crate::lzcfg::Titulos::origem(i, w, h, larg));
        }
        ("x".to_string(), "y".to_string(), (0, 0))
    }

    fn save_huds(&mut self) {
        for t in self.host.huds.clone() {
            let (cat, _) = Self::hud_keys(t.id);
            let (kx, ky, _) = self.pos_keys(t.id);
            for k in [kx, ky] {
                if let Some(v) = self.cfg.raw(&cat, &k).map(str::to_string) {
                    let _ = LzConfig::write_prop(&cat, &k, 'I', &v);
                }
            }
            if t.id == "potions" {
                if let Some(v) = self.cfg.raw(&cat, "ladoDireito").map(str::to_string) {
                    let _ = LzConfig::write_prop(&cat, "ladoDireito", 'B', &v);
                }
            }
        }
    }

    /// A barra do editor: compacta, e no primeiro lugar livre de HUDs (em cima da hotbar, no topo; senão o que cobre
    /// menos). Devolve (barra, botão Grade, botão Concluir) e se cabe a dica.
    fn toolbar_layout(&self, k: &Kit, w: f32, h: f32) -> ([f32; 4], [f32; 4], [f32; 4], bool) {
        let fo = k.f;
        let bh = 30.0;
        let grid_w = k.button_w("Livre").max(k.button_w("Grade")) - t::SPACE_2;
        let done_w = k.button_w("Concluir");
        let base = t::SPACE_3 + 13.0 + t::SPACE_2 + fo.bold.width("Editor de HUD") + t::SPACE_4 + grid_w + t::SPACE_1 + 4.0 + done_w + 3.0;
        let hint_w = fo.small.width(HUD_HINT) + t::SPACE_4;
        let room = w - t::SPACE_3;
        let hint = base + hint_w <= room;
        let tw = (if hint { base + hint_w } else { base }).min(room);
        let tx = ((w - tw) / 2.0).round();
        let mut bottom = h - bh - t::SPACE_3;
        // Com a HUD do Minecraft visível, a barra fica acima da hotbar (VanillaHud.bounds(0)[1] - 40).
        if self.cfg.bool("mod_vanillahud", "enabled", true) && !self.cfg.bool("mod_vanillahud", "hotbar", false) {
            let base = crate::lzcfg::VanillaHud::base(0, w.ceil() as i32, h.ceil() as i32)[1];
            bottom = bottom.min((base + self.cfg.int("mod_vanillahud", "hotbarY", 0)) as f32 - bh - t::SPACE_3);
        }
        // Primeiro com a folga da sombra (ela também não cai sobre um HUD); sem lugar assim, com a folga mínima.
        let overlap_m = |y: f32, m: f32| -> f32 {
            self.host
                .huds
                .iter()
                .map(|hd| {
                    let [x, yy, bw, bhh] = hd.b;
                    let ox = ((tx + tw + m).min(x + bw) - (tx - m).max(x)).max(0.0);
                    let oy = ((y + bh + m).min(yy + bhh) - (y - m).max(yy)).max(0.0);
                    ox * oy
                })
                .sum()
        };
        // O lugar de sempre (em cima da hotbar); senão o topo; senão, subindo de 4 em 4 a partir de baixo, o primeiro
        // livre; sem nenhum livre, o que cobre menos.
        let top = t::SPACE_3;
        let mut best = (f32::INFINITY, bottom);
        for m in [t::SPACE_3, t::SPACE_1 / 2.0] {
            let overlap = |y: f32| overlap_m(y, m);
            best = (overlap(bottom), bottom);
            if best.0 > 0.0 {
                let o = overlap(top);
                if o < best.0 {
                    best = (o, top);
                }
            }
            let mut y = bottom - t::SPACE_1;
            while best.0 > 0.0 && y > top {
                let o = overlap(y);
                if o < best.0 {
                    best = (o, y);
                }
                y -= t::SPACE_1;
            }
            if best.0 == 0.0 {
                break;
            }
        }
        let ty = best.1.round();
        let done = [tx + tw - done_w - 3.0, ty + 3.0, done_w, bh - 6.0];
        let grid = [done[0] - t::SPACE_1 - grid_w, ty + 3.0, grid_w, bh - 6.0];
        ([tx, ty, tw, bh], grid, done, hint)
    }

    fn hud_editor(&mut self, ui: &mut UiBatch, k: &Kit, anim: &mut Anim, ed: &mut HudEd, mouse: (f32, f32), sc: &mut String) -> Out {
        let (w, h) = self.size;
        let (mx, my) = mouse;
        k.rect(ui, 0.0, 0.0, w, h, t::BACKDROP);
        let mut x = 0.0;
        while x < w {
            k.rect(ui, x, 0.0, 1.0, h, 0x0CFF_FFFF);
            x += t::SPACE_4;
        }
        let mut y = 0.0;
        while y < h {
            k.rect(ui, 0.0, y, w, 1.0, 0x0CFF_FFFF);
            y += t::SPACE_4;
        }
        k.rect(ui, (w / 2.0).floor(), 0.0, 1.0, h, 0x1AFF_FFFF);
        k.rect(ui, 0.0, (h / 2.0).floor(), w, 1.0, 0x1AFF_FFFF);
        let mut out = Out::None;
        let (mut guide_x, mut guide_y) = (false, false);
        if ed.dragging {
            if !self.host.mouse_down {
                ed.dragging = false;
                self.save_huds();
            } else if let Some(tg) = ed.selected.and_then(|id| self.host.huds.iter().find(|t| t.id == id)).cloned() {
                let [_, _, bw, bh] = tg.b;
                let mut x = (mx - ed.offset.0).min(w - bw).max(0.0);
                let mut y = (my - ed.offset.1).min(h - bh).max(0.0);
                if ed.snap {
                    x = (x / t::SPACE_1).round() * t::SPACE_1;
                    y = (y / t::SPACE_1).round() * t::SPACE_1;
                }
                if (x + bw / 2.0 - w / 2.0).abs() < 5.0 {
                    x = w / 2.0 - bw / 2.0;
                    guide_x = true;
                }
                if (y + bh / 2.0 - h / 2.0).abs() < 5.0 {
                    y = h / 2.0 - bh / 2.0;
                    guide_y = true;
                }
                let (cat, _) = Self::hud_keys(tg.id);
                let (kx, ky, (ox, oy)) = self.pos_keys(tg.id);
                let (xs, ys) = ((x as i32 - ox).to_string(), (y as i32 - oy).to_string());
                if self.cfg.raw(&cat, &kx) != Some(xs.as_str()) || self.cfg.raw(&cat, &ky) != Some(ys.as_str()) {
                    self.cfg.set(&cat, &kx, &xs);
                    self.cfg.set(&cat, &ky, &ys);
                    if tg.id == "potions" {
                        self.cfg.set(&cat, "ladoDireito", "false");
                    }
                    ed.moved = true;
                    out = Out::Config;
                }
            }
        }
        if guide_x {
            k.rect(ui, w / 2.0, 0.0, 1.0, h, t::ACCENT);
        }
        if guide_y {
            k.rect(ui, 0.0, h / 2.0, w, 1.0, t::ACCENT);
        }
        for (n, tg) in self.host.huds.iter().enumerate() {
            let [bx, by, bw, bh] = tg.b;
            let sel = ed.selected == Some(tg.id);
            let s = anim.hover(key("sel", n), sel);
            let hv = anim.hover(key("hov", n), hit(mx, my, bx, by, bw, bh));
            // A moldura é a própria caixa, presa à tela: caixas vizinhas (as peças da HUD do Minecraft) não se cobrem.
            let (ox, oy) = (bx.max(0.0), by.max(0.0));
            let (ow, oh) = ((bx + bw).min(w) - ox, (by + bh).min(h) - oy);
            if tg.empty {
                k.round(ui, ox, oy, ow, oh, 2.0, 0x14FF_FFFF);
                // O nome reduzido até caber (a peça da vida tem 9 px de altura).
                let (lw, lh) = (k.f.small.width(tg.label), k.f.small.line_height());
                let sc = (oh / lh).min((ow - t::SPACE_1) / lw.max(1.0)).min(1.0);
                if sc >= MIN_LABEL_SCALE {
                    k.scaled(ui, sc, ox + (ow - lw * sc) / 2.0, oy + oh / 2.0 - k.f.small.cap_mid() * sc, |ui| k.f.small.draw(ui, tg.label, 0.0, 0.0, k.c(t::TEXT_2), 0.0));
                }
            }
            if s > 0.01 {
                k.round(ui, ox, oy, ow, oh, 2.0, fade(t::ACCENT, 0.18 * s));
            }
            k.outline(ui, ox, oy, ow, oh, 2.0, mix(fade(t::TEXT, 0.28 + 0.3 * hv), t::ACCENT, s));
            if s > 0.01 {
                let label = fmt(sc, format_args!("{}  {:.2}x", tg.label, tg.scale));
                let lw = k.f.small.width(label) + t::SPACE_3;
                let lh = vidro::Kit::chip_h();
                let ly = if by - lh - 4.0 < 2.0 { by + bh + 4.0 } else { by - lh - 4.0 };
                let lx = bx.min(w - lw - 2.0).max(2.0);
                k.with_alpha(k.a * s).chip(ui, label, lx, ly, true);
            }
        }
        let hv = anim.hover(key("help", 0), ed.help && !ed.dragging);
        let (bar, grid_b, done_b, hint) = self.toolbar_layout(k, w, h);
        (ed.toolbar, ed.grid_btn, ed.done_btn) = (bar, grid_b, done_b);
        if hv > 0.01 {
            let p = k.with_alpha(k.a * hv);
            let [tx, ty, tw, bh] = bar;
            let ty = ty + (1.0 - hv) * t::SPACE_2;
            // Sólida (os tokens do painel sem vidro): uma camada de vidro a mais só para a barra custava uma cópia e um
            // desfoque da tela inteira por quadro, e os HUDs por baixo já usam vidro.
            p.shadow(ui, tx, ty, tw, bh, t::RADIUS_M, t::SPACE_3);
            p.round(ui, tx, ty, tw, bh, t::RADIUS_M, t::SURFACE_SOLID);
            p.outline(ui, tx, ty, tw, bh, t::RADIUS_M, t::LINE);
            p.icon(ui, Icon::Layout, tx + t::SPACE_3, ty + (bh - 13.0) / 2.0, 0.5, t::TEXT);
            let lx = tx + t::SPACE_3 + 13.0 + t::SPACE_2;
            let lw = p.label(ui, "Editor de HUD", lx, p.mid(ty, bh, &k.f.bold), tw, t::TEXT);
            if hint {
                p.caption(ui, HUD_HINT, lx + lw + t::SPACE_3, p.mid(ty, bh, &k.f.small), grid_b[0] - lx - lw - t::SPACE_4, t::TEXT_2);
            }
            let dy = ty - bar[1];
            let g = anim.hover(key("g", 0), hit(mx, my, grid_b[0], grid_b[1], grid_b[2], grid_b[3]));
            // Grade ligada aparece selecionada (o acento é seleção); "Livre" é o botão comum.
            if ed.snap {
                p.round(ui, grid_b[0], grid_b[1] + dy, grid_b[2], grid_b[3], t::RADIUS_S, fade(t::ACCENT, 0.35 + 0.15 * g));
                p.outline(ui, grid_b[0], grid_b[1] + dy, grid_b[2], grid_b[3], t::RADIUS_S, t::ACCENT);
                p.label_center(ui, "Grade", grid_b[0] + grid_b[2] / 2.0, p.mid(grid_b[1] + dy, grid_b[3], &k.f.bold), t::TEXT);
            } else {
                p.button(ui, "Livre", grid_b[0], grid_b[1] + dy, grid_b[2], grid_b[3], g, Btn::Secondary);
            }
            let d = anim.hover(key("d", 0), hit(mx, my, done_b[0], done_b[1], done_b[2], done_b[3]));
            p.button(ui, "Concluir", done_b[0], done_b[1] + dy, done_b[2], done_b[3], d, Btn::Primary);
        }
        out
    }

    fn hud_click(&mut self, ed: &mut HudEd, x: f32, y: f32, button: u8) -> HudClick {
        if ed.help {
            let [a, b, c, d] = ed.done_btn;
            if button == 0 && hit(x, y, a, b, c, d) {
                return HudClick::Done;
            }
            let [a, b, c, d] = ed.grid_btn;
            if button == 0 && hit(x, y, a, b, c, d) {
                ed.snap = !ed.snap;
                return HudClick::None;
            }
            let [a, b, c, d] = ed.toolbar;
            if hit(x, y, a, b, c, d) {
                return HudClick::None;
            }
        }
        ed.selected = None;
        for t in self.host.huds.iter().rev() {
            let [bx, by, bw, bh] = t.b;
            if !hit(x, y, bx, by, bw, bh) {
                continue;
            }
            ed.selected = Some(t.id);
            ed.offset = (x - bx, y - by);
            if button == 1 {
                return HudClick::Options(t.id);
            }
            if button == 0 {
                ed.dragging = true;
            }
            return HudClick::None;
        }
        HudClick::None
    }

    // ------------------------------------------------------------------ entrada

    /// `mouseClicked` da tela do topo (`mouse` em px da GUI).
    pub fn click(&mut self, fonts: &MushFonts, mouse: (f32, f32), button: u8) -> Out {
        let out = self.click_raw(fonts, mouse, button);
        self.settle(out)
    }

    fn click_raw(&mut self, fonts: &MushFonts, mouse: (f32, f32), button: u8) -> Out {
        let (x, y) = self.canvas(mouse);
        let Some(mut scr) = self.stack.pop() else { return Out::Close };
        let mut push: Option<Box<dyn FnOnce(&mut Self)>> = None;
        let mut back = false;
        let act = if button == 0 { scr.areas.iter().rev().find(|(r, _)| hit(x, y, r[0], r[1], r[2], r[3])).map(|(_, a)| *a) } else { None };
        let out = match &mut scr.page {
            Page::Library { searching, query, query_lc, scroll, changed, .. } => {
                if button != 0 {
                    Out::None
                } else {
                    if act != Some(Act::Search) {
                        *searching = false;
                    }
                    match act {
                        Some(Act::Search) => {
                            *searching = true;
                            Out::None
                        }
                        Some(Act::Clear) => {
                            query.clear();
                            query_lc.clear();
                            *scroll = 0.0;
                            Out::None
                        }
                        Some(Act::Close) => {
                            back = true;
                            Out::None
                        }
                        Some(Act::Hud) => {
                            push = Some(Box::new(|s: &mut Self| s.open_hud()));
                            Out::None
                        }
                        Some(Act::Profiles) => {
                            push = Some(Box::new(|s: &mut Self| s.open_profiles()));
                            Out::None
                        }
                        Some(Act::Settings) => {
                            push = Some(Box::new(|s: &mut Self| s.open_settings()));
                            Out::None
                        }
                        // OPEN: com opções abre o ModuleScreen, sem opções alterna.
                        Some(Act::Open(i)) => {
                            if MODULES[i].options {
                                push = Some(Box::new(move |s: &mut Self| s.open_module(i)));
                                Out::None
                            } else {
                                self.toggle_module(i)
                            }
                        }
                        Some(Act::Toggle(i)) => self.toggle_module(i),
                        Some(Act::Filter(f)) => {
                            self.filter = f;
                            *scroll = 0.0;
                            scr.anim.set(key("scroll", 0), 0.0);
                            *changed = Instant::now();
                            Out::None
                        }
                        _ => Out::None,
                    }
                }
            }
            Page::Module { idx, list, armed } => {
                if let Some(o) = list.click(fonts, &scr.anim, &mut self.cfg, &self.host, x, y, button) {
                    o
                } else {
                    match act {
                        Some(Act::Back) => {
                            back = true;
                            Out::None
                        }
                        Some(Act::ModSwitch) => self.toggle_module(*idx),
                        Some(Act::Hud) => {
                            push = Some(Box::new(|s: &mut Self| s.open_hud()));
                            Out::None
                        }
                        Some(Act::Reset) => {
                            if *armed {
                                *armed = false;
                                let o = self.reset_module(*idx);
                                self.show_toast("Padrões restaurados");
                                o
                            } else {
                                *armed = true;
                                Out::None
                            }
                        }
                        _ => {
                            *armed = false;
                            Out::None
                        }
                    }
                }
            }
            Page::Settings { list } => {
                if let Some(o) = list.click(fonts, &scr.anim, &mut self.cfg, &self.host, x, y, button) {
                    o
                } else {
                    match act {
                        Some(Act::Back) => {
                            back = true;
                            Out::None
                        }
                        Some(Act::Section(i)) if i != self.section => {
                            list.close(&mut self.cfg);
                            self.section = i;
                            *list = settings_list(i);
                            scr.anim.set(key("scroll", 0), 0.0);
                            Out::None
                        }
                        _ => Out::None,
                    }
                }
            }
            Page::Profiles { armed, saved } => match act {
                Some(Act::Back) => {
                    back = true;
                    Out::None
                }
                Some(Act::Save(i)) => self.profile_save(i, armed, saved),
                Some(Act::Load(i)) => self.profile_load(i, armed),
                _ => Out::None,
            },
            Page::Hud(ed) => match self.hud_click(ed, mouse.0, mouse.1, button) {
                HudClick::Done => {
                    back = true;
                    Out::None
                }
                HudClick::Options(id) => {
                    // As peças da HUD do Minecraft abrem o módulo "HUD do Minecraft".
                    let id = if crate::lzcfg::VANILLA_TARGETS.contains(&id) {
                        "vanillahud"
                    } else if crate::lzcfg::TITULO_TARGETS.contains(&id) {
                        "titulos"
                    } else {
                        id
                    };
                    if let Some(i) = MODULES.iter().position(|m| m.id == id) {
                        push = Some(Box::new(move |s: &mut Self| s.open_module(i)));
                    }
                    Out::None
                }
                HudClick::None => Out::None,
            },
        };
        self.stack.push(scr);
        if back {
            return self.back();
        }
        if let Some(p) = push {
            p(self);
        }
        out
    }

    pub fn wheel(&mut self, up: bool) -> Out {
        let out = self.wheel_raw(up);
        self.settle(out)
    }

    fn wheel_raw(&mut self, up: bool) -> Out {
        let Some(mut scr) = self.stack.pop() else { return Out::None };
        let out = match &mut scr.page {
            Page::Library { list, scroll, .. } => {
                let max = Self::lib_max_scroll(list.len());
                *scroll = (*scroll + if up { -WHEEL_STEP } else { WHEEL_STEP }).clamp(0.0, max);
                Out::None
            }
            Page::Module { list, .. } | Page::Settings { list } => list.wheel(&mut self.cfg, up),
            Page::Profiles { .. } => Out::None,
            // HudEditor.handleMouseInput: a roda muda o tamanho do selecionado.
            Page::Hud(ed) => match ed.selected.and_then(|id| self.host.huds.iter().find(|t| t.id == id)).cloned() {
                Some(t) => {
                    let (cat, key) = Self::hud_keys(t.id);
                    let s = ((t.scale as f64 + if up { 0.05 } else { -0.05 }).clamp(0.5, 3.0) * 100.0).round() / 100.0;
                    let v = lzopts::fmt_double(s);
                    self.cfg.set(&cat, &key, &v);
                    let _ = LzConfig::write_prop(&cat, &key, 'D', &v);
                    Out::Config
                }
                None => Out::None,
            },
        };
        self.stack.push(scr);
        out
    }

    /// `keyTyped` da tela do topo.
    pub fn key(&mut self, code: KeyCode, text: Option<&str>) -> Out {
        let out = self.key_raw(code, text);
        self.settle(out)
    }

    fn key_raw(&mut self, code: KeyCode, text: Option<&str>) -> Out {
        let Some(mut scr) = self.stack.pop() else { return Out::Close };
        let mut back = false;
        let out = match &mut scr.page {
            Page::Library { searching, query, query_lc, scroll, changed, .. } => {
                let c = text.and_then(|t| t.chars().next());
                if code == KeyCode::Escape {
                    if *searching {
                        *searching = false;
                        if !query.is_empty() {
                            query.clear();
                            query_lc.clear();
                            *scroll = 0.0;
                        }
                    } else {
                        back = true;
                    }
                } else {
                    if !*searching && c.is_some_and(char::is_alphanumeric) {
                        *searching = true;
                    }
                    if *searching {
                        if matches!(code, KeyCode::Enter | KeyCode::NumpadEnter) {
                            *searching = false;
                        } else {
                            if code == KeyCode::Backspace {
                                query.pop();
                            } else if let Some(c) = c.filter(|c| *c as u32 >= 32 && *c as u32 != 127) {
                                if query.chars().count() < 32 {
                                    query.push(c);
                                }
                            }
                            *query_lc = query.to_lowercase();
                            *scroll = 0.0;
                            *changed = Instant::now() - std::time::Duration::from_secs(2);
                        }
                    }
                }
                Out::None
            }
            Page::Module { list, .. } | Page::Settings { list } => match list.key(&mut self.cfg, code, text) {
                Some(o) => o,
                None => {
                    if code == KeyCode::Escape {
                        back = true;
                    }
                    Out::None
                }
            },
            Page::Profiles { .. } => {
                if code == KeyCode::Escape {
                    back = true;
                }
                Out::None
            }
            Page::Hud(ed) => {
                if code == KeyCode::Escape {
                    back = true;
                }
                if code == KeyCode::KeyH {
                    ed.help = !ed.help;
                }
                Out::None
            }
        };
        self.stack.push(scr);
        if back {
            return self.back();
        }
        out
    }

    /// O mouse soltou: o editor de HUD grava a posição (os arrastes de slider e cor terminam no quadro).
    pub fn release(&mut self) {
        if let Some(Screen { page: Page::Hud(ed), .. }) = self.stack.last_mut() {
            if ed.dragging {
                ed.dragging = false;
                self.save_huds();
            }
        }
    }

    /// Fecha tudo (`onGuiClosed` das telas abertas).
    pub fn close_all(&mut self) {
        while !self.stack.is_empty() {
            self.back();
        }
    }

    /// Mundo de teste (`MINE_RS_TEST_LZMENU`): abre a tela da pose dos prints fixos do tema. Poses: `todos`,
    /// `filtro:<nome>`, `busca:<texto>`, `editor`, `ajustes[:seção]`, `perfis`, `modulo:<id>`; e as que mexem como o
    /// clique: `of:<chave>=<posição>` (opção do optionsof.txt da aba aberta), `rolar:<n>` e `fechar`. Devolve o que o jogo aplica.
    pub fn test_pose(&mut self, pose: &str) -> Out {
        let (name, arg) = pose.split_once(':').unwrap_or((pose, ""));
        match name {
            "of" => {
                let (k, v) = arg.split_once('=').unwrap_or((arg, "0"));
                let o = settings_options(self.section).into_iter().find(|o| matches!(&o.src, Src::Of(of) if of.key == k));
                return match o {
                    Some(o) => self.settle(Out::Of(o, v.parse().unwrap_or(0.0))),
                    None => Out::None,
                };
            }
            "fechar" => return Out::Close,
            // `rolar:<n>`: n passos da roda do mouse para baixo na tela aberta.
            "rolar" => {
                for _ in 0..arg.parse::<u32>().unwrap_or(1) {
                    self.wheel_raw(false);
                }
            }
            "filtro" => self.filter = FILTERS.iter().position(|f| f.eq_ignore_ascii_case(arg)).unwrap_or(0),
            "busca" => {
                if let Some(Screen { page: Page::Library { query, query_lc, searching, .. }, .. }) = self.stack.last_mut() {
                    query.push_str(arg);
                    *query_lc = query.to_lowercase();
                    *searching = true;
                }
            }
            "editor" => self.open_hud(),
            "ajustes" => {
                self.section = arg.parse::<usize>().unwrap_or(0).min(SECTIONS.len() - 1);
                self.open_settings();
            }
            "perfis" => self.open_profiles(),
            "modulo" => {
                if let Some(i) = MODULES.iter().position(|m| m.id == arg) {
                    self.open_module(i);
                }
            }
            // O aviso da pose fica o tempo do print (o normal some em 2,2 s).
            "aviso" => self.toast = Some((if arg.is_empty() { "Perfil 1 salvo" } else { arg }.to_string(), Instant::now(), 60.0)),
            _ => self.filter = 0,
        }
        Out::None
    }

    /// A área do painel na tela (px da GUI) enquanto uma página do menu está aberta (o editor de HUD não tem painel):
    /// os HUDs do mod que a cruzam não são desenhados (palavra cortada na borda, texto embaixo do vidro).
    pub fn cover(&self) -> Option<[f32; 4]> {
        if self.editing_huds() || self.stack.is_empty() {
            return None;
        }
        let (f, ox, oy) = self.layout();
        Some([ox + PANEL[0] * f, oy + PANEL[1] * f, PANEL[2] * f, PANEL[3] * f])
    }

    /// Mouse sobre o editor de HUD (o jogo desenha os HUDs por baixo, sem o canvas).
    pub fn editing_huds(&self) -> bool {
        matches!(self.stack.last(), Some(Screen { page: Page::Hud(_), .. }))
    }
}

/// Lado de um ícone na escala `k`.
fn vidro_icon(k: f32) -> f32 {
    crate::vidro::ICON * k
}

/// Dicas dos botões só com ícone: (centro x, hover, nome); aparece com o hover, embaixo do botão.
fn tips_draw(ui: &mut UiBatch, k: &Kit, tips: &[(f32, f32, &str)], extra: (f32, f32, &str)) {
    for &(cx, hv, s) in tips.iter().chain(std::iter::once(&extra)) {
        if hv > 0.01 && !s.is_empty() {
            let w = k.f.small.width(s) + t::SPACE_3;
            let x = (cx - w / 2.0).min(X1 - w);
            k.with_alpha(k.a * hv).chip(ui, s, x, HEAD_Y + t::CONTROL_H + t::SPACE_1 + (1.0 - hv) * 2.0, true);
        }
    }
}

/// Opacidade de um botão sem efeito agora.
const DISABLED_ALPHA: f32 = 0.45;

/// Menor redução do nome de uma peça vazia no editor (abaixo disso some).
const MIN_LABEL_SCALE: f32 = 0.6;

/// Dica da barra do editor de HUD.
const HUD_HINT: &str = "Arraste  •  Roda: tamanho  •  H: esconder";

enum HudClick {
    None,
    Done,
    Options(&'static str),
}

use crate::vidro;

#[cfg(test)]
mod tests {
    use super::*;
    use mc_render::ui::Font;

    /// Clique numa opção do OptiFine: o menu lê do optionsof.txt, grava só aquela linha e avisa o jogo (`Config`).
    #[test]
    fn opcao_do_optifine_grava_no_optionsof() {
        let d = std::env::temp_dir().join(format!("mine-rs-lzmenu-of-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("optionsof.txt");
        std::fs::write(&p, "ofFogType:3\nofSky:true\nofClouds:3\nofAnimatedWater:1\nkey_of.key.zoom:0\n").unwrap();
        let mut host = Host { of: crate::optionsof::OptionsOf::load_from(p.clone()), ..Host::default() };
        let cfg = &mut LzConfig::default();
        let opts: Vec<Opt> = lzopts::detail_options().into_iter().chain(lzopts::animation_options()).collect();
        let by = |k: &str| opts.iter().find(|o| matches!(&o.src, Src::Of(of) if of.key == k)).unwrap();
        let (sky, clouds, water, fog) = (by("ofSky"), by("ofClouds"), by("ofAnimatedWater"), by("ofFogType"));
        assert_eq!((value(sky, cfg, &host), value(clouds, cfg, &host), value(water, cfg, &host), value(fog, cfg, &host)), (1.0, 3.0, 1.0, 0.0));
        // Desliga o céu como o clique faz (o valor oposto, gravando).
        let Out::Of(o, v) = set_value(sky, 0.0, cfg, true) else { panic!("Of") };
        assert!(matches!(apply_of(&mut host.of, &o, v), Out::Config));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "ofFogType:3\nofSky:false\nofClouds:3\nofAnimatedWater:1\nkey_of.key.zoom:0\n");
        // Arrastar (sem gravar) não chega ao arquivo; a mesma posição de novo não grava nada.
        assert!(matches!(set_value(sky, 1.0, cfg, false), Out::None));
        let Out::Of(o, v) = set_value(water, 1.0, cfg, true) else { panic!("Of") };
        assert!(matches!(apply_of(&mut host.of, &o, v), Out::None), "Dinâmica já é ligada");
        let Out::Of(o, v) = set_value(clouds, 2.0, cfg, true) else { panic!("Of") };
        apply_of(&mut host.of, &o, v);
        let Out::Of(o, v) = set_value(fog, 1.0, cfg, true) else { panic!("Of") };
        apply_of(&mut host.of, &o, v);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "ofFogType:1\nofSky:false\nofClouds:2\nofAnimatedWater:1\nkey_of.key.zoom:0\n");
        // E o jogo relê: o Visuals do arquivo gravado.
        let vis = crate::lzcfg::Visuals::from(cfg, &std::fs::read_to_string(&p).unwrap(), false);
        assert!(!vis.sky && vis.fog && vis.clouds && vis.clouds_of == 2 && vis.anim_water);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// As fontes do lztweaks (`MINE_RS_LZ_JAR` ou o jar do lzofseven), com os glifos montados. Sem o jar o teste
    /// avisa e pula (o desenho depende das larguras reais da Inter).
    fn fonts() -> Option<MushFonts> {
        let mut f = MushFonts::load()?;
        for font in [&mut f.bold, &mut f.font, &mut f.small] {
            let _ = font.build(2, 1, 0);
        }
        Some(f)
    }

    fn rect_overlap(a: [f32; 4], b: [f32; 4]) -> bool {
        a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
    }

    /// HUDs nos cantos de baixo (Sessão à esquerda; CPS e Alcance à direita) e um no topo, na tela `w` x `h`.
    fn corner_huds(w: f32, h: f32) -> Vec<HudTarget> {
        vec![
            HudTarget { id: "fps", label: "FPS", b: [6.0, 6.0, 40.0, 17.0], scale: 1.0, empty: false },
            HudTarget { id: "session", label: "Sessão", b: [6.0, h - 23.0, 70.0, 17.0], scale: 1.0, empty: false },
            HudTarget { id: "reach", label: "Alcance", b: [w - 76.0, h - 23.0, 70.0, 17.0], scale: 1.0, empty: false },
            HudTarget { id: "cps", label: "CPS", b: [w - 56.0, h - 47.0, 50.0, 17.0], scale: 1.0, empty: false },
            HudTarget { id: "vhealth", label: "Vida", b: [w / 2.0 - 91.0, h - 39.0, 81.0, 9.0], scale: 1.0, empty: true },
        ]
    }

    fn menu(pose: &str, w: f32, h: f32) -> LzMenu {
        let mut m = LzMenu::open(0, 0);
        let host = m.host_mut();
        host.in_world = true;
        host.huds = corner_huds(w, h);
        host.bench = "Sem medição".into();
        host.mem = "512 MB em uso pelo jogo".into();
        m.test_pose(pose);
        m
    }

    fn frame(m: &mut LzMenu, ui: &mut UiBatch, f: &MushFonts, w: f32, h: f32, mouse: (f32, f32)) {
        ui.clear();
        let _ = m.draw(ui, f, w, h, 2.0, mouse, |_, _, _, _, _, _| {});
    }

    const POSES: [&str; 11] = ["todos", "filtro:hud", "busca:fps", "modulo:fps", "modulo:labelbg", "modulo:crosshair", "ajustes:0", "ajustes:1", "ajustes:2", "perfis", "editor"];

    #[test]
    fn menu_parado_nao_aloca_por_quadro() {
        let Some(f) = fonts() else {
            eprintln!("sem o jar do lztweaks (MINE_RS_LZ_JAR): teste de alocação pulado");
            return;
        };
        let (w, h) = (640.0, 360.0);
        for pose in POSES {
            let mut m = menu(pose, w, h);
            let mut ui = UiBatch::new(Font::fixed_width(6));
            ui.glass_enabled = true;
            // Aquecimento além da abertura (180 ms: com opacidade ~0 as formas nem saem) e de um ciclo inteiro do
            // cursor piscando (1 s): os buffers crescem até o tamanho de regime.
            let start = Instant::now();
            while start.elapsed().as_secs_f32() < 1.1 {
                frame(&mut m, &mut ui, &f, w, h, (1.0, 1.0));
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            // Parado longe de tudo e parado em cima de um cartão/linha (hover).
            for mouse in [(1.0, 1.0), (200.0, 150.0), (420.0, 230.0)] {
                for _ in 0..4 {
                    frame(&mut m, &mut ui, &f, w, h, mouse);
                    std::thread::sleep(std::time::Duration::from_millis(40));
                }
                let ((), n) = crate::alloc_count::count(|| {
                    for _ in 0..10 {
                        frame(&mut m, &mut ui, &f, w, h, mouse);
                    }
                });
                assert_eq!(n, 0, "{pose}, mouse em {mouse:?}: {n} alocações em 10 quadros");
            }
        }
    }

    #[test]
    fn vidro_do_menu_numa_captura_so() {
        let Some(f) = fonts() else {
            eprintln!("sem o jar do lztweaks (MINE_RS_LZ_JAR): teste do vidro pulado");
            return;
        };
        let (w, h) = (640.0, 360.0);
        for pose in ["todos", "ajustes:0", "modulo:fps", "perfis", "editor"] {
            let mut m = menu(pose, w, h);
            let mut ui = UiBatch::new(Font::fixed_width(6));
            ui.glass_enabled = true;
            m.stack.last_mut().unwrap().opened -= std::time::Duration::from_secs(1);
            frame(&mut m, &mut ui, &f, w, h, (200.0, 150.0));
            if pose == "editor" {
                // Sem painel: nada de vidro composto sobre ele.
                assert!(ui.glass.iter().all(|g| g.shape.base[3] == 0.0), "{pose}");
                continue;
            }
            let g = &ui.glass;
            assert!(g.len() > 4, "{pose}: o painel e os cartões/botões/campos de vidro ({})", g.len());
            assert_eq!(g[0].shape.base[3], 0.0, "{pose}: o painel vem primeiro, sem vidro embaixo");
            for s in &g[1..] {
                assert_eq!(s.layer, g[0].layer, "{pose}: uma captura só (sem copiar e desfocar de novo)");
                assert!(s.shape.base[3] > 0.0, "{pose}: por cima do painel, com a tinta dele");
            }
            // Desligado (ou sem cópia da superfície): tudo chapado.
            ui.glass_enabled = false;
            frame(&mut m, &mut ui, &f, w, h, (200.0, 150.0));
            assert!(ui.glass.is_empty(), "{pose}");
        }
    }

    /// Todo texto dentro de caixa (cartão, botão, campo, aba, chip, linha de opção) com as maiúsculas no centro
    /// vertical dela, em todas as telas, com e sem vidro, em dois tamanhos de tela (`mc_render::ui::desalinhados`).
    #[test]
    fn texto_centrado_nas_caixas_em_todas_as_telas() {
        let Some(f) = fonts() else {
            eprintln!("sem o jar do lztweaks (MINE_RS_LZ_JAR): teste de alinhamento pulado");
            return;
        };
        let mut erros = Vec::new();
        for (w, h) in [(640.0, 360.0), (427.0, 240.0)] {
            for pose in POSES.iter().chain(&["modulo:mush", "modulo:sairctrl", "filtro:pvp", "ajustes:3", "ajustes:4", "aviso"]) {
                for vidro in [true, false] {
                    let mut m = menu(pose, w, h);
                    let mut ui = UiBatch::new(Font::fixed_width(6));
                    ui.glass_enabled = vidro;
                    m.stack.last_mut().unwrap().opened -= std::time::Duration::from_secs(1);
                    ui.registro = Some(Vec::new());
                    frame(&mut m, &mut ui, &f, w, h, (0.0, 0.0));
                    for d in mc_render::ui::desalinhados(ui.registro.as_ref().unwrap(), 40.0, 0.6) {
                        erros.push(format!("{pose} {w}x{h} vidro={vidro}: \"{}\" {:+.2} na caixa {:?}", d.texto, d.desvio, d.caixa));
                    }
                }
            }
        }
        erros.dedup();
        assert!(erros.is_empty(), "{} textos fora do centro:\n{}", erros.len(), erros.join("\n"));
    }

    #[test]
    fn cabecalho_e_abas_cabem_sem_sobrepor() {
        let Some(f) = fonts() else {
            eprintln!("sem o jar do lztweaks (MINE_RS_LZ_JAR): teste de layout pulado");
            return;
        };
        for (w, h) in [(640.0, 360.0), (427.0, 240.0)] {
            for pose in ["todos", "ajustes:0", "perfis", "modulo:nametags"] {
                let mut m = menu(pose, w, h);
                let mut ui = UiBatch::new(Font::fixed_width(6));
                frame(&mut m, &mut ui, &f, w, h, (0.0, 0.0));
                let areas = &m.stack.last().unwrap().areas;
                assert!(!areas.is_empty(), "{pose}");
                for (r, a) in areas {
                    // Tudo dentro do conteúdo do painel.
                    assert!(r[0] >= X0 - 0.5 && r[0] + r[2] <= X1 + 0.5, "{pose}: {r:?} fora do painel ({:?})", std::mem::discriminant(a));
                    assert!(r[1] >= PANEL[1] && r[1] + r[3] <= PANEL[1] + PANEL[3], "{pose}: {r:?} fora do painel");
                }
                // Os controles do cabeçalho e as abas não se cobrem (cartões e chaves dentro deles podem).
                let top: Vec<[f32; 4]> = areas.iter().filter(|(r, a)| r[1] < BODY_Y - 1.0 && !matches!(a, Act::Clear)).map(|(r, _)| *r).collect();
                for (i, a) in top.iter().enumerate() {
                    for b in &top[i + 1..] {
                        assert!(!rect_overlap(*a, *b), "{pose} {w}x{h}: {a:?} cobre {b:?}");
                    }
                }
                if pose == "todos" {
                    let search = areas.iter().find(|(_, a)| *a == Act::Search).unwrap().0;
                    assert!(search[2] >= 100.0, "busca estreita demais: {search:?}");
                }
            }
        }
    }

    #[test]
    fn barra_do_editor_nao_cobre_os_huds() {
        let Some(f) = fonts() else {
            eprintln!("sem o jar do lztweaks (MINE_RS_LZ_JAR): teste de layout pulado");
            return;
        };
        // Escala 3 numa tela 1280x720 (427x240), escala 2 (640x360) e 1080p na 2 (960x540).
        for (w, h) in [(427.0, 240.0), (640.0, 360.0), (960.0, 540.0)] {
            let mut m = menu("editor", w, h);
            let mut ui = UiBatch::new(Font::fixed_width(6));
            frame(&mut m, &mut ui, &f, w, h, (0.0, 0.0));
            let Some(Screen { page: Page::Hud(ed), .. }) = m.stack.last() else { panic!("editor") };
            let bar = ed.toolbar;
            assert!(bar[0] >= 0.0 && bar[0] + bar[2] <= w && bar[1] >= 0.0 && bar[1] + bar[3] <= h, "{w}x{h}: {bar:?}");
            for hud in corner_huds(w, h) {
                assert!(!rect_overlap(bar, hud.b), "{w}x{h}: a barra {bar:?} cobre {} {:?}", hud.label, hud.b);
            }
            // Os botões ficam dentro da barra.
            for b in [ed.grid_btn, ed.done_btn] {
                assert!(b[0] >= bar[0] && b[0] + b[2] <= bar[0] + bar[2], "{w}x{h}: botão {b:?} fora da barra {bar:?}");
            }
        }
    }

    #[test]
    fn cliques_usam_as_caixas_do_desenho() {
        let Some(f) = fonts() else {
            eprintln!("sem o jar do lztweaks (MINE_RS_LZ_JAR): teste de layout pulado");
            return;
        };
        let (w, h) = (640.0, 360.0);
        let mut m = menu("todos", w, h);
        let mut ui = UiBatch::new(Font::fixed_width(6));
        frame(&mut m, &mut ui, &f, w, h, (0.0, 0.0));
        // Clica no centro da aba "HUD" (em px da GUI) e confere o filtro.
        let cell = m.stack.last().unwrap().areas.iter().find(|(_, a)| *a == Act::Filter(2)).unwrap().0;
        let (sc, ox, oy) = m.layout();
        let at = (ox + (cell[0] + cell[2] / 2.0) * sc, oy + (cell[1] + cell[3] / 2.0) * sc);
        let _ = m.click(&f, at, 0);
        assert_eq!(m.filter, 2);
        // Esc volta e fecha.
        assert!(matches!(m.key(KeyCode::Escape, None), Out::Close));
    }
}
