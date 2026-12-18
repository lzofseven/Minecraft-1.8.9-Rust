//! `ClientModules.Option` e as listas de opções do LzTweaks: as de cada módulo (`ClientModules.init`), as da
//! tela de Configurações (`Performance.interfaceOptions`/`performanceOptions`) e a do "Sobre".

/// `ClientModules.Kind`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Bool,
    Slider,
    Choice,
    Color,
    Text,
    Key,
    Header,
    Buttons,
    Info,
    /// Grade de pixels para desenhar (mira desenhada, [`crate::lzhud::Desenho`]), guardada como texto.
    Grade,
}

/// Opções de vídeo do Minecraft que a tela de Desempenho mexe (`GameSettings.Options`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum GameOpt {
    RenderDistance,
    MaxFps,
    VSync,
    Graphics,
    Ao,
    Clouds,
    Particles,
    Shadows,
    Mipmap,
    Vbo,
    Bobbing,
    /// `heldItemTooltips` e `advancedItemTooltips` (o OptiFine mostra os dois nas telas Detalhes e Outros).
    HeldTooltips,
    AdvancedTooltips,
}

/// Textos calculados na hora (`ClientModules.Text` sem `set`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Info {
    Fixed(&'static str),
    Modules,
    Bench,
    Memory,
}

/// Linhas de botões (`Kind.BUTTONS`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Buttons {
    Presets,
    Benchmark,
    Shortcuts,
}

/// De onde vem e para onde vai o valor.
#[derive(Clone, PartialEq, Debug)]
pub enum Src {
    /// Propriedade do lztweaks.cfg: categoria, chave e o tipo de uma linha nova.
    Cfg { cat: String, key: String, ty: char },
    Game(GameOpt),
    /// Linha do optionsof.txt do OptiFine.
    Of(crate::optionsof::OfOpt),
    /// `KeyBinding` pela descrição (`key.lztweaks.zoom`).
    Key(&'static str),
    Info(Info),
    Buttons(Buttons),
    None,
}

#[derive(Clone, Debug)]
pub struct Opt {
    pub kind: Kind,
    pub title: String,
    pub help: String,
    pub suffix: String,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub choices: Vec<String>,
    /// Uma descrição por escolha: o menu mostra a da escolha atual e troca o seletor por "< Nome >" (cabe uma lista
    /// longa, como as auras).
    pub choice_help: Vec<String>,
    /// Grupos do seletor "< Nome >" (nome e os valores de cada um), na ordem em que aparecem: as setas andam por
    /// essa ordem e a posição mostra "Grupo 2/7". Vazio: a ordem dos valores.
    pub choice_groups: Vec<(String, std::ops::Range<usize>)>,
    pub src: Src,
    /// Valor padrão como fica no arquivo (`setToDefault`), ou o código padrão da tecla.
    pub def: String,
}

impl Opt {
    fn new(kind: Kind, title: &str, src: Src, def: String) -> Self {
        Self { kind, title: title.to_string(), help: String::new(), suffix: String::new(), min: 0.0, max: 1.0, step: 1.0, choices: Vec::new(), choice_help: Vec::new(), choice_groups: Vec::new(), src, def }
    }

    /// O valor `passo` posições adiante (ou atrás, se negativo) de `cur` no seletor, dando a volta nas pontas; com
    /// grupos, na ordem deles.
    pub fn choice_step(&self, cur: usize, passo: isize) -> usize {
        let n = self.choices.len().max(1);
        let cur = cur % n;
        if self.choice_groups.is_empty() {
            return (cur as isize + passo).rem_euclid(n as isize) as usize;
        }
        let ordem = || self.choice_groups.iter().flat_map(|(_, r)| r.clone());
        let total = ordem().count().max(1);
        let pos = ordem().position(|v| v == cur).unwrap_or(0);
        ordem().nth((pos as isize + passo).rem_euclid(total as isize) as usize).unwrap_or(cur)
    }

    /// O grupo de `cur`: (nome, posição dentro dele a partir de 1, tamanho).
    pub fn choice_group(&self, cur: usize) -> Option<(&str, usize, usize)> {
        self.choice_groups.iter().find(|(_, r)| r.contains(&cur)).map(|(g, r)| (g.as_str(), cur - r.start + 1, r.len()))
    }

    /// O primeiro valor do grupo seguinte ao de `cur` (dá a volta); sem grupos, `cur`.
    pub fn choice_next_group(&self, cur: usize) -> usize {
        let n = self.choice_groups.len();
        match self.choice_groups.iter().position(|(_, r)| r.contains(&cur)) {
            Some(i) => self.choice_groups[(i + 1) % n].1.start,
            None => self.choice_groups.first().map_or(cur, |(_, r)| r.start),
        }
    }

    /// `Option.display`.
    pub fn display(&self, v: f64) -> String {
        let mut s = String::new();
        self.display_into(v, &mut s);
        s
    }

    /// `display` num texto reaproveitado (o menu desenha sem alocar por quadro).
    pub fn display_into(&self, v: f64, out: &mut String) {
        use std::fmt::Write as _;
        out.clear();
        // Vírgula decimal (pt-BR) só na tela; o cfg guarda com ponto.
        let start = out.len();
        let _ = if self.step >= 1.0 {
            write!(out, "{}", v.round() as i64)
        } else if self.step < 0.1 {
            write!(out, "{v:.2}")
        } else {
            write!(out, "{v:.1}")
        };
        if let Some(p) = out[start..].find('.') {
            out.replace_range(start + p..start + p + 1, ",");
        }
        out.push_str(&self.suffix);
    }

    /// `Option.set`: preso ao intervalo e ao passo.
    pub fn snap(&self, v: f64) -> f64 {
        ((v / self.step).round() * self.step).clamp(self.min, self.max)
    }
}

/// `Property.set(double)` do Forge: `Double.toString` (com ".0" quando inteiro).
pub fn fmt_double(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{v:.1}")
    } else {
        let s = format!("{v:.6}");
        s.trim_end_matches('0').to_string()
    }
}

/// Construtor de `Module` (`flag`, `range`, `choice`, ...) da categoria `mod_<id>`.
struct B {
    cat: String,
    v: Vec<Opt>,
}

