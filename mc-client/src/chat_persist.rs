//! Chat persistente (módulo `chatpersistente` do RSHIFT, categoria `mod_chatpersistente` do lztweaks.cfg).
//!
//! - Rascunho (`rascunho`): o texto de um chat fechado sem envio volta, com o cursor no fim, na próxima vez que o
//!   chat abrir (T, Enter ou "/"). Só fica na memória do jogo: não vai para o disco. Enviar (Enter) limpa.
//!   Abrindo com "/" e um rascunho guardado, o rascunho volta como estava (o "/" só entra com o campo vazio), para
//!   nunca juntar "/" a uma frase e mandar um comando que ninguém digitou.
//! - Manter aberto (`manterAberto`): carregar terreno (S01, S07 de outra dimensão, troca de lobby), o primeiro S08
//!   depois dele e o S2E do servidor não fecham o chat. Morrer já não fecha no 1.8.9 (a `GuiGameOver` só abre com
//!   `currentScreen == null`): ela aparece quando o chat fechar ou a mensagem for enviada.
//! - Telas abertas pelo servidor (S2D, S36, livro) substituem o chat como no vanilla; o rascunho fica guardado.
//!
//! As duas funções vêm ligadas, inclusive sem lztweaks.cfg. Com o módulo desligado tudo segue o 1.8.9.

use crate::lzcfg::LzConfig;

/// Categoria do lztweaks.cfg.
pub const CAT: &str = "mod_chatpersistente";
pub const KEY_DRAFT: &str = "rascunho";
pub const KEY_KEEP_OPEN: &str = "manterAberto";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatPersistCfg {
    pub draft: bool,
    pub keep_open: bool,
}

impl Default for ChatPersistCfg {
    /// O padrão do módulo: as duas funções ligadas.
    fn default() -> Self {
        Self { draft: true, keep_open: true }
    }
}

impl ChatPersistCfg {
    /// O 1.8.9 sem o módulo.
    #[cfg(test)]
    pub const VANILLA: Self = Self { draft: false, keep_open: false };

    pub fn from(c: &LzConfig) -> Self {
        let on = c.bool(CAT, "enabled", true);
        Self { draft: on && c.bool(CAT, KEY_DRAFT, true), keep_open: on && c.bool(CAT, KEY_KEEP_OPEN, true) }
    }

    /// Se a troca de tela `t`, chegando com o chat aberto, fecha o chat.
    pub fn closes_chat(self, t: Swap) -> bool {
        match t {
            // displayGuiScreen(GuiContainer/GuiEditSign/GuiScreenBook): a tela do servidor toma o lugar do chat.
            Swap::ServerScreen => true,
            Swap::LoadTerrain | Swap::TerrainReady | Swap::ServerClose => !self.keep_open,
        }
    }
}

/// O que, no 1.8.9, troca a tela atual com o chat aberto por causa do servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Swap {
    /// `displayGuiScreen(new GuiDownloadTerrain)`: S01 e S07 de outra dimensão (troca de mundo ou de lobby).
    LoadTerrain,
    /// Primeiro S08 com `!doneLoadingTerrain`: `displayGuiScreen(null)`.
    TerrainReady,
    /// S2E `closeScreenAndDropStack`.
    ServerClose,
    /// S2D, S36 ou `MC|BOpen`.
    ServerScreen,
}

/// O rascunho e a configuração; passa de uma conexão para a outra (a `Hud` é refeita a cada servidor).
#[derive(Debug, Default)]
pub struct ChatPersist {
    pub cfg: ChatPersistCfg,
    draft: String,
}

impl ChatPersist {
    pub fn new(cfg: ChatPersistCfg) -> Self {
        Self { cfg, draft: String::new() }
    }

    /// O texto inicial do chat que abre com `prefix` ("" ou "/"): o rascunho, se houver; tira o rascunho daqui (ele
    /// passa a viver no campo até o chat fechar de novo).
    pub fn opening_text(&mut self, prefix: &str) -> String {
        if self.cfg.draft && !self.draft.is_empty() {
            std::mem::take(&mut self.draft)
        } else {
            self.draft.clear();
            prefix.to_string()
        }
    }

    /// `GuiChat.onGuiClosed`: guarda `text` se o chat fechou sem envio. Só espaços não é rascunho.
    pub fn on_close(&mut self, text: &str, submitted: bool) {
        self.draft.clear();
        if self.cfg.draft && !submitted && !text.trim().is_empty() {
            self.draft.push_str(text);
        }
    }

    #[cfg(test)]
    pub fn draft(&self) -> &str {
        &self.draft
    }
}

