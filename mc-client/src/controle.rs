//! Os cliques do 1.8.9, portados linha a linha: o `PlayerControllerMP` (quebra de bloco, `isHittingBlock`, troca
//! de slot) e a parte do `Minecraft.runTick` que lê as teclas (`clickMouse`, `rightClickMouse`,
//! `sendClickBlockToController`, `leftClickCounter`, `rightClickDelayTimer`), com os mods da instância de
//! referência: o Hit-Delay-Fix (zera o `leftClickCounter` no fim do `clickMouse`). Colocar blocos segue o 1.8.9
//! puro (atraso de 4 ticks segurando o botão direito); a versão aberta não tem fast place.
//!
//! Não conhece janela, mundo nem rede: o jogo implementa [`Mundo`] e os testes usam um mundo falso para conferir os
//! pacotes de cada tick contra a ordem do Java.

use mc_protocol::nbt::Slot;
use mc_protocol::serverbound;

use crate::keybind::Teclas;

pub type Pos = (i32, i32, i32);

/// `currentBlock` inicial do `PlayerControllerMP`.
const SEM_BLOCO: Pos = (-1, -1, -1);
/// `C07PacketPlayerDigging.Action`.
const COMECAR: u8 = 0;
const DESISTIR: u8 = 1;
const TERMINAR: u8 = 2;
const SOLTAR_ITEM: u8 = 5;
/// `EnumFacing.DOWN` (o `resetBlockRemoving` manda o ABORT com ela).
const FACE_BAIXO: u8 = 0;
/// `blockHitDelay` depois de quebrar (e no criativo).
const ATRASO_QUEBRA: u32 = 5;
/// `rightClickDelayTimer` do `rightClickMouse`.
const ATRASO_DIREITO: u32 = 4;
/// `leftClickCounter` do clique no ar fora do criativo.
const ATRASO_ERRO: i32 = 10;
/// `leftClickCounter` com tela aberta e no `setIngameFocus`.
const ATRASO_FOCO: i32 = 10000;

/// `WorldSettings.GameType` (0 = sobrevivência).
pub const CRIATIVO: u8 = 1;
pub const AVENTURA: u8 = 2;
pub const ESPECTADOR: u8 = 3;

/// `objectMouseOver`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mira {
    Nada,
    Bloco { pos: Pos, face: u8 },
    Entidade(i32),
}