impl B {
    fn new(id: &str) -> Self {
        Self { cat: format!("mod_{id}"), v: Vec::new() }
    }
    fn src(&self, key: &str, ty: char) -> Src {
        Src::Cfg { cat: self.cat.clone(), key: key.to_string(), ty }
    }
    fn header(mut self, t: &str) -> Self {
        self.v.push(Opt::new(Kind::Header, t, Src::None, String::new()));
        self
    }
    fn flag(mut self, key: &str, t: &str, def: bool) -> Self {
        let s = self.src(key, 'B');
        self.v.push(Opt::new(Kind::Bool, t, s, def.to_string()));
        self
    }
    fn range(self, key: &str, t: &str, def: f64, min: f64, max: f64, step: f64) -> Self {
        self.range_s(key, t, def, min, max, step, "")
    }
    #[allow(clippy::too_many_arguments)]
    fn range_s(mut self, key: &str, t: &str, def: f64, min: f64, max: f64, step: f64, suffix: &str) -> Self {
        // range(): inteiro quando o passo e o padrão são inteiros.
        let int = step >= 1.0 && def == def.floor();
        let s = self.src(key, if int { 'I' } else { 'D' });
        let mut o = Opt::new(Kind::Slider, t, s, if int { (def as i64).to_string() } else { fmt_double(def) });
        o.min = min;
        o.max = max;
        o.step = step;
        o.suffix = suffix.to_string();
        self.v.push(o);
        self
    }
    fn choice(mut self, key: &str, t: &str, def: i32, labels: &[&str]) -> Self {
        let s = self.src(key, 'I');
        let mut o = Opt::new(Kind::Choice, t, s, def.to_string());
        o.choices = labels.iter().map(|l| l.to_string()).collect();
        o.max = labels.len() as f64 - 1.0;
        self.v.push(o);
        self
    }
    fn color(mut self, key: &str, t: &str, def: &str) -> Self {
        let s = self.src(key, 'S');
        self.v.push(Opt::new(Kind::Color, t, s, def.to_string()));
        self
    }
    fn grade(mut self, key: &str, t: &str, def: &str) -> Self {
        let s = self.src(key, 'S');
        self.v.push(Opt::new(Kind::Grade, t, s, def.to_string()));
        self
    }
    fn text(mut self, key: &str, t: &str, def: &str) -> Self {
        let s = self.src(key, 'S');
        self.v.push(Opt::new(Kind::Text, t, s, def.to_string()));
        self
    }
    fn bind(mut self, desc: &'static str, t: &str) -> Self {
        let def = default_key(desc).to_string();
        self.v.push(Opt::new(Kind::Key, t, Src::Key(desc), def));
        self
    }
    /// Texto fixo (sem valor no cfg).
    fn info(mut self, t: &str, i: Info) -> Self {
        self.v.push(Opt::new(Kind::Info, t, Src::Info(i), String::new()));
        self
    }
    /// Descrições das escolhas da última opção (uma por escolha).
    fn choice_help(mut self, d: &[&str]) -> Self {
        if let Some(o) = self.v.last_mut() {
            debug_assert_eq!(o.choices.len(), d.len());
            o.choice_help = d.iter().map(|x| x.to_string()).collect();
        }
        self
    }
    /// Grupos do seletor da última opção (ver `Opt::choice_groups`).
    fn choice_groups(mut self, g: &[(&str, std::ops::Range<usize>)]) -> Self {
        if let Some(o) = self.v.last_mut() {
            debug_assert_eq!(g.iter().map(|(_, r)| r.len()).sum::<usize>(), o.choices.len());
            o.choice_groups = g.iter().map(|(n, r)| (n.to_string(), r.clone())).collect();
        }
        self
    }
    fn help(mut self, h: &str) -> Self {
        if let Some(o) = self.v.last_mut() {
            o.help = h.to_string();
        }
        self
    }
    /// `legacy`: propriedade de outra categoria; o tipo da linha diz o widget.
    #[allow(clippy::too_many_arguments)]
    fn legacy(mut self, cat: &str, key: &str, t: &str, ty: char, def: &str, min: f64, max: f64, step: f64) -> Self {
        let kind = match ty {
            'B' => Kind::Bool,
            'S' => Kind::Text,
            _ => Kind::Slider,
        };
        let mut o = Opt::new(kind, t, Src::Cfg { cat: cat.to_string(), key: key.to_string(), ty }, def.to_string());
        o.min = min;
        o.max = max;
        o.step = step;
        self.v.push(o);
        self
    }
    /// `textStyle`: aparência comum dos HUDs de texto.
    fn text_style(self, label: &str, formats: bool) -> Self {
        let mut m = self.header("Aparência").range_s("scale", "Tamanho", 1.0, 0.5, 3.0, 0.05, "x");
        m = m.choice("font", "Fonte", 0, &["Cliente", "Minecraft"]).flag("shadow", "Sombra no texto", true);
        if formats {
            m = m.choice("format", "Formato", 0, &["Rótulo: valor", "[Rótulo: valor]", "valor Rótulo", "Só o valor"]);
            m = m.text("label", "Texto do rótulo", label).help("Deixe vazio para esconder o rótulo");
        }
        m.color("labelColor", "Cor do rótulo", "FFB9B9C2")
            .color("valueColor", "Cor do valor", "FFFFFFFF")
            .flag("chroma", "Cor arco-íris (chroma)", false)
            .choice("align", "Alinhamento", 1, &["Esquerda", "Centro", "Direita"])
            .header("Fundo")
            .flag("background", "Mostrar fundo", true)
            .color("bgColor", "Cor do fundo", "6E000000")
            .flag("border", "Borda", false)
            .color("borderColor", "Cor da borda", "40FFFFFF")
            .range("radius", "Arredondamento", 3.0, 0.0, 10.0, 1.0)
            .range("padding", "Espaçamento interno", 4.0, 1.0, 12.0, 1.0)
    }
    fn keystrokes(self) -> Self {
        self.header("Aparência")
            .range_s("scale", "Tamanho", 1.0, 0.5, 3.0, 0.05, "x")
            .choice("font", "Fonte", 0, &["Cliente", "Minecraft"])
            .flag("shadow", "Sombra no texto", false)
            .range("key", "Tamanho da tecla", 26.0, 16.0, 40.0, 1.0)
            .range("gap", "Espaçamento", 3.0, 0.0, 8.0, 1.0)
            .range("radius", "Arredondamento", 3.0, 0.0, 10.0, 1.0)
            .header("Teclas")
            .flag("mouse", "Mostrar botões do mouse", true)
            .flag("cps", "CPS nos botões do mouse", true)
            .flag("space", "Mostrar espaço", true)
            .header("Cores")
            .flag("background", "Fundo nas teclas", true)
            .color("bgColor", "Fundo", "6E000000")
            .color("pressedColor", "Fundo pressionado", "DCFFFFFF")
            .color("textColor", "Texto", "FFFFFFFF")
            .color("pressedText", "Texto pressionado", "FF111111")
            .flag("chroma", "Texto arco-íris (chroma)", false)
            .range_s("fade", "Transição", 120.0, 0.0, 400.0, 10.0, " ms")
    }
    fn armor(self) -> Self {
        self.header("Aparência")
            .range_s("scale", "Tamanho", 1.0, 0.5, 3.0, 0.05, "x")
            .choice("font", "Fonte", 0, &["Cliente", "Minecraft"])
            .flag("shadow", "Sombra no texto", true)
            .choice("layout", "Layout", 0, &["Vertical", "Horizontal"])
            .choice("durability", "Durabilidade", 0, &["Porcentagem", "Valor", "Esconder"])
            .flag("held", "Incluir item na mão", true)
            .flag("colorize", "Cor pela durabilidade", true)
            .color("valueColor", "Cor do texto", "FFFFFFFF")
            .header("Fundo")
            .flag("background", "Mostrar fundo", false)
            .color("bgColor", "Cor do fundo", "6E000000")
            .flag("border", "Borda", false)
            .color("borderColor", "Cor da borda", "40FFFFFF")
            .range("radius", "Arredondamento", 3.0, 0.0, 10.0, 1.0)
            .range("padding", "Espaçamento interno", 4.0, 1.0, 12.0, 1.0)
    }
    fn items(self, general: bool) -> Self {
        let mut m = self.header("Itens");
        m = if general {
            m.flag("arrows", "Flechas", true).flag("pearls", "Pérolas", true).flag("gapples", "Maçãs douradas", true).flag("blocks", "Blocos", true).flag("tnt", "TNT", false).flag("potions", "Poções", false)
        } else {
            m.flag("iron", "Ferro", true).flag("gold", "Ouro", true).flag("diamond", "Diamante", true).flag("emerald", "Esmeralda", true)
        };
        m.flag("hideZero", "Esconder itens zerados", false)
            .header("Aparência")
            .range_s("scale", "Tamanho", 1.0, 0.5, 3.0, 0.05, "x")
            .choice("font", "Fonte", 0, &["Cliente", "Minecraft"])
            .flag("shadow", "Sombra no texto", true)
            .choice("layout", "Layout", 0, &["Vertical", "Horizontal"])
            .color("valueColor", "Cor do texto", "FFFFFFFF")
            .header("Fundo")
            .flag("background", "Mostrar fundo", true)
            .color("bgColor", "Cor do fundo", "6E000000")
            .flag("border", "Borda", false)
            .color("borderColor", "Cor da borda", "40FFFFFF")
            .range("radius", "Arredondamento", 3.0, 0.0, 10.0, 1.0)
            .range("padding", "Espaçamento interno", 4.0, 1.0, 12.0, 1.0)
    }
}

/// Teclas padrão dos `KeyBinding` do LzTweaks (códigos LWJGL).
pub fn default_key(desc: &str) -> i32 {
    match desc {
        "key.lztweaks.zoom" => 46,
        "key.lztweaks.config" => 54,
        "key.lztweaks.sprint" => 47,
        "key.lztweaks.mush" => 34,
        "key.lztweaks.rearview" => 49,
        "key.lztweaks.itemlock" => 38,
        "key.lztweaks.waypointAdd" => 48,
        "key.lztweaks.waypointNext" => 36,
        // Perspective Mod 3.0: o mesmo nome de keybind do mod Java (o options.txt dele vale aqui), F por padrão.
        "Toggle Perspective" => 33,
        _ => 0,
    }
}

