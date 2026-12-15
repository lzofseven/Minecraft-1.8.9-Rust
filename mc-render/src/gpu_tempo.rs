//! Tempo de GPU por etapa do quadro, com timestamps gravados pela própria GPU (`write_timestamp`).
//!
//! O quadro marca o começo e o fim de cada etapa (`marca`). Os valores voltam por um anel de buffers mapeados
//! alguns quadros depois, sem a CPU esperar a GPU. Precisa de `TIMESTAMP_QUERY_INSIDE_PASSES` (Vulkan); sem isso
//! (GL) a medição fica indisponível e nada é gravado.

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// Marcas por quadro: o começo e o fim de até `MARCAS - 1` etapas.
const MARCAS: usize = 24;
/// Leituras em voo: os tempos de um quadro chegam 1 a 3 quadros depois.
const ANEL: usize = 3;
/// Quadros guardados para média, p99 e pior (60 s a 300 quadros/s cabem com folga).
const MAX_QUADROS: usize = 1 << 16;

const LIVRE: u8 = 0;
const MAPEANDO: u8 = 1;
const PRONTO: u8 = 2;

/// Features que a medição pede ao device (o que o adaptador tiver delas).
pub const FEATURES: wgpu::Features = wgpu::Features::TIMESTAMP_QUERY
    .union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS)
    .union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES);