/// O que o controle precisa do jogo. Os métodos com efeito fazem só a parte do mundo (pacotes de rede que o
/// `PlayerControllerMP` manda ficam aqui no controle, para a ordem ser a do Java).
pub trait Mundo {
    /// `objectMouseOver` atual.
    fn mira(&self) -> Mira;
    /// `entityRenderer.getMouseOver(1.0F)`.
    fn atualizar_mira(&mut self);
    /// Estado do bloco (0 = ar).
    fn bloco(&self, pos: Pos) -> u16;
    /// `Block.getPlayerRelativeBlockHardness` para o jogador agora.
    fn dureza(&self, estado: u16) -> f32;
    /// `inventory.getCurrentItem()`.
    fn item(&self) -> Option<Slot>;
    /// `inventory.currentItem`.
    fn slot(&self) -> u8;
    /// `currentGameType`.
    fn modo(&self) -> u8;
    /// `getWorldBorder().contains(pos)`.
    fn na_borda(&self, pos: Pos) -> bool;
    /// Aventura sem `isAllowEdit`: o item na mão pode quebrar o bloco (`canDestroy`)?
    fn pode_quebrar(&self, pos: Pos) -> bool;
    /// `thePlayer.isUsingItem()`.
    fn usando(&self) -> bool;
    /// `currentScreen != null` agora (um clique pode abrir uma tela no meio do tick, como o livro).
    fn tela(&self) -> bool;
    /// `inGameHasFocus` agora.
    fn foco(&self) -> bool;
    fn enviar(&mut self, pacote: Vec<u8>);
    /// `thePlayer.swingItem()` (animação e C0A).
    fn balancar(&mut self);
    /// Só a animação do `swingItem`, sem o C0A (soco durante o uso do Old Animations).
    fn balancar_local(&mut self);
    /// `attackTargetEntityWithCurrentItem` (o C02 já saiu).
    fn atacar(&mut self, id: i32);
    /// O mundo do `onPlayerDestroyBlock`: `playAuxSFX(2001)`, `setBlockToAir`, `onBlockDestroyedByPlayer`.
    fn quebrar(&mut self, pos: Pos, estado: u16);
    /// `World.extinguishFire` do `clickBlockCreative`: apaga o fogo na face clicada; true se apagou.
    fn apagar_fogo(&mut self, pos: Pos, face: u8) -> bool;
    /// `effectRenderer.addBlockHitEffects`.
    fn batida(&mut self, pos: Pos, face: u8);
    /// O som de passo do bloco a cada 4 ticks de quebra.
    fn som_quebrando(&mut self, pos: Pos, estado: u16);
    /// `onPlayerRightClick` depois do `syncCurrentPlayItem`: o C08 com posição e o uso do bloco ou do item nele.
    fn direito_no_bloco(&mut self, pos: Pos, face: u8) -> bool;
    /// `isPlayerRightClickingOnEntity` || `interactWithEntitySendPacket` depois do sync (os dois C02).
    fn direito_na_entidade(&mut self, id: i32) -> bool;
    /// `sendUseItem` depois do sync, fora do espectador: o C08 sem posição e o `useItemRightClick`. True quando o
    /// uso mudou a pilha no cliente (arremessáveis).
    fn usar_item(&mut self, item: &Slot) -> bool;
    /// `ItemRenderer.resetEquippedProgress` / `resetEquippedProgress2` (iguais na 1.8.9): o item da mão re-equipa.
    fn reequipar(&mut self);
    /// `middleClickMouse`.
    fn meio(&mut self);
    /// O `stopUsingItem` do `onStoppedUsingItem` (o C07 já saiu).
    fn parar_de_usar(&mut self);
}

/// O estado do controle de cliques: o do `PlayerControllerMP` e o do `Minecraft` que os cliques usam.
#[derive(Clone, Debug)]
pub struct Controle {
    /// As teclas de ataque, usar e escolher bloco.
    pub teclas: Teclas,
    /// Old Animations: segurar o ataque usando um item balança a mão só no cliente (`mod_animacoes`).
    pub soco_usando: bool,
    // PlayerControllerMP
    bloco_atual: Pos,
    item_batendo: Option<Slot>,
    dano: f32,
    passos: f32,
    atraso_quebra: u32,
    batendo: bool,
    slot_enviado: u8,
    /// O último `sendBlockBreakProgress` do próprio jogador: posição e estágio da rachadura.
    rachadura: Option<(Pos, u8)>,
    // Minecraft
    atraso_direito: u32,
    contador_esquerdo: i32,
}

impl Default for Controle {
    fn default() -> Self {
        Self {
            teclas: Teclas::default(),
            soco_usando: false,
            bloco_atual: SEM_BLOCO,
            item_batendo: None,
            dano: 0.0,
            passos: 0.0,
            atraso_quebra: 0,
            batendo: false,
            slot_enviado: 0,
            rachadura: None,
            atraso_direito: 0,
            contador_esquerdo: 0,
        }
    }
}

/// `ItemStack.isItemStackDamageable`: ferramentas, armas, armaduras, arco, vara, tesoura, isqueiro e cenoura na vara.
pub fn danificavel(id: i16) -> bool {
    matches!(id, 256..=259 | 261 | 267..=279 | 283..=286 | 290..=294 | 298..=317 | 346 | 359 | 398)
}

impl Controle {
    /// `handleJoinGame`: um `PlayerControllerMP` novo (as teclas e os contadores do `Minecraft` continuam).
    pub fn novo_controlador(&mut self) {
        let Self { teclas, atraso_direito, contador_esquerdo, .. } = std::mem::take(self);
        *self = Self { teclas, atraso_direito, contador_esquerdo, ..Self::default() };
    }

