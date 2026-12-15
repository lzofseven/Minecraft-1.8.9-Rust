//! A tela de música da Caixa de Som: o que está tocando (capa, progresso, controles, volume), a busca digitada,
//! as curtidas, a fila e os aparelhos do Spotify. Desenhada com o kit de vidro do LzTweaks (`vidro`), no mesmo
//! canvas de 720x430 das outras telas. A tela só pede (`Sai::Pedir`); quem fala com o Spotify é o `spot`.

use crate::mush::MushFonts;
use crate::spot::{Estado, Faixa, Pedido, Situacao};
use crate::vidro::{self, Anim, Btn, Icon, Kit};
use mc_render::theme as t;
use mc_render::ui::UiBatch;
use std::time::{Duration, Instant};
use winit::keyboard::KeyCode;

const CANVAS_W: f32 = 720.0;
const CANVAS_H: f32 = 430.0;
const PX: f32 = 70.0;
const PY: f32 = 26.0;
const PW: f32 = 580.0;
const PH: f32 = 378.0;
const MARGEM: f32 = 16.0;
const CAPA: f32 = 88.0;
const LINHA: f32 = 24.0;
/// O verde do Spotify, para o que toca agora.
const VERDE: u32 = 0xFF1D_B954;
/// Espera depois da última tecla antes de buscar sozinho.
const ESPERA_BUSCA: Duration = Duration::from_millis(450);
const BUSCA_MAX: usize = 60;
const ABAS: [&str; 3] = ["Busca", "Curtidas", "Fila"];

#[derive(Clone, Debug, PartialEq)]
pub enum Sai {
    Nada,
    Fechar,
    Pedir(Pedido),
    /// Abrir o player web no navegador (para ter um aparelho onde o som sai).
    AbrirPlayer,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Acao {
    Fechar,
    Anterior,
    Alternar,
    Proxima,
    Curtidas,
    Dj,
    Volume,
    Progresso,
    Aba(usize),
    Busca,
    LimpaBusca,
    Linha(usize),
    Aparelho(usize),
    AbrirPlayer,
}

pub struct Tela {
    aba: usize,
    busca: String,
    digitando: bool,
    /// Primeira linha à mostra da lista.
    rolagem: usize,
    anim: Anim,
    aberta: Instant,
    ultimo_quadro: Option<Instant>,
    /// Quando a busca digitada deve sair sozinha.
    busca_em: Option<Instant>,
    areas: Vec<([f32; 4], Acao)>,
    tamanho: (f32, f32),
    /// Volume enquanto o botão está preso na barra (só é enviado ao soltar).
    volume_preso: Option<u8>,
    aviso_local: Option<(String, Instant)>,
    linhas_visiveis: usize,
    total_linhas: usize,
}

impl Default for Tela {
    fn default() -> Self {
        Self::new()
    }
}

pub fn tempo(ms: u32) -> String {
    format!("{}:{:02}", ms / 60_000, ms / 1000 % 60)
}

fn dentro(m: (f32, f32), r: [f32; 4]) -> bool {
    vidro::hit(m.0, m.1, r[0], r[1], r[2], r[3])
}

/// Um triângulo apontando para a direita (ou esquerda) feito de faixas de 1 unidade.
fn triangulo(ui: &mut UiBatch, k: &Kit, x: f32, y: f32, lado: f32, esquerda: bool, cor: u32) {
    let n = lado.round().max(2.0) as i32;
    for i in 0..n {
        let meio = (n - 1) as f32 / 2.0;
        let larg = lado * 0.9 * (1.0 - ((i as f32 - meio).abs() / (meio + 0.5)));
        let x0 = if esquerda { x + lado * 0.9 - larg } else { x };
        k.rect(ui, x0, y + i as f32, larg.max(1.0), 1.0, cor);
    }
}

impl Tela {
    pub fn new() -> Self {
        Self {
            aba: 0,
            busca: String::new(),
            digitando: true,
            rolagem: 0,
            anim: Anim::default(),
            aberta: Instant::now(),
            ultimo_quadro: None,
            busca_em: None,
            areas: Vec::with_capacity(48),
            tamanho: (CANVAS_W, CANVAS_H),
            volume_preso: None,
            aviso_local: None,
            linhas_visiveis: 0,
            total_linhas: 0,
        }
    }

