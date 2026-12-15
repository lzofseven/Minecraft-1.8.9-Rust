//! Caixa-preta do movimento do próprio jogador.
//!
//! Guarda os últimos ~60 s de cada tick (posição e velocidade antes e depois do movimento, chão, corrida antes e
//! depois, tecla de corrida, valor do atributo de velocidade, parede, teclas, pacote de movimento, quadro e hora),
//! os pacotes que mexem no jogador (S12 knockback, S27 explosão, S08 correção, S1C flags, S20 velocidade, S1D/S1E
//! efeitos, S06 vida), os pacotes de combate mandados (C02, C07, C08, C09, C0A, C0B, C0F e movimento, com o corpo
//! inteiro do C03..C06) e, crus e na ordem exata de chegada, os S08/S12 (de qualquer entidade)/S32/S27/S19/S0B/S23
//! com a hora em que a thread de rede os leu. A cada S08 guarda também os blocos em volta do jogador, e os blocos
//! que mudam perto dele (previstos pelo cliente ou mandados pelo servidor) entram na ordem.
//! Quando o servidor corrige a posição várias vezes em pouco tempo (o puxão do anticheat depois de um hit), grava
//! tudo em `<config>/caixa-preta/` (só com `MINE_RS_DIAG=1`) para comparar tick a tick com a física do 1.8.9. A memória é fixa: depois de
//! cheia, cada registro novo ocupa o lugar do mais antigo. Os métodos pedem só `&self` (o `send` do jogo também
//! registra).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use glam::DVec3;

/// ~60 s de ticks com folga para os pacotes do meio: em PvP cada tick tem ~10 registros (transações, combate,
/// knockback de quem apanha). ~2 MB fixos.
const CAPACIDADE: usize = 20 * 60 * 12;
/// Correções que contam como puxão dentro da janela.
const CORRECOES: usize = 3;
/// Janela das correções, em ticks (2 s).
const JANELA: u64 = 40;
/// Intervalo mínimo entre dois arquivos, em ticks (10 s).
const INTERVALO: u64 = 200;
/// Arquivos guardados (os mais antigos saem) e o teto de espaço da pasta (cada arquivo de PvP tem ~1,5 MB).
const MAX_ARQUIVOS: usize = 200;
const MAX_BYTES: u64 = 256 * 1024 * 1024;
/// Bytes do corpo guardados de cada pacote: o C06/S08 inteiro (33) e o começo do C08 (posição, face, item).
pub const CORPO: usize = 34;
/// Blocos guardados em volta do jogador a cada S08: 3 x 4 x 3 (um abaixo dos pés até um acima da cabeça).
pub const VOLTA: usize = 36;

