//! Diagnóstico do clique direito (fireball olhando para o chão, fast place que para depois de soltar e segurar):
//! cada tentativa de usar a mão vai para `~/.config/mine-rs/cliques/cliques-<ms>.txt`, numa thread própria.
//!
//! A fireball (item 385) tem uma vigia própria: cada C08 com ela na mão abre uma janela de [`VIGIA_TICKS`] ticks em
//! que entram, na ordem, o que prova se ela saiu: o S0E da entidade (tipo 63 com o `data` = id de quem atirou), o
//! S13 que a tira, o S2F da mão, S08, S27, chat e sons. No fim da janela sai uma linha `fogo-fim` com o resultado.
//! A vigia também guarda o que o servidor sabe do jogador (posição do último C04/C06 e rotação do último C05/C06),
//! para o jogo refazer as contas do servidor no clique (o raio do C08 do ar, o alcance do C08 no bloco).
//! Fora das janelas nada é formatado (sem alocar no quadro).

use std::cell::RefCell;
use std::io::Write;
use std::sync::mpsc;

use glam::DVec3;

/// O item da fireball (`Items.fire_charge`).
pub const FOGO: i16 = 385;
/// Ticks que um clique de fireball fica sendo acompanhado.
pub const VIGIA_TICKS: u64 = 20;
/// Cliques acompanhados ao mesmo tempo (o fast place manda um C08 por tick com o botão segurado).
const JANELAS: usize = 4;
/// Fireballs recentes lembradas (para a idade da que a mira pegou).
const BOLAS: usize = 8;