const VANILLA_IDS: [&str; 7] = ["hotbar", "health", "food", "armor", "air", "xp", "boss"];
const VANILLA_NAMES: [&str; 7] = ["Hotbar", "Vida", "Fome", "Armadura", "Ar", "Experiência", "Barra de chefe"];

/// As opções de um módulo, como o `ClientModules.init` registra.
pub fn module_options(id: &str) -> Vec<Opt> {
    let b = B::new(id);
    let m = match id {
        "fps" => b.text_style("FPS", true),
        "cps" => b.text_style("CPS", true).header("CPS").choice("mode", "Mostrar", 1, &["Esquerdo", "Esquerdo | Direito", "Total"]),
        "keys" => b.keystrokes(),
        "coords" => b
            .text_style("XYZ", true)
            .header("Coordenadas")
            .choice("axes", "Mostrar coordenadas", 0, &["X, Y, Z", "Apenas Y"])
            .choice("layout", "Layout", 0, &["Uma linha", "Vertical"])
            .range("decimals", "Casas decimais", 0.0, 0.0, 2.0, 1.0)
            .flag("showDir", "Mostrar direção", true)
            .flag("showBiome", "Mostrar bioma", false),
        "direction" => b.text_style("Direção", true).header("Direção").choice("style", "Estilo", 2, &["Letra", "Graus", "Letra e graus"]),
        "ping" => b
            .text_style("Ping", true)
            .header("Ping")
            .flag("colorize", "Colorir pela latência", true)
            .flag("aboveHeads", "Mostrar o ping acima da cabeça dos jogadores", false)
            .flag("tab", "Mostrar o ping em ms no TAB", true)
            .flag("consultarServidor", "Perguntar pelo /ping onde o TAB não mostra (Mush)", true),
        "armor" => b.armor(),
        "held" => b.text_style("Item", true),
        "speed" => b
            .text_style("Velocidade", true)
            .header("Velocidade")
            .choice("unit", "Unidade", 0, &["blocos/s", "km/h"])
            .range("decimals", "Casas decimais", 1.0, 0.0, 2.0, 1.0),
        "clock" => b
            .text_style("Hora", true)
            .header("Relógio")
            .choice("hours", "Formato", 0, &["24 horas", "12 horas"])
            .flag("seconds", "Mostrar segundos", false)
            .flag("date", "Mostrar data", false),
        "memory" => b.text_style("RAM", true).header("Memória").choice("display", "Mostrar", 0, &["Usado / máximo", "Porcentagem"]),
        "server" => b.text_style("Servidor", true),
        "reach" => b
            .text_style("Alcance", true)
            .header("Alcance")
            .range("decimals", "Casas decimais", 2.0, 0.0, 3.0, 1.0)
            .range_s("reset", "Zerar após", 3.0, 1.0, 10.0, 1.0, " s"),
        "combo" => b.text_style("Combo", true).header("Combo").range_s("reset", "Zerar após", 2.0, 1.0, 10.0, 1.0, " s"),
        "saturation" => b.text_style("Saturação", true),
        "items" => b.items(true),
        "resources" => b.items(false),
        "pack" => b.text_style("Pack", true),
        "day" => b.text_style("Dia", true),
        "stopwatch" => b
            .text_style("Cronômetro", true)
            .header("Cronômetro")
            .bind("key.lztweaks.stopwatch", "Iniciar / pausar")
            .flag("tenths", "Mostrar décimos", true),
        "session" => b
            .text_style("Sessão", true)
            .header("Sessão")
            .flag("perServer", "Reiniciar ao entrar em um servidor", false),
        "sprint" => b
            .text_style("", false)
            .header("Controle")
            .bind("key.lztweaks.sprint", "Tecla")
            .flag("hud", "Mostrar status na tela", true)
            .text("sprintText", "Texto correndo", "Correndo (alternado)")
            .text("sneakText", "Texto agachado", "Agachado (alternado)"),
        "scoreboard" => b
            .header("Aparência")
            .range_s("scale", "Tamanho", 1.0, 0.5, 3.0, 0.05, "x")
            .choice("font", "Fonte", 1, &["Cliente", "Minecraft"])
            .flag("shadow", "Sombra no texto", false)
            .flag("title", "Mostrar título", true)
            .flag("numbers", "Mostrar números vermelhos", false)
            .color("numberColor", "Cor dos números", "FFFF5555")
            .header("Fundo")
            .flag("background", "Mostrar fundo", true)
            .legacy("lz_interface", GLASS_SIDEBAR, "Estilo vidro", 'B', "false", 0.0, 1.0, 1.0)
            .help("Precisa do Vidro líquido ligado (Configurações › Interface)")
            .color("bgColor", "Cor do fundo", "50000000")
            .color("titleColor", "Fundo do título", "60000000")
            .flag("border", "Borda", false)
            .color("borderColor", "Cor da borda", "40FFFFFF")
            .range("radius", "Arredondamento", 0.0, 0.0, 10.0, 1.0)
            .range("padding", "Espaçamento interno", 2.0, 0.0, 10.0, 1.0)
            .header("Visibilidade")
            .flag("hide", "Esconder o scoreboard", false)
            .help("Some com o placar mas o overlay do Mush continua lendo ele"),
        "potions" => b
            .legacy("pocoes", "escala", "Tamanho", 'D', "1.0", 0.5, 3.0, 0.05)
            .legacy("pocoes", "icones", "Ícones", 'B', "true", 0.0, 1.0, 1.0)
            .legacy("pocoes", "piscarNoFim", "Piscar no fim", 'B', "true", 0.0, 1.0, 1.0)
            .legacy("pocoes", "ladoDireito", "Ancorar à direita", 'B', "false", 0.0, 1.0, 1.0),
        "crosshair" => b
            .header("Formato")
            .choice("style", "Estilo", 0, &["Cruz", "Cruz + ponto", "Ponto", "Círculo", "T", "Desenho"])
            .grade("desenho", "Desenho", &crate::lzhud::Desenho::modelo(1).texto())
            .help("Estilo Desenho: toque ou arraste para pintar; começar num pixel aceso apaga")
            .range("pixel", "Tamanho do pixel (desenho)", 1.0, 1.0, 4.0, 1.0)
            .range("length", "Comprimento", 4.0, 1.0, 14.0, 1.0)
            .range("gap", "Espaçamento", 2.0, 0.0, 8.0, 1.0)
            .range("thickness", "Espessura", 1.0, 1.0, 4.0, 1.0)
            .header("Cores")
            .color("cor", "Cor", "FFFFFFFF")
            .flag("outline", "Contorno", true)
            .color("outlineColor", "Cor do contorno", "B4000000")
            .flag("dynamic", "Mudar cor ao mirar em jogador", false)
            .color("targetColor", "Cor no alvo", "FFFF5555")
            .header("Comportamento")
            .flag("third", "Mostrar em terceira pessoa", false)
            .flag("debug", "Mostrar com F3", false),
        "hitbox" => b
            .color("color", "Cor", "FFFFFFFF")
            .range("width", "Espessura", 1.5, 1.0, 4.0, 0.5)
            .flag("look", "Linha do olhar", true)
            .flag("players", "Somente jogadores", true)
            .range_s("distance", "Distância máxima", 32.0, 4.0, 64.0, 1.0, " blocos"),
        "particles" => b
            .range_s("crits", "Multiplicador de críticos", 2.0, 1.0, 10.0, 1.0, "x")
            .flag("sharp", "Sempre mostrar partícula de afiação", true),
        "hitcolor" => b.range_s("strength", "Intensidade", 30.0, 0.0, 100.0, 1.0, "%"),
        "itemlock" => b.bind("key.lztweaks.itemlock", "Travar ou destravar o slot selecionado"),
        "waypoints" => b
            .bind("key.lztweaks.waypointAdd", "Marcar posição atual")
            .bind("key.lztweaks.waypointNext", "Alternar marcador")
            .bind("key.lztweaks.waypointRemove", "Remover marcador ativo"),
        "blockoverlay" => b
            .color("color", "Cor da linha", "66000000")
            .range("width", "Espessura", 2.0, 1.0, 6.0, 0.5)
            .flag("fill", "Preencher", false)
            .color("fillColor", "Cor do preenchimento", "22FFFFFF"),
        "aura" => b
            .header("Aura")
            .choice("aura", "Estilo", crate::aura::PADRAO as i32, &crate::aura::ESTILOS)
            .choice_help(&crate::aura::DESCRICOES)
            .choice_groups(&crate::aura::GRUPOS)
            .choice("intensidade", "Intensidade", 1, &crate::aura::INTENSIDADES)
            .help("Cada aura reage a parado, andar, correr, pular, agachar e aterrissar; em primeira pessoa fica abaixo da cintura")
            .header("Cor")
            .choice("cor", "Cor", 0, &crate::aura::CORES)
            .color("corPersonalizada", "Cor personalizada", &format!("{:08X}", crate::aura::COR_PERSONALIZADA_PADRAO))
            .header("Movimento")
            .range_s("giro", "Velocidade da animação", 1.0, crate::aura::GIRO_MIN, crate::aura::GIRO_MAX, crate::aura::GIRO_PASSO, "x"),
        "pet" => b
            .header("Pet")
            .choice("pet", "Bichinho", 0, crate::pets::NOMES)
            .choice_help(crate::pets::DESCRICOES)
            .help("Segue você como um lobo: fica parado e só vem quando você se afasta. Reage a pular, agachar e ao clique nele")
            .flag("particulas", "Partículas", true)
            .choice("transparencia", "Transparência pontilhada", 0, crate::pets::TRANSPARENCIAS)
            .help("Dithering: o pet some aos pontinhos em vez de tapar a visão. Perto da câmera: só a menos de 2 blocos do olho. Sempre: fica meio transparente o tempo todo")
            .flag("clique", "Clicar no pet com a mão vazia", true)
            .help("O clique só vale com a mão vazia e a mira fora de qualquer jogador; na Caixa de Som, abre o painel de música"),
        "trilha" => b
            .header("Trilha")
            .choice("trilha", "Estilo", 0, &crate::aura::trilha::NOMES)
            .choice_help(&crate::aura::trilha::DESCRICOES)
            .choice("intensidade", "Intensidade", 1, &crate::aura::INTENSIDADES)
            .help("Mais densa e mais longa no Forte; parado não deixa rastro")
            .header("Cor")
            .choice("cor", "Cor", 0, &crate::aura::CORES)
            .color("corPersonalizada", "Cor personalizada", &format!("{:08X}", crate::aura::COR_PERSONALIZADA_PADRAO)),
        "explosoes" => b
            .header("Efeito")
            .choice("estilo", "Estilo", 0, &crate::explosao::ESTILOS)
            .choice_help(&crate::explosao::DESCRICOES)
            .choice("intensidade", "Intensidade", 1, &crate::explosao::INTENSIDADES)
            .help("Mais partículas no Exagerada; com o FPS baixo a quantidade cai sozinha")
            .choice("cor", "Cor", 0, &crate::explosao::CORES)
            .range_s("tamanho", "Tamanho", 1.0, crate::explosao::ESCALA_MIN, crate::explosao::ESCALA_MAX, crate::explosao::ESCALA_PASSO, "x")
            .range_s("duracao", "Duração", 1.0, crate::explosao::ESCALA_MIN, crate::explosao::ESCALA_MAX, crate::explosao::ESCALA_PASSO, "x")
            .header("Quando")
            .flag("fireball", "Na fireball", true)
            .flag("tnt", "Na TNT", true)
            .header("Comportamento")
            .flag("tremor", "Tremor de câmera", false)
            .help("Só a imagem treme: a mira e o movimento não mudam")
            .flag("vanilla", "Manter as partículas vanilla", false)
            .help("Desligado, o efeito substitui a fumaça e a explosão do Minecraft"),
        "buraconegro" => b
            .header("Efeito")
            .choice("intensidade", "Intensidade", 1, &crate::buraco_negro::INTENSIDADES)
            .help("Mais brilhos e um buraco maior no Exagerada")
            .choice("cor", "Cor", 0, &crate::buraco_negro::CORES)
            .range_s("tamanho", "Tamanho", 1.0, crate::buraco_negro::ESCALA_MIN, crate::buraco_negro::ESCALA_MAX, crate::buraco_negro::ESCALA_PASSO, "x")
            .range_s("duracao", "Duração", 1.0, crate::buraco_negro::ESCALA_MIN, crate::buraco_negro::ESCALA_MAX, crate::buraco_negro::ESCALA_PASSO, "x")
            .flag("distorcao", "Distorcer o espaço", true)
            .help("Entorta a imagem em volta do buraco; desligado, fica só o brilho (mais leve em GPU fraca)")
            .header("Quando")
            .flag("mobs", "Também nos mobs", false)
            .help("Desligado, só jogadores que você matou viram buraco negro"),
        "abates" => b
            .header("Efeito")
            .choice("estilo", "Estilo", 0, &crate::abate::ESTILOS)
            .choice_help(&crate::abate::DESCRICOES)
            .choice("intensidade", "Intensidade", 1, &crate::abate::INTENSIDADES)
            .help("Mais cacos e grãos no Exagerada")
            .range_s("tamanho", "Tamanho", 1.0, crate::abate::ESCALA_MIN, crate::abate::ESCALA_MAX, crate::abate::ESCALA_PASSO, "x")
            .range_s("duracao", "Duração", 1.0, crate::abate::ESCALA_MIN, crate::abate::ESCALA_MAX, crate::abate::ESCALA_PASSO, "x")
            .header("Quando")
            .flag("mobs", "Também em mobs", false)
            .help("Só conta abate seu: a vítima morre até 5 s depois do seu último golpe nela"),
        "ownnametag" => b
            .range_s("scale", "Tamanho", 1.0, 0.5, 2.0, 0.05, "x")
            .flag("background", "Fundo", true)
            .color("bgColor", "Cor do fundo", "40000000")
            .flag("shadow", "Sombra no texto", false)
            .flag("through", "Visível através de blocos", true)
            .flag("fixed", "Mesmo tamanho a qualquer distância", false),
        "rearview" => b
            .header("Visão")
            .bind("key.lztweaks.rearview", "Mostrar / esconder")
            .range_s("fov", "Campo de visão", 70.0, 40.0, 110.0, 1.0, "°")
            .range_s("pitch", "Inclinação", 0.0, -30.0, 30.0, 1.0, "°")
            .flag("mirror", "Espelhar (como um retrovisor)", true)
            .header("Rastreio")
            .flag("trackPlayers", "Acompanhar jogadores ao redor", false)
            .help("A câmera acompanha jogadores em qualquer direção e altura; NPCs sem perfil real são ignorados")
            .range_s("trackDistance", "Alcance horizontal", 32.0, 4.0, 128.0, 1.0, " blocos")
            .header("Tamanho")
            .range_s("scale", "Tamanho", 1.0, 0.5, 3.0, 0.05, "x")
            .range("width", "Largura", 180.0, 80.0, 420.0, 10.0)
            .range_s("ratio", "Proporção", 3.0, 1.2, 5.0, 0.1, ":1")
            .header("Desempenho")
            .range_s("quality", "Resolução", 100.0, 25.0, 100.0, 5.0, "%")
            .range_s("every", "Atualizar a cada", 1.0, 1.0, 4.0, 1.0, " quadro(s)")
            .help("1 = todo quadro (suave). Cada atualização desenha o mundo de novo, então custa FPS.")
            .header("Borda")
            .flag("border", "Borda", true)
            .color("borderColor", "Cor da borda", "C0000000")
            .range("radius", "Arredondamento", 3.0, 0.0, 10.0, 1.0),
        "nametags" => b
            .range_s("scale", "Tamanho", 1.0, 0.5, 2.5, 0.05, "x")
            .flag("fixed", "Mesmo tamanho a qualquer distância", false)
            .flag("background", "Fundo", true)
            .color("bgColor", "Cor do fundo", "40000000")
            .flag("shadow", "Sombra no texto", false)
            .flag("through", "Visível através de blocos", true),
        "animacoes" => b
            .header("Estilo (OverflowAnimations)")
            .choice("equip", "Troca de item", 0, &crate::lzmods::Animacoes::EQUIP)
            .help("1.7 re-equipa ao trocar de slot; 1.8 só quando a pilha muda")
            .choice("agachar", "Agachar", 0, &crate::lzmods::Animacoes::AGACHAR)
            .help("1.7: a câmera desce na hora e sobe suave, e o corpo agachado não desce 0,2")
            .flag("balancoAgachado", "Balanço da câmera agachado (1.21.2)", true)
            .header("Old Animations (1.7)")
            .flag("blockhit", "Blockhit", true)
            .help("O soco continua com a espada defendendo, comendo, bebendo e no arco")
            .flag("socoUsando", "Soco durante o uso", true)
            .help("Segurar o ataque usando um item balança a mão (só a animação, nada vai ao servidor)")
            .flag("itens17", "Posição dos itens 1.7", true)
            .help("Espada, ferramentas, vara e itens planos na mão como no 1.7, em 1ª e 3ª pessoa, e a defesa da 3ª pessoa")
            .flag("arco17", "Arco 1.7", true)
            .flag("vidaSemPiscar", "Corações sem piscar", false),
        "labelbg" => b
            .header("Jogadores")
            .flag("players", "Mostrar fundo", true)
            .help("Vale também com os módulos Nametags e Meu nick em 3ª pessoa ligados")
            .range_s("playersOpacity", "Opacidade do fundo", LABEL_BG_OPACITY, 0.0, 100.0, 5.0, "%")
            .help("25% é o fundo do Minecraft")
            .header("Hologramas e outras entidades")
            .flag("holograms", "Mostrar fundo", true)
            .range_s("hologramsOpacity", "Opacidade do fundo", LABEL_BG_OPACITY, 0.0, 100.0, 5.0, "%")
            .help("Armor stands com nome (hologramas dos servidores), mobs com nome e itens"),
        "blur" => b
            .range("radius", "Intensidade", 8.0, 1.0, 20.0, 1.0)
            .range_s("fade", "Transição", 200.0, 0.0, 1000.0, 50.0, " ms")
            .header("Onde desfocar")
            .flag("inventory", "Inventário e baús", true)
            .flag("pause", "Menu de pausa", true)
            .flag("client", "Menus do Lz Client", true)
            .flag("chat", "Chat", false)
            .flag("other", "Outras telas", true),
        "fullbright" => b.range("level", "Brilho", 10.0, 1.0, 15.0, 1.0),
        "fog" => b
            .flag("water", "Sem névoa na água", true)
            .flag("lava", "Sem névoa na lava", true)
            .flag("distance", "Sem névoa de distância", false),
        "overlays" => b
            .flag("pumpkin", "Esconder abóbora", true)
            .flag("fire", "Esconder fogo", true)
            .flag("water", "Esconder água", false)
            .flag("block", "Esconder bloco sufocando", true),
        "vanillahud" => {
            // Uma seção por peça da HUD do Minecraft: esconder, tamanho e, nas estatísticas, o estilo e o contador. A
            // posição de cada uma é no Editar HUD (arrastar; "Restaurar padrão" volta todas ao lugar).
            let mut v = b.header("Posição").info("Mover", Info::Fixed("Arraste cada peça no Editar HUD (botão abaixo)"));
            for i in 0..VANILLA_IDS.len() {
                let id = VANILLA_IDS[i];
                v = v.header(VANILLA_NAMES[i]).flag(id, "Esconder", false).range_s(&format!("{id}Scale"), "Tamanho", 1.0, 0.5, 3.0, 0.05, "x");
                if crate::lzcfg::STAT_PIECES.contains(&i) {
                    v = v
                        .choice(&format!("{id}Style"), "Estilo", 0, &crate::lzcfg::STAT_STYLES)
                        .help("Minecraft: os ícones de sempre. Número: um ícone e o valor. Barra: preenchida, com o valor dentro.")
                        .flag(&format!("{id}Counter"), "Contador ao lado", false)
                        .help("O valor em número ao lado dos ícones (no estilo Minecraft)");
                }
            }
            v
        }
        "titulos" => {
            // Título, subtítulo e action bar: a posição é no Editar HUD (arrastar; a roda muda o tamanho).
            let mut v = b.header("Posição").info("Mover", Info::Fixed("Arraste cada texto no Editar HUD (botão abaixo)"));
            for i in 0..crate::lzcfg::TITULO_IDS.len() {
                let id = crate::lzcfg::TITULO_IDS[i];
                v = v
                    .header(crate::lzcfg::TITULO_NAMES[i])
                    .flag(id, "Esconder", false)
                    .range_s(&format!("{id}Scale"), "Tamanho", 1.0, 0.5, 3.0, 0.05, "x")
                    .flag(&format!("{id}Sombra"), "Sombra", crate::lzcfg::TITULO_SOMBRA[i])
                    .flag(&format!("{id}Fundo"), "Fundo escuro", false);
            }
            v
        }
        "zoom" => b
            .bind("key.lztweaks.zoom", "Tecla")
            .legacy("zoom", "nivel", "Aproximação", 'D', "4.0", 1.5, 30.0, 0.5)
            .legacy("zoom", "suave", "Transição suave", 'B', "true", 0.0, 1.0, 1.0)
            .legacy("zoom", "velocidade", "Velocidade", 'D', "8.0", 1.0, 40.0, 1.0)
            .legacy("zoom", "rodaAjusta", "Ajustar pela roda", 'B', "true", 0.0, 1.0, 1.0)
            .legacy("zoom", "cameraCinematica", "Câmera cinematográfica", 'B', "false", 0.0, 1.0, 1.0)
            .legacy("zoom", "sensibilidade", "Sensibilidade", 'D', "0.6", 0.1, 1.0, 0.05),
        "perspective" => b
            .bind("Toggle Perspective", "Olhar em volta")
            .flag("segurar", "Segurar a tecla (soltar volta a câmera)", false)
            .help("Desligado: aperta uma vez para soltar a câmera e outra para voltar"),
        "perspectivefov" => b.range_s("step", "Graus por passo", 5.0, 1.0, 15.0, 1.0, "°").flag("smooth", "Transição suave", true),
        "chat" => b
            .legacy("chat", "suave", "Animação suave", 'B', "true", 0.0, 1.0, 1.0)
            .legacy("chat", "duracaoAnimacaoMs", "Duração da animação (ms)", 'I', "180", 30.0, 1000.0, 10.0)
            .legacy("chat", "fundo", "Fundo", 'B', "true", 0.0, 1.0, 1.0)
            .legacy("chat", "opacidadeFundo", "Opacidade do fundo", 'D', "0.5", 0.0, 1.0, 0.05)
            .legacy("chat", "corFundo", "Cor do fundo (hex)", 'S', "000000", 0.0, 0.0, 1.0)
            .legacy("chat", "horario", "Mostrar horário", 'B', "false", 0.0, 1.0, 1.0)
            .legacy("chat", "agruparRepetidas", "Agrupar repetidas", 'B', "true", 0.0, 1.0, 1.0)
            .legacy("chat", "sombraTexto", "Sombra do texto", 'B', "true", 0.0, 1.0, 1.0)
            .legacy("chat", "nuncaSumir", "Sempre visível", 'B', "false", 0.0, 1.0, 1.0)
            .legacy("chat", "segundosVisivel", "Tempo visível (s)", 'I', "10", 1.0, 120.0, 1.0),
        "time" => b.range_s("hour", "Hora", 12.0, 0.0, 23.5, 0.5, "h"),
        "sneak" => b.bind("key.lztweaks.sneak", "Tecla"),
        "mush" => b
            .header("Ativação")
            .bind("key.lztweaks.mush", "Tecla do overlay")
            .bind("key.lztweaks.mushbusca", "Tecla da busca (abre direto)")
            .help("Com o overlay na tela, Enter abre a busca de jogador")
            .choice("mode", "Modo", 0, &["Segurar", "Alternar"])
            .flag("onlyBedwars", "Só em partidas (minigame reconhecido no placar)", true)
            .flag("onlyMush", "Só no servidor Mush", true)
            .header("Conteúdo (disfarçados no topo, depois a 1ª coluna decrescente)")
            .flag("self", "Mostrar você na lista", true)
            .flag("realAbove", "Mostrar o nick real de quem usa fake acima da cabeça", true)
            .flag("finals", "Coluna de finais / vitórias", true)
            .flag("ws", "Coluna de winstreak", true)
            .flag("prefetch", "Pré-carregar stats na partida", true)
            .header("Aparência")
            .range_s("scale", "Tamanho", 1.0, 0.6, 1.6, 0.05, "x")
            .range("opacity", "Opacidade do fundo", 0.88, 0.3, 1.0, 0.02),
        "autogg" => b
            .text("message", "Mensagem", "gg")
            .text("triggers", "Frases de fim de jogo", "venceu,vencedor,vitória,fim de jogo,winner")
            .help("Separe por vírgula. Qualquer mensagem do chat com uma delas dispara o gg.")
            .range_s("delay", "Atraso", 700.0, 0.0, 5000.0, 100.0, " ms"),
        "autotext" => {
            const DESCS: [&str; 6] = ["key.lztweaks.autotext1", "key.lztweaks.autotext2", "key.lztweaks.autotext3", "key.lztweaks.autotext4", "key.lztweaks.autotext5", "key.lztweaks.autotext6"];
            let defaults = ["gg", "/l", "/party accept", "", "", ""];
            let mut a = b;
            for i in 0..6 {
                a = a.header(&format!("Atalho {}", i + 1)).bind(DESCS[i], "Tecla").text(&format!("text{i}"), "Mensagem ou comando", defaults[i]);
            }
            a.header("Proteção").range_s("cooldown", "Intervalo mínimo entre envios", 1000.0, 250.0, 5000.0, 250.0, " ms")
        }
        "nickhider" => b.text("name", "Nome exibido", "Voce"),
        "chatpersistente" => b
            .flag(crate::chat_persist::KEY_DRAFT, "Guardar o texto não enviado", true)
            .help("Esc, morte ou troca de mundo: o texto volta ao abrir o chat (some ao fechar o jogo)")
            .flag(crate::chat_persist::KEY_KEEP_OPEN, "Não fechar o chat ao morrer ou trocar de mundo", true)
            .help("O chat fica aberto; a tela de morte aparece quando você fechar ou enviar"),
        _ => b,
    };
    m.v
}

