//! Sequência de pacotes por tick contra a ordem do 1.8.9 (Minecraft.runTick + PlayerControllerMP), com um mundo
//! falso: um bloco mirado, um item na mão e o registro de cada pacote em texto.

use std::collections::HashMap;

use super::*;

/// Mundo de teste: os pacotes que o controle e os efeitos "do jogo" mandam, em ordem.
struct Falso {
    mira: Mira,
    /// Mira do `getMouseOver(1.0F)` do tick (a de `mira` é a do último quadro).
    mira_do_tick: Option<Mira>,
    blocos: HashMap<Pos, u16>,
    dureza: f32,
    item: Option<Slot>,
    slot: u8,
    modo: u8,
    usando: bool,
    /// O que o `onPlayerRightClick` devolve (bloco/fireball: true; espada no chão: false).
    direito_pega: bool,
    /// `useItemRightClick` começa a usar (espada, comida).
    usar_comeca: bool,
    /// `currentScreen != null` e `inGameHasFocus`.
    tela: bool,
    foco: bool,
    /// O `useItemRightClick` do item abre uma tela (o livro e pena).
    abre_tela: bool,
    p: Vec<String>,
    ataques: u32,
    /// O `onPlayerRightClick` gasta um da pilha (bloco colocado).
    gasta: bool,
    /// O `sendUseItem` muda a pilha no cliente (arremessável).
    arremessa: bool,
    /// Chamadas do `resetEquippedProgress`/`resetEquippedProgress2`.
    reequipados: u32,
}

const SOBREVIVENCIA: u8 = 0;
const CHAO: Pos = (0, 63, 2);
const LA: Pos = (5, 63, 5);
const LA_ESTADO: u16 = 35 << 4;

fn item(id: i16) -> Slot {
    Slot { id, count: 1, damage: 0, nbt: None, raw_nbt: Vec::new() }
}

impl Falso {
    fn new(mira: Mira) -> Self {
        let mut blocos = HashMap::new();
        blocos.insert(CHAO, 1 << 4);
        blocos.insert(LA, LA_ESTADO);
        Self { mira, mira_do_tick: None, blocos, dureza: 0.3, item: None, slot: 0, modo: SOBREVIVENCIA, usando: false, direito_pega: true, usar_comeca: false, tela: false, foco: true, abre_tela: false, p: Vec::new(), ataques: 0, gasta: false, arremessa: false, reequipados: 0 }
    }

    fn tirar(&mut self) -> Vec<String> {
        std::mem::take(&mut self.p)
    }

    /// `--stackSize`, e o slot vira vazio no zero.
    fn gastar_um(&mut self) {
        if let Some(i) = &mut self.item {
            i.count -= 1;
            if i.count == 0 {
                self.item = None;
            }
        }
    }
}

fn posicao(v: i64) -> Pos {
    ((v >> 38) as i32, ((v << 26) >> 52) as i32, ((v << 38) >> 38) as i32)
}