/// Estado do jogador num tick, antes e depois do movimento.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct TickInfo {
    /// Velocidade e corrida logo antes do movimento (depois do kb e dos golpes do tick).
    pub vel_antes: DVec3,
    pub corre_antes: bool,
    /// Tecla de corrida (bind) segurada neste tick.
    pub tecla_corrida: bool,
    pub pos: DVec3,
    pub vel: DVec3,
    pub chao: bool,
    pub corre: bool,
    pub agacha: bool,
    pub yaw: f32,
    pub pitch: f32,
    pub frente: f32,
    pub lado: f32,
    pub pulo: bool,
    pub usando: bool,
    /// Valor do atributo de velocidade depois do tick (0,1 andando; 0,13 com o bônus de corrida).
    pub velocidade: f64,
    pub parede: bool,
    /// 3 = C03, 4 = C04, 5 = C05, 6 = C06, 0 = nenhum.
    pub pacote: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Registro {
    Tick { tick: u64, quadro: u64, ms: u32, t: TickInfo },
    /// S12 no próprio jogador (já em blocos/tick).
    Knockback { tick: u64, ms: u32, vel: DVec3 },
    /// S27: empurrão somado à velocidade.
    Explosao { tick: u64, empurra: [f32; 3] },
    /// S08: posição antes e depois e as flags de eixo relativo.
    Correcao { tick: u64, ms: u32, antes: DVec3, depois: DVec3, flags: u8 },
    /// Golpe dado (C02), com a corrida antes do golpe.
    Ataque { tick: u64, alvo: i32, corria: bool },
    /// S32 respondido (C0F).
    Transacao { tick: u64, acao: u16 },
    /// S1C do próprio jogador: o byte de flags (bit 3 = correndo, bit 1 = agachado, bit 4 = usando item).
    Flags { tick: u64, flags: u8 },
    /// S20 do próprio jogador: base, quantos modificadores, se veio o de corrida e o valor final.
    Atributo { tick: u64, base: f64, n: u8, corrida: bool, valor: f64 },
    /// S1D/S1E do próprio jogador.
    Efeito { tick: u64, id: u8, amp: i8, tirou: bool },
    /// S06.
    Vida { tick: u64, vida: f32 },
    /// Pacote mandado: id e o começo do corpo.
    Enviado { tick: u64, id: u8, corpo: [u8; CORPO], tam: u8 },
    /// Pacote recebido cru (S08, S12 de qualquer entidade, S32, S27, S19, S0B, S23), na ordem em que a rede leu,
    /// com a hora da leitura (antes de o jogo processar).
    Recebido { tick: u64, ms: u32, id: u8, corpo: [u8; CORPO], tam: u8 },
    /// Blocos em volta do jogador quando chegou um S08: x, y, z do canto (x-1, pés-1, z-1) e os estados (id << 4 |
    /// meta) em ordem x, y, z.
    Blocos { tick: u64, canto: [i32; 3], estados: [u16; VOLTA] },
    /// Bloco que mudou perto do jogador: previsto pelo cliente (colocar/quebrar) ou mandado pelo servidor.
    Bloco { tick: u64, pos: [i32; 3], estado: u16, previsto: bool },
    /// Posição do servidor (x32) do último alvo golpeado, a cada tick por [`ALVO_TICKS`]: o S12 do alvo só vai para
    /// ele, então o deslocamento dele é o que mostra se o servidor deu o bônus de KB de quem corre (+0,5).
    Alvo { tick: u64, id: i32, pos: [i32; 3] },
}

/// Ticks depois de um golpe em que a posição do alvo é registrada.
pub const ALVO_TICKS: u64 = 10;

/// Contagem da sessão para o resumo do diagnóstico: mostra que houve luta mesmo quando não houve puxão (a caixa só
/// grava arquivo quando o servidor corrige a posição).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Resumo {
    /// S12 no próprio jogador (fora os que acompanham um puxão).
    pub kb: u32,
    pub golpes: u32,
    pub golpes_correndo: u32,
    /// Golpe correndo no mesmo tick de um KB: o caso que o anticheat do Mush puxava.
    pub kb_com_golpe_correndo: u32,
    /// C0B de começar e de parar de correr.
    pub comecos: u32,
    pub paradas: u32,
    /// Correções do servidor com eixos relativos (flags 24) e deslocamento: o começo de cada puxão.
    pub puxoes: u32,
}

impl std::fmt::Display for Resumo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "kb {} golpes {} correndo {} kb+golpe-correndo {} c0b-comecar {} c0b-parar {} puxoes {}",
            self.kb, self.golpes, self.golpes_correndo, self.kb_com_golpe_correndo, self.comecos, self.paradas, self.puxoes
        )
    }
}

/// Flags do S08 dos puxões do anticheat (yaw e pitch relativos).
const FLAGS_PUXAO: u8 = 24;
/// Um puxão manda um S08 por tick durante alguns ticks: só o primeiro conta.
const TICKS_DO_MESMO_PUXAO: u64 = 3;
/// Ação do C0B de começar e de parar de correr.
const C0B_COMECAR: u8 = 3;
const C0B_PARAR: u8 = 4;

pub struct CaixaPreta {
    resumo: Cell<Resumo>,
    /// Tick do último KB e da última correção com deslocamento (para o resumo).
    kb_tick: Cell<Option<u64>>,
    puxao_tick: Cell<Option<u64>>,
    regs: RefCell<VecDeque<Registro>>,
    correcoes: RefCell<VecDeque<u64>>,
    ultimo: Cell<Option<u64>>,
    tick: Cell<u64>,
    quadro: Cell<u64>,
    /// Último golpe dado: alvo e tick.
    golpe: Cell<Option<(i32, u64)>>,
    inicio: Instant,
    dir: PathBuf,
    /// Arquivo sendo escrito fora da thread do jogo.
    gravando: RefCell<Option<std::thread::JoinHandle<()>>>,
}