/// Os padrões das propriedades da categoria `mod_<id>` que o "Restaurar padrão" volta (`setToDefault`):
/// as opções, o tamanho e o fundo dos HUDs e as posições das peças da HUD do Minecraft.
pub fn module_defaults(id: &str, hud: bool) -> Vec<(String, char, String)> {
    let cat = format!("mod_{id}");
    let mut out: Vec<(String, char, String)> = Vec::new();
    for o in module_options(id) {
        if let Src::Cfg { cat: c, key, ty } = &o.src {
            if *c == cat {
                out.push((key.clone(), *ty, o.def.clone()));
            }
        }
    }
    if hud {
        for (k, ty, v) in [("scale", 'D', "1.0"), ("background", 'B', "true")] {
            if !out.iter().any(|(key, _, _)| key == k) {
                out.push((k.to_string(), ty, v.to_string()));
            }
        }
    }
    if id == "vanillahud" {
        for v in VANILLA_IDS {
            out.push((format!("{v}X"), 'I', "0".into()));
            out.push((format!("{v}Y"), 'I', "0".into()));
        }
    }
    if id == "titulos" {
        for v in crate::lzcfg::TITULO_IDS {
            out.push((format!("{v}X"), 'I', "0".into()));
            out.push((format!("{v}Y"), 'I', "0".into()));
        }
    }
    out
}