/// `Minecraft.runTick`: `currentScreen == null` com o jogador morto abre o `GuiGameOver`. Um chat aberto adia a
/// tela de morte até fechar (Esc ou Enter), nunca a impede: fechar o chat sempre zera `chat_open`.
pub fn game_over_due(no_menu: bool, inventory_open: bool, chat_open: bool, dead: bool) -> bool {
    dead && no_menu && !inventory_open && !chat_open
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg_text(t: &str) -> ChatPersistCfg {
        ChatPersistCfg::from(&LzConfig::parse(t))
    }

    #[test]
    fn ligado_por_padrao_inclusive_sem_arquivo() {
        assert_eq!(ChatPersistCfg::from(&LzConfig::default()), ChatPersistCfg { draft: true, keep_open: true });
        assert_eq!(ChatPersistCfg::default(), ChatPersistCfg::from(&LzConfig::default()));
    }

    #[test]
    fn opcoes_do_cfg_e_modulo_desligado() {
        let off = cfg_text("mod_chatpersistente {\n    B:enabled=false\n}\n");
        assert_eq!(off, ChatPersistCfg::VANILLA);
        let so_rascunho = cfg_text("mod_chatpersistente {\n    B:enabled=true\n    B:manterAberto=false\n}\n");
        assert_eq!(so_rascunho, ChatPersistCfg { draft: true, keep_open: false });
        let so_aberto = cfg_text("mod_chatpersistente {\n    B:rascunho=false\n}\n");
        assert_eq!(so_aberto, ChatPersistCfg { draft: false, keep_open: true });
    }

    #[test]
    fn quem_fecha_o_chat() {
        let on = ChatPersistCfg::default();
        for t in [Swap::LoadTerrain, Swap::TerrainReady, Swap::ServerClose] {
            assert!(!on.closes_chat(t), "{t:?} não fecha com o módulo");
            assert!(ChatPersistCfg::VANILLA.closes_chat(t), "{t:?} fecha no vanilla");
        }
        // Inventário/placa/livro do servidor substituem o chat sempre (o rascunho guarda o texto).
        assert!(on.closes_chat(Swap::ServerScreen));
        assert!(ChatPersistCfg::VANILLA.closes_chat(Swap::ServerScreen));
    }

    #[test]
    fn rascunho_volta_e_enviar_limpa() {
        let mut p = ChatPersist::new(ChatPersistCfg::default());
        assert_eq!(p.opening_text(""), "");
        p.on_close("oi gente", false);
        assert_eq!(p.draft(), "oi gente");
        assert_eq!(p.opening_text(""), "oi gente");
        // Enquanto o chat está aberto o texto vive no campo.
        assert_eq!(p.draft(), "");
        p.on_close("oi gente", true);
        assert_eq!(p.opening_text(""), "");
        // Só espaços não guarda.
        p.on_close("   ", false);
        assert_eq!(p.draft(), "");
    }

    #[test]
    fn barra_com_rascunho() {
        let mut p = ChatPersist::new(ChatPersistCfg::default());
        assert_eq!(p.opening_text("/"), "/");
        p.on_close("bom dia", false);
        assert_eq!(p.opening_text("/"), "bom dia", "o rascunho volta como estava, sem '/' na frente");
        p.on_close("/tell fulano o", false);
        assert_eq!(p.opening_text("/"), "/tell fulano o");
        assert_eq!(p.opening_text("/"), "/", "sem rascunho o '/' entra");
    }

    #[test]
    fn desligado_nao_guarda_nada() {
        let mut p = ChatPersist::new(ChatPersistCfg::VANILLA);
        p.on_close("perdido como no vanilla", false);
        assert_eq!(p.draft(), "");
        assert_eq!(p.opening_text(""), "");
        assert_eq!(p.opening_text("/"), "/");
    }
}

/// Os casos do pedido com a `Hud` e as teclas de verdade da `ChatScreen`; as trocas de tela são as mesmas chamadas
/// que o `game.rs` faz em cada pacote (`chat_swap`, `for_next_connection`, `game_over_due`).
#[cfg(test)]
mod fluxo {
    use super::*;
    use crate::chat_gui::ChatEffect;
    use crate::hud::Hud;
    use mc_render::ui::{Font, UiBatch};
    use winit::keyboard::KeyCode;

    fn ui() -> UiBatch {
        UiBatch::new(Font::fixed_width(6))
    }

    fn hud(cfg: ChatPersistCfg) -> Hud {
        let mut h = Hud::default();
        h.chat_persist.cfg = cfg;
        h
    }

