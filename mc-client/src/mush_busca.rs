//! Busca de jogador do Mush Overlay ("Ficha do jogador"): com o overlay na tela, Enter abre um campo dentro do
//! próprio painel; o nick (ou a UUID) vira a ficha completa da API, montada uma vez na thread dela
//! (`mush_perfil::Perfil`). Sem ficha, o corpo mostra a tabela da partida, com as linhas clicáveis.
//!
//! O desenho lê só a geração da API (atômica) por quadro: a ficha, as medidas e os textos são refeitos quando a
//! resposta, a seção ou o segundo mudam. Nada aloca com a ficha aberta e parada.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::Instant;

use mc_render::theme as t;
use mc_render::ui::UiBatch;
use winit::keyboard::KeyCode;

use crate::mush::{tema, Kind, Mode, MushApi, MushOverlay, Row, State};
use crate::mush_perfil::{self as perfil, Origem, Perfil, Sugestao};
use crate::vidro::{fade, hit, key, mix, Btn, Icon, Kit, ICON};

/// Largura do painel da busca e as medidas do layout (px da GUI, dentro do painel).
pub const BUSCA_W: f32 = 620.0;
const BUSCA_H_MAX: f32 = 392.0;
const HEAD_H: f32 = 28.0;
const CONTROL_H: f32 = t::CONTROL_H;
const PAD: f32 = 12.0;
/// Linha dos cartões de modo: a altura da linha da fonte mais a folga (`linhas_dos_cartoes_tem_folga`).
const ROW: f32 = 21.0;
const RAIL_W: f32 = 140.0;
const GAP: f32 = 12.0;
const CAMPO_Y: f32 = 34.0;
const CORPO_Y: f32 = 72.0;
const CARTAO_PERFIL_H: f32 = 58.0;
const AVISO_H: f32 = 22.0;
const TRILHO_LINHA: f32 = 24.0;
/// O conteúdo da seção, à direita do trilho.
const CONTEUDO_X: f32 = PAD + RAIL_W + GAP;
const CONTEUDO_W: f32 = BUSCA_W - PAD - CONTEUDO_X;
const DESTAQUE_W: f32 = (CONTEUDO_W - 3.0 * DESTAQUE_GAP) / 4.0;
const DESTAQUE_H: f32 = 52.0;
/// Espaço entre as linhas do destaque (rótulo, valor e legenda), de maiúscula a maiúscula.
const DESTAQUE_ENTRE: f32 = 6.0;
const DESTAQUE_GAP: f32 = 8.0;
const CARTAO_W: f32 = (CONTEUDO_W - GAP) / 2.0;
const CARTAO_TOPO: f32 = 24.0;
/// Margem interna dos lados do cartão de modo e o espaço mínimo entre o rótulo e o número (ou entre colunas).
const CARTAO_LADO: f32 = 10.0;
const CARTAO_ENTRE: f32 = 10.0;
const CARTAO_PE: f32 = 8.0;
const SUG_H: f32 = 20.0;
const RODAPE_H: f32 = 20.0;
const WHEEL_STEP: f32 = 48.0;
const CAMPO_MAX: usize = 36;
/// Chips das buscas recentes e quantas ficam guardadas (para as sugestões).
const RECENTES_CHIPS: usize = 5;
const RECENTES_MAX: usize = 10;
const CARET_S: f32 = 0.5;
/// O espaçamento das letras do `Kit::overline`.
const OVERLINE_TRACKING: f32 = 0.9;

const TITULO: &str = "Buscar jogador";
const DICA_TOPO: &str = "Enter buscar  •  Esc fechar";
const DICA_RODAPE: &str = "Enter buscar  •  Tab seção  •  ↑↓ rolar  •  Esc fechar";
const MARCADOR: &str = "Nick ou UUID do jogador";
const LEGENDA_TABELA: &str = "Clique num jogador para abrir a ficha";
const LEGENDA_INVALIDA: &str = "Use um nick (até 16 letras, números ou _) ou uma UUID";
const SEM_MINIGAME: &str = "Esse jogador ainda não jogou nenhum minigame com estatística";

/// Altura mínima do painel da busca (px do painel).
pub const ALTURA_MIN: f32 = 200.0;

/// Largura da tabela da partida dentro da busca: o corpo inteiro.
pub const LARGURA_TABELA: f32 = BUSCA_W - 2.0 * PAD;

/// Altura do painel da busca (px do painel) na tela de altura `sh` (px da GUI) com o painel na escala `escala`: o
/// espaço acima da hotbar, até `BUSCA_H_MAX`.
pub fn altura(sh: f32, escala: f32) -> f32 {
    ((sh - 36.0) / escala.max(0.25)).clamp(ALTURA_MIN, BUSCA_H_MAX)
}

#[derive(Clone, Debug, PartialEq)]
pub enum EstadoBusca {
    Vazio,
    Invalido,
    Carregando,
    NaoExiste,
    Erro(String),
    /// A fila das fichas está cheia (`Recusa::Cheia`): nada foi pedido.
    Cheia,
    Pronto,
}

/// O que a busca pede ao overlay.
#[derive(Clone, Debug, PartialEq)]
pub enum SaidaBusca {
    Nada,
    Fechar,
    /// Buscar esse nick ou UUID.
    Pedir(String),
    /// Abrir a ficha da linha `i` da tabela do overlay.
    Linha(usize),
}

/// O que o corpo do painel mostra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Corpo {
    Ficha,
    /// A ficha anterior a 50% enquanto a nova carrega.
    FichaApagada,
    Esqueleto,
    NaoExiste,
    Erro,
    SemFicha,
}

/// O que um lugar clicável faz.
#[derive(Clone, Copy, Debug, PartialEq)]
enum AcaoBusca {
    Limpar,
    Sugestao(usize),
    Recente(usize),
    Linha(usize),
    Secao(usize),
    AbrirReal,
    BuscarUuid,
    TentarDeNovo,
}

/// Medidas da seção escolhida: a alvenaria dos cartões (coluna, y relativo ao topo do conteúdo, altura) e a altura
/// total. Refeita quando a ficha, a seção ou a escala mudam.
struct Medida {
    secao: usize,
    escala: f32,
    /// (coluna, y, altura, largura): o cartão que não cabe na meia largura ocupa as duas colunas.
    cartoes: Vec<(usize, f32, f32, f32)>,
    altura: f32,
}

pub struct Busca {
    campo: String,
    /// O texto todo selecionado (o nick da mira ou a última busca): digitar substitui.
    selecionado: bool,
    /// A chave da ficha na tela (`mush_perfil::chave`).
    consulta: Option<String>,
    /// O que foi digitado para ela ("Buscando X…").
    exibido: String,
    /// O nick e a UUID da tab de quem foi buscado (disfarce: "este nick é de outra conta").
    pub alvo_tab: Option<(String, u128)>,
    /// O nick já foi procurado na tab (as linhas podem chegar depois da busca, no primeiro quadro).
    alvo_conferido: bool,
    estado: EstadoBusca,
    ficha: Option<Arc<Perfil>>,
    /// A ficha veio do cache (rodapé "do cache, há 2 min").
    do_cache: bool,
    recebido: Option<Instant>,
    gen: u64,
    medida: Option<Medida>,
    /// Índice em `ordem` da seção escolhida.
    secao: usize,
    /// As seções da ficha, a do jogo detectado primeiro.
    ordem: Vec<usize>,
    rolagem: f32,
    rolagem_max: f32,
    anim: crate::vidro::Anim,
    ultimo: Option<Instant>,
    aberta: Instant,
    areas: Vec<([f32; 4], AcaoBusca)>,
    /// O trilho de seções no último quadro (a roda sobre ele troca de seção).
    trilho: [f32; 4],
    sugestoes: Vec<Sugestao>,
    candidatos: Vec<Sugestao>,
    sug_sel: Option<usize>,
    sug_aberta: bool,
    sug_sig: u64,
    /// As buscas da sessão, mais nova primeiro.
    pub recentes: VecDeque<String>,
    /// Teclas que já estavam apertadas ao abrir: a repetição delas não conta até soltarem.
    pub ignorar_repeticao: [Option<KeyCode>; 2],
    /// A transformação do painel no último quadro (o clique chega em px da GUI).
    transform: [f32; 6],
    altura: f32,
    hover: Vec<f32>,
    rodape: String,
    rodape_seg: u64,
    /// A mensagem do carregando no corpo ("Buscando X…", "Na fila da API: 3º", "Limite da API…").
    aviso_carga: String,
    /// A altura que o corpo sem ficha precisa (o painel encolhe até ela); `f32::MAX` com a ficha.
    altura_pedida: f32,
    visto: String,
    visto_min: i64,
    inicial: String,
    voce: bool,
    /// A faixa de aviso (disfarce, dados de antes).
    aviso: String,
    /// O nick real do nick fake (Não existe): o botão abre a ficha dele.
    real: Option<String>,
    rotulo_real: String,
    /// A UUID da tab é de conta: dá para buscar por ela.
    pode_uuid: bool,
    erro_em: Option<Instant>,
}

impl Busca {
    pub fn new(pre: Option<&str>, recentes: VecDeque<String>) -> Self {
        let campo = pre.map(str::to_string).unwrap_or_default();
        Self {
            selecionado: !campo.is_empty(),
            campo,
            consulta: None,
            exibido: String::new(),
            alvo_tab: None,
            alvo_conferido: false,
            estado: EstadoBusca::Vazio,
            ficha: None,
            do_cache: false,
            recebido: None,
            gen: u64::MAX,
            medida: None,
            secao: 0,
            ordem: Vec::new(),
            rolagem: 0.0,
            rolagem_max: 0.0,
            anim: {
                let mut a = crate::vidro::Anim::default();
                a.on = true;
                a
            },
            ultimo: None,
            aberta: Instant::now(),
            areas: Vec::with_capacity(64),
            trilho: [0.0; 4],
            sugestoes: Vec::new(),
            candidatos: Vec::new(),
            sug_sel: None,
            sug_aberta: false,
            sug_sig: 0,
            recentes,
            ignorar_repeticao: [None; 2],
            transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            altura: BUSCA_H_MAX,
            hover: Vec::with_capacity(32),
            rodape: String::with_capacity(96),
            rodape_seg: u64::MAX,
            aviso_carga: String::with_capacity(96),
            altura_pedida: f32::MAX,
            visto: String::with_capacity(48),
            visto_min: i64::MIN,
            inicial: String::new(),
            voce: false,
            aviso: String::new(),
            real: None,
            rotulo_real: String::new(),
            pode_uuid: false,
            erro_em: None,
        }
    }