    fn layout(&self) -> (f32, f32, f32) {
        let (w, h) = self.tamanho;
        let f = 1.6f32.min((w / (CANVAS_W + 20.0)).min(h / (CANVAS_H + 20.0)));
        (f, (w - CANVAS_W * f) / 2.0, (h - CANVAS_H * f) / 2.0)
    }

    fn canvas(&self, mouse: (f32, f32)) -> (f32, f32) {
        let (f, ox, oy) = self.layout();
        ((mouse.0 - ox) / f, (mouse.1 - oy) / f)
    }

    fn lista<'a>(&self, e: &'a Estado) -> &'a [Faixa] {
        match self.aba {
            0 => &e.busca,
            1 => &e.curtidas,
            _ => &e.fila,
        }
    }

    fn area(&mut self, r: [f32; 4], a: Acao) {
        self.areas.push((r, a));
    }

    /// Um quadro. `capa`: onde a capa está no atlas da interface (x, y, lado em pixels). Devolve a busca que
    /// venceu a espera, quando há.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, ui: &mut UiBatch, fonts: &MushFonts, w: f32, h: f32, gui_scale: f32, mouse: (f32, f32), e: &Estado, capa: Option<(f32, f32, f32)>, no_mundo: bool) -> Sai {
        let agora = Instant::now();
        self.anim.dt = self.ultimo_quadro.map_or(1.0 / 60.0, |l| agora.duration_since(l).as_secs_f32().min(0.1));
        self.anim.on = true;
        self.ultimo_quadro = Some(agora);
        self.tamanho = (w, h);
        self.areas.clear();
        let (f, ox, oy) = self.layout();
        let m = self.canvas(mouse);
        let intro = t::ease_out(agora.duration_since(self.aberta).as_secs_f32() / t::MOTION_OPEN);
        let salvo = ui.transform;
        if no_mundo {
            let c = t::fade(if ui.glass_enabled { t::BACKDROP_GLASS } else { t::BACKDROP }, intro);
            ui.gradient(0.0, 0.0, w, h, c, c);
        }
        let s = 0.985 + 0.015 * intro;
        let base = [f * s, 0.0, 0.0, f * s, ox + f * CANVAS_W / 2.0 * (1.0 - s), oy + f * CANVAS_H / 2.0 * (1.0 - s)];
        ui.transform = Some(base);
        let k = Kit { f: fonts, base, px: 1.0 / (f * gui_scale.max(1.0)), a: intro, glass: true };
        k.panel(ui, PX, PY, PW, PH);

        // ---------------------------------------------------------------- cabeçalho
        let (x0, x1) = (PX + MARGEM, PX + PW - MARGEM);
        k.title(ui, "Caixa de Som", x0, PY + 12.0, t::TEXT);
        let onde = match (&e.situacao, &e.aparelho) {
            (Situacao::Conectando, _) => "Conectando ao Spotify...".to_string(),
            (Situacao::Erro(m), _) => m.clone(),
            (Situacao::Pronto, Some(a)) if a.nome == crate::spot_nativo::NOME => "O som sai aqui no jogo".to_string(),
            (Situacao::Pronto, Some(a)) => format!("Tocando em {}", a.nome),
            (Situacao::Pronto, None) => match e.som_no_jogo {
                crate::spot_nativo::Fase::Ligando => "Ligando o som no jogo...".to_string(),
                crate::spot_nativo::Fase::Autorizando => "Aceite a autorização do Spotify no navegador (só na primeira vez)".to_string(),
                crate::spot_nativo::Fase::Pronto => "Som no jogo pronto: escolha uma música".to_string(),
                _ => "Nenhum aparelho do Spotify ativo".to_string(),
            },
        };
        let cor_onde = if matches!(e.situacao, Situacao::Erro(_)) { t::DANGER } else { t::TEXT_2 };
        k.caption(ui, &onde, x0 + k.title_w("Caixa de Som") + 10.0, PY + 18.0, PW - 220.0, cor_onde);
        let fechar = [x1 - 22.0, PY + 9.0, 22.0, 22.0];
        let hv = self.anim.hover(vidro::key("spot.fechar", 0), dentro(m, fechar));
        k.icon_button(ui, Icon::Close, fechar[0], fechar[1], fechar[2], hv);
        self.area(fechar, Acao::Fechar);
        k.divider(ui, x0, PY + 40.0, PW - 2.0 * MARGEM);

        // ---------------------------------------------------------------- tocando agora
        let y0 = PY + 50.0;
        k.round(ui, x0, y0, CAPA, CAPA, t::RADIUS_S, t::SUNKEN);
        match capa.filter(|_| e.capa.is_some()) {
            Some((sx, sy, lado)) => ui.sprite(x0 + 2.0, y0 + 2.0, CAPA - 4.0, CAPA - 4.0, sx, sy, lado, lado, k.c(0xFFFF_FFFF)),
            None => k.label_center(ui, "♪", x0 + CAPA / 2.0, y0 + CAPA / 2.0 - 6.0, t::TEXT_2),
        }
        let tx = x0 + CAPA + 14.0;
        let largura = x1 - tx - 150.0;
        let (nome, artista) = match &e.faixa {
            Some(fx) if e.dj => (fx.nome.clone(), format!("AI DJ · {}", fx.artistas)),
            Some(fx) => (fx.nome.clone(), if fx.album.is_empty() { fx.artistas.clone() } else { format!("{} — {}", fx.artistas, fx.album) }),
            None if e.dj => ("Spotify AI DJ".to_string(), "Locução do DJ...".to_string()),
            None => ("Nada tocando".to_string(), "Busque uma música ou toque as curtidas".to_string()),
        };
        k.label(ui, &nome, tx, y0 + 2.0, largura, t::TEXT);
        k.body(ui, &artista, tx, y0 + 20.0, largura, t::TEXT_2);
        // Progresso: tempo, barra (clicável) e duração.
        let (prog, dur) = (e.progresso(), e.faixa.as_ref().map_or(0, |fx| fx.duracao_ms));
        let barra = [tx + 30.0, y0 + 44.0, x1 - tx - 60.0, 4.0];
        k.caption(ui, &tempo(prog), tx, y0 + 40.5, 30.0, t::TEXT_2);
        k.caption(ui, &tempo(dur), barra[0] + barra[2] + 6.0, y0 + 40.5, 30.0, t::TEXT_2);
        k.round(ui, barra[0], barra[1], barra[2], barra[3], 2.0, t::SWITCH_OFF);
        let fr = if dur > 0 { (prog as f32 / dur as f32).clamp(0.0, 1.0) } else { 0.0 };
        k.round(ui, barra[0], barra[1], (barra[2] * fr).max(4.0), barra[3], 2.0, VERDE);
        k.round(ui, barra[0] + barra[2] * fr - 3.5, barra[1] - 1.5, 7.0, 7.0, 3.5, t::KNOB);
        self.area([barra[0], barra[1] - 6.0, barra[2], 16.0], Acao::Progresso);
        // Controles: anterior, tocar/pausar, próxima.
        let yc = y0 + 60.0;
        for (i, acao) in [Acao::Anterior, Acao::Alternar, Acao::Proxima].into_iter().enumerate() {
            let r = [tx + i as f32 * 34.0, yc, 30.0, t::CONTROL_H];
            let hv = self.anim.hover(vidro::key("spot.ctl", i), dentro(m, r));
            let principal = acao == Acao::Alternar;
            k.button(ui, "", r[0], r[1], r[2], r[3], hv, if principal { Btn::Primary } else { Btn::Secondary });
            let cor = if principal { t::ON_ACCENT } else { t::TEXT };
            let (cx, cy) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
            match acao {
                Acao::Alternar if e.tocando => {
                    k.rect(ui, cx - 4.5, cy - 5.0, 3.0, 10.0, cor);
                    k.rect(ui, cx + 1.5, cy - 5.0, 3.0, 10.0, cor);
                }
                Acao::Alternar => triangulo(ui, &k, cx - 3.5, cy - 5.0, 10.0, false, cor),
                Acao::Proxima => {
                    triangulo(ui, &k, cx - 5.0, cy - 4.0, 8.0, false, cor);
                    k.rect(ui, cx + 3.5, cy - 4.0, 1.5, 8.0, cor);
                }
                _ => {
                    triangulo(ui, &k, cx - 2.5, cy - 4.0, 8.0, true, cor);
                    k.rect(ui, cx - 5.0, cy - 4.0, 1.5, 8.0, cor);
                }
            }
            self.area(r, acao);
        }
        // Volume.
        let vol = self.volume_preso.unwrap_or(e.volume) as f32 / 100.0;
        let bv = [tx + 122.0, yc + 11.0, 96.0, 4.0];
        k.caption(ui, "Vol", bv[0] - 0.0, yc - 1.0, 30.0, t::TEXT_2);
        k.round(ui, bv[0], bv[1], bv[2], bv[3], 2.0, t::SWITCH_OFF);
        k.round(ui, bv[0], bv[1], (bv[2] * vol).max(4.0), bv[3], 2.0, t::TEXT);
        k.round(ui, bv[0] + bv[2] * vol - 3.5, bv[1] - 1.5, 7.0, 7.0, 3.5, t::KNOB);
        self.area([bv[0] - 4.0, bv[1] - 8.0, bv[2] + 8.0, 20.0], Acao::Volume);
        // Fontes: as curtidas embaralhadas e o DJ.
        for (i, (rotulo, acao)) in [("♥ Curtidas", Acao::Curtidas), (if e.dj { "DJ ativo" } else { "AI DJ" }, Acao::Dj)].into_iter().enumerate() {
            let lw = k.button_w(rotulo).max(64.0);
            let r = [x1 - lw - if i == 0 { k.button_w(if e.dj { "DJ ativo" } else { "AI DJ" }).max(64.0) + 8.0 } else { 0.0 }, yc, lw, t::CONTROL_H];
            let hv = self.anim.hover(vidro::key("spot.fonte", i), dentro(m, r));
            k.button(ui, rotulo, r[0], r[1], r[2], r[3], hv, if acao == Acao::Dj && e.dj { Btn::Primary } else { Btn::Secondary });
            self.area(r, acao);
        }

        // ---------------------------------------------------------------- abas e busca
        let y1 = y0 + CAPA + 14.0;
        k.divider(ui, x0, y1 - 7.0, PW - 2.0 * MARGEM);
        let mut cx = x0;
        for (i, nome) in ABAS.iter().enumerate() {
            let lw = k.chip(ui, nome, cx, y1 + 1.0, self.aba == i);
            self.area([cx, y1 + 1.0, lw, Kit::chip_h()], Acao::Aba(i));
            cx += lw + 6.0;
        }
        let campo = [x1 - 280.0, y1, 280.0, 24.0];
        let foco = self.anim.ease(vidro::key("spot.busca", 0), if self.digitando { 1.0 } else { 0.0 }, t::MOTION_HOVER);
        let cursor = self.digitando && agora.duration_since(self.aberta).as_millis() / 500 % 2 == 0;
        if let Some(limpar) = k.search(ui, campo[0], campo[1], campo[2], campo[3], &self.busca, "Digite o nome da música ou do artista", foco, cursor) {
            self.area(limpar, Acao::LimpaBusca);
        }
        self.area(campo, Acao::Busca);

        // ---------------------------------------------------------------- lista
        let y2 = y1 + 32.0;
        let rodape = PY + PH - 34.0;
        let lista = self.lista(e);
        self.linhas_visiveis = ((rodape - y2) / LINHA).floor().max(1.0) as usize;
        self.total_linhas = lista.len();
        self.rolagem = self.rolagem.min(lista.len().saturating_sub(self.linhas_visiveis));
        let tocando_uri = e.faixa.as_ref().map(|fx| fx.uri.as_str()).unwrap_or("");
        if lista.is_empty() {
            let vazio = match self.aba {
                0 if e.buscando => "Buscando...",
                0 if self.busca.trim().is_empty() => "Digite acima para buscar no Spotify",
                0 => "Nada encontrado",
                1 => "Carregando as curtidas...",
                _ => "A fila está vazia",
            };
            k.body_center(ui, vazio, PX + PW / 2.0, y2 + 40.0, t::TEXT_2);
        }
        for (linha, i) in (self.rolagem..lista.len().min(self.rolagem + self.linhas_visiveis)).enumerate() {
            let fx = &lista[i];
            let r = [x0, y2 + linha as f32 * LINHA, PW - 2.0 * MARGEM, LINHA - 2.0];
            let hv = self.anim.hover(vidro::key("spot.linha", linha), dentro(m, r));
            if hv > 0.0 {
                k.round(ui, r[0], r[1], r[2], r[3], t::RADIUS_S, t::fade(t::ELEVATED_HOVER, hv));
            }
            let agora_toca = fx.uri == tocando_uri;
            let cor = if agora_toca { VERDE } else { t::TEXT };
            let ty = k.mid(r[1], r[3], &fonts.font);
            k.caption(ui, &format!("{}", i + 1), r[0] + 6.0, k.mid(r[1], r[3], &fonts.small), 20.0, t::TEXT_2);
            let wn = k.body(ui, &fx.nome, r[0] + 28.0, ty, r[2] * 0.5, cor);
            k.body(ui, &fx.artistas, r[0] + 28.0 + wn + 10.0, ty, r[2] - 28.0 - wn - 70.0, t::TEXT_2);
            k.body_right(ui, &tempo(fx.duracao_ms), r[0] + r[2] - 8.0, ty, 50.0, t::TEXT_2);
            self.area(r, Acao::Linha(i));
        }
        if lista.len() > self.linhas_visiveis {
            let de = format!("{}–{} de {}", self.rolagem + 1, (self.rolagem + self.linhas_visiveis).min(lista.len()), lista.len());
            k.body_right(ui, &de, x1, rodape + 12.0, 120.0, t::TEXT_2);
        }

        // ---------------------------------------------------------------- rodapé: aparelhos e avisos
        k.divider(ui, x0, rodape + 2.0, PW - 2.0 * MARGEM);
        let yr = rodape + 8.0;
        let aviso = self.aviso_local.as_ref().or(e.aviso.as_ref()).filter(|(_, em)| em.elapsed() < Duration::from_secs(5));
        if let Some((texto, _)) = aviso {
            k.body(ui, texto, x0, yr + 4.0, PW - 2.0 * MARGEM - 130.0, t::DANGER);
        } else if !e.som_erro.is_empty() {
            k.body(ui, &format!("Som no jogo: {}", e.som_erro), x0, yr + 4.0, PW - 2.0 * MARGEM - 130.0, t::DANGER);
        } else if e.aparelhos.is_empty() {
            k.body(ui, "Sem aparelho: abra o player para o som sair", x0, yr + 4.0, 300.0, t::TEXT_2);
            let r = [x0 + 250.0, yr - 1.0, k.button_w("Abrir player"), 22.0];
            let hv = self.anim.hover(vidro::key("spot.player", 0), dentro(m, r));
            k.button(ui, "Abrir player", r[0], r[1], r[2], r[3], hv, Btn::Primary);
            self.area(r, Acao::AbrirPlayer);
        } else {
            let mut cx = x0 + k.caption(ui, "Aparelhos", x0, yr + 6.0, 60.0, t::TEXT_2) + 8.0;
            for (i, a) in e.aparelhos.iter().take(4).enumerate() {
                let lw = k.chip(ui, &a.nome, cx, yr, a.ativo);
                self.area([cx, yr, lw, Kit::chip_h()], Acao::Aparelho(i));
                cx += lw + 6.0;
            }
        }
        ui.transform = salvo;

        // A busca digitada sai sozinha depois de um instante sem teclas.
        if self.busca_em.is_some_and(|em| agora >= em) {
            self.busca_em = None;
            return Sai::Pedir(Pedido::Buscar(self.busca.clone()));
        }
        Sai::Nada
    }

    fn fracao(&self, m: (f32, f32), r: [f32; 4]) -> f32 {
        ((m.0 - r[0]) / r[2]).clamp(0.0, 1.0)
    }

    pub fn click(&mut self, mouse: (f32, f32), botao: u8, e: &Estado) -> Sai {
        if botao != 0 {
            return Sai::Nada;
        }
        let m = self.canvas(mouse);
        // A última área registrada que contém o ponto ganha (as de cima são desenhadas depois).
        let Some((r, acao)) = self.areas.iter().rev().find(|(r, _)| dentro(m, *r)).copied() else {
            self.digitando = false;
            return if dentro(m, [PX, PY, PW, PH]) { Sai::Nada } else { Sai::Fechar };
        };
        self.digitando = matches!(acao, Acao::Busca | Acao::LimpaBusca | Acao::Aba(0));
        match acao {
            Acao::Fechar => Sai::Fechar,
            Acao::Anterior => Sai::Pedir(Pedido::Anterior),
            Acao::Alternar => Sai::Pedir(Pedido::Alternar),
            Acao::Proxima => Sai::Pedir(Pedido::Proxima),
            Acao::Curtidas => {
                self.aba = 1;
                self.rolagem = 0;
                Sai::Pedir(Pedido::TocarCurtidas)
            }
            Acao::Dj => {
                // O DJ não pode ser iniciado pela API do Spotify: só continua o que um aplicativo oficial começou.
                if !e.dj {
                    self.aviso_local = Some(("Inicie o AI DJ no aplicativo do Spotify; daqui dá para controlar".into(), Instant::now()));
                }
                Sai::Pedir(Pedido::Atualizar)
            }
            Acao::Volume => {
                // A área tem 4 de folga de cada lado da barra.
                let v = (self.fracao(m, [r[0] + 4.0, r[1], r[2] - 8.0, r[3]]) * 100.0).round() as u8;
                self.volume_preso = Some(v);
                Sai::Nada
            }
            Acao::Progresso => {
                let dur = e.faixa.as_ref().map_or(0, |fx| fx.duracao_ms);
                if dur == 0 {
                    return Sai::Nada;
                }
                Sai::Pedir(Pedido::Posicao((self.fracao(m, r) * dur as f32) as u32))
            }
            Acao::Aba(i) => {
                self.aba = i;
                self.rolagem = 0;
                match i {
                    1 => Sai::Pedir(Pedido::Curtidas),
                    2 => Sai::Pedir(Pedido::Fila),
                    _ => Sai::Nada,
                }
            }
            Acao::Busca => {
                self.aba = 0;
                Sai::Nada
            }
            Acao::LimpaBusca => {
                self.busca.clear();
                self.busca_em = None;
                self.aba = 0;
                Sai::Pedir(Pedido::Buscar(String::new()))
            }
            Acao::Linha(i) => {
                // Toca a linha clicada e deixa as seguintes na sequência.
                let uris: Vec<String> = self.lista(e).iter().skip(i).map(|fx| fx.uri.clone()).collect();
                if uris.is_empty() { Sai::Nada } else { Sai::Pedir(Pedido::Tocar(uris)) }
            }
            Acao::Aparelho(i) => match e.aparelhos.get(i) {
                Some(a) if !a.ativo => Sai::Pedir(Pedido::Transferir(a.id.clone())),
                _ => Sai::Nada,
            },
            Acao::AbrirPlayer => Sai::AbrirPlayer,
        }
    }

    /// O mouse andou com o botão preso (só o volume arrasta).
    pub fn arrasta(&mut self, mouse: (f32, f32)) {
        if self.volume_preso.is_none() {
            return;
        }
        let m = self.canvas(mouse);
        if let Some((r, _)) = self.areas.iter().find(|(_, a)| *a == Acao::Volume).copied() {
            self.volume_preso = Some((self.fracao(m, [r[0] + 4.0, r[1], r[2] - 8.0, r[3]]) * 100.0).round() as u8);
        }
    }

    /// O botão soltou: o volume preso é enviado.
    pub fn release(&mut self) -> Sai {
        match self.volume_preso.take() {
            Some(v) => Sai::Pedir(Pedido::Volume(v)),
            None => Sai::Nada,
        }
    }

    pub fn wheel(&mut self, up: bool) {
        let max = self.total_linhas.saturating_sub(self.linhas_visiveis);
        self.rolagem = if up { self.rolagem.saturating_sub(3) } else { (self.rolagem + 3).min(max) };
    }

    pub fn key(&mut self, code: KeyCode, text: Option<&str>) -> Sai {
        if code == KeyCode::Escape {
            if self.digitando && !self.busca.is_empty() {
                self.busca.clear();
                self.busca_em = None;
                return Sai::Pedir(Pedido::Buscar(String::new()));
            }
            return Sai::Fechar;
        }
        let c = text.and_then(|s| s.chars().next()).filter(|c| *c as u32 >= 32 && *c as u32 != 127);
        // Sem o campo em foco, a barra de espaço pausa e as setas pulam; qualquer letra volta a digitar.
        if !self.digitando {
            match code {
                KeyCode::Space => return Sai::Pedir(Pedido::Alternar),
                KeyCode::ArrowRight => return Sai::Pedir(Pedido::Proxima),
                KeyCode::ArrowLeft => return Sai::Pedir(Pedido::Anterior),
                _ => {}
            }
            if c.is_some_and(char::is_alphanumeric) {
                self.digitando = true;
            } else {
                return Sai::Nada;
            }
        }
        match code {
            KeyCode::Enter | KeyCode::NumpadEnter => {
                self.busca_em = None;
                self.aba = 0;
                self.rolagem = 0;
                Sai::Pedir(Pedido::Buscar(self.busca.clone()))
            }
            KeyCode::Backspace => {
                self.busca.pop();
                self.depois_de_digitar()
            }
            _ => match c {
                Some(c) if self.busca.chars().count() < BUSCA_MAX => {
                    self.busca.push(c);
                    self.depois_de_digitar()
                }
                _ => Sai::Nada,
            },
        }
    }

    fn depois_de_digitar(&mut self) -> Sai {
        self.aba = 0;
        self.rolagem = 0;
        self.busca_em = Some(Instant::now() + ESPERA_BUSCA);
        Sai::Nada
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempo_em_minutos_e_segundos() {
        assert_eq!(tempo(0), "0:00");
        assert_eq!(tempo(83_000), "1:23");
        assert_eq!(tempo(600_999), "10:00");
    }

    #[test]
    fn digitar_marca_a_busca_e_enter_busca_na_hora() {
        let mut t = Tela::new();
        assert_eq!(t.key(KeyCode::KeyA, Some("a")), Sai::Nada);
        assert_eq!(t.key(KeyCode::KeyB, Some("b")), Sai::Nada);
        assert_eq!(t.busca, "ab");
        assert!(t.busca_em.is_some());
        assert_eq!(t.key(KeyCode::Enter, None), Sai::Pedir(Pedido::Buscar("ab".into())));
        assert!(t.busca_em.is_none());
        assert_eq!(t.key(KeyCode::Backspace, None), Sai::Nada);
        assert_eq!(t.busca, "a");
    }

    #[test]
    fn esc_limpa_a_busca_antes_de_fechar() {
        let mut t = Tela::new();
        t.key(KeyCode::KeyA, Some("a"));
        assert_eq!(t.key(KeyCode::Escape, None), Sai::Pedir(Pedido::Buscar(String::new())));
        assert_eq!(t.key(KeyCode::Escape, None), Sai::Fechar);
    }

    #[test]
    fn busca_tem_tamanho_maximo_e_recusa_controle() {
        let mut t = Tela::new();
        for _ in 0..200 {
            t.key(KeyCode::KeyA, Some("a"));
        }
        assert_eq!(t.busca.chars().count(), BUSCA_MAX);
        let antes = t.busca.clone();
        t.key(KeyCode::Tab, Some("\t"));
        assert_eq!(t.busca, antes);
    }

    #[test]
    fn fora_do_campo_espaco_pausa_e_setas_pulam() {
        let mut t = Tela::new();
        t.digitando = false;
        assert_eq!(t.key(KeyCode::Space, Some(" ")), Sai::Pedir(Pedido::Alternar));
        assert_eq!(t.key(KeyCode::ArrowRight, None), Sai::Pedir(Pedido::Proxima));
        assert_eq!(t.key(KeyCode::ArrowLeft, None), Sai::Pedir(Pedido::Anterior));
    }

    #[test]
    fn roda_do_mouse_fica_dentro_da_lista() {
        let mut t = Tela::new();
        t.total_linhas = 20;
        t.linhas_visiveis = 8;
        t.wheel(true);
        assert_eq!(t.rolagem, 0);
        for _ in 0..10 {
            t.wheel(false);
        }
        assert_eq!(t.rolagem, 12);
    }
}