impl CaixaPreta {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            resumo: Cell::new(Resumo::default()),
            kb_tick: Cell::new(None),
            puxao_tick: Cell::new(None),
            regs: RefCell::new(VecDeque::with_capacity(CAPACIDADE)),
            correcoes: RefCell::new(VecDeque::with_capacity(CORRECOES)),
            ultimo: Cell::new(None),
            tick: Cell::new(0),
            quadro: Cell::new(0),
            golpe: Cell::new(None),
            inicio: Instant::now(),
            dir,
            gravando: RefCell::new(None),
        }
    }

    /// Ticks do jogador desde a entrada (o tick que está rodando ou o último que rodou).
    pub fn tick(&self) -> u64 {
        self.tick.get()
    }

    /// Começo de um tick do jogador.
    pub fn novo_tick(&self) -> u64 {
        self.tick.set(self.tick.get() + 1);
        self.tick.get()
    }

    /// Um quadro desenhado.
    pub fn novo_quadro(&self) {
        self.quadro.set(self.quadro.get() + 1);
    }

    pub fn quadro(&self) -> u64 {
        self.quadro.get()
    }

    /// Milissegundos desde que a caixa foi criada.
    pub fn ms(&self) -> u32 {
        self.ms_de(Instant::now())
    }

    /// Um instante (o de chegada que a thread de rede marcou) no relógio da caixa.
    pub fn ms_de(&self, t: Instant) -> u32 {
        t.saturating_duration_since(self.inicio).as_millis().min(u32::MAX as u128) as u32
    }

    /// O alvo do último golpe, se foi há no máximo [`ALVO_TICKS`] ticks.
    pub fn alvo_recente(&self) -> Option<i32> {
        self.golpe.get().filter(|g| self.tick().saturating_sub(g.1) <= ALVO_TICKS).map(|g| g.0)
    }

    /// A contagem da sessão até agora.
    pub fn resumo(&self) -> Resumo {
        self.resumo.get()
    }

    fn contar(&self, r: &Registro) {
        let mut s = self.resumo.get();
        match *r {
            // O S12 que acompanha um puxão é a velocidade que o servidor impõe, não um golpe levado.
            Registro::Knockback { tick, .. } if self.puxao_tick.get() != Some(tick) => {
                s.kb += 1;
                self.kb_tick.set(Some(tick));
            }
            Registro::Ataque { tick, corria, .. } => {
                s.golpes += 1;
                s.golpes_correndo += corria as u32;
                s.kb_com_golpe_correndo += (corria && self.kb_tick.get() == Some(tick)) as u32;
            }
            Registro::Enviado { id: 0x0B, corpo, tam, .. } if tam >= 2 => match corpo[tam as usize - 2] {
                C0B_COMECAR => s.comecos += 1,
                C0B_PARAR => s.paradas += 1,
                _ => {}
            },
            Registro::Correcao { tick, antes, depois, flags, .. } if flags == FLAGS_PUXAO && antes != depois => {
                if self.puxao_tick.get().is_none_or(|t| tick.saturating_sub(t) > TICKS_DO_MESMO_PUXAO) {
                    s.puxoes += 1;
                }
                self.puxao_tick.set(Some(tick));
            }
            _ => {}
        }
        self.resumo.set(s);
    }

    pub fn registrar(&self, r: Registro) {
        self.contar(&r);
        if let Registro::Ataque { tick, alvo, .. } = r {
            self.golpe.set(Some((alvo, tick)));
        }
        let mut regs = self.regs.borrow_mut();
        if regs.len() == CAPACIDADE {
            regs.pop_front();
        }
        regs.push_back(r);
    }

    /// Pacote mandado ao servidor (o vetor começa pelo id). Só os de combate e movimento.
    pub fn enviado(&self, p: &[u8]) {
        let Some((&id, corpo)) = p.split_first() else { return };
        if !matches!(id, 0x02..=0x0B | 0x0F | 0x13) {
            return;
        }
        let (corpo, tam) = copiar(corpo);
        self.registrar(Registro::Enviado { tick: self.tick(), id, corpo, tam });
    }

    /// Pacote recebido cru (o começo do corpo, sem o id, e o tamanho real, de [`copiar`]), com a hora em que a rede
    /// o leu.
    pub fn recebido(&self, id: u8, ms: u32, corpo: [u8; CORPO], tam: u8) {
        self.registrar(Registro::Recebido { tick: self.tick(), ms, id, corpo, tam });
    }

    /// Mundo novo (entrada, respawn): o histórico de outro mundo não ajuda e as correções de chegada não contam.
    pub fn limpar(&self) {
        self.regs.borrow_mut().clear();
        self.correcoes.borrow_mut().clear();
        self.golpe.set(None);
    }

    /// S08 já dentro do mundo: registra e, se for o terceiro em 2 s, grava o arquivo. Devolve o caminho gravado.
    pub fn correcao(&self, antes: DVec3, depois: DVec3, flags: u8) -> Option<PathBuf> {
        let tick = self.tick();
        self.registrar(Registro::Correcao { tick, ms: self.ms(), antes, depois, flags });
        let n = {
            let mut c = self.correcoes.borrow_mut();
            while c.front().is_some_and(|t| tick - t > JANELA) {
                c.pop_front();
            }
            if c.len() == CORRECOES {
                c.pop_front();
            }
            c.push_back(tick);
            c.len()
        };
        if n < CORRECOES || self.ultimo.get().is_some_and(|u| tick - u < INTERVALO) {
            return None;
        }
        self.ultimo.set(Some(tick));
        match self.gravar() {
            Ok(p) => Some(p),
            Err(e) if e.kind() == std::io::ErrorKind::Unsupported => None,
            Err(e) => {
                eprintln!("caixa-preta: não gravou: {e}");
                None
            }
        }
    }

    /// Texto do histórico de agora (testes; o jogo grava pelo `gravar`).
    #[cfg(test)]
    fn texto(&self) -> String {
        texto_de(self.regs.borrow().iter())
    }

    /// Grava o histórico de agora. Na thread do jogo só copia os registros (~2 MB, uma cópia de memória, no máximo
    /// uma vez a cada 10 s); montar o texto e escrever
    /// (~5 ms, medido) fica numa thread própria, para o quadro não travar bem na hora do puxão.
    fn gravar(&self) -> std::io::Result<PathBuf> {
        // Pasta vazia = gravação desligada (o padrão; `MINE_RS_DIAG=1` liga).
        if self.dir.as_os_str().is_empty() {
            return Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "caixa-preta desligada"));
        }
        let nome = format!("puxao-{}.txt", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()));
        let path = self.dir.join(nome);
        let regs: Vec<Registro> = self.regs.borrow().iter().copied().collect();
        let (dir, destino) = (self.dir.clone(), path.clone());
        let fio = std::thread::Builder::new().name("caixa-preta".into()).spawn(move || {
            if let Err(e) = escrever(&dir, &destino, &regs) {
                eprintln!("caixa-preta: não gravou: {e}");
            }
        });
        match fio {
            Ok(h) => *self.gravando.borrow_mut() = Some(h),
            // Sem thread nova: escreve aqui mesmo.
            Err(_) => escrever(&self.dir, &path, &self.regs.borrow().iter().copied().collect::<Vec<_>>())?,
        }
        Ok(path)
    }

    /// Espera o arquivo em escrita terminar (testes).
    #[cfg(test)]
    fn esperar(&self) {
        if let Some(h) = self.gravando.borrow_mut().take() {
            let _ = h.join();
        }
    }
}