impl Mundo for Falso {
    fn mira(&self) -> Mira {
        self.mira
    }
    fn atualizar_mira(&mut self) {
        if let Some(m) = self.mira_do_tick {
            self.mira = m;
        }
    }
    fn bloco(&self, pos: Pos) -> u16 {
        self.blocos.get(&pos).copied().unwrap_or(0)
    }
    fn dureza(&self, _estado: u16) -> f32 {
        self.dureza
    }
    fn item(&self) -> Option<Slot> {
        self.item.clone()
    }
    fn slot(&self) -> u8 {
        self.slot
    }
    fn modo(&self) -> u8 {
        self.modo
    }
    fn na_borda(&self, _pos: Pos) -> bool {
        true
    }
    fn pode_quebrar(&self, _pos: Pos) -> bool {
        false
    }
    fn usando(&self) -> bool {
        self.usando
    }
    fn tela(&self) -> bool {
        self.tela
    }
    fn foco(&self) -> bool {
        self.foco
    }
    fn enviar(&mut self, b: Vec<u8>) {
        let s = match b[0] {
            0x02 => format!("C02 {} {}", b[1], ["interagir", "atacar", "interagir_em"][b[2] as usize]),
            0x07 => {
                let pos = posicao(i64::from_be_bytes(b[2..10].try_into().unwrap()));
                format!("C07 {} {:?} {}", b[1], pos, b[10])
            }
            0x09 => format!("C09 {}", u16::from_be_bytes([b[1], b[2]])),
            id => format!("0x{id:02x}"),
        };
        self.p.push(s);
    }
    fn balancar(&mut self) {
        self.p.push("C0A".into());
    }
    fn balancar_local(&mut self) {
        self.p.push("soco local".into());
    }
    fn atacar(&mut self, _id: i32) {
        self.ataques += 1;
    }
    fn quebrar(&mut self, pos: Pos, _estado: u16) {
        self.blocos.remove(&pos);
    }
    fn apagar_fogo(&mut self, _pos: Pos, _face: u8) -> bool {
        false
    }
    fn batida(&mut self, _pos: Pos, _face: u8) {}
    fn som_quebrando(&mut self, _pos: Pos, _estado: u16) {}
    fn direito_no_bloco(&mut self, pos: Pos, face: u8) -> bool {
        self.p.push(format!("C08 {pos:?} {face}"));
        if self.direito_pega && self.gasta {
            self.gastar_um();
        }
        self.direito_pega
    }
    fn direito_na_entidade(&mut self, id: i32) -> bool {
        self.p.push(format!("C02 {id} interagir_em"));
        self.p.push(format!("C02 {id} interagir"));
        false
    }
    fn usar_item(&mut self, i: &Slot) -> bool {
        self.p.push(format!("C08 ar {}", i.id));
        if self.usar_comeca {
            self.usando = true;
        }
        if self.abre_tela {
            self.tela = true;
            self.foco = false;
        }
        if self.arremessa {
            self.gastar_um();
        }
        self.arremessa
    }
    fn reequipar(&mut self) {
        self.reequipados += 1;
    }
    fn meio(&mut self) {
        self.p.push("meio".into());
    }
    fn parar_de_usar(&mut self) {
        self.usando = false;
    }
}

fn controle() -> Controle {
    let mut c = Controle::default();
    c.teclas.definir(-100, -99, -98);
    c
}

const MIRA_LA: Mira = Mira::Bloco { pos: LA, face: 1 };
const MIRA_CHAO: Mira = Mira::Bloco { pos: CHAO, face: 1 };

fn tick(c: &mut Controle, m: &mut Falso) -> Vec<String> {
    c.tick(m, false);
    m.tirar()
}

#[test]
fn golpe_manda_c0a_e_c02_e_ataca_uma_vez() {
    let (mut c, mut m) = (controle(), Falso::new(Mira::Entidade(7)));
    c.teclas.evento(-100, true);
    c.teclas.evento(-100, false);
    assert_eq!(tick(&mut c, &mut m), ["C0A", "C02 7 atacar"]);
    assert_eq!(m.ataques, 1);
    assert!(tick(&mut c, &mut m).is_empty(), "solto: nada no tick seguinte");
}

#[test]
fn slot_trocado_sai_no_updatecontroller_antes_do_golpe() {
    let (mut c, mut m) = (controle(), Falso::new(Mira::Entidade(7)));
    m.slot = 2;
    c.teclas.evento(-100, true);
    assert_eq!(tick(&mut c, &mut m), ["C09 2", "C0A", "C02 7 atacar"]);
}

#[test]
fn segurar_quebra_e_soltar_desiste_com_a_face_de_baixo() {
    let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
    c.teclas.evento(-100, true);
    // clickMouse: C0A + START; sendClickBlockToController: onPlayerDamageBlock (0,3) + C0A.
    assert_eq!(tick(&mut c, &mut m), ["C0A", "C07 0 (5, 63, 5) 1", "C0A"]);
    assert!(c.batendo());
    assert_eq!(c.rachadura(), Some((LA, 2)), "(int)(0,3 * 10) - 1");
    assert_eq!(tick(&mut c, &mut m), ["C0A"]);
    c.teclas.evento(-100, false);
    assert_eq!(tick(&mut c, &mut m), ["C07 1 (5, 63, 5) 0"]);
    assert!(!c.batendo() && c.rachadura().is_none());
    assert!(tick(&mut c, &mut m).is_empty(), "nada fica preso depois de soltar");
}