    /// Uma tecla como o `Game::chat_key` + `apply_chat_effects` (o fechar chama `close_chat`).
    fn tecla(h: &mut Hud, u: &mut UiBatch, code: KeyCode, text: Option<&str>) -> Vec<ChatEffect> {
        let fx = h.chat_key(u, code, text, false, false);
        if fx.contains(&ChatEffect::Close) {
            h.close_chat();
        }
        fx
    }

    fn digita(h: &mut Hud, u: &mut UiBatch, s: &str) {
        tecla(h, u, KeyCode::KeyA, Some(s));
    }

    /// O texto e o cursor do campo depois do primeiro quadro (o `initGui` aplica o texto inicial).
    fn campo(h: &mut Hud, u: &mut UiBatch) -> (String, usize) {
        let s = h.chat_screen.as_mut().expect("chat aberto");
        s.draw(u, 400, 240);
        (s.input.text.clone(), s.input.cursor())
    }

    #[test]
    fn esc_guarda_e_t_enter_ou_barra_devolvem_com_o_cursor_no_fim() {
        let mut u = ui();
        let mut h = hud(ChatPersistCfg::default());
        // T e Enter abrem com "" (key.chat); "/" abre com "/" (key.command).
        for prefixo in ["", "", "/"] {
            h.open_chat("");
            digita(&mut h, &mut u, "oi gente");
            tecla(&mut h, &mut u, KeyCode::Escape, None);
            assert!(!h.chat_open);
            h.open_chat(prefixo);
            assert_eq!(campo(&mut h, &mut u), ("oi gente".to_string(), 8), "prefixo {prefixo:?}");
            tecla(&mut h, &mut u, KeyCode::Escape, None);
            h.open_chat(prefixo);
            assert_eq!(campo(&mut h, &mut u).0, "oi gente");
            // Deixa o campo vazio para o próximo prefixo.
            h.chat_screen.as_mut().unwrap().input.set_text(&mut u, "");
            tecla(&mut h, &mut u, KeyCode::Escape, None);
        }
        h.open_chat("/");
        assert_eq!(campo(&mut h, &mut u), ("/".to_string(), 1), "sem rascunho a barra entra");
    }

    #[test]
    fn enviar_com_enter_limpa_o_rascunho() {
        let mut u = ui();
        let mut h = hud(ChatPersistCfg::default());
        h.open_chat("");
        digita(&mut h, &mut u, "mensagem");
        let fx = tecla(&mut h, &mut u, KeyCode::Enter, None);
        assert_eq!(fx, [ChatEffect::Send("mensagem".into(), true), ChatEffect::Close]);
        h.open_chat("");
        assert_eq!(campo(&mut h, &mut u).0, "");
        // Enter com só espaços fecha sem rascunho, como o vanilla.
        digita(&mut h, &mut u, "   ");
        tecla(&mut h, &mut u, KeyCode::Enter, None);
        h.open_chat("");
        assert_eq!(campo(&mut h, &mut u).0, "");
    }

    #[test]
    fn morrer_void_ou_morto_por_outro_nao_fecha_e_a_tela_de_morte_vem_ao_fechar() {
        // Morrer de qualquer jeito chega igual ao cliente: S06 com vida 0 (dano, void, golpe de outro jogador).
        // Nada no pacote de vida mexe no chat; a GuiGameOver espera o chat fechar.
        for fechar in [KeyCode::Escape, KeyCode::Enter] {
            let mut u = ui();
            let mut h = hud(ChatPersistCfg::default());
            h.open_chat("");
            digita(&mut h, &mut u, "socorro");
            h.set_health(0.0, 20, 5.0, true);
            assert!(h.chat_open);
            assert!(!game_over_due(true, false, h.chat_open, true), "chat aberto adia a tela de morte");
            assert_eq!(campo(&mut h, &mut u).0, "socorro");
            digita(&mut h, &mut u, " aqui");
            assert_eq!(campo(&mut h, &mut u).0, "socorro aqui", "continua digitando morto");
            tecla(&mut h, &mut u, fechar, None);
            assert!(game_over_due(true, false, h.chat_open, true), "{fechar:?}: a tela de morte abre no tick seguinte");
        }
        // Mesmo com o módulo desligado é o 1.8.9: currentScreen != null adia o GuiGameOver.
        assert!(!game_over_due(true, false, true, true));
        assert!(!game_over_due(true, true, false, true));
        assert!(!game_over_due(false, false, false, true));
        assert!(!game_over_due(true, false, false, false));
    }