struct Leitura {
    buf: wgpu::Buffer,
    estado: Arc<AtomicU8>,
    nomes: [&'static str; MARCAS],
    n: usize,
}

/// Média de cada etapa e o tempo total de GPU de cada quadro medido.
#[derive(Clone, Debug, Default)]
pub struct GpuResumo {
    /// (etapa, ms por quadro em média), na ordem em que a etapa roda.
    pub etapas: Vec<(&'static str, f32)>,
    /// (etapa, pior quadro em ms), na mesma ordem: o pico de uma etapa (uma explosão, uma onda de partículas).
    pub piores: Vec<(&'static str, f32)>,
    /// Tempo de GPU de cada quadro, em ms.
    pub quadros: Vec<f32>,
}

pub struct GpuTempo {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    anel: Vec<Leitura>,
    /// Nanossegundos por tique do contador da GPU.
    periodo_ns: f64,
    /// Ligado pelo jogo durante uma medição; desligado não grava nada.
    pub ligado: bool,
    /// Quadro sendo gravado: em qual leitura do anel ele vai e quantas marcas já tem.
    slot: Cell<Option<usize>>,
    n: Cell<usize>,
    nomes: [Cell<&'static str>; MARCAS],
    /// Leitura que espera o envio do quadro para ser mapeada.
    pendente: Option<usize>,
    medias: Medias,
}

/// Soma dos quadros medidos: cada etapa e o total de cada quadro.
#[derive(Default)]
struct Medias {
    /// (etapa, soma em ms, pior quadro em ms), na ordem em que apareceram.
    soma: Vec<(&'static str, f64, f64)>,
    quadros: Vec<f32>,
}

impl Medias {
    /// Um quadro: a etapa `k` vai da marca `k - 1` à marca `k`.
    fn somar(&mut self, periodo_ns: f64, ts: &[u64], nomes: &[&'static str]) {
        // Contador que voltou ou marca fora de ordem: o quadro inteiro é descartado.
        if ts.len() < 2 || ts.windows(2).any(|w| w[1] < w[0]) {
            return;
        }
        let ms = |a: u64, b: u64| (b - a) as f64 * periodo_ns / 1.0e6;
        // O tempo de cada etapa neste quadro (a mesma etapa pode aparecer duas vezes), para o pior quadro.
        let mut neste = [0.0f64; MARCAS];
        for k in 1..ts.len() {
            let d = ms(ts[k - 1], ts[k]);
            let i = match self.soma.iter().position(|s| s.0 == nomes[k]) {
                Some(i) => i,
                None => {
                    self.soma.push((nomes[k], 0.0, 0.0));
                    self.soma.len() - 1
                }
            };
            self.soma[i].1 += d;
            // Mais nomes que marcas por quadro (não acontece hoje): a média segue, o pior fica sem essa etapa.
            if let Some(n) = neste.get_mut(i) {
                *n += d;
            }
        }
        for (s, d) in self.soma.iter_mut().zip(neste) {
            s.2 = s.2.max(d);
        }
        if self.quadros.len() < MAX_QUADROS {
            self.quadros.push(ms(ts[0], ts[ts.len() - 1]) as f32);
        }
    }

    fn resumo(&self) -> GpuResumo {
        let n = self.quadros.len().max(1) as f64;
        GpuResumo {
            etapas: self.soma.iter().map(|(nome, s, _)| (*nome, (s / n) as f32)).collect(),
            piores: self.soma.iter().map(|(nome, _, p)| (*nome, *p as f32)).collect(),
            quadros: self.quadros.clone(),
        }
    }
}

impl GpuTempo {
    /// `None` quando o device não tem timestamps dentro dos passes.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device.features().contains(FEATURES) {
            return None;
        }
        let bytes = (MARCAS * 8) as u64;
        let set = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("tempo da gpu"), ty: wgpu::QueryType::Timestamp, count: MARCAS as u32 });
        let resolve = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tempo da gpu"),
            size: bytes,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let anel = (0..ANEL)
            .map(|_| Leitura {
                buf: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("tempo da gpu (leitura)"),
                    size: bytes,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                estado: Arc::new(AtomicU8::new(LIVRE)),
                nomes: [""; MARCAS],
                n: 0,
            })
            .collect();
        Some(Self {
            set,
            resolve,
            anel,
            periodo_ns: queue.get_timestamp_period() as f64,
            ligado: false,
            slot: Cell::new(None),
            n: Cell::new(0),
            nomes: std::array::from_fn(|_| Cell::new("")),
            pendente: None,
            medias: Medias::default(),
        })
    }

    /// Começo do quadro: lê o que já voltou da GPU e, ligado e com leitura livre, marca o começo.
    pub fn comecar(&mut self, device: &wgpu::Device, enc: &mut wgpu::CommandEncoder) {
        self.colher(device);
        self.slot.set(None);
        if !self.ligado {
            return;
        }
        let Some(i) = self.anel.iter().position(|l| l.estado.load(Ordering::Acquire) == LIVRE) else { return };
        self.slot.set(Some(i));
        self.n.set(0);
        self.marca_enc(enc, "");
    }

    /// Fim de uma etapa fora de passe (entre passes do encoder).
    pub fn marca_enc(&self, enc: &mut wgpu::CommandEncoder, etapa: &'static str) {
        if let Some(i) = self.proxima(etapa) {
            enc.write_timestamp(&self.set, i);
        }
    }

    /// Fim de uma etapa dentro de um passe.
    pub fn marca(&self, pass: &mut wgpu::RenderPass, etapa: &'static str) {
        if let Some(i) = self.proxima(etapa) {
            pass.write_timestamp(&self.set, i);
        }
    }

    fn proxima(&self, etapa: &'static str) -> Option<u32> {
        self.slot.get()?;
        let n = self.n.get();
        if n >= MARCAS {
            return None;
        }
        self.nomes[n].set(etapa);
        self.n.set(n + 1);
        Some(n as u32)
    }

    /// Fim do quadro, antes do envio: copia as marcas para a leitura do anel.
    pub fn fechar(&mut self, enc: &mut wgpu::CommandEncoder) {
        let Some(i) = self.slot.take() else { return };
        let n = self.n.get();
        if n < 2 {
            return;
        }
        let bytes = (n * 8) as u64;
        enc.resolve_query_set(&self.set, 0..n as u32, &self.resolve, 0);
        enc.copy_buffer_to_buffer(&self.resolve, 0, &self.anel[i].buf, 0, bytes);
        let l = &mut self.anel[i];
        for (k, nome) in l.nomes.iter_mut().zip(&self.nomes).take(n) {
            *k = nome.get();
        }
        l.n = n;
        l.estado.store(MAPEANDO, Ordering::Release);
        self.pendente = Some(i);
    }

    /// Depois do `queue.submit`: pede o mapeamento da leitura do quadro enviado.
    pub fn apos_envio(&mut self) {
        let Some(i) = self.pendente.take() else { return };
        let l = &self.anel[i];
        let estado = l.estado.clone();
        l.buf.slice(..(l.n * 8) as u64).map_async(wgpu::MapMode::Read, move |r| {
            estado.store(if r.is_ok() { PRONTO } else { LIVRE }, Ordering::Release);
        });
    }

    fn colher(&mut self, device: &wgpu::Device) {
        if self.anel.iter().all(|l| l.estado.load(Ordering::Acquire) != MAPEANDO) && !self.anel.iter().any(|l| l.estado.load(Ordering::Acquire) == PRONTO) {
            return;
        }
        let _ = device.poll(wgpu::Maintain::Poll);
        for i in 0..self.anel.len() {
            if self.anel[i].estado.load(Ordering::Acquire) != PRONTO {
                continue;
            }
            let mut ts = [0u64; MARCAS];
            let n = self.anel[i].n;
            {
                let dados = self.anel[i].buf.slice(..(n * 8) as u64).get_mapped_range();
                for (t, b) in ts.iter_mut().zip(dados.chunks_exact(8)) {
                    *t = u64::from_le_bytes(b.try_into().unwrap());
                }
            }
            self.anel[i].buf.unmap();
            let nomes = self.anel[i].nomes;
            self.anel[i].estado.store(LIVRE, Ordering::Release);
            self.medias.somar(self.periodo_ns, &ts[..n], &nomes[..n]);
        }
    }

    /// Zera as médias (começo de uma medição).
    pub fn zerar(&mut self) {
        self.medias = Medias::default();
    }

    /// Médias por etapa (por quadro medido) e o total de cada quadro.
    pub fn resumo(&self) -> GpuResumo {
        self.medias.resumo()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etapas_somam_entre_marcas_e_descartam_contador_fora_de_ordem() {
        let mut m = Medias::default();
        let nomes = ["", "ceu", "terreno"];
        // 1000 ns por tique: 1000 tiques = 1 ms.
        m.somar(1000.0, &[0, 1000, 3000], &nomes);
        m.somar(1000.0, &[10_000, 12_000, 18_000], &nomes);
        // Contador que voltou: não entra na média.
        m.somar(1000.0, &[50_000, 40_000, 60_000], &nomes);
        // Quadro sem etapa (só o começo): ignorado.
        m.somar(1000.0, &[70_000], &nomes[..1]);
        let r = m.resumo();
        assert_eq!(r.quadros, vec![3.0, 8.0]);
        assert_eq!(r.etapas, vec![("ceu", 1.5), ("terreno", 4.0)]);
    }

    #[test]
    fn etapa_repetida_no_quadro_soma_as_duas_partes() {
        let mut m = Medias::default();
        m.somar(1.0e6, &[0, 1, 3, 6], &["", "gui", "mao", "gui"]);
        assert_eq!(m.resumo().etapas, vec![("gui", 4.0), ("mao", 2.0)]);
        // O pior quadro soma as duas vezes da etapa no mesmo quadro e guarda o maior entre os quadros.
        m.somar(1.0e6, &[10, 12, 13, 14], &["", "gui", "mao", "gui"]);
        assert_eq!(m.resumo().piores, vec![("gui", 4.0), ("mao", 2.0)]);
        m.somar(1.0e6, &[20, 29, 30, 31], &["", "gui", "mao", "gui"]);
        assert_eq!(m.resumo().piores, vec![("gui", 10.0), ("mao", 2.0)]);
    }
}