    #[cfg(test)]
    pub fn estado(&self) -> &EstadoBusca {
        &self.estado
    }

    #[cfg(test)]
    pub fn campo(&self) -> &str {
        &self.campo
    }

    // ------------------------------------------------------------------------------------------- estado

    /// Busca `consulta`: inválida não pede nada; senão um pedido à API (ou nenhum, com a ficha no cache).
    pub fn pedir(&mut self, api: &MushApi, rows: &[Row], consulta: &str) {
        let c = consulta.trim();
        self.sug_aberta = false;
        self.sug_sel = None;
        if self.campo != c {
            self.campo.clear();
            self.campo.push_str(c);
        }
        self.selecionado = !c.is_empty();
        let Some(chave) = perfil::chave(c) else {
            self.estado = if c.is_empty() { EstadoBusca::Vazio } else { EstadoBusca::Invalido };
            self.consulta = None;
            return;
        };
        // A UUID da tab continua valendo quando a busca é por ela ("Buscar pela UUID da partida").
        let mesmo_alvo = self.alvo_tab.as_ref().is_some_and(|(n, u)| n.eq_ignore_ascii_case(c) || perfil::chave_uuid(&chave) == Some(*u));
        if !mesmo_alvo {
            self.alvo_tab = rows.iter().find(|r| r.nick.eq_ignore_ascii_case(c)).map(|r| (r.nick.clone(), r.uuid));
        }
        self.alvo_conferido = self.alvo_tab.is_some() || !rows.is_empty();
        self.do_cache = api.perfil(&chave).is_some_and(|e| e.em_cache());
        let cheia = api.buscar(c) == Err(crate::mush::Recusa::Cheia);
        self.consulta = Some(chave);
        self.exibido.clear();
        self.exibido.push_str(c);
        self.estado = if cheia { EstadoBusca::Cheia } else { EstadoBusca::Carregando };
        self.secao = 0;
        self.rolagem = 0.0;
        self.gen = u64::MAX;
        self.medida = None;
        self.erro_em = None;
        self.rodape_seg = u64::MAX;
        self.sug_sig = 0;
    }

    /// A busca feita antes das linhas da tab existirem procura o nick nelas quando chegam (uma vez; achou, a ficha
    /// é relida para o aviso de disfarce).
    fn conferir_alvo(&mut self, rows: &[Row]) {
        if self.alvo_conferido || rows.is_empty() {
            return;
        }
        self.alvo_conferido = true;
        let Some(c) = self.consulta.as_deref().filter(|c| perfil::chave_uuid(c).is_none()) else { return };
        if let Some(r) = rows.iter().find(|r| r.nick.eq_ignore_ascii_case(c)) {
            self.alvo_tab = Some((r.nick.clone(), r.uuid));
            self.gen = u64::MAX;
        }
    }

    /// Lê a ficha da API quando a geração muda (só então aloca): estado, aviso de disfarce e a ordem das seções.
    pub fn sincronizar(&mut self, api: &MushApi, rows: &[Row], mode: Mode) {
        let g = api.generation();
        if g == self.gen {
            return;
        }
        self.gen = g;
        let Some(e) = self.consulta.as_ref().and_then(|c| api.perfil(c)) else { return };
        let now = Instant::now();
        self.recebido = e.idade().and_then(|d| now.checked_sub(d));
        let antes = self.estado.clone();
        match e.estado {
            State::Loading => {
                self.estado = EstadoBusca::Carregando;
                if e.perfil.is_some() {
                    self.ficha = e.perfil;
                }
            }
            State::Ready => {
                self.estado = EstadoBusca::Pronto;
                self.ficha = e.perfil;
                // Só a busca que abriu uma ficha entra nas recentes (erro e "não existe" não).
                if let Some(i) = self.recentes.iter().position(|r| r.eq_ignore_ascii_case(&self.exibido)) {
                    self.recentes.remove(i);
                }
                self.recentes.push_front(self.exibido.clone());
                self.recentes.truncate(RECENTES_MAX);
            }
            State::Disfarcado => {
                self.estado = EstadoBusca::NaoExiste;
                self.ficha = None;
            }
            State::Error => {
                self.estado = EstadoBusca::Erro(e.erro.clone().unwrap_or_default());
                self.ficha = e.perfil;
                if !matches!(antes, EstadoBusca::Erro(_)) {
                    self.erro_em = Some(now);
                }
            }
        }
        self.aviso.clear();
        self.real = None;
        self.pode_uuid = false;
        let alvo = self.alvo_tab.clone();
        match (&self.estado, &alvo, &self.ficha) {
            (EstadoBusca::NaoExiste, Some((nick, uuid)), _) => {
                // O nick real só de fonte confiável: o que a linha da tabela já sabe ou o `identity` (sem pedido).
                self.real = rows.iter().find(|r| r.nick.eq_ignore_ascii_case(nick)).and_then(|r| r.real.clone()).or_else(|| api.identity(nick, nick, *uuid, None));
                match &self.real {
                    Some(r) => {
                        let _ = write!(self.aviso, "Na partida, este nick é da conta {r}");
                        self.rotulo_real.clear();
                        let _ = write!(self.rotulo_real, "Abrir ficha de {r}");
                    }
                    None => self.pode_uuid = crate::mush::account_uuid(*uuid),
                }
            }
            (EstadoBusca::Pronto, Some((nick, uuid)), Some(f)) => {
                if f.conta.as_ref().is_some_and(|(id, _)| id != uuid) && !api.mesmo_nome(nick, *uuid) {
                    let _ = write!(self.aviso, "Atenção: o {nick} desta partida é outra conta (disfarce). Esta ficha é do dono do nome.");
                }
            }
            (EstadoBusca::Erro(d), _, Some(_)) => {
                let _ = write!(self.aviso, "Sem resposta da API do Mush ({d}): dados de antes");
            }
            _ => {}
        }
        self.ordem.clear();
        self.inicial.clear();
        self.voce = false;
        if let Some(f) = &self.ficha {
            let jogo = mode.map(|g| g.secao);
            self.ordem.extend(f.secoes.iter().position(|s| Some(s.chave) == jogo));
            let primeiro = self.ordem.first().copied();
            self.ordem.extend((0..f.secoes.len()).filter(|i| Some(*i) != primeiro));
            self.inicial.extend(f.nick.chars().next().map(|c| c.to_ascii_uppercase()));
            self.voce = rows.iter().any(|r| r.is_self && (f.conta.as_ref().is_some_and(|c| c.0 == r.uuid) || r.nick.eq_ignore_ascii_case(&f.nick)));
        }
        self.secao = self.secao.min(self.ordem.len().saturating_sub(1));
        self.medida = None;
        self.rodape_seg = u64::MAX;
        self.visto_min = i64::MIN;
    }

    /// As sugestões do campo, refeitas só quando o texto, a tab ou as recentes mudam.
    pub(crate) fn atualizar_sugestoes(&mut self, rows: &[Row]) {
        let mut h = DefaultHasher::new();
        self.campo.hash(&mut h);
        for r in rows {
            (&r.nick, r.kind, r.is_self, r.team).hash(&mut h);
        }
        self.recentes.len().hash(&mut h);
        self.recentes.front().hash(&mut h);
        let sig = h.finish() | 1;
        if sig == self.sug_sig {
            return;
        }
        self.sug_sig = sig;
        self.candidatos.clear();
        for r in rows {
            let origem = if r.is_self { Origem::Voce } else { Origem::Partida };
            self.candidatos.push(Sugestao { nick: r.nick.clone(), origem, cor: r.team, disfarcado: r.kind == Kind::Disfarcado });
        }
        for n in &self.recentes {
            self.candidatos.push(Sugestao { nick: n.clone(), origem: Origem::Recente, cor: tema::NIVEL, disfarcado: false });
        }
        perfil::sugerir(&self.campo, &self.candidatos, &mut self.sugestoes);
        if self.sug_sel.is_some_and(|i| i >= self.sugestoes.len()) {
            self.sug_sel = None;
        }
    }

    /// O rodapé e o "visto há", refeitos quando o segundo (ou o minuto) muda.
    fn atualizar_textos(&mut self, api: &MushApi, now: Instant) {
        let seg = now.duration_since(self.aberta).as_secs();
        if seg == self.rodape_seg {
            return;
        }
        self.rodape_seg = seg;
        self.rodape.clear();
        self.aviso_carga.clear();
        let idade = self.recebido.map(|r| now.duration_since(r).as_secs());
        match &self.estado {
            EstadoBusca::Carregando => {
                let chave = self.consulta.as_deref().unwrap_or_default();
                if let Some(p) = api.pausa_restante() {
                    let s = p.as_secs_f32().ceil() as u64;
                    let _ = write!(self.rodape, "Limite da API: volta em {s} s");
                    let _ = write!(self.aviso_carga, "Limite da API do Mush, tentando de novo em {s} s");
                } else if let Some(n) = api.posicao(chave).filter(|n| *n > 1) {
                    let _ = write!(self.rodape, "Na fila: {n}º");
                    let _ = write!(self.aviso_carga, "Na fila da API: {n}º");
                } else {
                    let _ = write!(self.rodape, "Buscando {}…", self.exibido);
                    let _ = write!(self.aviso_carga, "Buscando {}…", self.exibido);
                }
            }
            EstadoBusca::Pronto | EstadoBusca::NaoExiste | EstadoBusca::Erro(_) => {
                if let Some(s) = idade {
                    self.rodape.push_str(if self.do_cache { "do cache, há " } else { "Atualizado há " });
                    crate::datas::ha_quanto(&mut self.rodape, s);
                }
            }
            EstadoBusca::Vazio | EstadoBusca::Invalido | EstadoBusca::Cheia => {}
        }
        let Some(f) = &self.ficha else { return };
        let agora_ms = f.agora_ms.saturating_add((idade.unwrap_or(0) as i64).saturating_mul(1000));
        let minuto = agora_ms / 60_000;
        if minuto == self.visto_min {
            return;
        }
        self.visto_min = minuto;
        self.visto.clear();
        if f.online {
            self.visto.push_str("Online");
        } else {
            self.visto.push_str("Offline");
            if let Some(v) = f.visto_ms {
                self.visto.push_str(" · visto há ");
                crate::datas::ha_quanto(&mut self.visto, (agora_ms.saturating_sub(v).max(0) / 1000) as u64);
            }
        }
    }

