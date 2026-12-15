//! Estado de jogo dos módulos do LzTweaks que os HUDs mostram: cliques por segundo (`ClientHud.mouse`), Toggle
//! Sprint (`ClientHud.tick`), cronômetro, tempo de sessão, alcance e combo (`Features`).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub struct LzFeatures {
    /// `ClientHud.LEFT/RIGHT`: instantes dos cliques do último segundo.
    left: VecDeque<Instant>,
    right: VecDeque<Instant>,
    /// `ClientHud.sprint`: a corrida alternada.
    pub sprint: bool,
    /// Cronômetro: (início, acumulado, rodando, tecla apertada desde).
    sw_start: Instant,
    sw_elapsed: Duration,
    sw_running: bool,
    sw_down_at: Option<Instant>,
    game_start: Instant,
    server_start: Instant,
    /// Alcance do último golpe e quando foi.
    reach: f64,
    reach_at: Option<Instant>,
    /// Combo: golpes seguidos, último golpe, alvo e o `hurtTime` visto do alvo e do jogador.
    combo: i32,
    combo_at: Option<Instant>,
    combo_target: Option<i32>,
    target_hurt: i32,
    self_hurt: i32,
}

impl Default for LzFeatures {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            left: VecDeque::new(),
            right: VecDeque::new(),
            sprint: false,
            sw_start: now,
            sw_elapsed: Duration::ZERO,
            sw_running: false,
            sw_down_at: None,
            game_start: now,
            server_start: now,
            reach: -1.0,
            reach_at: None,
            combo: 0,
            combo_at: None,
            combo_target: None,
            target_hurt: 0,
            self_hurt: 0,
        }
    }
}

fn since(t: Option<Instant>) -> Duration {
    t.map_or(Duration::MAX, |t| t.elapsed())
}

impl LzFeatures {
    /// `ClientHud.mouse`: todo botão apertado entra na fila (0 esquerdo, 1 direito).
    pub fn click(&mut self, left: bool) {
        if left { &mut self.left } else { &mut self.right }.push_back(Instant::now());
    }

    /// `ClientHud.cps`.
    pub fn cps(&mut self, left: bool) -> usize {
        let q = if left { &mut self.left } else { &mut self.right };
        let now = Instant::now();
        while q.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(1)) {
            q.pop_front();
        }
        q.len()
    }

    /// `FMLNetworkEvent.ClientConnectedToServerEvent`.
    pub fn connected(&mut self) {
        self.server_start = Instant::now();
    }

    /// `Features.tick`, tecla do cronômetro (`isPressed`): toque inicia ou pausa.
    pub fn stopwatch_pressed(&mut self) {
        if self.sw_running {
            self.sw_elapsed += self.sw_start.elapsed();
            self.sw_running = false;
        } else {
            self.sw_start = Instant::now();
            self.sw_running = true;
        }
    }

    /// `Features.tick`, `isKeyDown` do cronômetro: segurar mais de 1 s zera.
    pub fn stopwatch_held(&mut self, down: bool) {
        if !down {
            self.sw_down_at = None;
        } else if let Some(t) = self.sw_down_at {
            if t.elapsed() > Duration::from_secs(1) {
                self.sw_running = false;
                self.sw_elapsed = Duration::ZERO;
            }
        } else {
            self.sw_down_at = Some(Instant::now());
        }
    }

    /// `Features.stopwatch` em ms.
    pub fn stopwatch(&self) -> u64 {
        (self.sw_elapsed + if self.sw_running { self.sw_start.elapsed() } else { Duration::ZERO }).as_millis() as u64
    }

    /// `Features.session` em ms.
    pub fn session(&self, per_server: bool) -> u64 {
        (if per_server { self.server_start } else { self.game_start }).elapsed().as_millis() as u64
    }

    /// `Features.reach`: -1 depois de `reset` segundos.
    pub fn reach(&self, reset_s: f64) -> f64 {
        if since(self.reach_at).as_secs_f64() * 1000.0 > reset_s * 1000.0 { -1.0 } else { self.reach }
    }

    /// `Features.combo`: 0 depois de `reset` segundos.
    pub fn combo(&self, reset_s: f64) -> i32 {
        if since(self.combo_at).as_secs_f64() * 1000.0 > reset_s * 1000.0 { 0 } else { self.combo }
    }

    /// `Features.attack`: o alcance até o ponto mirado e o alvo do combo.
    pub fn attack(&mut self, target: i32, target_hurt: i32, reach: Option<f64>) {
        if let Some(r) = reach {
            self.reach = r;
            self.reach_at = Some(Instant::now());
        }
        if self.combo_target != Some(target) {
            self.combo_target = Some(target);
            self.combo = 0;
            self.target_hurt = target_hurt;
        }
        self.combo_at = Some(Instant::now());
    }

    /// `Features.tick`: cada nova animação de dano no alvo em até 700 ms do golpe soma um; apanhar zera.
    pub fn tick_combo(&mut self, target_hurt: Option<i32>, self_hurt: i32) {
        if let Some(h) = target_hurt {
            if h > self.target_hurt && since(self.combo_at) < Duration::from_millis(700) {
                self.combo += 1;
                self.combo_at = Some(Instant::now());
            }
            self.target_hurt = h;
        }
        if self_hurt > self.self_hurt {
            self.combo = 0;
        }
        self.self_hurt = self_hurt;
    }

    pub fn combo_target(&self) -> Option<i32> {
        self.combo_target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combo_conta_golpes_e_zera_ao_apanhar() {
        let mut f = LzFeatures::default();
        f.attack(7, 0, Some(2.9));
        f.tick_combo(Some(10), 0);
        assert_eq!(f.combo(2.0), 1);
        f.tick_combo(Some(9), 0);
        f.attack(7, 9, None);
        f.tick_combo(Some(10), 0);
        assert_eq!(f.combo(2.0), 2);
        f.tick_combo(Some(10), 10);
        assert_eq!(f.combo(2.0), 0);
        assert!((f.reach(3.0) - 2.9).abs() < 1e-9);
        // Outro alvo recomeça.
        f.attack(8, 0, None);
        assert_eq!(f.combo(2.0), 0);
    }

    #[test]
    fn cronometro_pausa_e_zera() {
        let mut f = LzFeatures::default();
        f.stopwatch_pressed();
        f.sw_start -= Duration::from_millis(1500);
        f.stopwatch_pressed();
        assert!((1500..1600).contains(&f.stopwatch()));
        f.stopwatch_held(true);
        f.sw_down_at = Some(Instant::now() - Duration::from_millis(1100));
        f.stopwatch_held(true);
        assert_eq!(f.stopwatch(), 0);
    }
}