#[test]
fn quebra_completa_termina_e_espera_5_ticks_e_o_bloco_novo_comeca_de_novo() {
    let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
    m.dureza = 0.5;
    c.teclas.evento(-100, true);
    assert_eq!(tick(&mut c, &mut m), ["C0A", "C07 0 (5, 63, 5) 1", "C0A"]);
    assert_eq!(tick(&mut c, &mut m), ["C07 2 (5, 63, 5) 1", "C0A"]);
    assert_eq!(m.bloco(LA), 0);
    assert!(!c.batendo() && c.rachadura().is_none());
    // Bloco de volta no mesmo lugar (servidor desfez ou ponte): blockHitDelay de 5 ticks e depois START, porque o
    // onPlayerDestroyBlock pôs o y do currentBlock em -1.
    m.blocos.insert(LA, LA_ESTADO);
    for _ in 0..5 {
        assert_eq!(tick(&mut c, &mut m), ["C0A"]);
    }
    assert_eq!(tick(&mut c, &mut m), ["C07 0 (5, 63, 5) 1", "C0A"]);
}

#[test]
fn olhar_para_fora_e_voltar_continua_sem_start_nem_is_hitting_block() {
    // Quirk do 1.8.9: o resetBlockRemoving não muda o currentBlock, e o isHittingPosition não olha o
    // isHittingBlock. Voltar ao mesmo bloco segurando continua a quebra sem C07 e sem travar o botão direito.
    let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
    c.teclas.evento(-100, true);
    tick(&mut c, &mut m);
    m.mira = Mira::Nada;
    assert_eq!(tick(&mut c, &mut m), ["C07 1 (5, 63, 5) 0"]);
    m.mira = MIRA_LA;
    assert_eq!(tick(&mut c, &mut m), ["C0A"]);
    assert!(!c.batendo(), "o Java não liga o isHittingBlock nesse caminho");
}

#[test]
fn trocar_de_item_quebrando_desiste_e_comeca_de_novo() {
    let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
    m.item = Some(item(278));
    c.teclas.evento(-100, true);
    tick(&mut c, &mut m);
    m.slot = 1;
    m.item = Some(item(4));
    assert_eq!(tick(&mut c, &mut m), ["C09 1", "C07 1 (5, 63, 5) 1", "C07 0 (5, 63, 5) 1", "C0A"]);
}

#[test]
fn perder_o_foco_solta_tudo_e_desiste_da_quebra() {
    let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
    c.teclas.evento(-100, true);
    c.teclas.evento(-99, true);
    tick(&mut c, &mut m);
    // setIngameNotInFocus -> unPressAllKeys (o jogo chama no Focused(false) e ao abrir qualquer tela).
    c.teclas.soltar_tudo();
    m.foco = false;
    assert_eq!(tick(&mut c, &mut m), ["C07 1 (5, 63, 5) 0"]);
    for _ in 0..3 {
        c.tick(&mut m, false);
        assert!(m.tirar().is_empty(), "sem foco nada fica apertado");
    }
}

#[test]
fn tela_aberta_nao_le_teclas_e_so_desiste_quando_fecha() {
    let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
    c.teclas.evento(-100, true);
    tick(&mut c, &mut m);
    // Uma tela que já estava aberta no começo do tick (baú aberto pelo servidor): o runTick não lê teclas nem chama o
    // sendClickBlockToController.
    c.teclas.soltar_tudo();
    (m.tela, m.foco) = (true, false);
    for _ in 0..3 {
        c.tick(&mut m, true);
        assert!(m.tirar().is_empty());
        assert!(c.batendo());
    }
    // Fechou (setIngameFocus): o primeiro tick sem tela desiste da quebra.
    (m.tela, m.foco) = (false, true);
    c.focou();
    assert_eq!(tick(&mut c, &mut m), ["C07 1 (5, 63, 5) 0"]);
}

#[test]
fn clique_que_captura_o_mouse_nao_ataca_mas_segurar_ja_quebra() {
    // setIngameFocus põe o leftClickCounter em 10000; o clickMouse do aperto é pulado e o Hit-Delay-Fix zera o
    // contador no fim dele, então o sendClickBlockToController já quebra no mesmo tick.
    let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
    c.teclas.evento(-100, true);
    c.focou();
    assert_eq!(tick(&mut c, &mut m), ["C07 0 (5, 63, 5) 1", "C0A"]);
    let (mut c, mut m) = (controle(), Falso::new(Mira::Entidade(9)));
    c.teclas.evento(-100, true);
    c.focou();
    assert!(tick(&mut c, &mut m).is_empty(), "o clique de foco não bate");
    assert_eq!(m.ataques, 0);
}