fn ui(key: &str) -> Src {
    Src::Cfg { cat: "lz_interface".into(), key: key.into(), ty: 'I' }
}

fn perf(key: &str, ty: char) -> Src {
    Src::Cfg { cat: "lz_desempenho".into(), key: key.into(), ty }
}

fn header(t: &str) -> Opt {
    Opt::new(Kind::Header, t, Src::None, String::new())
}

fn toggle(t: &str, src: Src, def: bool) -> Opt {
    Opt::new(Kind::Bool, t, src, def.to_string())
}

fn slider(t: &str, src: Src, def: f64, min: f64, max: f64, step: f64, suffix: &str) -> Opt {
    let mut o = Opt::new(Kind::Slider, t, src, (def as i64).to_string());
    o.min = min;
    o.max = max;
    o.step = step;
    o.suffix = suffix.to_string();
    o
}

fn choice(t: &str, src: Src, def: i32, labels: &[&str]) -> Opt {
    let mut o = Opt::new(Kind::Choice, t, src, def.to_string());
    o.choices = labels.iter().map(|l| l.to_string()).collect();
    o.max = labels.len() as f64 - 1.0;
    o
}

fn info(t: &str, i: Info) -> Opt {
    Opt::new(Kind::Info, t, Src::Info(i), String::new())
}