    /// `getIsHittingBlock`.
    pub fn batendo(&self) -> bool {
        self.batendo
    }

    /// `rightClickDelayTimer` (diagnóstico).
    pub fn atraso_direito(&self) -> u32 {
        self.atraso_direito
    }

    /// A rachadura do próprio jogador (`RenderGlobal.damagedBlocks` do id dele).
    pub fn rachadura(&self) -> Option<(Pos, u8)> {
        self.rachadura
    }

    /// `setIngameFocus`: o clique que captura o mouse não ataca (`leftClickCounter = 10000`).
    pub fn focou(&mut self) {
        self.contador_esquerdo = ATRASO_FOCO;
    }

    /// `RenderGlobal.sendBlockBreakProgress(id, pos, (int)(curBlockDamageMP * 10) - 1)`: fora de 0..10 apaga.
    fn progresso(&mut self) {
        let estagio = (self.dano * 10.0) as i32 - 1;
        self.rachadura = (0..10).contains(&estagio).then_some((self.bloco_atual, estagio as u8));
    }

    /// `syncCurrentPlayItem`: o C09 só quando o slot mudou.
    pub fn sync(&mut self, m: &mut impl Mundo) {
        let slot = m.slot();
        if slot != self.slot_enviado {
            self.slot_enviado = slot;
            m.enviar(serverbound::held_item_change(slot as u16));
        }
    }

    /// `isHittingPosition`: mesmo bloco e mesmo item (dano só conta nos não danificáveis).
    fn batendo_em(&self, m: &impl Mundo, pos: Pos) -> bool {
        let item = m.item();
        let mesmo = match (&self.item_batendo, &item) {
            (None, None) => true,
            (Some(a), Some(b)) => b.id == a.id && b.raw_nbt == a.raw_nbt && (danificavel(b.id) || b.damage == a.damage),
            _ => false,
        };
        pos == self.bloco_atual && mesmo
    }

    /// `onPlayerDestroyBlock`.
    fn quebrar(&mut self, m: &mut impl Mundo, pos: Pos) -> bool {
        let modo = m.modo();
        if modo == ESPECTADOR || (modo == AVENTURA && !m.pode_quebrar(pos)) {
            return false;
        }
        // Criativo com espada não quebra.
        if modo == CRIATIVO && m.item().is_some_and(|h| matches!(h.id, 267 | 268 | 272 | 276 | 283)) {
            return false;
        }
        let estado = m.bloco(pos);
        if estado == 0 {
            return false;
        }
        m.quebrar(pos, estado);
        self.bloco_atual.1 = -1;
        true
    }

    /// `PlayerControllerMP.clickBlockCreative`: apaga o fogo da face ou quebra pelo `onPlayerDestroyBlock` (que
    /// recusa a espada no criativo).
    fn quebrar_criativo(&mut self, m: &mut impl Mundo, pos: Pos, face: u8) {
        if !m.apagar_fogo(pos, face) {
            self.quebrar(m, pos);
        }
    }

    /// `clickBlock`.
    pub fn click_block(&mut self, m: &mut impl Mundo, pos: Pos, face: u8) -> bool {
        let modo = m.modo();
        if modo == ESPECTADOR || (modo == AVENTURA && !m.pode_quebrar(pos)) {
            return false;
        }
        if !m.na_borda(pos) {
            return false;
        }
        if modo == CRIATIVO {
            m.enviar(serverbound::digging(COMECAR, pos, face));
            self.quebrar_criativo(m, pos, face);
            self.atraso_quebra = ATRASO_QUEBRA;
        } else if !self.batendo || !self.batendo_em(m, pos) {
            if self.batendo {
                m.enviar(serverbound::digging(DESISTIR, self.bloco_atual, face));
            }
            m.enviar(serverbound::digging(COMECAR, pos, face));
            let estado = m.bloco(pos);
            // `Block.onBlockClicked` (com `curBlockDamageMP == 0`) não foi portado: no cliente só acende o minério de
            // redstone e solta as partículas do ovo do dragão; não manda pacote.
            if estado != 0 && m.dureza(estado) >= 1.0 {
                self.quebrar(m, pos);
            } else {
                self.batendo = true;
                self.bloco_atual = pos;
                self.item_batendo = m.item();
                self.dano = 0.0;
                self.passos = 0.0;
                self.progresso();
            }
        }
        true
    }

