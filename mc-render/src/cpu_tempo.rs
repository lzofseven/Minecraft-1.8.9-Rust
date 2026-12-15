//! Tempo de CPU de cada etapa do `Renderer::render` (o `[prof]` do `MINE_RS_STATS` e a rota de benchmark).
//!
//! O quadro marca o fim de cada etapa; a soma fica guardada até alguém tirar (`tirar`). Desligado, nada lê o relógio.
//! Sem alocação: um vetor fixo de `Cell`, então dá para marcar com o resto do `Renderer` emprestado.

use std::cell::Cell;
use std::time::{Duration, Instant};

/// Etapas na ordem em que rodam. A espera pela textura da tela fica de fora (é o `espera_gpu` do renderer).
pub const ETAPAS: [&str; 8] = ["globais", "secoes", "lote", "codificador", "mundo", "mao", "gui", "envio"];
pub const GLOBAIS: usize = 0;
pub const SECOES: usize = 1;
pub const LOTE: usize = 2;
pub const CODIFICADOR: usize = 3;
pub const MUNDO: usize = 4;
pub const MAO: usize = 5;
pub const GUI: usize = 6;
pub const ENVIO: usize = 7;

#[derive(Default)]
pub struct CpuTempo {
    /// Ligado pelo jogo quando mede (`MINE_RS_STATS`).
    pub ligado: bool,
    desde: Cell<Option<Instant>>,
    soma: [Cell<Duration>; ETAPAS.len()],
}

impl CpuTempo {
    /// Começo de um trecho medido (o começo do quadro, ou a volta depois de uma espera que não conta).
    pub fn comecar(&self) {
        self.desde.set(self.ligado.then(Instant::now));
    }

    /// Fim da etapa `etapa`: soma o tempo desde a última marca e começa a próxima.
    pub fn fim(&self, etapa: usize) {
        if let Some(t0) = self.desde.get() {
            let t = Instant::now();
            let s = &self.soma[etapa];
            s.set(s.get() + (t - t0));
            self.desde.set(Some(t));
        }
    }

    /// As somas desde a última leitura, zerando.
    pub fn tirar(&self) -> [Duration; ETAPAS.len()] {
        std::array::from_fn(|i| self.soma[i].take())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soma_cada_etapa_e_zera_ao_tirar() {
        let mut t = CpuTempo { ligado: true, ..Default::default() };
        t.comecar();
        std::thread::sleep(Duration::from_millis(2));
        t.fim(MUNDO);
        t.fim(GUI);
        let s = t.tirar();
        assert!(s[MUNDO] >= Duration::from_millis(2), "{s:?}");
        assert!(s[GUI] < Duration::from_millis(2), "{s:?}");
        assert!(t.tirar().iter().all(|d| d.is_zero()));
        // Desligado: nada é medido, nem depois de começar.
        t.ligado = false;
        t.comecar();
        std::thread::sleep(Duration::from_millis(1));
        t.fim(MUNDO);
        assert!(t.tirar().iter().all(|d| d.is_zero()));
    }

    #[test]
    fn indices_batem_com_os_nomes() {
        let pares = [(GLOBAIS, "globais"), (SECOES, "secoes"), (LOTE, "lote"), (CODIFICADOR, "codificador"), (MUNDO, "mundo"), (MAO, "mao"), (GUI, "gui"), (ENVIO, "envio")];
        for (i, nome) in pares {
            assert_eq!(ETAPAS[i], nome);
        }
    }
}