fn buttons(t: &str, b: Buttons, labels: &[&str]) -> Opt {
    let mut o = Opt::new(Kind::Buttons, t, Src::Buttons(b), String::new());
    o.choices = labels.iter().map(|l| l.to_string()).collect();
    o
}

fn with_help(mut o: Opt, h: &str) -> Opt {
    o.help = h.to_string();
    o
}

/// `Performance.interfaceOptions`: movimento e o vidro (o tema é um só, o Vidro).
pub fn interface_options() -> Vec<Opt> {
    let b = |key: &str| Src::Cfg { cat: "lz_interface".into(), key: key.into(), ty: 'B' };
    let anim = with_help(toggle("Animações da interface", b("animacoes"), true), "Hover em 120 ms e abertura das telas em 180 ms.");
    let vidro = with_help(toggle("Vidro líquido", b("vidro"), true), "Menu e HUDs de vidro (Liquid Glass Studio). Desligado, as mesmas cores ficam sólidas.");
    let pct = |t: &str, key: &str, help: &str| with_help(slider(t, ui(key), 100.0, 0.0, 200.0, 10.0, "%"), help);
    vec![
        header("Movimento"),
        anim,
        header("Vidro líquido"),
        vidro,
        pct("Espessura da borda", "vidroEspessura", "Largura da faixa curva da borda, onde o fundo entorta."),
        pct("Refração", "vidroRefracao", "Quanto a borda puxa o fundo, como uma lente."),
        pct("Desfoque", "vidroDesfoque", "Quanto o fundo atrás do vidro fica borrado."),
        pct("Brilho da borda", "vidroBrilho", "Reflexo de luz (fresnel e glare) na borda."),
        header("Vidro no jogo"),
        with_help(toggle("Lista do TAB de vidro", b(GLASS_TAB), false), "Desligado: o fundo preto do Minecraft."),
        with_help(toggle("Placar lateral de vidro", b(GLASS_SIDEBAR), false), "Desligado: a cor de fundo do módulo Scoreboard."),
        info("Desfoque do mundo", Info::Fixed("Configure no módulo Blur (categoria Visual).")),
    ]
}

/// Opacidade do fundo das nametags do `renderLivingLabel` (0x40 de 0xFF), em %.
pub const LABEL_BG_OPACITY: f64 = 25.0;

/// Chaves de `lz_interface` do vidro na lista do TAB e no placar lateral (padrão desligado, como o Java).
pub const GLASS_TAB: &str = "vidroTab";
pub const GLASS_SIDEBAR: &str = "vidroPlacar";

/// "Céu completo (textura no void)" no lztweaks.cfg: `lz_interface` porque o `Configuration` do Forge do LzTweaks
/// Java guarda as chaves que não conhece (como `vidroTab`) e não toca no optionsof.txt do OptiFine. Padrão ligado.
pub const FULL_SKY_CAT: &str = "lz_interface";
pub const FULL_SKY_KEY: &str = "ceuCompleto";

