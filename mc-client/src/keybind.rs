//! `KeyBinding` do 1.8.9 para as teclas que o `runTick` lê por aperto: ataque, usar e escolher bloco.
//!
//! Cada tecla guarda se está segurada (`pressed`, lido por `isKeyDown`) e quantos apertos ainda não foram
//! processados (`pressTime`, consumido um a um por `isPressed`). O jogo só manda eventos para cá quando não há tela
//! aberta (o `runTick` lê `Mouse.next`/`Keyboard.next` só com `currentScreen == null`; com tela, o
//! `GuiScreen.handleInput` drena os eventos sem tocar nas teclas) e chama [`Teclas::soltar_tudo`] quando a entrada
//! sai do jogo (`setIngameNotInFocus` -> `KeyBinding.unPressAllKeys`). Assim nenhum botão fica "preso": soltar sem
//! tela zera o `pressed`, e abrir qualquer tela zera tudo.

/// Botões do mouse no código do LWJGL (`Mouse.getEventButton() - 100`): esquerdo -100, direito -99, meio -98...
pub const MOUSE_ESQUERDO: i32 = -100;
/// Quantos botões do mouse ficam guardados para as teclas de movimento ligadas a eles.
const BOTOES: i32 = 8;

/// Um `KeyBinding`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tecla {
    /// `keyCode` (0 = sem tecla).
    pub codigo: i32,
    pressed: bool,
    press_time: u32,
}

impl Tecla {
    pub fn new(codigo: i32) -> Self {
        Self { codigo, ..Self::default() }
    }

    /// `KeyBinding.isKeyDown`.
    pub fn is_key_down(&self) -> bool {
        self.pressed
    }

    /// `KeyBinding.isPressed`: consome um aperto da fila.
    pub fn is_pressed(&mut self) -> bool {
        if self.press_time == 0 {
            return false;
        }
        self.press_time -= 1;
        true
    }

    /// Apertos ainda na fila (só para o diagnóstico).
    pub fn fila(&self) -> u32 {
        self.press_time
    }

    /// `KeyBinding.setKeyBindState` para esta tecla.
    fn set_state(&mut self, codigo: i32, apertou: bool) {
        if codigo != 0 && codigo == self.codigo {
            self.pressed = apertou;
        }
    }

    /// `KeyBinding.onTick` para esta tecla.
    fn on_tick(&mut self, codigo: i32) {
        if codigo != 0 && codigo == self.codigo {
            self.press_time += 1;
        }
    }

    /// `KeyBinding.unpressKey`.
    fn soltar(&mut self) {
        self.press_time = 0;
        self.pressed = false;
    }
}

/// As teclas do `runTick` que o controle de cliques lê, mais os botões do mouse segurados (as teclas de movimento
/// podem estar ligadas a um botão; elas leem o `pressed` pelo [`Teclas::botao`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Teclas {
    /// `keyBindAttack`.
    pub ataque: Tecla,
    /// `keyBindUseItem`.
    pub usar: Tecla,
    /// `keyBindPickBlock`.
    pub escolher: Tecla,
    /// Botões do mouse com `pressed` (bit n = código -100 + n).
    botoes: u8,
}

impl Teclas {
    /// Troca os códigos (opções de controles), sem mexer no estado de quem não mudou de tecla.
    pub fn definir(&mut self, ataque: i32, usar: i32, escolher: i32) {
        for (t, c) in [(&mut self.ataque, ataque), (&mut self.usar, usar), (&mut self.escolher, escolher)] {
            if t.codigo != c {
                *t = Tecla::new(c);
            }
        }
    }

    /// `KeyBinding.setKeyBindState(codigo, apertou)` e, no aperto, `KeyBinding.onTick(codigo)`.
    pub fn evento(&mut self, codigo: i32, apertou: bool) {
        self.estado(codigo, apertou);
        if apertou {
            for t in [&mut self.ataque, &mut self.usar, &mut self.escolher] {
                t.on_tick(codigo);
            }
        }
    }

