//! Benchmark de trajeto fixo no mundo de teste (`--test-world`, de preferência com `MINE_RS_TEST_TERRENO=1` e
//! `MINE_RS_TEST_RADIUS=12`).
//!
//! `MINE_RS_ROTA=<arquivo.json>`: espera o mundo terminar de montar e voa `MINE_RS_ROTA_SEG` segundos (padrão 60)
//! sempre pelo mesmo caminho, no ritmo dos ticks. No fim grava no arquivo a média, o p99 e o pior quadro (CPU e GPU)
//! e o tempo de GPU de cada etapa, e fecha o jogo. Duas medições com o mesmo trajeto são comparáveis.
//!
//! `MINE_RS_ROTA_POSE=1..6`: a câmera fica parada numa das poses do trajeto (prints iguais para o crítico visual).
//!
//! `MINE_RS_ROTA_GPU=0`: voa sem os timestamps da GPU (o relatório fica sem as etapas). Na Intel cada marca esvazia o
//! pipeline, então o FPS de verdade sai desta medição e o tempo por etapa sai da outra.

use std::path::PathBuf;
use std::time::Instant;

use glam::DVec3;

/// (fração do trajeto, pés, yaw, pitch). Altura conferida contra `test_world::hill_height`: o caminho entre as
/// poses passa ao menos 2 blocos acima do chão.
pub const POSES: [(f64, [f64; 3], f32, f32); 6] = [
    // Chão plano do centro, virando 180° no lugar.
    (0.0, [0.5, 66.0, 0.5], 180.0, 12.0),
    (0.2, [0.5, 66.0, 0.5], 0.0, 0.0),
    // Subindo e olhando os morros de cima.
    (0.35, [20.0, 95.0, 40.0], 45.0, 30.0),
    // Alto, olhando longe (neblina, céu e terreno distante).
    (0.55, [70.0, 125.0, 60.0], 135.0, 15.0),
    // Baixo, de frente para o lago (água e translúcidos).
    (0.75, [-60.0, 72.0, 20.0], 58.0, 20.0),
    (1.0, [-50.0, 118.0, -70.0], 315.0, 35.0),
];

/// Ticks esperando depois do mundo pronto (o LOD e as texturas assentam).
const AQUECER: u32 = 40;
/// Sem o mundo pronto em 60 s o voo começa assim mesmo (e o relatório diz).
const ESPERA_MAX: u32 = 1200;

/// Posição e giro da câmera numa fração `t` (0 a 1) do trajeto: suave entre poses vizinhas.
pub fn pose_em(t: f64) -> (DVec3, f32, f32) {
    let t = t.clamp(0.0, 1.0);
    let i = POSES.iter().rposition(|p| p.0 <= t).unwrap_or(0).min(POSES.len() - 2);
    let (a, b) = (POSES[i], POSES[i + 1]);
    let u = ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
    let e = u * u * (3.0 - 2.0 * u);
    let lerp = |x: f64, y: f64| x + (y - x) * e;
    let pos = DVec3::new(lerp(a.1[0], b.1[0]), lerp(a.1[1], b.1[1]), lerp(a.1[2], b.1[2]));
    (pos, lerp(a.2 as f64, b.2 as f64) as f32, lerp(a.3 as f64, b.3 as f64) as f32)
}

/// Média, p99 e pior de uma lista de tempos (ms). p99 pelo posto mais próximo: 99% dos quadros levam no máximo isso.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Resumo {
    pub quadros: usize,
    pub media: f32,
    pub p99: f32,
    pub pior: f32,
}

pub fn resumo(ms: &[f32]) -> Resumo {
    if ms.is_empty() {
        return Resumo::default();
    }
    let mut v = ms.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    let rank = ((0.99 * n as f64).ceil() as usize).clamp(1, n);
    Resumo { quadros: n, media: v.iter().sum::<f32>() / n as f32, p99: v[rank - 1], pior: v[n - 1] }
}

/// O que o tick da rota pede ao jogo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Evento {
    Nada,
    /// O voo começou: zerar e ligar a medição da GPU.
    Comecou,
    /// O voo acabou: gravar o relatório e fechar.
    Terminou,
}