/// `Performance.performanceOptions` sem OptiFine (o mine-rs não tem).
pub fn performance_options() -> Vec<Opt> {
    let g = Src::Game;
    vec![
        header("Predefinições"),
        with_help(
            buttons("Aplicar", Buttons::Presets, &["Máximo FPS", "Equilibrado", "Qualidade"]),
            "Máximo FPS: 4 chunks, gráficos rápidos, sem nuvens/sombras/mipmap. Não esconde entidades nem baús.",
        ),
        header("Medir"),
        buttons("Benchmark de 15 s", Buttons::Benchmark, &["Medir FPS"]),
        info("Resultado", Info::Bench),
        header("Minecraft"),
        slider("Distância de renderização", g(GameOpt::RenderDistance), 8.0, 2.0, 16.0, 1.0, " chunks"),
        with_help(slider("Limite de FPS", g(GameOpt::MaxFps), 120.0, 10.0, 260.0, 10.0, ""), "260 = ilimitado."),
        toggle("VSync", g(GameOpt::VSync), false),
        choice("Gráficos", g(GameOpt::Graphics), 1, &["Rápidos", "Bonitos"]),
        choice("Iluminação suave", g(GameOpt::Ao), 2, &["Desligada", "Mínima", "Máxima"]),
        choice("Nuvens", g(GameOpt::Clouds), 2, &["Desligadas", "Rápidas", "Bonitas"]),
        choice("Partículas", g(GameOpt::Particles), 0, &["Todas", "Reduzidas", "Mínimas"]),
        toggle("Sombras de entidades", g(GameOpt::Shadows), true),
        choice("Mipmap", g(GameOpt::Mipmap), 4, &["0", "1", "2", "3", "4"]),
        toggle("VBOs", g(GameOpt::Vbo), true),
        toggle("Balanço da câmera", g(GameOpt::Bobbing), true),
        header("Otimizações sem perda visual"),
        with_help(toggle("Culling por oclusão", perf("cullingOclusao", 'B'), true), "Pula modelos em seções ocultas. Colisões e movimento continuam normais."),
        with_help(toggle("Pular partículas fora da visão", perf("cullingParticulas", 'B'), true), "Partículas atrás de você não são enviadas para a placa de vídeo."),
        with_help(toggle("Incluir baús, placas e cabeças no culling", perf("cullingTiles", 'B'), false), "Desligado por padrão."),
        with_help(toggle("Incluir jogadores no culling", perf("cullingJogadores", 'B'), false), "Mais FPS com muita gente, mas nomes atrás de paredes somem."),
        with_help(toggle("Sem checagem de erros do OpenGL", perf("semChecagemGl", 'B'), true), "Opção compartilhada com o Forge. O cliente Rust usa wgpu."),
        header("Lz Client"),
        with_help(slider("Distância de baús/placas/cabeças", perf("distanciaTileEntities", 'I'), 64.0, 8.0, 64.0, 4.0, " blocos"), "64 = distância normal do Minecraft."),
        with_help(slider("Distância de entidades", perf("distanciaEntidades", 'I'), 128.0, 8.0, 128.0, 4.0, " blocos"), "Jogadores e mobs mais longe não são desenhados. 128 = sem limite."),
        toggle("Ocultar armor stands (hologramas)", perf("ocultarArmorStands", 'B'), false),
        toggle("Ocultar nomes a mais de 24 blocos", perf("ocultarNomesDistantes", 'B'), false),
        toggle("Limitar FPS com a janela sem foco", perf("limitarSemFoco", 'B'), true),
        slider("FPS sem foco", perf("fpsSemFoco", 'I'), 30.0, 5.0, 120.0, 5.0, ""),
        with_help(slider("FPS nos menus", perf("fpsMenus", 'I'), 144.0, 30.0, 260.0, 10.0, ""), "O Minecraft trava os menus em 30 FPS; aqui o limite é seu."),
        slider("Atualização dos HUDs", perf("atualizacaoHudMs", 'I'), 100.0, 16.0, 1000.0, 4.0, " ms"),
        header("OptiFine"),
        info("Opções de vídeo", Info::Fixed("Céu, névoa, nuvens e animações nas abas Detalhes e Animações (gravam no optionsof.txt).")),
        header("Memória"),
        info("Uso", Info::Memory),
    ]
}