#[test]
fn clique_no_ar_nao_trava_o_proximo_com_o_hit_delay_fix() {
    let (mut c, mut m) = (controle(), Falso::new(Mira::Nada));
    c.teclas.evento(-100, true);
    c.teclas.evento(-100, false);
    assert_eq!(tick(&mut c, &mut m), ["C0A"]);
    m.mira = Mira::Entidade(3);
    c.teclas.evento(-100, true);
    c.teclas.evento(-100, false);
    assert_eq!(tick(&mut c, &mut m), ["C0A", "C02 3 atacar"]);
}

#[test]
fn varios_cliques_entre_dois_ticks_contam_todos() {
    let (mut c, mut m) = (controle(), Falso::new(Mira::Entidade(4)));
    for _ in 0..3 {
        c.teclas.evento(-100, true);
        c.teclas.evento(-100, false);
    }
    assert_eq!(tick(&mut c, &mut m), ["C0A", "C02 4 atacar", "C0A", "C02 4 atacar", "C0A", "C02 4 atacar"]);
}

/// Ponte segurando o botão direito: no 1.8.9 puro, um C08 a cada 4 ticks (sem fast place).
#[test]
fn ponte_segurando_coloca_a_cada_4_ticks() {
    for esperado in [3] {
        let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
        m.item = Some(item(35));
        c.teclas.evento(-99, true);
        let mut c08 = 0;
        for _ in 0..12 {
            let p = tick(&mut c, &mut m);
            c08 += p.iter().filter(|s| s.starts_with("C08 (")).count();
            assert!(p.iter().all(|s| !s.starts_with("C08 ar")), "{p:?}");
        }
        assert_eq!(c08, esperado);
    }
}

#[test]
fn segurar_soltar_segurar_o_direito() {
    let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
    m.item = Some(item(35));
    c.teclas.evento(-99, true);
    assert_eq!(tick(&mut c, &mut m), ["C08 (5, 63, 5) 1", "C0A"]);
    c.teclas.evento(-99, false);
    assert!(tick(&mut c, &mut m).is_empty());
    // Apertou de novo antes do atraso acabar: o aperto (isPressed) coloca na hora, como no Java.
    c.teclas.evento(-99, true);
    assert_eq!(tick(&mut c, &mut m), ["C08 (5, 63, 5) 1", "C0A"]);
}

#[test]
fn fireball_no_chao_correndo_manda_so_o_c08_do_bloco() {
    // ItemFireball.onItemUse no cliente (isRemote) devolve true: o rightClickMouse não manda o C08 do ar.
    let (mut c, mut m) = (controle(), Falso::new(MIRA_CHAO));
    m.item = Some(item(385));
    c.teclas.evento(-99, true);
    c.teclas.evento(-99, false);
    assert_eq!(tick(&mut c, &mut m), ["C08 (0, 63, 2) 1", "C0A"]);
    // Mirando o fireball que acabou de sair (entidade): os dois C02 e o C08 do ar.
    m.mira = Mira::Entidade(50);
    c.teclas.evento(-99, true);
    c.teclas.evento(-99, false);
    assert_eq!(tick(&mut c, &mut m), ["C02 50 interagir_em", "C02 50 interagir", "C08 ar 385"]);
}

#[test]
fn espada_no_chao_vai_para_o_c08_do_ar() {
    let (mut c, mut m) = (controle(), Falso::new(MIRA_CHAO));
    m.item = Some(item(276));
    m.direito_pega = false;
    m.usar_comeca = true;
    c.teclas.evento(-99, true);
    assert_eq!(tick(&mut c, &mut m), ["C08 (0, 63, 2) 1", "C08 ar 276"]);
    assert!(m.usando);
    c.teclas.evento(-99, false);
    // onStoppedUsingItem no tick em que o botão está solto.
    assert_eq!(tick(&mut c, &mut m), ["C07 5 (0, 0, 0) 0"]);
    assert!(!m.usando);
}