    /// O que o corpo mostra.
    fn corpo(&self) -> Corpo {
        match (&self.estado, self.ficha.is_some()) {
            (EstadoBusca::Pronto | EstadoBusca::Erro(_), true) => Corpo::Ficha,
            (EstadoBusca::Carregando, true) => Corpo::FichaApagada,
            (EstadoBusca::Carregando, false) => Corpo::Esqueleto,
            (EstadoBusca::NaoExiste, _) => Corpo::NaoExiste,
            (EstadoBusca::Erro(_), false) | (EstadoBusca::Cheia, _) => Corpo::Erro,
            _ => Corpo::SemFicha,
        }
    }

    /// A ficha está na tela (Esc fecha direto).
    fn mostra_ficha(&self) -> bool {
        self.ficha.is_some() && matches!(self.estado, EstadoBusca::Pronto | EstadoBusca::Erro(_))
    }

    fn trocar_secao(&mut self, d: i32) {
        let n = self.ordem.len() as i32;
        if n == 0 || !self.mostra_ficha() {
            return;
        }
        self.secao = (self.secao as i32 + d).rem_euclid(n) as usize;
        self.rolagem = 0.0;
        self.medida = None;
    }

    /// Escolhe a seção pela chave da API (`secao:duels`).
    pub fn escolher_secao(&mut self, chave: &str) {
        let Some(f) = &self.ficha else { return };
        if let Some(i) = self.ordem.iter().position(|&s| f.secoes[s].chave == chave) {
            self.secao = i;
            self.rolagem = 0.0;
            self.medida = None;
        }
    }

    fn rolar(&mut self, d: f32) {
        self.rolagem = (self.rolagem + d).clamp(0.0, self.rolagem_max.max(0.0));
    }

    // ------------------------------------------------------------------------------------------- entrada

    fn editou(&mut self) {
        self.selecionado = false;
        self.sug_aberta = !self.campo.is_empty();
        self.sug_sel = None;
        if self.estado == EstadoBusca::Invalido {
            self.estado = EstadoBusca::Vazio;
        }
    }

    fn digitar(&mut self, texto: &str) {
        if self.selecionado {
            self.campo.clear();
        }
        for c in texto.chars().filter(|c| *c as u32 >= 32 && *c as u32 != 127) {
            if self.campo.chars().count() >= CAMPO_MAX {
                break;
            }
            self.campo.push(c);
        }
        self.editou();
    }

    pub fn tecla(&mut self, code: KeyCode, text: Option<&str>, repeat: bool, ctrl: bool, shift: bool) -> SaidaBusca {
        // A tecla do overlay e o Enter que abriram continuam apertados: a repetição deles não digita nem busca.
        if self.ignorar_repeticao.contains(&Some(code)) {
            return SaidaBusca::Nada;
        }
        let sug = self.sug_aberta && !self.sugestoes.is_empty();
        let n = self.sugestoes.len();
        match code {
            KeyCode::Escape => {
                if self.mostra_ficha() || self.campo.is_empty() {
                    return SaidaBusca::Fechar;
                }
                self.campo.clear();
                self.editou();
            }
            KeyCode::Enter | KeyCode::NumpadEnter => {
                if repeat {
                    return SaidaBusca::Nada;
                }
                let c = match (sug, self.sug_sel) {
                    (true, Some(i)) => self.sugestoes[i].nick.clone(),
                    _ => self.campo.trim().to_string(),
                };
                return if c.is_empty() { SaidaBusca::Nada } else { SaidaBusca::Pedir(c) };
            }
            KeyCode::Backspace => {
                if ctrl || self.selecionado {
                    self.campo.clear();
                } else {
                    self.campo.pop();
                }
                self.editou();
            }
            KeyCode::Tab if sug => {
                let i = self.sug_sel.unwrap_or(0);
                self.campo.clone_from(&self.sugestoes[i].nick);
                self.selecionado = false;
                self.sug_aberta = false;
                self.sug_sel = None;
            }
            KeyCode::ArrowDown if sug => self.sug_sel = Some(self.sug_sel.map_or(0, |i| (i + 1) % n)),
            KeyCode::ArrowUp if sug => self.sug_sel = Some(self.sug_sel.map_or(n - 1, |i| (i + n - 1) % n)),
            KeyCode::Tab => self.trocar_secao(if shift { -1 } else { 1 }),
            KeyCode::ArrowRight => self.trocar_secao(1),
            KeyCode::ArrowLeft => self.trocar_secao(-1),
            KeyCode::ArrowDown => self.rolar(WHEEL_STEP),
            KeyCode::ArrowUp => self.rolar(-WHEEL_STEP),
            KeyCode::PageDown => self.rolar(self.altura / 2.0),
            KeyCode::PageUp => self.rolar(-self.altura / 2.0),
            KeyCode::Home => self.rolagem = 0.0,
            KeyCode::End => self.rolagem = self.rolagem_max.max(0.0),
            KeyCode::KeyV if ctrl => {
                let colado = limpar_colado(&crate::desktop::get());
                self.digitar(&colado);
            }
            _ if !ctrl => {
                if let Some(t) = text {
                    self.digitar(t);
                }
            }
            _ => {}
        }
        SaidaBusca::Nada
    }

    /// A tecla foi solta: a repetição dela volta a contar.
    pub fn soltar(&mut self, code: KeyCode) {
        for s in &mut self.ignorar_repeticao {
            if *s == Some(code) {
                *s = None;
            }
        }
    }

    /// O ponto da GUI no espaço do painel.
    fn no_painel(&self, mx: f32, my: f32) -> (f32, f32) {
        let [a, _, _, d, tx, ty] = self.transform;
        ((mx - tx) / a, (my - ty) / d)
    }

    pub fn clique(&mut self, mx: f32, my: f32, botao: u8) -> SaidaBusca {
        let (x, y) = self.no_painel(mx, my);
        // Só o botão esquerdo age (fora do painel, fecha).
        if botao != 0 {
            return SaidaBusca::Nada;
        }
        if !hit(x, y, 0.0, 0.0, BUSCA_W, self.altura) {
            return SaidaBusca::Fechar;
        }
        // O que foi desenhado por último (o popup das sugestões) fica por cima.
        let Some(acao) = self.areas.iter().rev().find(|(r, _)| hit(x, y, r[0], r[1], r[2], r[3])).map(|a| a.1) else { return SaidaBusca::Nada };
        match acao {
            AcaoBusca::Limpar => {
                self.campo.clear();
                self.editou();
                SaidaBusca::Nada
            }
            AcaoBusca::Sugestao(i) => self.sugestoes.get(i).map_or(SaidaBusca::Nada, |s| SaidaBusca::Pedir(s.nick.clone())),
            AcaoBusca::Recente(i) => self.recentes.get(i).map_or(SaidaBusca::Nada, |s| SaidaBusca::Pedir(s.clone())),
            AcaoBusca::Linha(i) => SaidaBusca::Linha(i),
            AcaoBusca::Secao(i) => {
                self.secao = i;
                self.rolagem = 0.0;
                self.medida = None;
                SaidaBusca::Nada
            }
            AcaoBusca::AbrirReal => self.real.clone().map_or(SaidaBusca::Nada, SaidaBusca::Pedir),
            AcaoBusca::BuscarUuid => self.alvo_tab.as_ref().map_or(SaidaBusca::Nada, |(_, u)| SaidaBusca::Pedir(format!("{u:032x}"))),
            AcaoBusca::TentarDeNovo => SaidaBusca::Pedir(self.exibido.clone()),
        }
    }

    /// Roda do mouse: sobre o trilho troca de seção; no resto, rola (`passo` > 0 = para cima).
    pub fn roda(&mut self, mx: f32, my: f32, passo: i32) {
        let (x, y) = self.no_painel(mx, my);
        let [tx, ty, tw, th] = self.trilho;
        if hit(x, y, tx, ty, tw, th) {
            self.trocar_secao(-passo.signum());
        } else {
            self.rolar(-passo as f32 * WHEEL_STEP);
        }
    }

    /// Poses fixas dos prints e testes (`MINE_RS_TEST_MUSH_BUSCA`). `secao:<chave>` é aplicada depois da ficha chegar
    /// (`MushOverlay::busca_pose`).
    pub fn test_pose(&mut self, pose: &str) -> SaidaBusca {
        let (nome, arg) = pose.split_once(':').unwrap_or((pose, ""));
        match nome {
            "vazio" | "secao" => SaidaBusca::Nada,
            "digitar" => {
                self.digitar(arg);
                SaidaBusca::Nada
            }
            "nick" | "invalido" => SaidaBusca::Pedir(arg.to_string()),
            "rolar" => {
                self.rolagem += arg.parse::<f32>().unwrap_or(1.0) * WHEEL_STEP;
                SaidaBusca::Nada
            }
            _ => {
                eprintln!("[Mush Busca] pose desconhecida: {pose}");
                SaidaBusca::Nada
            }
        }
    }