    /// Só o `KeyBinding.setKeyBindState` (o botão do meio do espectador não entra na fila).
    pub fn estado(&mut self, codigo: i32, apertou: bool) {
        self.ataque.set_state(codigo, apertou);
        self.usar.set_state(codigo, apertou);
        self.escolher.set_state(codigo, apertou);
        if (MOUSE_ESQUERDO..MOUSE_ESQUERDO + BOTOES).contains(&codigo) {
            let bit = 1u8 << (codigo - MOUSE_ESQUERDO);
            if apertou {
                self.botoes |= bit;
            } else {
                self.botoes &= !bit;
            }
        }
    }

    /// `KeyBinding.unPressAllKeys`.
    pub fn soltar_tudo(&mut self) {
        self.ataque.soltar();
        self.usar.soltar();
        self.escolher.soltar();
        self.botoes = 0;
    }

    /// `pressed` de uma tecla ligada a um botão do mouse (código -100 + n).
    pub fn botao(&self, codigo: i32) -> bool {
        (MOUSE_ESQUERDO..MOUSE_ESQUERDO + BOTOES).contains(&codigo) && self.botoes & (1u8 << (codigo - MOUSE_ESQUERDO)) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn padrao() -> Teclas {
        let mut t = Teclas::default();
        t.definir(-100, -99, -98);
        t
    }

    #[test]
    fn aperto_entra_na_fila_e_is_pressed_consome_um_por_vez() {
        let mut t = padrao();
        t.evento(-100, true);
        t.evento(-100, false);
        t.evento(-100, true);
        assert!(t.ataque.is_key_down());
        assert!(t.ataque.is_pressed());
        assert!(t.ataque.is_pressed());
        assert!(!t.ataque.is_pressed());
        assert!(t.ataque.is_key_down(), "isPressed não solta a tecla");
    }

    #[test]
    fn segurar_soltar_segurar() {
        let mut t = padrao();
        t.evento(-100, true);
        assert!(t.ataque.is_key_down());
        t.evento(-100, false);
        assert!(!t.ataque.is_key_down(), "soltar sem tela solta a tecla");
        t.evento(-100, true);
        assert!(t.ataque.is_key_down());
        assert_eq!(t.ataque.fila(), 2);
    }

    #[test]
    fn soltar_tudo_zera_estado_e_fila() {
        let mut t = padrao();
        t.evento(-100, true);
        t.evento(-99, true);
        t.evento(-98, true);
        t.soltar_tudo();
        for k in [&mut t.ataque, &mut t.usar, &mut t.escolher] {
            assert!(!k.is_key_down());
            assert!(!k.is_pressed());
        }
        assert!(!t.botao(-100) && !t.botao(-99));
    }

    #[test]
    fn codigo_zero_e_outras_teclas_nao_mexem() {
        let mut t = padrao();
        t.evento(0, true);
        t.evento(17, true);
        assert_eq!(t, padrao());
    }

    #[test]
    fn tecla_do_teclado_pode_ser_o_ataque() {
        let mut t = Teclas::default();
        t.definir(33, -99, -98);
        t.evento(-100, true);
        assert!(!t.ataque.is_key_down(), "o botão esquerdo não é mais o ataque");
        assert!(t.botao(-100), "mas fica segurado para as teclas de movimento");
        t.evento(33, true);
        assert!(t.ataque.is_key_down() && t.ataque.is_pressed());
    }

    #[test]
    fn trocar_a_tecla_zera_so_quem_mudou() {
        let mut t = padrao();
        t.evento(-100, true);
        t.evento(-99, true);
        t.definir(-100, -97, -98);
        assert!(t.ataque.is_key_down());
        assert!(!t.usar.is_key_down());
    }

    #[test]
    fn botoes_fora_da_faixa_sao_ignorados() {
        let mut t = padrao();
        t.evento(-100 + BOTOES, true);
        t.evento(-101, true);
        assert!(!t.botao(-100 + BOTOES) && !t.botao(-101));
    }
}