#[test]
fn usando_item_descarta_os_cliques_da_fila() {
    let (mut c, mut m) = (controle(), Falso::new(Mira::Entidade(7)));
    m.usando = true;
    c.teclas.evento(-99, true);
    c.teclas.evento(-100, true);
    c.teclas.evento(-100, false);
    assert!(tick(&mut c, &mut m).is_empty(), "defendendo: o golpe da fila some");
    assert_eq!(c.teclas.ataque.fila(), 0);
}

#[test]
fn soco_durante_o_uso_so_anima_e_so_com_o_ataque_seguro() {
    let (mut c, mut m) = (controle(), Falso::new(Mira::Entidade(7)));
    m.usando = true;
    c.teclas.evento(-100, true);
    c.teclas.evento(-99, true);
    assert!(tick(&mut c, &mut m).is_empty(), "desligado: igual ao 1.8");
    c.soco_usando = true;
    assert_eq!(tick(&mut c, &mut m), ["soco local"], "nada de C0A nem C02");
    c.teclas.evento(-100, false);
    assert!(tick(&mut c, &mut m).is_empty(), "soltou o ataque");
}

#[test]
fn toque_rapido_do_direito_batendo_se_perde_como_no_java() {
    // rightClickMouse sai cedo com isHittingBlock.
    let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
    m.item = Some(item(35));
    c.teclas.evento(-100, true);
    tick(&mut c, &mut m);
    c.teclas.evento(-99, true);
    c.teclas.evento(-99, false);
    assert_eq!(tick(&mut c, &mut m), ["C0A"]);
}

#[test]
fn criativo_quebra_na_hora_com_atraso_de_5() {
    let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
    m.modo = CRIATIVO;
    c.teclas.evento(-100, true);
    assert_eq!(tick(&mut c, &mut m), ["C0A", "C07 0 (5, 63, 5) 1"]);
    assert_eq!(m.bloco(LA), 0);
}

#[test]
fn espectador_nao_bate_nem_usa() {
    let (mut c, mut m) = (controle(), Falso::new(Mira::Entidade(2)));
    m.modo = ESPECTADOR;
    m.item = Some(item(35));
    c.teclas.evento(-100, true);
    c.teclas.evento(-100, false);
    c.teclas.evento(-99, true);
    c.teclas.evento(-99, false);
    let p = tick(&mut c, &mut m);
    assert_eq!(p, ["C0A", "C02 2 atacar", "C02 2 interagir_em", "C02 2 interagir"]);
    assert_eq!(m.ataques, 0, "attackTargetEntityWithCurrentItem não roda no espectador");
}

#[test]
fn entrar_no_servidor_zera_o_controlador_e_mantem_as_teclas() {
    let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
    c.teclas.evento(-100, true);
    m.slot = 3;
    tick(&mut c, &mut m);
    c.novo_controlador();
    assert!(!c.batendo() && c.rachadura().is_none());
    assert!(c.teclas.ataque.is_key_down());
    // currentPlayerItem volta a 0: o slot 3 sai de novo.
    assert_eq!(tick(&mut c, &mut m)[0], "C09 3");
}

/// Inventário (ou chat, ou Esc) aberto pelo teclado enquanto defende: no Java a tela abre no meio do bloco de teclas,
/// o `unPressAllKeys` solta o direito e o mesmo tick manda o onStoppedUsingItem. Nos ticks seguintes, nada.
#[test]
fn abrir_o_inventario_defendendo_solta_o_item_no_mesmo_tick() {
    let (mut c, mut m) = (controle(), Falso::new(Mira::Entidade(7)));
    m.usando = true;
    c.teclas.evento(-99, true);
    assert!(tick(&mut c, &mut m).is_empty(), "defendendo, nada sai");
    c.teclas.soltar_tudo();
    (m.tela, m.foco) = (true, false);
    c.tick(&mut m, false);
    assert_eq!(m.tirar(), ["C07 5 (0, 0, 0) 0"]);
    assert!(!m.usando);
    c.tick(&mut m, true);
    assert!(m.tirar().is_empty());
}