    /// `resetBlockRemoving`.
    pub fn reset_block_removing(&mut self, m: &mut impl Mundo) {
        if self.batendo {
            m.enviar(serverbound::digging(DESISTIR, self.bloco_atual, FACE_BAIXO));
            self.batendo = false;
            self.dano = 0.0;
            self.rachadura = None;
        }
    }

    /// `onPlayerDamageBlock`: um passo da quebra por tick com o ataque segurado.
    pub fn on_player_damage_block(&mut self, m: &mut impl Mundo, pos: Pos, face: u8) -> bool {
        self.sync(m);
        if self.atraso_quebra > 0 {
            self.atraso_quebra -= 1;
            return true;
        }
        if m.modo() == CRIATIVO && m.na_borda(pos) {
            self.atraso_quebra = ATRASO_QUEBRA;
            m.enviar(serverbound::digging(COMECAR, pos, face));
            self.quebrar_criativo(m, pos, face);
            return true;
        }
        if !self.batendo_em(m, pos) {
            return self.click_block(m, pos, face);
        }
        let estado = m.bloco(pos);
        if estado == 0 {
            self.batendo = false;
            return false;
        }
        self.dano += m.dureza(estado);
        if self.passos % 4.0 == 0.0 {
            m.som_quebrando(pos, estado);
        }
        self.passos += 1.0;
        if self.dano >= 1.0 {
            self.batendo = false;
            m.enviar(serverbound::digging(TERMINAR, pos, face));
            self.quebrar(m, pos);
            self.dano = 0.0;
            self.passos = 0.0;
            self.atraso_quebra = ATRASO_QUEBRA;
        }
        self.progresso();
        true
    }

    /// `Minecraft.clickMouse` com o Hit-Delay-Fix (`leftClickCounter = 0` no RETURN).
    fn click_mouse(&mut self, m: &mut impl Mundo) {
        if self.contador_esquerdo <= 0 {
            m.balancar();
            match m.mira() {
                // PlayerControllerMP.attackEntity.
                Mira::Entidade(id) => {
                    self.sync(m);
                    m.enviar(serverbound::use_entity(id, 1, None));
                    if m.modo() != ESPECTADOR {
                        m.atacar(id);
                    }
                }
                Mira::Bloco { pos, face } if m.bloco(pos) != 0 => {
                    self.click_block(m, pos, face);
                }
                _ => {
                    if m.modo() != CRIATIVO {
                        self.contador_esquerdo = ATRASO_ERRO;
                    }
                }
            }
        }
        self.contador_esquerdo = 0;
    }

    /// `Minecraft.rightClickMouse`.
    fn right_click_mouse(&mut self, m: &mut impl Mundo) {
        if self.batendo {
            return;
        }
        self.atraso_direito = ATRASO_DIREITO;
        let mut usar = true;
        let item = m.item();
        match m.mira() {
            Mira::Entidade(id) => {
                self.sync(m);
                if m.direito_na_entidade(id) {
                    usar = false;
                }
            }
            Mira::Bloco { pos, face } if m.bloco(pos) != 0 => {
                self.sync(m);
                if m.direito_no_bloco(pos, face) {
                    usar = false;
                    m.balancar();
                }
                let Some(antes) = &item else { return };
                // stackSize 0 já virou slot vazio (sem reequipar); quantidade mudada (bloco colocado) ou criativo:
                // resetEquippedProgress.
                if m.item().is_some_and(|agora| agora.count != antes.count || m.modo() == CRIATIVO) {
                    m.reequipar();
                }
            }
            _ => {}
        }
        if usar {
            // sendUseItem: nada no espectador; true (a pilha mudou) -> resetEquippedProgress2.
            if let Some(item) = m.item().filter(|_| m.modo() != ESPECTADOR) {
                self.sync(m);
                if m.usar_item(&item) {
                    m.reequipar();
                }
            }
        }
    }