impl Drop for CaixaPreta {
    /// Jogo fechando no meio de uma gravação: termina o arquivo em vez de deixar pela metade.
    fn drop(&mut self) {
        if let Some(h) = self.gravando.get_mut().take() {
            let _ = h.join();
        }
    }
}

/// O começo do corpo num vetor fixo e o tamanho real (até 255), sem alocar.
pub fn copiar(corpo: &[u8]) -> ([u8; CORPO], u8) {
    let mut c = [0u8; CORPO];
    let n = corpo.len().min(CORPO);
    c[..n].copy_from_slice(&corpo[..n]);
    (c, corpo.len().min(255) as u8)
}

fn escrever(dir: &Path, destino: &Path, regs: &[Registro]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(destino, texto_de(regs.iter()))?;
    limpar_antigos(dir, MAX_ARQUIVOS, MAX_BYTES);
    Ok(())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// O texto de uma sequência de registros, com o cabeçalho que explica cada linha: um registro por linha, números
/// com todas as casas (`{:?}`).
fn texto_de<'a>(regs: impl Iterator<Item = &'a Registro>) -> String {
    let mut s = String::from(
        "# caixa-preta do movimento (mine-rs) v3. Um registro por linha, do mais antigo ao mais novo.\n\
         # tick N quadro Q ms M antes vel x y z corre tecla | depois pos x y z vel x y z chao corre agacha yaw pitch frente lado pulo usando velocidade parede pacote(3=C03 4=C04 5=C05 6=C06 0=nada)\n\
         # kb N ms M vel x y z | explosao N x y z | correcao N ms M antes x y z depois x y z flags | ataque N alvo corria | transacao N acao\n\
         # flags N byte(bit3 corre, bit1 agacha, bit4 usa) | atributo N base n corrida valor | efeito N id amp tirou | vida N v | enviado N 0xID tam corpo-hex\n\
         # recebido N ms M 0xID tam corpo-hex: cru e na ordem de chegada (S08 0x08, S12 0x12 de qualquer entidade, S32 0x32, S27 0x27,\n\
         #   S19 0x1a status, S0B 0x0b animação, S23 0x23); ms = hora em que a thread de rede leu. Os 34 primeiros bytes do corpo.\n\
         # blocos N x y z e0..e35: no S08, estados (id<<4|meta) de x..x+2, y..y+3, z..z+2 a partir do canto (x, y, z), x mais devagar\n\
         # bloco N x y z estado previsto|servidor: bloco que mudou a até 6 blocos do jogador\n\
         # alvo N id x y z: posição do servidor do último alvo golpeado, por 10 ticks (o bônus de KB de quem corre aparece no deslocamento)\n\
         # Pacotes recebidos com N chegaram depois do tick N e valem a partir do N+1. Os cliques (ataque e enviados C02/C07/C08/C09/C0A)\n\
         # do tick N+1 saem antes da linha do tick N+1 e levam o número N; o C0B e o movimento do tick N saem logo depois da linha dele.\n",
    );
    let b = |v: bool| v as u8;
    for r in regs {
        let _ = match *r {
            Registro::Tick { tick, quadro, ms, t } => writeln!(
                s,
                "tick {tick} quadro {quadro} ms {ms} antes vel {:?} {:?} {:?} {} {} | depois pos {:?} {:?} {:?} vel {:?} {:?} {:?} {} {} {} {:?} {:?} {:?} {:?} {} {} {:?} {} {}",
                t.vel_antes.x,
                t.vel_antes.y,
                t.vel_antes.z,
                b(t.corre_antes),
                b(t.tecla_corrida),
                t.pos.x,
                t.pos.y,
                t.pos.z,
                t.vel.x,
                t.vel.y,
                t.vel.z,
                b(t.chao),
                b(t.corre),
                b(t.agacha),
                t.yaw,
                t.pitch,
                t.frente,
                t.lado,
                b(t.pulo),
                b(t.usando),
                t.velocidade,
                b(t.parede),
                t.pacote
            ),
            Registro::Knockback { tick, ms, vel } => writeln!(s, "kb {tick} ms {ms} vel {:?} {:?} {:?}", vel.x, vel.y, vel.z),
            Registro::Explosao { tick, empurra } => writeln!(s, "explosao {tick} {:?} {:?} {:?}", empurra[0], empurra[1], empurra[2]),
            Registro::Correcao { tick, ms, antes, depois, flags } => writeln!(
                s,
                "correcao {tick} ms {ms} antes {:?} {:?} {:?} depois {:?} {:?} {:?} {flags}",
                antes.x, antes.y, antes.z, depois.x, depois.y, depois.z
            ),
            Registro::Ataque { tick, alvo, corria } => writeln!(s, "ataque {tick} {alvo} {}", b(corria)),
            Registro::Transacao { tick, acao } => writeln!(s, "transacao {tick} {acao}"),
            Registro::Flags { tick, flags } => writeln!(s, "flags {tick} {flags}"),
            Registro::Atributo { tick, base, n, corrida, valor } => writeln!(s, "atributo {tick} {base:?} {n} {} {valor:?}", b(corrida)),
            Registro::Efeito { tick, id, amp, tirou } => writeln!(s, "efeito {tick} {id} {amp} {}", b(tirou)),
            Registro::Vida { tick, vida } => writeln!(s, "vida {tick} {vida:?}"),
            Registro::Enviado { tick, id, corpo, tam } => writeln!(s, "enviado {tick} 0x{id:02x} {tam} {}", hex(&corpo[..(tam as usize).min(CORPO)])),
            Registro::Recebido { tick, ms, id, corpo, tam } => {
                writeln!(s, "recebido {tick} ms {ms} 0x{id:02x} {tam} {}", hex(&corpo[..(tam as usize).min(CORPO)]))
            }
            Registro::Blocos { tick, canto, estados } => {
                let _ = write!(s, "blocos {tick} {} {} {}", canto[0], canto[1], canto[2]);
                for e in estados {
                    let _ = write!(s, " {e}");
                }
                writeln!(s)
            }
            Registro::Bloco { tick, pos, estado, previsto } => {
                writeln!(s, "bloco {tick} {} {} {} {estado} {}", pos[0], pos[1], pos[2], if previsto { "previsto" } else { "servidor" })
            }
            Registro::Alvo { tick, id, pos } => {
                writeln!(s, "alvo {tick} {id} {:?} {:?} {:?}", pos[0] as f64 / 32.0, pos[1] as f64 / 32.0, pos[2] as f64 / 32.0)
            }
        };
    }
    s
}