    #[test]
    fn respawn_troca_de_mundo_e_de_lobby_mantem_o_chat_e_o_texto() {
        let mut u = ui();
        let mut h = hud(ChatPersistCfg::default());
        h.open_chat("");
        digita(&mut h, &mut u, "gg");
        // S07 na mesma dimensão (respawn depois da morte): o game.rs só refaz o jogador, sem troca de tela.
        h.on_respawn();
        assert!(h.chat_open);
        // S07 de outra dimensão / troca de lobby / S01: GuiDownloadTerrain e depois o primeiro S08.
        assert!(h.chat_swap(Swap::LoadTerrain));
        digita(&mut h, &mut u, " wp");
        assert!(h.chat_swap(Swap::TerrainReady));
        assert_eq!(campo(&mut h, &mut u).0, "gg wp");
        // Teleporte comum com S2E do servidor.
        assert!(h.chat_swap(Swap::ServerClose));
        assert_eq!(campo(&mut h, &mut u).0, "gg wp");
    }

    #[test]
    fn inventario_do_servidor_abre_e_o_texto_fica_no_rascunho() {
        let mut u = ui();
        let mut h = hud(ChatPersistCfg::default());
        h.open_chat("");
        digita(&mut h, &mut u, "/party convidar");
        assert!(!h.chat_swap(Swap::ServerScreen), "S2D substitui o chat como no 1.8.9");
        h.open_chat("/");
        assert_eq!(campo(&mut h, &mut u), ("/party convidar".to_string(), 15));
    }

    #[test]
    fn fechar_antes_do_primeiro_quadro_nao_perde_o_rascunho() {
        let mut u = ui();
        let mut h = hud(ChatPersistCfg::default());
        h.open_chat("");
        digita(&mut h, &mut u, "abc");
        tecla(&mut h, &mut u, KeyCode::Escape, None);
        // Reabre e o servidor troca a tela antes de o campo ser desenhado.
        h.open_chat("");
        assert!(!h.chat_swap(Swap::ServerScreen));
        h.open_chat("");
        assert_eq!(campo(&mut h, &mut u).0, "abc");
    }

    #[test]
    fn desconectar_e_reconectar_na_mesma_sessao_mantem_o_rascunho() {
        let mut u = ui();
        let mut h = hud(ChatPersistCfg::default());
        h.open_chat("");
        digita(&mut h, &mut u, "volto ja");
        h.add_chat(&mut u, &crate::chat::Component::from_json(r#"{"text":"linha do servidor antigo"}"#));
        let mut nova = h.for_next_connection();
        assert!(!nova.chat_open);
        assert!(nova.chat.drawn.is_empty(), "o resto da Hud é nova");
        assert_eq!(nova.chat_persist.cfg, ChatPersistCfg::default());
        nova.open_chat("");
        assert_eq!(campo(&mut nova, &mut u).0, "volto ja");
    }

    #[test]
    fn setas_do_historico_continuam_como_o_vanilla() {
        let mut u = ui();
        let mut h = hud(ChatPersistCfg::default());
        h.remember_sent("antiga", true);
        h.open_chat("");
        digita(&mut h, &mut u, "nova");
        tecla(&mut h, &mut u, KeyCode::Escape, None);
        h.open_chat("");
        tecla(&mut h, &mut u, KeyCode::ArrowUp, None);
        assert_eq!(campo(&mut h, &mut u).0, "antiga");
        tecla(&mut h, &mut u, KeyCode::ArrowDown, None);
        assert_eq!(campo(&mut h, &mut u).0, "nova", "a seta para baixo volta ao rascunho");
    }

    #[test]
    fn modulo_desligado_e_identico_ao_vanilla() {
        let mut u = ui();
        let mut h = hud(ChatPersistCfg::VANILLA);
        h.open_chat("");
        digita(&mut h, &mut u, "perdido");
        tecla(&mut h, &mut u, KeyCode::Escape, None);
        h.open_chat("");
        assert_eq!(campo(&mut h, &mut u).0, "", "Esc perde o texto");
        tecla(&mut h, &mut u, KeyCode::Escape, None);
        for t in [Swap::LoadTerrain, Swap::TerrainReady, Swap::ServerClose, Swap::ServerScreen] {
            h.open_chat("");
            digita(&mut h, &mut u, "x");
            assert!(!h.chat_swap(t), "{t:?} fecha o chat no vanilla");
            h.open_chat("/");
            assert_eq!(campo(&mut h, &mut u), ("/".to_string(), 1), "{t:?}: o texto some no vanilla");
            tecla(&mut h, &mut u, KeyCode::Escape, None);
        }
        let mut nova = h.for_next_connection();
        nova.open_chat("");
        assert_eq!(campo(&mut nova, &mut u).0, "");
    }
}