enum Estado {
    Esperando { ticks: u32, pronto_ha: u32 },
    Voando { tick: u32, quadros: Vec<f32>, ultimo: Option<Instant>, mundo_pronto: bool },
    Fim { quadros: Vec<f32>, mundo_pronto: bool },
}

/// Contadores de hardware (instruções e ciclos) da thread que voa a rota, pelo `perf_event_open`: o custo de CPU por
/// quadro sem o ruído da temperatura e da frequência (o mesmo binário varia mais de 10% em FPS com o processador
/// quente). Em processador híbrido abre um contador por tipo de núcleo (P e E) e soma. Conta o kernel junto (os
/// ioctl do driver); se o sistema negar, só o modo usuário. Sem permissão nenhuma
/// (`kernel.perf_event_paranoid` acima de 2) ou fora do Linux, não mede.
#[derive(Default)]
struct Contadores {
    /// (descritor, 0 = instruções ou 1 = ciclos).
    abertos: Vec<(i32, usize)>,
}

#[cfg(target_os = "linux")]
impl Contadores {
    fn ligar(&mut self) {
        /// `perf_event_attr` da versão 0 (64 bytes).
        #[repr(C)]
        #[derive(Default)]
        struct Attr {
            tipo: u32,
            tamanho: u32,
            config: u64,
            amostra: u64,
            tipo_amostra: u64,
            formato: u64,
            bits: u64,
            acordar: u32,
            bp: u32,
            config1: u64,
        }
        // PERF_TYPE_HARDWARE = 0; PERF_COUNT_HW_INSTRUCTIONS = 1 e PERF_COUNT_HW_CPU_CYCLES = 0.
        const EVENTOS: [(u64, usize); 2] = [(1, 0), (0, 1)];
        // Núcleos híbridos: o tipo da PMU de cada um vai nos 32 bits altos do `config`.
        let pmus: Vec<u64> = ["cpu_core", "cpu_atom"].iter().filter_map(|p| std::fs::read_to_string(format!("/sys/devices/{p}/type")).ok()?.trim().parse().ok()).collect();
        let pmus = if pmus.is_empty() { vec![0] } else { pmus };
        for pmu in pmus {
            for (evento, qual) in EVENTOS {
                // bits: disabled (0) e exclude_hv (6); com o kernel e, se negado, sem ele (exclude_kernel, 5).
                for bits in [1 | 1 << 6, 1 | 1 << 6 | 1 << 5] {
                    let attr = Attr { tamanho: std::mem::size_of::<Attr>() as u32, config: pmu << 32 | evento, bits, ..Default::default() };
                    // SAFETY: `attr` é um perf_event_attr válido durante a chamada; pid 0 = esta thread, em qualquer CPU.
                    let fd = unsafe { libc::syscall(libc::SYS_perf_event_open, &attr as *const Attr, 0, -1, -1, 0) } as i32;
                    if fd >= 0 {
                        self.abertos.push((fd, qual));
                        break;
                    }
                }
            }
        }
        for &(fd, _) in &self.abertos {
            // SAFETY: descritores abertos acima. PERF_EVENT_IOC_RESET = 0x2403 e PERF_EVENT_IOC_ENABLE = 0x2400.
            unsafe {
                libc::ioctl(fd, 0x2403, 0);
                libc::ioctl(fd, 0x2400, 0);
            }
        }
    }

    /// Para, lê e fecha: [instruções, ciclos] desde o `ligar`.
    fn ler(&mut self) -> Option<[u64; 2]> {
        if self.abertos.is_empty() {
            return None;
        }
        let mut soma = [0u64; 2];
        for (fd, qual) in self.abertos.drain(..) {
            let mut v = 0u64;
            // SAFETY: PERF_EVENT_IOC_DISABLE = 0x2401; lê 8 bytes num u64 e fecha o descritor.
            unsafe {
                libc::ioctl(fd, 0x2401, 0);
                if libc::read(fd, &mut v as *mut u64 as *mut libc::c_void, 8) == 8 {
                    soma[qual] += v;
                }
                libc::close(fd);
            }
        }
        Some(soma)
    }
}

#[cfg(not(target_os = "linux"))]
impl Contadores {
    fn ligar(&mut self) {}

    fn ler(&mut self) -> Option<[u64; 2]> {
        None
    }
}