#[test]
fn abrir_o_chat_quebrando_desiste_no_mesmo_tick() {
    let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
    c.teclas.evento(-100, true);
    tick(&mut c, &mut m);
    c.teclas.soltar_tudo();
    (m.tela, m.foco) = (true, false);
    c.tick(&mut m, false);
    assert_eq!(m.tirar(), ["C07 1 (5, 63, 5) 0"]);
}

#[test]
fn tela_aberta_pelo_servidor_nao_solta_o_item() {
    // S2D antes do runTick: a tela já está aberta no começo do tick e o bloco de teclas não roda (Java igual).
    let (mut c, mut m) = (controle(), Falso::new(Mira::Entidade(7)));
    m.usando = true;
    c.teclas.soltar_tudo();
    (m.tela, m.foco) = (true, false);
    c.tick(&mut m, true);
    assert!(m.tirar().is_empty());
    assert!(m.usando);
}

#[test]
fn livro_abre_no_meio_do_tick_e_solta_as_teclas() {
    // O livro e pena abre a tela dentro do rightClickMouse: os outros apertos da fila acabam e o segurar não repete.
    let (mut c, mut m) = (controle(), Falso::new(Mira::Nada));
    m.item = Some(item(386));
    m.abre_tela = true;
    c.teclas.evento(-99, true);
    c.teclas.evento(-99, false);
    c.teclas.evento(-99, true);
    c.teclas.evento(-100, true);
    let p = tick(&mut c, &mut m);
    assert_eq!(p.iter().filter(|s| s.starts_with("C08 ar")).count(), 1, "{p:?}");
    assert!(!c.teclas.usar.is_key_down() && !c.teclas.ataque.is_key_down());
}

#[test]
fn criativo_com_espada_nao_quebra() {
    // clickBlockCreative -> onPlayerDestroyBlock devolve false com espada no criativo.
    let (mut c, mut m) = (controle(), Falso::new(MIRA_LA));
    m.modo = CRIATIVO;
    m.item = Some(item(276));
    c.teclas.evento(-100, true);
    // O bloco fica; o blockHitDelay de 5 faz o onPlayerDamageBlock do mesmo tick devolver true (mais um swing).
    assert_eq!(tick(&mut c, &mut m), ["C0A", "C07 0 (5, 63, 5) 1", "C0A"]);
    assert_eq!(m.bloco(LA), LA_ESTADO);
}

#[test]
fn botao_do_meio_do_espectador_nao_entra_na_fila() {
    let mut t = crate::keybind::Teclas::default();
    t.definir(-100, -99, -98);
    t.estado(-98, true);
    assert!(t.escolher.is_key_down() && !t.escolher.is_pressed());
}

/// `rightClickMouse` + `ItemRenderer`: re-equipa quando o bloco clicado muda a quantidade (ou no criativo) e quando
/// o `sendUseItem` muda a pilha; a pilha que zera vira slot vazio sem re-equipar; espada no ar não re-equipa.
#[test]
fn clique_direito_reequipa_como_o_rightclickmouse() {
    // (mira, item, quantidade, onPlayerRightClick pega, gasta, arremessa, modo, re-equipadas esperadas)
    let casos = [
        (MIRA_LA, 35, 5, true, true, false, SOBREVIVENCIA, 1),
        (MIRA_LA, 35, 5, true, false, false, SOBREVIVENCIA, 0),
        (MIRA_LA, 35, 5, true, false, false, CRIATIVO, 1),
        (MIRA_LA, 35, 1, true, true, false, SOBREVIVENCIA, 0),
        (Mira::Nada, 332, 16, false, false, true, SOBREVIVENCIA, 1),
        (Mira::Nada, 276, 1, false, false, false, SOBREVIVENCIA, 0),
    ];
    for (mira, id, qtd, pega, gasta, arremessa, modo, esperado) in casos {
        let (mut c, mut m) = (controle(), Falso::new(mira));
        m.item = Some(Slot { count: qtd, ..item(id) });
        (m.direito_pega, m.gasta, m.arremessa, m.modo) = (pega, gasta, arremessa, modo);
        c.teclas.evento(-99, true);
        c.teclas.evento(-99, false);
        tick(&mut c, &mut m);
        assert_eq!(m.reequipados, esperado, "{mira:?} item {id} x{qtd} pega={pega} gasta={gasta} arremessa={arremessa} modo={modo}");
    }
}