fn of(key: &'static str, vals: &'static [&'static str]) -> Src {
    Src::Of(crate::optionsof::OfOpt { key, vals })
}

/// Liga/desliga do OptiFine `true`/`false` (padrão ligado).
fn of_bool(t: &str, key: &'static str) -> Opt {
    toggle(t, of(key, &["false", "true"]), true)
}

/// Rápido/Bonito/Desligado do OptiFine (`1`/`2`/`3`, ou `0` = Padrão) como liga/desliga: o client desenha um modo
/// só; ligar volta ao `on` sem trocar a variante que o arquivo já tinha.
fn of_onoff(t: &str, key: &'static str, vals: &'static [&'static str]) -> Opt {
    toggle(t, of(key, vals), true)
}

/// `GuiDetailSettingsOF` + `GuiQualitySettingsOF` + `GuiOtherSettingsOF` do OptiFine HD_U_M5, só com o que o client
/// aplica (a lista completa e o que falta estão em docs/noite4/opcoes/AUDITORIA.md). Grava no optionsof.txt, menos o
/// Céu completo (só do cliente Rust, no lztweaks.cfg).
pub fn detail_options() -> Vec<Opt> {
    vec![
        header("Céu"),
        of_bool("Céu", "ofSky"),
        of_bool("Estrelas", "ofStars"),
        of_bool("Sol e Lua", "ofSunMoon"),
        with_help(of_bool("Céu personalizado", "ofCustomSky"), "O céu do pacote de recursos (pasta sky). Desligado: o céu do Minecraft."),
        with_help(
            toggle("Céu completo (textura no void)", Src::Cfg { cat: FULL_SKY_CAT.into(), key: FULL_SKY_KEY.into(), ty: 'B' }, true),
            "O céu do pacote também embaixo do horizonte, sem o chão escuro nem a caixa preta do vazio. Desligado: igual ao OptiFine.",
        ),
        header("Mundo"),
        with_help(
            choice("Nuvens", of("ofClouds", &["0", "1", "2", "3"]), 0, &["Padrão", "Rápidas", "Bonitas", "Desligadas"]),
            "Padrão: a opção Nuvens do Minecraft.",
        ),
        with_help(
            choice("Árvores", of("ofTrees", &["0", "1", "2", "4"]), 0, &["Padrão", "Rápidas", "Bonitas", "Inteligentes"]),
            "Rápidas: folhas opacas. Inteligentes: bonitas por fora, sem o miolo da copa (mais FPS). Padrão: segue os Gráficos.",
        ),
        with_help(of_onoff("Chuva e neve", "ofRain", &["3", "0"]), "Desligado: não desenha a chuva nem a neve."),
        with_help(of_bool("Clima", "ofWeather"), "Desligado: sem chuva nem trovão no mundo (o céu não escurece)."),
        with_help(of_onoff("Névoa", "ofFogType", &["3", "1"]), "Névoa de distância. A da água e da lava fica no módulo Névoa."),
        header("Tela"),
        with_help(choice("Vinheta", of("ofVignette", &["0", "1", "2"]), 0, &["Padrão", "Desligada", "Ligada"]), "Escurecimento nos cantos. Padrão: só com gráficos bonitos."),
        with_help(of_bool("Visão dinâmica", "ofDynamicFov"), "O campo de visão muda ao correr, com velocidade e ao puxar o arco."),
        with_help(toggle("Nome do item na mão", Src::Game(GameOpt::HeldTooltips), true), "Aparece acima da hotbar ao trocar de slot."),
        with_help(toggle("Descrições avançadas", Src::Game(GameOpt::AdvancedTooltips), false), "ID e durabilidade na descrição dos itens (o mesmo do F3+H)."),
        header("Pacote de recursos"),
        with_help(of_onoff("Texturas ligadas", "ofConnectedTextures", &["3", "2"]), "Vidro e estantes ligados (CTM do pacote). Mudar recarrega os recursos."),
    ]
}

/// `GuiAnimationSettingsOF` do OptiFine HD_U_M5: texturas animadas e partículas (`RenderGlobal.spawnEntityFX`).
pub fn animation_options() -> Vec<Opt> {
    vec![
        header("Texturas"),
        with_help(of_onoff("Água animada", "ofAnimatedWater", &["2", "0"]), "Desligada: a água para no quadro atual."),
        of_onoff("Lava animada", "ofAnimatedLava", &["2", "0"]),
        of_bool("Fogo animado", "ofAnimatedFire"),
        of_bool("Portal animado", "ofAnimatedPortal"),
        with_help(of_bool("Terreno animado", "ofAnimatedTerrain"), "Os outros blocos animados (lanterna do mar, prismarinho, bloco de comando)."),
        header("Partículas"),
        with_help(of_bool("Explosão animada", "ofAnimatedExplosion"), "Fumaça e clarão das explosões."),
        with_help(of_bool("Chama animada", "ofAnimatedFlame"), "Chamas das tochas, fornalhas e spawners."),
        with_help(of_bool("Fumaça animada", "ofAnimatedSmoke"), "Fumaça das tochas, da lava e do fogo."),
        with_help(of_bool("Redstone animada", "ofAnimatedRedstone"), "Partículas da redstone e das tochas de redstone."),
        with_help(of_bool("Partículas de poção", "ofPotionParticles"), "Redemoinhos dos efeitos de poção e das poções jogadas."),
        of_bool("Partículas de portal", "ofPortalParticles"),
        with_help(of_bool("Partículas de água", "ofWaterParticles"), "Pontinhos que flutuam dentro da água."),
        with_help(of_bool("Partículas do vazio", "ofVoidParticles"), "Pontinhos perto da camada de bedrock."),
        with_help(of_bool("Gotas de água e lava", "ofDrippingWaterLava"), "Gotas que pingam embaixo de blocos com água ou lava."),
        with_help(of_bool("Respingos de chuva", "ofRainSplash"), "Gotas da chuva no chão, fumaça na lava e o som da chuva."),
    ]
}

/// `SettingsScreen.about`.
pub fn about_options() -> Vec<Opt> {
    vec![
        header("Lz Client"),
        info("Versão", Info::Fixed("2.0 para Minecraft 1.8.9 (mine-rs)")),
        info("Módulos", Info::Modules),
        info("Abrir menu", Info::Fixed("RSHIFT (muda em Teclas)")),
        header("Atalhos do Minecraft"),
        buttons("Abrir", Buttons::Shortcuts, &["Opções do jogo", "Teclas"]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opcoes_dos_modulos() {
        let fps = module_options("fps");
        assert!(fps.iter().any(|o| o.title == "Texto do rótulo" && o.def == "FPS"));
        let scale = fps.iter().find(|o| o.title == "Tamanho").unwrap();
        assert_eq!(scale.src, Src::Cfg { cat: "mod_fps".into(), key: "scale".into(), ty: 'D' });
        assert_eq!(scale.display(1.05), "1,05x");
        assert_eq!(module_options("autotext").iter().filter(|o| o.kind == Kind::Key).count(), 6);
        assert!(module_options("hurtcam").is_empty());
        let d = module_defaults("ping", true);
        assert!(d.iter().any(|(k, t, v)| k == "padding" && *t == 'I' && v == "4"));
        assert_eq!(fmt_double(1.0), "1.0");
        assert_eq!(fmt_double(0.05), "0.05");
    }

    #[test]
    fn interface_sem_tema_e_com_o_vidro_no_jogo() {
        let o = interface_options();
        assert!(!o.iter().any(|o| matches!(&o.src, Src::Cfg { key, .. } if key == "tema")), "o tema saiu (um só)");
        for k in [GLASS_TAB, GLASS_SIDEBAR] {
            let opt = o.iter().find(|o| matches!(&o.src, Src::Cfg { cat, key, .. } if cat == "lz_interface" && key == k)).expect(k);
            assert_eq!((opt.kind, opt.def.as_str()), (Kind::Bool, "false"), "{k}: padrão como o Java");
        }
        // O placar também liga o vidro pela tela do módulo (a mesma chave).
        assert!(module_options("scoreboard").iter().any(|o| matches!(&o.src, Src::Cfg { cat, key, .. } if cat == "lz_interface" && key == GLASS_SIDEBAR)));
        // O Mush Overlay também é só vidro (ramo noite/mush): sem o "Estilo" Clássico/Grafite.
        assert!(!module_options("mush").iter().any(|o| matches!(&o.src, Src::Cfg { key, .. } if key == "style")));
    }

    #[test]
    fn fundo_dos_nomes_padrao_do_minecraft() {
        let o = module_options("labelbg");
        let def = |k: &str| o.iter().find(|o| matches!(&o.src, Src::Cfg { key, .. } if key == k)).map(|o| o.def.clone());
        assert_eq!(def("players").as_deref(), Some("true"));
        assert_eq!(def("holograms").as_deref(), Some("true"));
        assert_eq!(def("playersOpacity").as_deref(), Some("25"));
        assert_eq!(def("hologramsOpacity").as_deref(), Some("25"));
        // 25% = 0x40 de 0xFF, o fundo do renderLivingLabel.
        assert_eq!((LABEL_BG_OPACITY / 100.0 * 255.0).round() as u32, 0x40);
    }

    /// Cada opção do OptiFine nas abas Detalhes e Animações muda o `Visuals` (ou a opção do Minecraft) em toda troca
    /// de posição: nenhum botão morto. Também confere que o valor gravado é um que o OptiFine aceita.
    #[test]
    fn opcoes_do_optifine_mudam_o_visuals() {
        use crate::lzcfg::{LzConfig, Visuals};
        let lz = LzConfig::default();
        let mut n = 0;
        for o in detail_options().into_iter().chain(animation_options()) {
            match &o.src {
                Src::Of(of) => {
                    n += 1;
                    let toggle = o.kind == Kind::Bool;
                    assert!(toggle || o.kind == Kind::Choice, "{}", o.title);
                    assert_eq!(o.choices.len().max(2), of.vals.len(), "{}: um valor por posição", o.title);
                    let vis = |i: usize| format!("{:?}", Visuals::from(&lz, &format!("{}:{}\n", of.key, of.vals[i]), false));
                    for i in 0..of.vals.len() {
                        for j in i + 1..of.vals.len() {
                            assert_ne!(vis(i), vis(j), "{} ({}): {} e {} dão o mesmo", o.title, of.key, of.vals[i], of.vals[j]);
                        }
                        assert_eq!(of.index(Some(of.vals[i]), toggle, 0), i, "{}: lê o que grava", o.title);
                    }
                    // Padrão do menu = o do OptiFine sem a linha (arquivo novo).
                    let def = if o.def == "true" { 1 } else { o.def.parse().unwrap_or(0) };
                    assert_eq!(vis(def), format!("{:?}", Visuals::from(&lz, "", false)), "{}: padrão", o.title);
                }
                Src::Game(g) => assert!(matches!(g, GameOpt::HeldTooltips | GameOpt::AdvancedTooltips), "{}", o.title),
                Src::None => assert_eq!(o.kind, Kind::Header),
                // A única do lztweaks.cfg: o Céu completo, que liga por padrão e muda o `Visuals`.
                Src::Cfg { cat, key, ty } => {
                    assert_eq!((cat.as_str(), key.as_str(), *ty, o.kind, o.def.as_str()), (FULL_SKY_CAT, FULL_SKY_KEY, 'B', Kind::Bool, "true"), "{}", o.title);
                    let com = |v: &str| Visuals::from(&LzConfig::parse(&format!("{cat} {{\n    B:{key}={v}\n}}\n")), "", false).full_sky;
                    assert!(com("true") && !com("false") && Visuals::from(&lz, "", false).full_sky, "{}", o.title);
                }
                _ => panic!("{}: fonte inesperada", o.title),
            }
        }
        assert_eq!(n, 27, "opções do optionsof.txt nas abas novas");
        // As chaves pedidas pelo Lohan estão lá.
        let keys: Vec<&str> = detail_options().iter().chain(animation_options().iter()).filter_map(|o| if let Src::Of(of) = &o.src { Some(of.key) } else { None }).collect();
        for k in ["ofSky", "ofStars", "ofSunMoon", "ofCustomSky", "ofFogType", "ofClouds", "ofRain", "ofWeather", "ofDynamicFov", "ofAnimatedWater", "ofAnimatedLava", "ofAnimatedFire"] {
            assert!(keys.contains(&k), "{k}");
        }
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), keys.len(), "chave repetida");
    }

    /// HUD do Minecraft: uma seção por peça; estilo e contador só nas estatísticas; tudo volta no Restaurar padrão.
    #[test]
    fn hud_do_minecraft_por_peca() {
        let o = module_options("vanillahud");
        let key = |k: &str| o.iter().any(|o| matches!(&o.src, Src::Cfg { key, .. } if key == k));
        for id in ["health", "food", "armor", "air", "xp"] {
            assert!(key(&format!("{id}Style")) && key(&format!("{id}Counter")) && key(&format!("{id}Scale")) && key(id), "{id}");
        }
        for id in ["hotbar", "boss"] {
            assert!(!key(&format!("{id}Style")) && key(&format!("{id}Scale")) && key(id), "{id}");
        }
        let d = module_defaults("vanillahud", false);
        assert!(d.iter().any(|(k, t, v)| k == "healthStyle" && *t == 'I' && v == "0"));
        assert!(d.iter().any(|(k, _, v)| k == "xpY" && v == "0"));
    }
}