pub struct Rota {
    pub saida: Option<PathBuf>,
    pose: Option<usize>,
    ticks: u32,
    estado: Estado,
    contadores: Contadores,
    /// [instruções, ciclos] da thread principal durante o voo.
    hw: Option<[u64; 2]>,
}

impl Rota {
    pub fn from_env() -> Option<Self> {
        let pose = std::env::var("MINE_RS_ROTA_POSE").ok().and_then(|v| v.parse::<usize>().ok()).filter(|p| (1..=POSES.len()).contains(p));
        let saida = std::env::var_os("MINE_RS_ROTA").map(PathBuf::from);
        if pose.is_none() && saida.is_none() {
            return None;
        }
        let seg = std::env::var("MINE_RS_ROTA_SEG").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(60).clamp(5, 600);
        Some(Self { saida, pose: pose.map(|p| p - 1), ticks: seg * 20, estado: Estado::Esperando { ticks: 0, pronto_ha: 0 }, contadores: Contadores::default(), hw: None })
    }

    /// Um tick: a pose da câmera e o que mudou. `pronto`: nenhuma seção esperando malha.
    pub fn tick(&mut self, pronto: bool) -> (DVec3, f32, f32, Evento) {
        if let Some(p) = self.pose {
            let (_, pos, yaw, pitch) = POSES[p];
            return (DVec3::from_array(pos), yaw, pitch, Evento::Nada);
        }
        let mut ev = Evento::Nada;
        let t = match &mut self.estado {
            Estado::Esperando { ticks, pronto_ha } => {
                *ticks += 1;
                *pronto_ha = if pronto { *pronto_ha + 1 } else { 0 };
                if *pronto_ha >= AQUECER || *ticks >= ESPERA_MAX {
                    let mundo_pronto = *pronto_ha >= AQUECER;
                    self.estado = Estado::Voando { tick: 0, quadros: Vec::with_capacity(self.ticks as usize * 20), ultimo: None, mundo_pronto };
                    self.contadores.ligar();
                    ev = Evento::Comecou;
                }
                0.0
            }
            Estado::Voando { tick, quadros, mundo_pronto, .. } => {
                *tick += 1;
                if *tick >= self.ticks {
                    self.estado = Estado::Fim { quadros: std::mem::take(quadros), mundo_pronto: *mundo_pronto };
                    self.hw = self.contadores.ler();
                    ev = Evento::Terminou;
                    1.0
                } else {
                    *tick as f64 / self.ticks as f64
                }
            }
            Estado::Fim { .. } => 1.0,
        };
        let (pos, yaw, pitch) = pose_em(t);
        (pos, yaw, pitch, ev)
    }

    /// Um quadro desenhado: guarda o tempo desde o anterior enquanto voa.
    pub fn quadro(&mut self) {
        if let Estado::Voando { quadros, ultimo, .. } = &mut self.estado {
            let agora = Instant::now();
            if let Some(u) = ultimo {
                quadros.push(agora.duration_since(*u).as_secs_f32() * 1000.0);
            }
            *ultimo = Some(agora);
        }
    }

    pub fn terminou(&self) -> bool {
        matches!(self.estado, Estado::Fim { .. })
    }