    /// `sendClickBlockToController`.
    fn send_click_block(&mut self, m: &mut impl Mundo, esquerdo: bool) {
        if !esquerdo {
            self.contador_esquerdo = 0;
        }
        if self.contador_esquerdo > 0 || m.usando() {
            return;
        }
        match m.mira() {
            Mira::Bloco { pos, face } if esquerdo => {
                if m.bloco(pos) != 0 && self.on_player_damage_block(m, pos, face) {
                    m.batida(pos, face);
                    m.balancar();
                }
            }
            _ => self.reset_block_removing(m),
        }
    }

    /// `displayGuiScreen` no meio do bloco de teclas (um clique abriu uma tela, como o livro): `unPressAllKeys`, então
    /// as filas acabam e o resto do tick vê as teclas soltas.
    fn tela_abriu(&mut self, m: &impl Mundo) {
        if m.tela() {
            self.teclas.soltar_tudo();
        }
    }

    /// `Minecraft.runTick`, do `rightClickDelayTimer--` ao `sendClickBlockToController` (os eventos do mouse e do
    /// teclado já entraram em [`Teclas`]). `tela_no_inicio`: havia tela antes do bloco de teclas deste tick. Uma tela
    /// que o próprio jogador abriu pelas teclas (inventário, chat, Esc) abre no meio do bloco no Java: o tick ainda
    /// roda com as teclas soltas (solta o item em uso e desiste da quebra), então ela não conta como "no início".
    pub fn tick(&mut self, m: &mut impl Mundo, tela_no_inicio: bool) {
        if self.atraso_direito > 0 {
            self.atraso_direito -= 1;
        }
        m.atualizar_mira();
        // updateController.
        self.sync(m);
        if tela_no_inicio {
            // Com tela aberta o runTick não lê teclas nem chama o sendClickBlockToController (a quebra e o uso do item
            // ficam como estão até a tela fechar).
            self.contador_esquerdo = ATRASO_FOCO;
            return;
        }
        if self.contador_esquerdo > 0 {
            self.contador_esquerdo -= 1;
        }
        if m.usando() {
            if !self.teclas.usar.is_key_down() {
                // onStoppedUsingItem.
                self.sync(m);
                m.enviar(serverbound::digging(SOLTAR_ITEM, (0, 0, 0), FACE_BAIXO));
                m.parar_de_usar();
            }
            while self.teclas.ataque.is_pressed() {}
            while self.teclas.usar.is_pressed() {}
            while self.teclas.escolher.is_pressed() {}
            // O 1.7.10 seguia o `sendClickBlockToController` com o item em uso (o 1.8 barra com `isUsingItem`);
            // aqui só a animação, sem C0A nem quebra, para não mudar nada no servidor.
            if self.soco_usando && m.usando() && self.teclas.ataque.is_key_down() {
                m.balancar_local();
            }
        } else {
            while self.teclas.ataque.is_pressed() {
                self.click_mouse(m);
                self.tela_abriu(m);
            }
            while self.teclas.usar.is_pressed() {
                self.right_click_mouse(m);
                self.tela_abriu(m);
            }
            while self.teclas.escolher.is_pressed() {
                m.meio();
                self.tela_abriu(m);
            }
        }
        if self.teclas.usar.is_key_down() && self.atraso_direito == 0 && !m.usando() {
            self.right_click_mouse(m);
            self.tela_abriu(m);
        }
        // sendClickBlockToController(currentScreen == null && keyBindAttack.isKeyDown() && inGameHasFocus).
        let esquerdo = !m.tela() && self.teclas.ataque.is_key_down() && m.foco();
        self.send_click_block(m, esquerdo);
    }
}

#[cfg(test)]
mod tests;