/// O C08 (`C08PacketPlayerBlockPlacement`, com o id na frente) leva a fireball? Posição (8), face (1), item (2).
pub fn c08_de_fogo(p: &[u8]) -> bool {
    p.len() >= 13 && p[0] == 0x08 && i16::from_be_bytes([p[10], p[11]]) == FOGO
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Janela {
    tick: u64,
    /// Quantas fireballs havia na mão no clique.
    contagem: u8,
    /// Id da fireball do próprio jogador que o servidor criou nesta janela.
    bola: Option<i32>,
    /// A contagem da mão que o servidor mandou depois (S2F/S30).
    depois: Option<u8>,
}

#[derive(Debug, Default)]
struct Vigia {
    janelas: [Option<Janela>; JANELAS],
    /// Pés do último C04/C06 e rotação do último C05/C06 (o que o servidor sabe).
    pos: Option<DVec3>,
    rot: Option<(f32, f32)>,
    ultimo_s08: Option<u64>,
    bolas: [Option<(i32, u64)>; BOLAS],
    proxima_bola: usize,
}

impl Vigia {
    fn aberta(&self) -> bool {
        self.janelas.iter().any(Option::is_some)
    }

    /// A janela mais nova ainda sem fireball (o S0E responde ao clique mais antigo que ainda espera; com o fast
    /// place os dois C08 seguidos ficam na mesma conta).
    fn esperando(&mut self) -> Option<&mut Janela> {
        self.janelas.iter_mut().flatten().filter(|j| j.bola.is_none()).min_by_key(|j| j.tick)
    }
}

/// Os diagnósticos em arquivo (cliques e caixa-preta) só gravam com `MINE_RS_DIAG=1`.
pub fn ligado() -> bool {
    std::env::var("MINE_RS_DIAG").is_ok_and(|v| v == "1")
}

pub struct DiagCliques {
    tx: Option<mpsc::Sender<String>>,
    vigia: RefCell<Vigia>,
}

impl DiagCliques {
    /// Abre o arquivo da sessão; desligado (o padrão), sem HOME ou sem pasta, não grava nada (o jogo segue igual).
    pub fn new() -> Self {
        if !ligado() {
            return Self::sem_arquivo();
        }
        // A pasta de configuração do jogo (a `MINE_RS_CONFIG` dos testes não escreve na do dono).
        if std::env::var_os("HOME").is_none() && std::env::var_os("MINE_RS_CONFIG").is_none() {
            return Self::sem_arquivo();
        }
        let dir = crate::settings::config_dir().join("cliques");
        if std::fs::create_dir_all(&dir).is_err() {
            return Self::sem_arquivo();
        }
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let Ok(file) = std::fs::File::create(dir.join(format!("cliques-{stamp}.txt"))) else { return Self::sem_arquivo() };
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::Builder::new()
            .name("diag-cliques".into())
            .spawn(move || {
                let mut w = std::io::BufWriter::new(file);
                let _ = writeln!(w, "# tick ms evento | detalhes (fila=cliques do tick, segurado, usando, batendo=getIsHittingBlock, atraso=rightClickDelayTimer, mira, item)");
                let _ = writeln!(w, "# fogo-c08: C08 com a fireball (hex inteiro), estado do jogador, o que o servidor sabe (pos/rot), mira e as contas do servidor:");
                let _ = writeln!(w, "#   ar: raio do servidor (Spigot: olho do servidor, 4,5 blocos, só blocos; se acerta bloco não há RIGHT_CLICK_AIR);");
                let _ = writeln!(w, "#   bloco: olho-canto^2 (Spigot recusa > 36), pés-centro^2 (recusa >= 64), ticks desde o último S08 (checkMovement).");
                let _ = writeln!(w, "# fogo-s0e/s13/s2f/s08/s27/chat/som: o que chegou nos {VIGIA_TICKS} ticks depois; fogo-fim: saiu = S0E tipo 63 com data = id do jogador.");
                while let Ok(l) = rx.recv() {
                    let _ = writeln!(w, "{l}");
                    // Grava logo: o arquivo tem que existir mesmo se o jogo fechar de repente.
                    let _ = w.flush();
                }
            })
            .ok()
            .map_or_else(Self::sem_arquivo, |_| Self { tx: Some(tx), vigia: RefCell::default() })
    }

    fn sem_arquivo() -> Self {
        Self { tx: None, vigia: RefCell::default() }
    }

    pub fn log(&self, line: String) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(line);
        }
    }

    /// Pacote mandado (com o id na frente): guarda a posição/rotação que o servidor fica sabendo.
    pub fn enviado(&self, p: &[u8]) {
        let f64_em = |i: usize| p.get(i..i + 8).map(|b| f64::from_be_bytes(b.try_into().unwrap_or([0; 8])));
        let f32_em = |i: usize| p.get(i..i + 4).map(|b| f32::from_be_bytes(b.try_into().unwrap_or([0; 4])));
        let mut v = self.vigia.borrow_mut();
        match p.first() {
            Some(0x04) | Some(0x06) => {
                if let (Some(x), Some(y), Some(z)) = (f64_em(1), f64_em(9), f64_em(17)) {
                    v.pos = Some(DVec3::new(x, y, z));
                }
                if p[0] == 0x06 {
                    if let (Some(yaw), Some(pitch)) = (f32_em(25), f32_em(29)) {
                        v.rot = Some((yaw, pitch));
                    }
                }
            }
            Some(0x05) => {
                if let (Some(yaw), Some(pitch)) = (f32_em(1), f32_em(5)) {
                    v.rot = Some((yaw, pitch));
                }
            }
            _ => {}
        }
    }

    /// Há clique de fireball sendo acompanhado (fora disso o jogo nem monta o texto).
    pub fn vigiando(&self) -> bool {
        self.vigia.borrow().aberta()
    }

    /// O que o servidor sabe agora: pés e rotação (None antes do primeiro movimento).
    pub fn servidor(&self) -> (Option<DVec3>, Option<(f32, f32)>) {
        let v = self.vigia.borrow();
        (v.pos, v.rot)
    }

    /// Ticks desde o último S08 recebido.
    pub fn desde_s08(&self, tick: u64) -> Option<u64> {
        self.vigia.borrow().ultimo_s08.map(|t| tick.saturating_sub(t))
    }

    /// Idade (ticks) de uma fireball que o servidor criou há pouco.
    pub fn idade_bola(&self, id: i32, tick: u64) -> Option<u64> {
        self.vigia.borrow().bolas.iter().flatten().find(|b| b.0 == id).map(|b| tick.saturating_sub(b.1))
    }

    /// C08 com a fireball mandado: abre uma janela (a mais antiga sai se as quatro estão ocupadas) e grava a linha
    /// de contexto que o jogo montou.
    pub fn fogo_c08(&self, tick: u64, contagem: u8, linha: String) {
        {
            let mut v = self.vigia.borrow_mut();
            let livre = v.janelas.iter().position(Option::is_none);
            let i = livre.unwrap_or_else(|| v.janelas.iter().enumerate().min_by_key(|(_, j)| j.map_or(0, |j| j.tick)).map_or(0, |(i, _)| i));
            v.janelas[i] = Some(Janela { tick, contagem, bola: None, depois: None });
        }
        self.log(linha);
    }

    /// Fim do tick: fecha as janelas vencidas com o resultado.
    pub fn tick(&self, tick: u64) {
        let mut fim = [None; JANELAS];
        {
            let mut v = self.vigia.borrow_mut();
            for (slot, out) in v.janelas.iter_mut().zip(fim.iter_mut()) {
                if slot.is_some_and(|j| tick.saturating_sub(j.tick) >= VIGIA_TICKS) {
                    *out = slot.take();
                }
            }
        }
        for j in fim.into_iter().flatten() {
            let depois = j.depois.map_or("?".to_string(), |d| d.to_string());
            let res = match j.bola {
                Some(id) => format!("saiu bola {id}"),
                None => "NAO-SAIU".into(),
            };
            self.log(format!("{tick} fogo-fim | clique {} {res} contagem {} -> {depois}", j.tick, j.contagem));
        }
    }

    /// S08 recebido (a resposta C06 já saiu).
    pub fn correcao(&self, tick: u64) {
        let aberta = {
            let mut v = self.vigia.borrow_mut();
            v.ultimo_s08 = Some(tick);
            v.aberta()
        };
        if aberta {
            self.log(format!("{tick} fogo-s08 |"));
        }
    }

    /// S0E: guarda as fireballs (63 grande, 64 pequena) e, com janela aberta, registra; a do próprio jogador fecha a
    /// conta do clique que esperava.
    pub fn entidade_nova(&self, tick: u64, id: i32, tipo: u8, data: i32, pos: DVec3, dono: Option<i32>, jogador: DVec3) {
        let fogo = matches!(tipo, crate::naovivas::LARGE_FIREBALL | crate::naovivas::SMALL_FIREBALL);
        let aberta = {
            let mut v = self.vigia.borrow_mut();
            if fogo {
                let i = v.proxima_bola;
                v.bolas[i] = Some((id, tick));
                v.proxima_bola = (i + 1) % BOLAS;
                if dono == Some(data) {
                    if let Some(j) = v.esperando() {
                        j.bola = Some(id);
                    }
                }
            }
            v.aberta()
        };
        if aberta && fogo {
            self.log(format!("{tick} fogo-s0e | id {id} tipo {tipo} data {data} meu {} pos {:.3} {:.3} {:.3} dist {:.2}", (dono == Some(data)) as u8, pos.x, pos.y, pos.z, pos.distance(jogador)));
        }
    }

    /// S13: fireballs lembradas que saíram do mundo.
    pub fn removidas(&self, tick: u64, ids: &[i32]) {
        if !self.vigia.borrow().aberta() {
            return;
        }
        for &id in ids {
            if let Some(idade) = self.idade_bola(id, tick) {
                self.log(format!("{tick} fogo-s13 | id {id} idade {idade}"));
            }
        }
    }

    /// S2F/S30 do slot da mão: id e quantidade (None = vazio).
    pub fn mao(&self, tick: u64, item: Option<(i16, u8)>) {
        let aberta = {
            let mut v = self.vigia.borrow_mut();
            let n = item.filter(|i| i.0 == FOGO).map_or(0, |i| i.1);
            for j in v.janelas.iter_mut().flatten() {
                j.depois = Some(n);
            }
            v.aberta()
        };
        if aberta {
            let txt = item.map_or("vazia".to_string(), |(id, n)| format!("{id}x{n}"));
            self.log(format!("{tick} fogo-s2f | mão {txt}"));
        }
    }

    pub fn explosao(&self, tick: u64, pos: DVec3) {
        if self.vigia.borrow().aberta() {
            self.log(format!("{tick} fogo-s27 | {:.2} {:.2} {:.2}", pos.x, pos.y, pos.z));
        }
    }

    /// Chat (o texto já sem cor): avisos como "aguarde" do plugin.
    pub fn chat(&self, tick: u64, texto: &str) {
        if self.vigia.borrow().aberta() {
            let t: String = texto.chars().take(160).collect();
            self.log(format!("{tick} fogo-chat | {t}"));
        }
    }

    /// Sons do lançamento e da explosão (`mob.ghast.fireball`, `item.fireCharge.use`, `random.explode`).
    pub fn som(&self, tick: u64, nome: &str) {
        if self.vigia.borrow().aberta() && (nome.contains("fireball") || nome.contains("fireCharge") || nome.contains("explode")) {
            self.log(format!("{tick} fogo-som | {nome}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    fn diag() -> (DiagCliques, Receiver<String>) {
        let (tx, rx) = mpsc::channel();
        (DiagCliques { tx: Some(tx), vigia: RefCell::default() }, rx)
    }

    fn linhas(rx: &Receiver<String>) -> Vec<String> {
        rx.try_iter().collect()
    }

    fn c08(item: i16) -> Vec<u8> {
        let mut p = vec![0x08];
        p.extend_from_slice(&0x0000_06c0_4000_003e_u64.to_be_bytes());
        p.push(1);
        p.extend_from_slice(&item.to_be_bytes());
        p.extend_from_slice(&[1, 0, 0, 0, 8, 16, 8]);
        p
    }

    #[test]
    fn reconhece_o_c08_da_fireball() {
        assert!(c08_de_fogo(&c08(385)));
        assert!(!c08_de_fogo(&c08(35)));
        // C08 com a mão vazia (item -1) e pacote curto.
        assert!(!c08_de_fogo(&c08(-1)));
        assert!(!c08_de_fogo(&[0x08, 0, 0]));
    }

    #[test]
    fn guarda_o_que_o_servidor_sabe_dos_movimentos() {
        let (d, _) = diag();
        assert_eq!(d.servidor(), (None, None));
        // C06: x, y, z, yaw, pitch, chão.
        let mut c06 = vec![0x06];
        for v in [10.5f64, 64.0, -3.25] {
            c06.extend_from_slice(&v.to_be_bytes());
        }
        c06.extend_from_slice(&90.0f32.to_be_bytes());
        c06.extend_from_slice(&45.0f32.to_be_bytes());
        c06.push(1);
        d.enviado(&c06);
        assert_eq!(d.servidor(), (Some(DVec3::new(10.5, 64.0, -3.25)), Some((90.0, 45.0))));
        // C05 só gira; C03 não muda nada; pacote truncado não quebra.
        let mut c05 = vec![0x05];
        c05.extend_from_slice(&(-10.0f32).to_be_bytes());
        c05.extend_from_slice(&80.0f32.to_be_bytes());
        c05.push(0);
        d.enviado(&c05);
        d.enviado(&[0x03, 1]);
        d.enviado(&[0x04, 1, 2]);
        assert_eq!(d.servidor(), (Some(DVec3::new(10.5, 64.0, -3.25)), Some((-10.0, 80.0))));
    }

    #[test]
    fn fireball_que_sai_fecha_com_a_bola_do_jogador() {
        let (d, rx) = diag();
        let eu = Some(7);
        // Fora de janela: nada é gravado.
        d.entidade_nova(1, 99, 63, 7, DVec3::ZERO, eu, DVec3::ZERO);
        d.mao(1, Some((385, 2)));
        assert!(linhas(&rx).is_empty());
        d.fogo_c08(10, 2, "10 fogo-c08 | teste".into());
        // Fireball de outro jogador não conta; a do próprio sim.
        d.entidade_nova(11, 100, 63, 8, DVec3::new(0.0, 1.0, 0.0), eu, DVec3::ZERO);
        d.entidade_nova(11, 101, 63, 7, DVec3::new(3.0, 4.0, 0.0), eu, DVec3::ZERO);
        d.mao(11, Some((385, 1)));
        d.chat(12, "Aguarde para usar de novo");
        d.som(12, "mob.ghast.fireball");
        d.som(12, "step.stone");
        d.removidas(18, &[101, 5]);
        d.tick(29);
        assert_eq!(linhas(&rx).len(), 7, "a janela ainda está aberta no tick 29");
        d.tick(30);
        let l = linhas(&rx);
        assert_eq!(l, vec!["30 fogo-fim | clique 10 saiu bola 101 contagem 2 -> 1"]);
    }

    #[test]
    fn fireball_que_nao_sai_e_o_fast_place_duplo() {
        let (d, rx) = diag();
        let eu = Some(7);
        // Dois C08 seguidos (fast place): a bola que chega fecha o mais antigo; o outro não saiu.
        d.fogo_c08(10, 1, "c08 a".into());
        d.fogo_c08(11, 1, "c08 b".into());
        d.correcao(12);
        d.entidade_nova(12, 55, 63, 7, DVec3::ZERO, eu, DVec3::ZERO);
        d.mao(12, None);
        assert_eq!(d.desde_s08(15), Some(3));
        assert_eq!(d.idade_bola(55, 15), Some(3));
        d.tick(30);
        d.tick(31);
        let l = linhas(&rx);
        assert!(l.contains(&"12 fogo-s08 |".to_string()) && l.contains(&"12 fogo-s2f | mão vazia".to_string()), "{l:?}");
        assert_eq!(&l[l.len() - 2..], ["30 fogo-fim | clique 10 saiu bola 55 contagem 1 -> 0", "31 fogo-fim | clique 11 NAO-SAIU contagem 1 -> 0"]);
        // Cinco cliques: o mais antigo cede a vaga e a vigia segue com quatro.
        for t in 40..45 {
            d.fogo_c08(t, 3, format!("c08 {t}"));
        }
        d.tick(70);
        let fim: Vec<String> = linhas(&rx).into_iter().filter(|l| l.contains("fogo-fim")).collect();
        assert_eq!(fim.len(), 4);
        assert!(fim.iter().all(|l| !l.contains("clique 40")));
    }
}