    /// Relatório em JSON e uma linha para o terminal.
    pub fn relatorio(&self, gpu: Option<&mc_render::gpu_tempo::GpuResumo>, adaptador: &str, opcoes: serde_json::Value) -> (String, String) {
        let Estado::Fim { quadros, mundo_pronto } = &self.estado else { return (String::new(), String::new()) };
        let cpu = resumo(quadros);
        let seg = self.ticks as f32 / 20.0;
        let r = |x: &Resumo| serde_json::json!({ "media": x.media, "p99": x.p99, "pior": x.pior, "quadros": x.quadros });
        let g = gpu.map(|g| (resumo(&g.quadros), &g.etapas));
        // Custo de CPU por quadro em instruções e ciclos (thread principal, usuário e kernel).
        let hw = self.hw.filter(|_| cpu.quadros > 0).map(|[i, c]| ((i as f64 / cpu.quadros as f64).round(), (c as f64 / cpu.quadros as f64).round()));
        let json = serde_json::json!({
            "segundos": seg,
            "quadros_por_segundo": cpu.quadros as f32 / seg,
            "quadro_ms": r(&cpu),
            "instrucoes_por_quadro": hw.map(|h| h.0),
            "ciclos_por_quadro": hw.map(|h| h.1),
            "gpu_ms": g.map(|(t, _)| r(&t)),
            "gpu_etapas_ms": g.map(|(_, e)| e.iter().map(|(n, ms)| serde_json::json!([n, ms])).collect::<Vec<_>>()),
            "gpu_etapas_pior_ms": gpu.map(|g| g.piores.iter().map(|(n, ms)| serde_json::json!([n, ms])).collect::<Vec<_>>()),
            "mundo_pronto": mundo_pronto,
            "adaptador": adaptador,
            "opcoes": opcoes,
        });
        let mut linha = format!("[rota] {:.0} quadros/s; quadro média {:.2} ms, p99 {:.2}, pior {:.2}", cpu.quadros as f32 / seg, cpu.media, cpu.p99, cpu.pior);
        if let Some((i, c)) = hw {
            linha += &format!("; por quadro {:.0} mil instruções e {:.0} mil ciclos", i / 1e3, c / 1e3);
        }
        if let Some((t, etapas)) = g {
            linha += &format!("; GPU média {:.2} ms, p99 {:.2}, pior {:.2}:", t.media, t.p99, t.pior);
            for (n, ms) in etapas.iter().filter(|(_, ms)| *ms >= 0.005) {
                linha += &format!(" {n} {ms:.2}");
            }
        }
        (serde_json::to_string_pretty(&json).unwrap_or_default(), linha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resumo_com_p99_pelo_posto_mais_proximo() {
        let ms: Vec<f32> = (1..=200).map(|i| i as f32).collect();
        let r = resumo(&ms);
        assert_eq!(r.quadros, 200);
        assert_eq!(r.media, 100.5);
        // 99% de 200 = 198: o 198º menor.
        assert_eq!(r.p99, 198.0);
        assert_eq!(r.pior, 200.0);
        assert_eq!(resumo(&[]), Resumo::default());
        assert_eq!(resumo(&[7.0]).p99, 7.0);
    }

    #[test]
    fn trajeto_passa_pelas_poses_e_e_continuo() {
        for (t, pos, yaw, pitch) in POSES {
            let (p, y, pt) = pose_em(t);
            assert!((p - DVec3::from_array(pos)).length() < 1e-9 && (y - yaw).abs() < 1e-4 && (pt - pitch).abs() < 1e-4, "pose em {t}");
        }
        // Sem saltos: de um tick para o outro (60 s = 1200 ticks) a câmera anda pouco.
        let mut prev = pose_em(0.0).0;
        for k in 1..=1200 {
            let p = pose_em(k as f64 / 1200.0).0;
            assert!((p - prev).length() < 1.5, "salto no tick {k}");
            prev = p;
        }
    }

    #[test]
    fn espera_o_mundo_aquecer_voa_e_termina() {
        let mut r = Rota { saida: None, pose: None, ticks: 100, estado: Estado::Esperando { ticks: 0, pronto_ha: 0 }, contadores: Contadores::default(), hw: None };
        // Mundo ainda montando: segura na primeira pose.
        for _ in 0..10 {
            assert_eq!(r.tick(false).3, Evento::Nada);
        }
        let mut eventos = Vec::new();
        for _ in 0..(AQUECER + 100 + 5) {
            let (_, _, _, e) = r.tick(true);
            if e != Evento::Nada {
                eventos.push(e);
            }
            r.quadro();
            r.quadro();
        }
        assert_eq!(eventos, vec![Evento::Comecou, Evento::Terminou]);
        assert!(r.terminou());
        let (json, linha) = r.relatorio(None, "teste", serde_json::json!({}));
        assert!(json.contains("\"mundo_pronto\": true") && linha.starts_with("[rota]"), "{json}");
    }

    #[test]
    fn pose_fixa_nao_mede_nem_termina() {
        let mut r = Rota { saida: None, pose: Some(3), ticks: 100, estado: Estado::Esperando { ticks: 0, pronto_ha: 0 }, contadores: Contadores::default(), hw: None };
        for _ in 0..500 {
            let (p, yaw, _, e) = r.tick(true);
            assert_eq!(e, Evento::Nada);
            assert_eq!((p, yaw), (DVec3::from_array(POSES[3].1), POSES[3].2));
        }
        assert!(!r.terminou());
    }
}