/// Deixa só os `max` arquivos `puxao-*.txt` mais novos (o nome leva o horário) e, entre eles, só os mais novos que
/// cabem em `max_bytes`.
fn limpar_antigos(dir: &Path, max: usize, max_bytes: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut nomes: Vec<(PathBuf, u64)> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with("puxao-") && n.ends_with(".txt")))
        .map(|e| (e.path(), e.metadata().map_or(0, |m| m.len())))
        .collect();
    // Do mais novo para o mais antigo: fica quem cabe na contagem e no espaço.
    nomes.sort_by(|a, b| b.0.cmp(&a.0));
    let mut total = 0u64;
    for (i, (p, tam)) in nomes.iter().enumerate() {
        total += tam;
        if i >= max || (i > 0 && total > max_bytes) {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caixa(nome: &str) -> (CaixaPreta, PathBuf) {
        let dir = std::env::temp_dir().join(format!("caixa-preta-teste-{}-{nome}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (CaixaPreta::new(dir.clone()), dir)
    }

    #[test]
    fn grava_no_terceiro_puxao_em_dois_segundos() {
        let (c, dir) = caixa("puxao");
        let p = DVec3::new(1.0, 64.0, 2.0);
        c.registrar(Registro::Knockback { tick: 0, ms: 7, vel: DVec3::new(0.4, 0.36, 0.0) });
        // Correções espaçadas (teleporte de jogo, /spawn): nunca três dentro de 2 s.
        for t in [0, 50, 100, 150] {
            c.tick.set(t);
            assert!(c.correcao(p, p, 0).is_none());
        }
        c.tick.set(200);
        assert!(c.correcao(p, p, 0).is_none());
        c.tick.set(205);
        assert!(c.correcao(p, p, 0).is_none());
        c.tick.set(210);
        let arquivo = c.correcao(p, DVec3::new(1.5, 64.2, 2.0), 0).expect("terceira em 2 s grava");
        // A escrita roda numa thread própria, não na do jogo.
        assert!(c.gravando.borrow().as_ref().is_some_and(|h| h.thread().name() == Some("caixa-preta")));
        c.esperar();
        let txt = std::fs::read_to_string(&arquivo).unwrap();
        assert!(txt.contains("kb 0 ms 7 vel 0.4 0.36 0.0") && txt.contains("antes 1.0 64.0 2.0 depois 1.5 64.2 2.0 0"), "{txt}");
        // Logo depois não grava de novo (10 s entre arquivos).
        c.tick.set(215);
        assert!(c.correcao(p, p, 0).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn resumo_conta_kb_golpes_corrida_e_puxoes() {
        let (c, _) = caixa("resumo");
        let p = |x: f64| DVec3::new(x, 64.0, 0.0);
        c.novo_tick();
        c.enviado(&[0x0B, 0x96, 0x01, 0x03, 0x00]);
        c.registrar(Registro::Knockback { tick: c.tick(), ms: 0, vel: DVec3::X });
        c.registrar(Registro::Ataque { tick: c.tick(), alvo: 7, corria: true });
        c.enviado(&[0x0B, 0x96, 0x01, 0x04, 0x00]);
        c.novo_tick();
        // Golpe sem correr e sem KB no tick; depois um puxão de 3 ticks (um S08 por tick) com o S12 que o acompanha.
        c.registrar(Registro::Ataque { tick: c.tick(), alvo: 7, corria: false });
        for _ in 0..3 {
            c.novo_tick();
            c.correcao(p(0.0), p(0.3), 24);
            c.registrar(Registro::Knockback { tick: c.tick(), ms: 0, vel: DVec3::X });
        }
        // Teleporte absoluto (respawn) e correção sem deslocamento não são puxão.
        c.novo_tick();
        c.correcao(p(0.0), p(50.0), 0);
        c.correcao(p(1.0), p(1.0), 24);
        let esperado = Resumo { kb: 1, golpes: 2, golpes_correndo: 1, kb_com_golpe_correndo: 1, comecos: 1, paradas: 1, puxoes: 1 };
        assert_eq!(c.resumo(), esperado);
        assert_eq!(c.resumo().to_string(), "kb 1 golpes 2 correndo 1 kb+golpe-correndo 1 c0b-comecar 1 c0b-parar 1 puxoes 1");
    }

    #[test]
    fn registra_so_os_pacotes_de_combate_mandados() {
        let (c, _) = caixa("enviado");
        c.novo_tick();
        // C0B (ação 3 = começar a correr), C02 (ataque), C01 chat (fica de fora), C0F (transação).
        c.enviado(&[0x0B, 0x96, 0x01, 0x03, 0x00]);
        c.enviado(&[0x02, 0x2A, 0x01]);
        c.enviado(&[0x01, b'o', b'i']);
        c.enviado(&[0x0F, 0x00, 0x12, 0x34, 0x01]);
        // C06 inteiro (33 bytes): posição, rotação e o onGround do fim.
        let mut c06 = vec![0x06];
        c06.extend((0..33).map(|i| i as u8));
        c.enviado(&c06);
        let txt = c.texto();
        let linhas: Vec<&str> = txt.lines().filter(|l| l.starts_with("enviado")).collect();
        let c06_hex: String = (0..33).map(|i| format!("{i:02x}")).collect();
        assert_eq!(
            linhas,
            vec!["enviado 1 0x0b 4 96010300".to_string(), "enviado 1 0x02 2 2a01".into(), "enviado 1 0x0f 4 00123401".into(), format!("enviado 1 0x06 33 {c06_hex}")]
        );
    }

    #[test]
    fn memoria_fixa_e_limpa_no_mundo_novo() {
        let (c, _) = caixa("memoria");
        for t in 0..(CAPACIDADE as u64 * 2) {
            c.registrar(Registro::Transacao { tick: t, acao: 1 });
        }
        assert_eq!(c.regs.borrow().len(), CAPACIDADE);
        assert_eq!(c.regs.borrow().front(), Some(&Registro::Transacao { tick: CAPACIDADE as u64, acao: 1 }));
        c.limpar();
        assert!(c.regs.borrow().is_empty() && c.texto().lines().all(|l| l.starts_with('#')));
    }

    fn sobrou(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }

    #[test]
    fn guarda_so_os_arquivos_mais_novos() {
        let (_, dir) = caixa("arquivos");
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..5 {
            std::fs::write(dir.join(format!("puxao-{i}.txt")), "x").unwrap();
        }
        std::fs::write(dir.join("outro.txt"), "x").unwrap();
        limpar_antigos(&dir, 2, MAX_BYTES);
        assert_eq!(sobrou(&dir), vec!["outro.txt", "puxao-3.txt", "puxao-4.txt"]);
        // O padrão guarda 200 (antes eram 20 e uma noite de PvP perdia as primeiras gravações).
        for i in 10..40 {
            std::fs::write(dir.join(format!("puxao-{i}.txt")), "x").unwrap();
        }
        limpar_antigos(&dir, MAX_ARQUIVOS, MAX_BYTES);
        assert_eq!(sobrou(&dir).len(), 33);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn teto_de_espaco_tira_os_antigos_mas_nunca_o_mais_novo() {
        let (_, dir) = caixa("bytes");
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..4 {
            std::fs::write(dir.join(format!("puxao-{i}.txt")), vec![b'x'; 100]).unwrap();
        }
        // 250 bytes: cabem os dois mais novos.
        limpar_antigos(&dir, 200, 250);
        assert_eq!(sobrou(&dir), vec!["puxao-2.txt", "puxao-3.txt"]);
        // Um arquivo maior que o teto sozinho fica (é o puxão que acabou de acontecer).
        std::fs::write(dir.join("puxao-9.txt"), vec![b'x'; 1000]).unwrap();
        limpar_antigos(&dir, 200, 250);
        assert_eq!(sobrou(&dir), vec!["puxao-9.txt"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn segue_o_alvo_por_dez_ticks_depois_do_golpe() {
        let (c, _) = caixa("alvo");
        c.tick.set(100);
        assert_eq!(c.alvo_recente(), None);
        c.registrar(Registro::Ataque { tick: 100, alvo: 42, corria: true });
        c.tick.set(100 + ALVO_TICKS);
        assert_eq!(c.alvo_recente(), Some(42));
        c.registrar(Registro::Alvo { tick: 110, id: 42, pos: [32 * 5 + 16, 64 * 32, -8] });
        assert!(c.texto().lines().any(|l| l == "alvo 110 42 5.5 64.0 -0.25"), "{}", c.texto());
        c.tick.set(101 + ALVO_TICKS);
        assert_eq!(c.alvo_recente(), None);
        // Golpe novo renova; mundo novo esquece.
        c.registrar(Registro::Ataque { tick: 111, alvo: 7, corria: false });
        assert_eq!(c.alvo_recente(), Some(7));
        c.limpar();
        assert_eq!(c.alvo_recente(), None);
    }

    #[test]
    fn recebidos_crus_na_ordem_e_blocos_em_volta() {
        let (c, _) = caixa("recebido");
        c.novo_tick();
        let rec = |id, ms, b: &[u8]| {
            let (corpo, tam) = copiar(b);
            c.recebido(id, ms, corpo, tam);
        };
        // S32 (janela 0, ação 0x1234, recusada), S12 de outra entidade, S08 (33 bytes: o corpo inteiro cabe).
        rec(0x32, 10, &[0x00, 0x12, 0x34, 0x00]);
        rec(0x12, 11, &[0x2A, 0x00, 0x10, 0x0C, 0x80, 0xFF, 0xF0]);
        let s08: Vec<u8> = (0..33).collect();
        rec(0x08, 12, &s08);
        let mut estados = [0u16; VOLTA];
        estados[0] = 1 << 4;
        estados[VOLTA - 1] = 35 << 4 | 14;
        c.registrar(Registro::Blocos { tick: 1, canto: [-3, 63, 7], estados });
        c.registrar(Registro::Bloco { tick: 1, pos: [-2, 64, 8], estado: 0, previsto: true });
        let txt = c.texto();
        let l: Vec<&str> = txt.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(l[0], "recebido 1 ms 10 0x32 4 00123400");
        assert_eq!(l[1], "recebido 1 ms 11 0x12 7 2a00100c80fff0");
        assert_eq!(l[2], format!("recebido 1 ms 12 0x08 33 {}", s08.iter().map(|b| format!("{b:02x}")).collect::<String>()));
        assert!(l[3].starts_with("blocos 1 -3 63 7 16 0 ") && l[3].ends_with(" 0 574"), "{}", l[3]);
        assert_eq!(l[3].split(' ').count(), 5 + VOLTA);
        assert_eq!(l[4], "bloco 1 -2 64 8 0 previsto");
        // Corpo maior que o guardado: o tamanho real vai na linha, o corpo para em CORPO bytes.
        rec(0x27, 13, &[7u8; 200]);
        let ultima = c.texto().lines().last().unwrap().to_string();
        assert_eq!(ultima, format!("recebido 1 ms 13 0x27 200 {}", "07".repeat(CORPO)));
    }
}