    /// As poses que o `test_pose` conhece.
    #[cfg(test)]
    pub const POSES: [&'static str; 6] = ["vazio", "digitar", "nick", "secao", "rolar", "invalido"];

    // ------------------------------------------------------------------------------------------- desenho

    /// Um quadro da busca dentro do painel (a transformação do painel já está no `ui`). Lê a API só pela geração.
    #[allow(clippy::too_many_arguments)]
    pub fn desenhar(&mut self, ui: &mut UiBatch, k: &Kit, ov: &MushOverlay, mouse: (f32, f32), message: Option<(&str, &str)>, t: f64, h: f32) {
        let now = Instant::now();
        self.anim.dt = self.ultimo.map_or(1.0 / 60.0, |l| now.duration_since(l).as_secs_f32().min(0.1));
        self.anim.on = ov.cfg.animations;
        self.ultimo = Some(now);
        self.transform = k.base;
        self.altura = h;
        self.conferir_alvo(&ov.rows);
        self.sincronizar(&ov.api, &ov.rows, ov.mode);
        self.atualizar_textos(&ov.api, now);
        self.atualizar_sugestoes(&ov.rows);
        self.areas.clear();
        let (mx, my) = self.no_painel(mouse.0, mouse.1);
        let f = k.f;
        // Cabeçalho.
        let ik = 0.5;
        k.icon(ui, Icon::Search, PAD, HEAD_H / 2.0 - ICON * ik / 2.0, ik, tema::TEXTO);
        f.bold.draw(ui, TITULO, PAD + ICON * ik + 6.0, k.mid(0.0, HEAD_H, &f.bold), k.c(tema::TEXTO), 0.0);
        f.font.right(ui, DICA_TOPO, BUSCA_W - PAD, k.mid(0.0, HEAD_H, &f.font), k.c(tema::TEXTO_FRACO));
        self.desenhar_campo(ui, k, now);
        // Corpo.
        let fundo = h - 30.0;
        let ficha = self.ficha.clone();
        self.altura_pedida = f32::MAX;
        match (self.corpo(), ficha.as_deref()) {
            (Corpo::Ficha, Some(p)) => self.desenhar_ficha(ui, k, p, mx, my, fundo),
            (Corpo::FichaApagada, Some(p)) => {
                self.desenhar_ficha(ui, &k.with_alpha(k.a * 0.5), p, mx, my, fundo);
                // A ficha anterior é só fundo enquanto a nova carrega: o trilho não recebe clique.
                self.areas.retain(|a| !matches!(a.1, AcaoBusca::Secao(_)));
            }
            (Corpo::Esqueleto, _) => esqueleto(ui, k, t, &self.aviso_carga),
            (Corpo::NaoExiste | Corpo::Erro, _) => {
                let y = self.cartao_mensagem(ui, k, mx, my, now);
                self.sem_ficha(ui, k, ov, mx, my, y, fundo, message, t);
            }
            _ => self.sem_ficha(ui, k, ov, mx, my, CORPO_Y, fundo, message, t),
        }
        // Rodapé.
        let ry = h - 24.0;
        k.caption(ui, &self.rodape, PAD, k.mid(ry, RODAPE_H, &f.small), BUSCA_W / 2.0, t::TEXT_2);
        f.small.draw(ui, DICA_RODAPE, BUSCA_W - PAD - f.small.width(DICA_RODAPE), k.mid(ry, RODAPE_H, &f.small), k.c(tema::TEXTO_FRACO), 0.0);
        self.desenhar_sugestoes(ui, k, mx, my);
    }

    fn desenhar_campo(&mut self, ui: &mut UiBatch, k: &Kit, now: Instant) {
        let f = k.f;
        let (x, w) = (PAD, BUSCA_W - 2.0 * PAD);
        let caret = !self.selecionado && (now.duration_since(self.aberta).as_secs_f32() / CARET_S) as u32 % 2 == 0;
        if let Some(r) = k.search(ui, x, CAMPO_Y, w, CONTROL_H, &self.campo, MARCADOR, 1.0, caret) {
            self.areas.push((r, AcaoBusca::Limpar));
        }
        let tx = Kit::search_text_x(x);
        let ty = k.mid(CAMPO_Y, CONTROL_H, &f.font);
        if self.campo.is_empty() {
            // O campo está sempre em foco: o marcador fica até a primeira letra.
            k.body(ui, MARCADOR, tx, ty, w - (tx - x) - t::SPACE_2, t::TEXT_2);
        } else if self.selecionado {
            let (c0, c1) = f.font.cap();
            k.rect(ui, tx - 1.0, ty + c0 - 3.0, f.font.width(&self.campo) + 2.0, c1 - c0 + 6.0, fade(t::ACCENT, 0.45));
        }
        if self.estado == EstadoBusca::Invalido {
            k.outline(ui, x, CAMPO_Y, w, CONTROL_H, t::RADIUS_S, t::DANGER);
        }
    }

    /// Cartão de mensagem (não existe, nick falso, erro, fila cheia) com o botão de ação; devolve onde o corpo
    /// continua. O nick falso com o dono conhecido e o com o dono desconhecido têm a mesma forma.
    fn cartao_mensagem(&mut self, ui: &mut UiBatch, k: &Kit, mx: f32, my: f32, now: Instant) -> f32 {
        let f = k.f;
        let (x, y, w, h) = (PAD, CORPO_Y, BUSCA_W - 2.0 * PAD, CARTAO_PERFIL_H);
        k.card(ui, x, y, w, h, 0.0);
        let (titulo, legenda) = match &self.estado {
            EstadoBusca::Erro(d) => ("Sem resposta da API do Mush", d.as_str()),
            EstadoBusca::Cheia => ("Na fila, aguarde", "Muitas buscas esperando a API do Mush: tente de novo em instantes"),
            EstadoBusca::NaoExiste if self.real.is_some() => ("Nick falso (disfarce)", self.aviso.as_str()),
            EstadoBusca::NaoExiste if self.pode_uuid => ("Nick falso ou trocado", "A conta deste nick na partida ainda é desconhecida"),
            _ => ("Ninguém usa esse nick no Mush", "Pode ser um nick fake (disfarce) ou o nome foi trocado"),
        };
        let (rotulo, acao, ativo) = match &self.estado {
            EstadoBusca::Erro(_) => ("Tentar de novo", AcaoBusca::TentarDeNovo, self.erro_em.is_none_or(|t| now.duration_since(t) >= crate::mush::RETENTAR)),
            EstadoBusca::Cheia => ("Tentar de novo", AcaoBusca::TentarDeNovo, true),
            _ if self.real.is_some() => (self.rotulo_real.as_str(), AcaoBusca::AbrirReal, true),
            _ if self.pode_uuid => ("Buscar pela UUID da partida", AcaoBusca::BuscarUuid, true),
            _ => ("", AcaoBusca::Limpar, false),
        };
        let bw = if rotulo.is_empty() { 0.0 } else { k.button_w(rotulo) };
        let (y1, y2) = k.two_lines(y, h, &f.bold, 3.0, &f.small);
        let texto_w = w - 32.0 - if bw > 0.0 { bw + 16.0 } else { 0.0 };
        k.label(ui, titulo, x + 16.0, y1, texto_w, t::TEXT);
        k.caption(ui, legenda, x + 16.0, y2, texto_w, t::TEXT_2);
        if !rotulo.is_empty() {
            let (bx, by) = (x + w - 16.0 - bw, y + (h - CONTROL_H) / 2.0);
            let hv = self.anim.hover(key("botao", 0), ativo && hit(mx, my, bx, by, bw, CONTROL_H));
            let kb = if ativo { k.with_alpha(k.a) } else { k.with_alpha(k.a * 0.5) };
            kb.button(ui, rotulo, bx, by, bw, CONTROL_H, hv, if acao == AcaoBusca::TentarDeNovo { Btn::Secondary } else { Btn::Primary });
            if ativo {
                self.areas.push(([bx, by, bw, CONTROL_H], acao));
            }
        }
        y + h + 6.0
    }

    fn faixa_aviso(&self, ui: &mut UiBatch, k: &Kit, y: f32) {
        let w = BUSCA_W - 2.0 * PAD;
        k.round(ui, PAD, y, w, AVISO_H, t::RADIUS_S, tema::DISFARCADO_FUNDO);
        k.label(ui, &self.aviso, PAD + 10.0, k.mid(y, AVISO_H, &k.f.bold), w - 20.0, tema::DISFARCADO);
    }

    /// Corpo sem ficha: os chips das buscas recentes, a legenda e a tabela da partida (linhas clicáveis).
    #[allow(clippy::too_many_arguments)]
    fn sem_ficha(&mut self, ui: &mut UiBatch, k: &Kit, ov: &MushOverlay, mx: f32, my: f32, y0: f32, fundo: f32, message: Option<(&str, &str)>, t: f64) {
        let f = k.f;
        let mut y = y0;
        if !self.recentes.is_empty() {
            let mut x = PAD;
            let cy = y + (22.0 - Kit::chip_h()) / 2.0;
            for (i, r) in self.recentes.iter().take(RECENTES_CHIPS).enumerate() {
                let w = k.chip_w(r);
                if x + w > BUSCA_W - PAD {
                    break;
                }
                let hv = self.anim.hover(key("recente", i), hit(mx, my, x, cy, w, Kit::chip_h()));
                k.chip_cor(ui, r, x, cy, mix(t::ELEVATED_HOVER, t::HOVER_LINE, hv), t::TEXT_2);
                self.areas.push(([x, cy, w, Kit::chip_h()], AcaoBusca::Recente(i)));
                x += w + 6.0;
            }
            y += 26.0;
        }
        let (legenda, cor) = if self.estado == EstadoBusca::Invalido { (LEGENDA_INVALIDA, t::DANGER) } else { (LEGENDA_TABELA, t::TEXT_2) };
        k.caption(ui, legenda, PAD, k.mid(y, 14.0, &f.small), BUSCA_W - 2.0 * PAD, cor);
        y += 18.0;
        if let Some((msg, detail)) = message {
            k.label_center(ui, msg, BUSCA_W / 2.0, y + 10.0, t::TEXT);
            f.small.center(ui, detail, BUSCA_W / 2.0, y + 26.0, k.c(tema::TEXTO_FRACO));
            self.altura_pedida = y + 40.0 + 36.0;
            return;
        }
        let Some(tb) = ov.layout_busca.as_ref() else { return };
        // A tabela usa a escala do painel (só encolhe na largura se o conteúdo dela for maior que o corpo); as linhas
        // que não cabem até o rodapé são cortadas.
        let disp = BUSCA_W - 2.0 * PAD;
        let kk = 1.0f32.min(disp / tb.width);
        let tx = PAD + (disp - tb.width * kk) / 2.0;
        self.altura_pedida = y + ov.altura_tabela() * kk + 30.0 + 6.0;
        self.hover.clear();
        for i in 0..ov.rows.len() {
            let (top, bh) = MushOverlay::faixa_da_linha(f, 0.0, i);
            let r = [tx + crate::mush::ROW_INSET * kk, y + top * kk, (tb.width - 2.0 * crate::mush::ROW_INSET) * kk, bh * kk];
            let sob = hit(mx, my, r[0], r[1], r[2], r[3]);
            self.hover.push(self.anim.hover(key("linha", i), sob));
            if r[1] + r[3] <= fundo {
                self.areas.push((r, AcaoBusca::Linha(i)));
            }
        }
        let hover = &self.hover;
        // O popup das sugestões cobre o topo da tabela e o rodapé, o fim: o que fica fora não é desenhado.
        let topo = self.fim_sugestoes().map_or(f32::MIN, |fim| (fim - y) / kk);
        let corte = (topo, (fundo - y) / kk);
        let saved = ui.clip_y;
        k.scaled(ui, kk, tx, y, |ui| {
            ui.clip_y = Some(corte);
            ov.desenhar_tabela(ui, f, tb, tb.width, 0.0, t, k.px / kk, hover, true);
        });
        ui.clip_y = saved;
    }

    /// A altura que o corpo pediu no último quadro (o painel encolhe até ela, sem buraco embaixo da tabela).
    pub fn altura_pedida(&self) -> f32 {
        self.altura_pedida
    }

    /// O pé do popup das sugestões, se ele está aberto.
    fn fim_sugestoes(&self) -> Option<f32> {
        (self.sug_aberta && !self.sugestoes.is_empty()).then(|| CAMPO_Y + CONTROL_H + 2.0 + self.sugestoes.len() as f32 * SUG_H + 8.0)
    }

    /// A ficha: cartão do perfil, aviso, trilho de seções e o conteúdo da seção escolhida.
    #[allow(clippy::too_many_arguments)]
    fn desenhar_ficha(&mut self, ui: &mut UiBatch, k: &Kit, p: &Perfil, mx: f32, my: f32, fundo: f32) {
        let f = k.f;
        let (x, y, w, h) = (PAD, CORPO_Y, BUSCA_W - 2.0 * PAD, CARTAO_PERFIL_H);
        k.card(ui, x, y, w, h, 0.0);
        // Avatar: a inicial sobre a cor do rank.
        let (ax, ay, r) = (x + 12.0 + 16.0, y + h / 2.0, 16.0);
        ui.circle(ax, ay, r, k.c(fade(p.rank_cor, 0.35)));
        f.bold.center(ui, &self.inicial, ax, k.mid(ay - r, 2.0 * r, &f.bold), k.c(t::TEXT));
        // Nick e chips, o bloco centrado no cartão.
        let nx = x + 60.0;
        let bloco = 20.0 + 4.0 + Kit::chip_h();
        let topo = y + (h - bloco) / 2.0;
        k.title(ui, &p.nick, nx, k.mid_title(topo, 20.0), p.rank_cor);
        let cy = topo + 24.0;
        let mut cx = nx;
        cx += k.chip_cor(ui, &p.rank, cx, cy, fade(p.rank_cor, 0.35), t::TEXT) + 6.0;
        cx += if p.original { k.chip_cor(ui, "Original", cx, cy, fade(t::SUCCESS, 0.3), t::TEXT) } else { k.chip_cor(ui, "Pirata", cx, cy, t::ELEVATED_HOVER, t::TEXT_2) } + 6.0;
        if self.voce {
            cx += k.chip_cor(ui, "VOCÊ", cx, cy, tema::VOCE_FUNDO, tema::VOCE_TEXTO) + 6.0;
        }
        // Status: bolinha e o texto num chip.
        let sw = f.small.width(&self.visto) + t::SPACE_3 + 8.0;
        k.round(ui, cx, cy, sw, Kit::chip_h(), t::RADIUS_S, t::ELEVATED_HOVER);
        ui.circle(cx + 8.0, cy + Kit::chip_h() / 2.0, 2.5, k.c(if p.online { t::SUCCESS } else { tema::ESPECTADOR }));
        f.small.draw(ui, &self.visto, cx + 14.0, k.mid(cy, Kit::chip_h(), &f.small), k.c(t::TEXT_2), 0.0);
        // Coluna da direita.
        let right = x + w - 12.0;
        for (i, s) in [&p.desde, &p.amigos, &p.medalhas].into_iter().enumerate() {
            let ly = y + 8.0 + i as f32 * 14.0;
            f.small.draw(ui, s, right - f.small.width(s), k.mid(ly, 14.0, &f.small), k.c(t::TEXT_2), 0.0);
        }
        let mut y0 = y + h + 8.0;
        if !self.aviso.is_empty() {
            self.faixa_aviso(ui, k, y + h + 6.0);
            y0 += AVISO_H + 6.0;
        }
        if self.ordem.is_empty() {
            k.body_center(ui, SEM_MINIGAME, BUSCA_W / 2.0, k.mid(y0 + 10.0, 20.0, &f.font), t::TEXT_2);
            return;
        }
        self.desenhar_trilho(ui, k, p, mx, my, y0, fundo);
        self.desenhar_secao(ui, k, p, y0, fundo);
    }

    #[allow(clippy::too_many_arguments)]
    fn desenhar_trilho(&mut self, ui: &mut UiBatch, k: &Kit, p: &Perfil, mx: f32, my: f32, y0: f32, fundo: f32) {
        let f = k.f;
        let alto = fundo - y0;
        self.trilho = [PAD, y0, RAIL_W, alto];
        let total = self.ordem.len() as f32 * TRILHO_LINHA;
        let alvo = (self.secao as f32 * TRILHO_LINHA + TRILHO_LINHA / 2.0 - alto / 2.0).clamp(0.0, (total - alto).max(0.0));
        let off = self.anim.ease(key("trilho", 0), alvo, t::MOTION_OPEN);
        let saved = ui.clip_y;
        ui.clip_y = Some((y0, fundo));
        let py = self.anim.ease(key("pilula", 0), self.secao as f32 * TRILHO_LINHA, t::MOTION_OPEN) + y0 - off;
        for i in 0..self.ordem.len() {
            let ry = y0 + i as f32 * TRILHO_LINHA - off;
            let sob = i != self.secao && hit(mx, my, PAD, ry, RAIL_W, TRILHO_LINHA) && my >= y0 && my < fundo;
            let hv = self.anim.hover(key("trilho", i + 1), sob);
            if hv > 0.01 {
                k.round(ui, PAD, ry, RAIL_W, TRILHO_LINHA, t::RADIUS_S, fade(t::ELEVATED_HOVER, hv));
            }
            if ry + TRILHO_LINHA > y0 && ry < fundo {
                self.areas.push(([PAD, ry.max(y0), RAIL_W, (ry + TRILHO_LINHA).min(fundo) - ry.max(y0)], AcaoBusca::Secao(i)));
            }
        }
        k.round(ui, PAD, py, RAIL_W, TRILHO_LINHA, t::RADIUS_S, t::ACCENT);
        for (i, &s) in self.ordem.iter().enumerate() {
            let ry = y0 + i as f32 * TRILHO_LINHA - off;
            if ry + TRILHO_LINHA <= y0 || ry >= fundo {
                continue;
            }
            let sec = &p.secoes[s];
            let sel = i == self.secao;
            let (c1, c2) = if sel { (t::ON_ACCENT, t::ON_ACCENT) } else { (t::TEXT, t::TEXT_2) };
            let nw = f.small.width(&sec.modos);
            k.body(ui, &sec.titulo, PAD + 10.0, k.mid(ry, TRILHO_LINHA, &f.font), RAIL_W - 26.0 - nw, c1);
            f.small.draw(ui, &sec.modos, PAD + RAIL_W - 10.0 - nw, k.mid(ry, TRILHO_LINHA, &f.small), k.c(c2), 0.0);
        }
        ui.clip_y = saved;
    }

    /// O conteúdo da seção: os destaques e os cartões dos modos em alvenaria, com rolagem.
    fn desenhar_secao(&mut self, ui: &mut UiBatch, k: &Kit, p: &Perfil, y0: f32, fundo: f32) {
        let f = k.f;
        let Some(&si) = self.ordem.get(self.secao) else { return };
        let sec = &p.secoes[si];
        let escala = k.px;
        if self.medida.as_ref().is_none_or(|m| m.secao != si || m.escala != escala) {
            self.medida = Some(medir(f, sec, si, escala));
        }
        let Some(m) = self.medida.as_ref() else { return };
        let cx = CONTEUDO_X;
        self.rolagem_max = (m.altura - (fundo - y0)).max(0.0);
        self.rolagem = self.rolagem.clamp(0.0, self.rolagem_max);
        let off = self.anim.ease(key("rolagem", si), self.rolagem, t::MOTION_OPEN);
        let saved = ui.clip_y;
        ui.clip_y = Some((y0, fundo));
        let y = y0 - off;
        for (i, d) in sec.destaques.iter().enumerate() {
            let x = cx + i as f32 * (DESTAQUE_W + DESTAQUE_GAP);
            k.card(ui, x, y, DESTAQUE_W, DESTAQUE_H, 0.0);
            // Rótulo, valor e (se houver) a legenda com o mesmo espaço entre as maiúsculas, o bloco no centro do cartão.
            let (cs, cb) = (f.small.cap_height(), f.bold.cap_height());
            // Rótulo, valor e legenda sempre nas mesmas alturas em todos os cartões (o bloco das três linhas no centro).
            let legenda = !d.legenda.is_empty();
            let bloco = cs + DESTAQUE_ENTRE + cb + DESTAQUE_ENTRE + cs;
            let topo = y + (DESTAQUE_H - bloco) / 2.0;
            let y_rotulo = k.snap(topo - f.small.cap().0);
            let y_valor = k.snap(topo + cs + DESTAQUE_ENTRE - f.bold.cap().0);
            let y_legenda = k.snap(topo + cs + cb + 2.0 * DESTAQUE_ENTRE - f.small.cap().0);
            // Rótulo comprido ("MAIOR SEQUÊNCIA") perde o espaçamento e, se preciso, é cortado: nada sai do cartão.
            if f.small.width_t(&d.rotulo, OVERLINE_TRACKING) <= DESTAQUE_W - 16.0 {
                k.overline(ui, &d.rotulo, x + 8.0, y_rotulo, t::TEXT_2);
            } else {
                k.caption(ui, &d.rotulo, x + 8.0, y_rotulo, DESTAQUE_W - 16.0, t::TEXT_2);
            }
            f.bold.formatted(ui, &d.valor, x + 8.0, y_valor, k.c(t::TEXT), false);
            if legenda {
                k.caption(ui, &d.legenda, x + 8.0, y_legenda, DESTAQUE_W - 16.0, t::TEXT_2);
            }
        }
        // O título desce o bastante para o bloco (das maiúsculas do título ao pé da última linha) ficar no centro do
        // cartão: a folga de cima igual à de baixo.
        let desce = CARTAO_PE + ROW / 2.0 - CARTAO_TOPO / 2.0 - (f.bold.cap_height() - f.small.cap_height()) / 2.0;
        for (c, &(col, cy, ch, cw)) in sec.cartoes.iter().zip(&m.cartoes) {
            let (x, yy) = (cx + col as f32 * (CARTAO_W + GAP), y + cy);
            if yy > fundo || yy + ch < y0 {
                continue;
            }
            k.card(ui, x, yy, cw, ch, 0.0);
            let sw = f.font.width(&c.selo);
            k.overline(ui, &c.titulo, x + 10.0, k.mid(yy + desce, CARTAO_TOPO, &f.small), t::TEXT_2);
            if !c.selo.is_empty() {
                f.font.formatted(ui, &c.selo, x + cw - CARTAO_LADO - sw, k.mid(yy + desce, CARTAO_TOPO, &f.font), k.c(t::TEXT), true);
            }
            if !c.colunas.is_empty() {
                // Cartão com colunas (missões): os títulos numa linha, os números alinhados à direita de cada coluna.
                let (direitas, rotulo_max) = colunas_do_cartao(f, c, cw);
                let hy = yy + CARTAO_TOPO;
                for (i, h) in c.colunas.iter().enumerate() {
                    f.small.draw(ui, h, x + direitas[i] - f.small.width(h), k.mid(hy, ROW, &f.small), k.c(t::TEXT_2), 0.0);
                }
                for (j, l) in c.linhas.iter().enumerate() {
                    let ly = hy + (j + 1) as f32 * ROW;
                    k.body(ui, &l.rotulo, x + CARTAO_LADO, k.mid(ly, ROW, &f.font), rotulo_max, t::TEXT_2);
                    for (i, v) in std::iter::once(&l.valor).chain(&l.extras).enumerate().take(c.colunas.len()) {
                        f.bold.draw(ui, v, x + direitas[i] - f.bold.width(v), k.mid(ly, ROW, &f.bold), k.c(t::TEXT), 0.0);
                    }
                }
                continue;
            }
            for (j, l) in c.linhas.iter().enumerate() {
                let ly = yy + CARTAO_TOPO + j as f32 * ROW;
                let vmax = cw / 2.0;
                let vw = f.bold.width(&l.valor).min(vmax);
                k.body(ui, &l.rotulo, x + CARTAO_LADO, k.mid(ly, ROW, &f.font), cw - 2.0 * CARTAO_LADO - CARTAO_ENTRE - vw, t::TEXT_2);
                f.bold.draw_fit(ui, &l.valor, x + cw - CARTAO_LADO - vw, k.mid(ly, ROW, &f.bold), vmax, k.c(if l.cor == 0 { t::TEXT } else { l.cor }));
            }
        }
        ui.clip_y = saved;
        k.scrollbar(ui, BUSCA_W - PAD + 3.0, y0, fundo - y0, off, self.rolagem_max);
    }

    fn desenhar_sugestoes(&mut self, ui: &mut UiBatch, k: &Kit, mx: f32, my: f32) {
        let f = k.f;
        let ks = k.solid();
        let Some(fim) = self.fim_sugestoes() else { return };
        let (x, y, w) = (PAD, CAMPO_Y + CONTROL_H + 2.0, BUSCA_W - 2.0 * PAD);
        let h = fim - y;
        ks.shadow(ui, x, y, w, h, t::RADIUS_M, t::SPACE_3);
        ks.round(ui, x, y, w, h, t::RADIUS_M, t::SURFACE_SOLID);
        ks.outline(ui, x, y, w, h, t::RADIUS_M, t::LINE);
        for (i, s) in self.sugestoes.iter().enumerate() {
            let ly = y + 4.0 + i as f32 * SUG_H;
            let sob = hit(mx, my, x + 4.0, ly, w - 8.0, SUG_H);
            let hv = self.anim.hover(key("sugestao", i), sob || self.sug_sel == Some(i));
            if hv > 0.01 {
                ks.round(ui, x + 4.0, ly, w - 8.0, SUG_H, t::RADIUS_S, fade(t::ELEVATED_HOVER, hv));
            }
            if self.sug_sel == Some(i) {
                ks.rect(ui, x + 4.0, ly + 4.0, 2.0, SUG_H - 8.0, t::ACCENT);
            }
            ui.circle(x + 16.0, ly + SUG_H / 2.0, 3.0, ks.c(s.cor));
            ks.label(ui, &s.nick, x + 26.0, ks.mid(ly, SUG_H, &f.bold), w / 2.0, t::TEXT);
            let (rot, bg, fg) = match (s.disfarcado, s.origem) {
                (true, _) => ("DISFARÇADO", tema::DISFARCADO_FUNDO, tema::DISFARCADO),
                (false, Origem::Partida) => ("na partida", t::ELEVATED_HOVER, t::TEXT_2),
                (false, Origem::Recente) => ("recente", t::ELEVATED_HOVER, t::TEXT_2),
                (false, Origem::Voce) => ("você", tema::VOCE_FUNDO, tema::VOCE_TEXTO),
            };
            let cw = ks.chip_w(rot);
            ks.chip_cor(ui, rot, x + w - 10.0 - cw, ly + (SUG_H - Kit::chip_h()) / 2.0, bg, fg);
            self.areas.push(([x + 4.0, ly, w - 8.0, SUG_H], AcaoBusca::Sugestao(i)));
        }
    }
}

/// Esqueleto (Carregando sem ficha anterior): o cartão do perfil com a mensagem ("Buscando X…", a fila ou o limite
/// da API) e 4 destaques e o trilho com o brilho correndo.
fn esqueleto(ui: &mut UiBatch, k: &Kit, t: f64, msg: &str) {
    let (x, y, w, h) = (PAD, CORPO_Y, BUSCA_W - 2.0 * PAD, CARTAO_PERFIL_H);
    k.card(ui, x, y, w, h, 0.0);
    k.label_center(ui, msg, x + w / 2.0, k.mid(y, h, &k.f.bold), t::TEXT);
    let cy = y + h + 8.0;
    for i in 0..4 {
        let cx = CONTEUDO_X + i as f32 * (DESTAQUE_W + DESTAQUE_GAP);
        k.card(ui, cx, cy, DESTAQUE_W, DESTAQUE_H, 0.0);
        barra(ui, k, cx + 8.0, cy + 12.0, 50.0, 6.0, t, i + 2);
        barra(ui, k, cx + 8.0, cy + 26.0, 70.0, 10.0, t, i + 2);
    }
    for i in 0..5 {
        barra(ui, k, PAD + 10.0, cy + 8.0 + i as f32 * TRILHO_LINHA, 90.0, 8.0, t, i + 6);
    }
}

/// Os blocos do esqueleto e o brilho: mais fortes que os do overlay (a busca é tela de leitura, sobre o painel
/// opaco).
const ESQUELETO: u32 = 0x2EFF_FFFF;
const ESQUELETO_BRILHO: u32 = 0x4CFF_FFFF;

/// Barra de esqueleto com o brilho passando.
#[allow(clippy::too_many_arguments)]
fn barra(ui: &mut UiBatch, k: &Kit, x: f32, y: f32, w: f32, h: f32, t: f64, i: usize) {
    k.round(ui, x, y, w, h, h / 2.0, ESQUELETO);
    let shift = ((t * 1.4 + i as f64 * 0.07) % 1.4) as f32 - 0.2;
    let bw = 20.0f32.min(w);
    let bx = (x + shift * (w - bw)).clamp(x, x + w - bw);
    ui.hgradient(bx, y + 1.0, bw, h - 2.0, k.c(ESQUELETO_BRILHO & 0xFF_FFFF), k.c(ESQUELETO_BRILHO));
}

/// A alvenaria da seção: cada cartão vai para a coluna mais curta.
/// As colunas de um cartão de missões, relativas à borda esquerda dele: a borda direita de cada coluna (a mais larga
/// entre o título e os números) e quanto sobra para o rótulo da linha. Não aloca.
fn colunas_do_cartao(f: &crate::mush::MushFonts, c: &perfil::Cartao, largura: f32) -> ([f32; 3], f32) {
    let mut direitas = [0.0f32; 3];
    let mut borda = largura - CARTAO_LADO;
    for i in (0..c.colunas.len().min(3)).rev() {
        let mut w = f.small.width(c.colunas[i]);
        for l in &c.linhas {
            let v = if i == 0 { Some(&l.valor) } else { l.extras.get(i - 1) };
            w = w.max(v.map_or(0.0, |v| f.bold.width(v)));
        }
        direitas[i] = borda;
        borda -= w + CARTAO_ENTRE;
    }
    (direitas, borda - CARTAO_LADO)
}

/// A largura que o cartão precisa para nada sair cortado (título com o selo, e cada linha com o rótulo e o número ou
/// as colunas).
fn largura_do_cartao(f: &crate::mush::MushFonts, c: &perfil::Cartao) -> f32 {
    let titulo = f.small.width_t(&c.titulo, OVERLINE_TRACKING) + CARTAO_ENTRE + f.font.width(&c.selo);
    let linhas = if c.colunas.is_empty() {
        c.linhas.iter().map(|l| f.font.width(&l.rotulo) + CARTAO_ENTRE + f.bold.width(&l.valor)).fold(0.0, f32::max)
    } else {
        let (_, sobra) = colunas_do_cartao(f, c, 0.0);
        c.linhas.iter().map(|l| f.font.width(&l.rotulo)).fold(0.0, f32::max) - sobra - CARTAO_LADO
    };
    titulo.max(linhas) + 2.0 * CARTAO_LADO
}

/// A alvenaria da seção: cada cartão vai para a coluna mais curta; o que não cabe na meia largura ocupa as duas, logo
/// abaixo da mais comprida.
fn medir(f: &crate::mush::MushFonts, sec: &perfil::Secao, si: usize, escala: f32) -> Medida {
    let base = if sec.destaques.is_empty() { 0.0 } else { DESTAQUE_H + GAP };
    let mut colunas = [0.0f32; 2];
    let mut cartoes = Vec::with_capacity(sec.cartoes.len());
    for c in &sec.cartoes {
        let titulos = if c.colunas.is_empty() { 0.0 } else { ROW };
        let h = CARTAO_TOPO + titulos + ROW * c.linhas.len() as f32 + CARTAO_PE;
        if largura_do_cartao(f, c) > CARTAO_W {
            let y = colunas[0].max(colunas[1]);
            cartoes.push((0, base + y, h, CONTEUDO_W));
            colunas = [y + h + GAP; 2];
            continue;
        }
        let col = if colunas[1] < colunas[0] { 1 } else { 0 };
        cartoes.push((col, base + colunas[col], h, CARTAO_W));
        colunas[col] += h + GAP;
    }
    let altura = base + colunas[0].max(colunas[1]) - if sec.cartoes.is_empty() { GAP.min(base) } else { GAP };
    Medida { secao: si, escala, cartoes, altura: altura.max(0.0) }
}

/// O texto colado no campo: até a primeira quebra de linha, sem espaços nas pontas e sem o `@` ou a `/` do começo
/// (quem copia "@Fulano" do chat ou "/tell Fulano").
pub fn limpar_colado(s: &str) -> String {
    let linha = s.lines().next().unwrap_or_default().trim();
    linha.trim_start_matches(['@', '/']).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mush::tests::{board, cfg, entry, scene};
    use crate::mush::{MushApi, MushFonts};

    fn overlay() -> MushOverlay {
        let g = crate::mush_jogos::por_titulo("BEDWARS");
        MushOverlay::with_api(cfg(), MushApi::with_demo(true), g)
    }

    fn com_tab(m: &mut MushOverlay) {
        let sb = board("§e§lBED WARS");
        let nomes = ["Jogador1", "Jogador2", "Jogador3", "Jogador4", "Jogador5", "Jogador7", "Eu"];
        let tab = nomes.iter().enumerate().map(|(i, n)| entry(n, 0x1000_0000_0000_4000_8000_0000_0000_0001 + i as u128)).collect();
        m.preparar_linhas(&scene(tab, &sb));
    }

    fn aberta(pre: Option<&str>) -> MushOverlay {
        let mut m = overlay();
        m.open = 1.0;
        com_tab(&mut m);
        m.abrir_busca(pre, [Some(KeyCode::KeyG), Some(KeyCode::Enter)]);
        m
    }

    fn b(m: &mut MushOverlay) -> &mut Busca {
        m.busca.as_mut().unwrap()
    }

    #[test]
    fn repeticao_do_g_e_do_enter_ignorada_ate_soltar() {
        let mut m = aberta(Some("Jogador7"));
        // O Enter que abriu (e a repetição dele) não busca; o G segurado não digita.
        assert!(!m.busca_tecla(KeyCode::Enter, None, false, false, false));
        assert!(!m.busca_tecla(KeyCode::Enter, None, true, false, false));
        assert!(!m.busca_tecla(KeyCode::KeyG, Some("g"), true, false, false));
        assert_eq!(b(&mut m).campo(), "Jogador7");
        assert_eq!(*b(&mut m).estado(), EstadoBusca::Vazio, "nada buscado");
        m.busca_soltar(KeyCode::Enter);
        m.busca_tecla(KeyCode::Enter, None, false, false, false);
        assert_eq!(*b(&mut m).estado(), EstadoBusca::Pronto, "a demo responde na hora");
        m.busca_soltar(KeyCode::KeyG);
        m.busca_tecla(KeyCode::KeyG, Some("g"), false, false, false);
        assert_eq!(b(&mut m).campo(), "g", "texto selecionado é substituído");
    }

    #[test]
    fn texto_selecionado_e_substituido_e_esc_em_dois_tempos() {
        let mut m = aberta(Some("Jogador7"));
        m.busca_tecla(KeyCode::KeyA, Some("a"), false, false, false);
        m.busca_tecla(KeyCode::KeyB, Some("b"), false, false, false);
        assert_eq!(b(&mut m).campo(), "ab");
        assert!(!m.busca_tecla(KeyCode::Escape, None, false, false, false), "1º Esc limpa");
        assert_eq!(b(&mut m).campo(), "");
        assert!(m.busca_tecla(KeyCode::Escape, None, false, false, false), "2º Esc fecha");
        // Com a ficha na tela, Esc fecha direto.
        let mut m = aberta(None);
        m.busca_pose("nick:Jogador7");
        assert!(m.busca_tecla(KeyCode::Escape, None, false, false, false));
    }

    #[test]
    fn colar_tira_arroba_e_barra() {
        assert_eq!(limpar_colado("@Fulano\nresto"), "Fulano");
        assert_eq!(limpar_colado("  /Fulano_2  "), "Fulano_2");
        assert_eq!(limpar_colado(""), "");
    }

    #[test]
    fn tab_circula_secoes_e_completa_a_sugestao() {
        let mut m = aberta(None);
        m.busca_pose("nick:Jogador7");
        let n = b(&mut m).ordem.len();
        assert!(n > 3, "{n}");
        assert_eq!(b(&mut m).secao, 0);
        let primeira = b(&mut m).ordem[0];
        assert_eq!(b(&mut m).ficha.as_ref().unwrap().secoes[primeira].chave, "bedwars", "o jogo detectado primeiro");
        m.busca_tecla(KeyCode::Tab, None, false, false, false);
        assert_eq!(b(&mut m).secao, 1);
        m.busca_tecla(KeyCode::Tab, None, false, false, true);
        m.busca_tecla(KeyCode::Tab, None, false, false, true);
        assert_eq!(b(&mut m).secao, n - 1, "Shift+Tab volta e dá a volta");
        // Com sugestões abertas, Tab completa o nick.
        let mut m = aberta(None);
        m.busca_pose("digitar:jogador5");
        let rows = std::mem::take(&mut m.rows);
        b(&mut m).atualizar_sugestoes(&rows);
        m.rows = rows;
        assert_eq!(b(&mut m).sugestoes[0].nick, "Jogador5");
        m.busca_tecla(KeyCode::Tab, None, false, false, false);
        assert_eq!(b(&mut m).campo(), "Jogador5");
    }

    #[test]
    fn estados_da_demo() {
        // O rodapé do carregando: a fila e o limite da API.
        for (nick, rodape) in [("fila", "Na fila: 3º"), ("limite", "Limite da API: volta em 12 s"), ("carregando", "Buscando carregando…")] {
            let mut m = aberta(None);
            m.busca_pose(&format!("nick:{nick}"));
            let api = m.api.clone();
            let bb = b(&mut m);
            bb.atualizar_textos(&api, Instant::now());
            assert_eq!(bb.rodape, rodape);
        }
        for (nick, estado) in [("naoexiste", EstadoBusca::NaoExiste), ("Jogador3", EstadoBusca::NaoExiste), ("carregando", EstadoBusca::Carregando), ("limite", EstadoBusca::Carregando), ("erro", EstadoBusca::Erro("tempo esgotado".into())), ("a!", EstadoBusca::Invalido)] {
            let mut m = aberta(None);
            m.busca_pose(&format!("nick:{nick}"));
            assert_eq!(*b(&mut m).estado(), estado, "{nick}");
        }
        // Só a busca que abriu uma ficha vai para as recentes.
        let mut m = aberta(None);
        for p in ["nick:erro", "nick:naoexiste", "invalido:a!", "nick:Jogador7", "nick:Jogador4", "nick:jogador7"] {
            m.busca_pose(p);
        }
        assert_eq!(b(&mut m).recentes, ["jogador7", "Jogador4"]);
        // O fake com o nick real conhecido: a faixa e o botão da conta original.
        let mut m = aberta(None);
        m.busca_pose("nick:Jogador5");
        assert_eq!(b(&mut m).real.as_deref(), Some("ContaOriginal"));
        let mut m = aberta(None);
        m.busca_pose("nick:Jogador3");
        assert!(b(&mut m).real.is_none() && b(&mut m).pode_uuid, "sem o real: busca pela UUID da partida");
        // Buscado antes das linhas da tab chegarem (primeiro quadro do jogo): o aviso aparece quando elas chegam.
        let mut m = overlay();
        m.abrir_busca(None, [None; 2]);
        m.busca_pose("nick:Jogador5");
        assert!(b(&mut m).real.is_none());
        com_tab(&mut m);
        let mut bb = m.busca.take().unwrap();
        bb.conferir_alvo(&m.rows);
        bb.sincronizar(&m.api, &m.rows, m.mode);
        assert_eq!(bb.real.as_deref(), Some("ContaOriginal"));
        let mut m = aberta(None);
        m.busca_pose("nick:pirata");
        assert!(!b(&mut m).ficha.as_ref().unwrap().original);
    }

    #[test]
    fn test_pose_reconhece_todas_as_poses() {
        let poses = ["vazio", "digitar:Jog", "nick:Jogador7", "secao:duels", "secao:play_time", "secao:missions", "rolar:3", "nick:Jogador3", "nick:naoexiste", "nick:erro", "nick:limite", "nick:carregando", "nick:pirata", "invalido:a!"];
        for p in poses {
            let nome = p.split(':').next().unwrap();
            assert!(Busca::POSES.contains(&nome), "{p}");
        }
        let mut m = aberta(None);
        m.busca_pose("nick:Jogador7");
        for (pose, chave) in [("secao:duels", "duels"), ("secao:play_time", "play_time"), ("secao:missions", "missions")] {
            m.busca_pose(pose);
            let bb = b(&mut m);
            assert_eq!(bb.ficha.as_ref().unwrap().secoes[bb.ordem[bb.secao]].chave, chave);
        }
    }

    // ------------------------------------------------------------------------------------- com as fontes

    fn fontes() -> Option<MushFonts> {
        let mut f = MushFonts::load()?;
        for font in [&mut f.bold, &mut f.font, &mut f.small] {
            let _ = font.build(2, 1, 0);
        }
        Some(f)
    }

    fn quadro(m: &mut MushOverlay, ui: &mut UiBatch, f: &MushFonts, sb: &crate::hud::Scoreboard, mouse: (f32, f32), (w, h): (f32, f32)) {
        ui.clear();
        let nomes = ["Jogador1", "Jogador2", "Jogador3", "Jogador4", "Jogador5", "Jogador7", "Eu"];
        let tab = nomes.iter().enumerate().map(|(i, n)| entry(n, 0x1000_0000_0000_4000_8000_0000_0000_0001 + i as u128)).collect();
        let mut sc = scene(tab, sb);
        sc.mouse = mouse;
        m.draw(ui, f, &sc, w, h, |_, _, _, _, _| {});
    }

    /// As linhas dos cartões com pelo menos 3 px entre elas e os nomes do trilho inteiros (sem "...").
    #[test]
    fn linhas_dos_cartoes_tem_folga_e_o_trilho_nao_corta() {
        let Some(f) = fontes() else {
            eprintln!("sem o jar do lztweaks (MINE_RS_LZ_JAR): teste de medidas pulado");
            return;
        };
        for font in [&f.font, &f.bold] {
            assert!(font.line_height() + 3.0 <= ROW, "linha {} + 3 > {ROW}", font.line_height());
        }
        let v = perfil::demo_resposta("Jogador7", false);
        let perfil::Resposta::Pronto(p) = perfil::montar(&v, perfil::DEMO_AGORA_MS) else { panic!() };
        let mut cortes = Vec::new();
        for s in &p.secoes {
            let livre = RAIL_W - 26.0 - f.small.width(&s.modos);
            if f.font.width(&s.titulo) > livre {
                cortes.push(format!("trilho: {}", s.titulo));
            }
            for d in &s.destaques {
                let max = DESTAQUE_W - 16.0;
                if f.small.width_t(&d.rotulo, OVERLINE_TRACKING) > max || f.small.width(&d.legenda) > max || f.bold.width(&d.valor) > max {
                    cortes.push(format!("destaque {}: {} / {} / {} ({:.1} {:.1} {:.1} > {max:.1})", s.chave, d.rotulo, d.valor, d.legenda, f.small.width_t(&d.rotulo, OVERLINE_TRACKING), f.bold.width(&d.valor), f.small.width(&d.legenda)));
                }
            }
            for c in &s.cartoes {
                // O cartão largo demais para a meia coluna ocupa as duas: nada pode passar da largura inteira.
                if largura_do_cartao(&f, c) > CONTEUDO_W {
                    cortes.push(format!("{} / {}: {:.0} > {CONTEUDO_W}", s.chave, c.titulo, largura_do_cartao(&f, c)));
                }
            }
        }
        assert!(cortes.is_empty(), "{} textos cortados:\n{}", cortes.len(), cortes.join("\n"));
    }

    /// Clique numa linha da tabela (geometria do quadro desenhado) abre a ficha do nick dela.
    #[test]
    fn clique_na_linha_da_tabela_abre_a_ficha() {
        let Some(f) = fontes() else {
            eprintln!("sem o jar do lztweaks (MINE_RS_LZ_JAR): teste do clique pulado");
            return;
        };
        let sb = board("§e§lBED WARS");
        let mut m = aberta(None);
        let mut ui = UiBatch::new(mc_render::ui::Font::empty());
        quadro(&mut m, &mut ui, &f, &sb, (0.0, 0.0), (640.0, 360.0));
        let (r, i) = b(&mut m).areas.iter().find_map(|(r, a)| if let AcaoBusca::Linha(i) = a { Some((*r, *i)) } else { None }).expect("linhas clicáveis");
        let nick = m.rows[i].nick.clone();
        let [a, _, _, d, tx, ty] = b(&mut m).transform;
        let (gx, gy) = (tx + a * (r[0] + r[2] / 2.0), ty + d * (r[1] + r[3] / 2.0));
        assert!(!m.busca_clique(gx, gy, 0));
        assert_eq!(b(&mut m).consulta.as_deref(), Some(nick.to_ascii_lowercase().as_str()));
        assert!(b(&mut m).alvo_tab.as_ref().is_some_and(|(n, _)| *n == nick));
        // Fora do painel fecha.
        assert!(m.busca_clique(1.0, 359.0, 0));
    }

    const POSES_PRINT: [&str; 12] = ["vazio", "digitar:Jog", "nick:Jogador7", "secao:duels", "secao:play_time", "secao:missions", "nick:Jogador3", "nick:Jogador5", "nick:naoexiste", "nick:erro", "nick:carregando", "invalido:a!"];

    fn na_pose(pose: &str) -> MushOverlay {
        let mut m = aberta(None);
        if pose.starts_with("secao:") {
            m.busca_pose("nick:Jogador7");
        }
        m.busca_pose(pose);
        m
    }

    /// Todo texto de caixa (campo, chips, botões, trilho, sugestões, linhas da tabela) centrado nela, em todas as
    /// poses da busca, com e sem vidro e em dois tamanhos de tela.
    #[test]
    fn busca_com_texto_centrado_nas_caixas() {
        let Some(f) = fontes() else {
            eprintln!("sem o jar do lztweaks (MINE_RS_LZ_JAR): teste de alinhamento pulado");
            return;
        };
        let sb = board("§e§lBED WARS");
        let mut erros = Vec::new();
        for tela in [(640.0, 360.0), (427.0, 240.0)] {
            for pose in POSES_PRINT.iter().chain(&["nick:pirata", "nick:limite", "rolar:3"]) {
                for vidro in [true, false] {
                    let mut m = na_pose(pose);
                    m.open = 1.0;
                    let mut ui = UiBatch::new(mc_render::ui::Font::empty());
                    ui.glass_enabled = vidro;
                    // Dois quadros: o primeiro mede (alvenaria, rodapé); o segundo é o registrado.
                    quadro(&mut m, &mut ui, &f, &sb, (0.0, 0.0), tela);
                    ui.registro = Some(Vec::new());
                    quadro(&mut m, &mut ui, &f, &sb, (0.0, 0.0), tela);
                    assert!(ui.registro.as_ref().unwrap().len() > 5, "{pose}: nada desenhado");
                    for d in mc_render::ui::desalinhados(ui.registro.as_ref().unwrap(), 40.0, 0.6) {
                        erros.push(format!("{pose} {tela:?} vidro={vidro}: \"{}\" {:+.2} na caixa {:?}", d.texto, d.desvio, d.caixa));
                    }
                }
            }
        }
        erros.dedup();
        assert!(erros.is_empty(), "{} textos fora do centro:\n{}", erros.len(), erros.join("\n"));
    }

    /// Com a ficha aberta e parada, 120 quadros depois do primeiro não alocam nada.
    #[test]
    fn ficha_aberta_nao_aloca_por_quadro() {
        let Some(f) = fontes() else {
            eprintln!("sem o jar do lztweaks (MINE_RS_LZ_JAR): teste de alocação pulado");
            return;
        };
        let sb = board("§e§lBED WARS");
        for pose in ["nick:Jogador7", "secao:duels", "vazio"] {
            let mut m = na_pose(pose);
            let mut ui = UiBatch::new(mc_render::ui::Font::empty());
            ui.glass_enabled = true;
            let nomes = ["Jogador1", "Jogador2", "Jogador3", "Jogador4", "Jogador5", "Jogador7", "Eu"];
            let tab = || nomes.iter().enumerate().map(|(i, n)| entry(n, 0x1000_0000_0000_4000_8000_0000_0000_0001 + i as u128)).collect();
            let mut sc = scene(tab(), &sb);
            sc.mouse = (300.0, 200.0);
            for _ in 0..3 {
                ui.clear();
                m.draw(&mut ui, &f, &sc, 640.0, 360.0, |_, _, _, _, _| {});
            }
            let ((), n) = crate::alloc_count::count(|| {
                for _ in 0..120 {
                    ui.clear();
                    m.draw(&mut ui, &f, &sc, 640.0, 360.0, |_, _, _, _, _| {});
                }
            });
            assert_eq!(n, 0, "{pose}: {n} alocações em 120 quadros");
        }
    }
}
