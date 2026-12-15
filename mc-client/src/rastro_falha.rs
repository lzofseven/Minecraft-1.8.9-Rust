//! Rastro de falha grave (segfault, abort e afins). Grava em `~/.config/mine-rs/falhas/falha-<ms>.txt`:
//! - o sinal, o endereço e a thread;
//! - a pilha: endereços `binário(+0x...)`, que viram função e linha com `addr2line -f -C -e <binário> 0x...`;
//! - o mapa de memória.
//!
//! Depois deixa o sinal seguir o caminho de antes: o tratador do Rust para estouro de pilha, senão o padrão do
//! sistema ("Falha de segmentação").
//!
//! Dentro do tratador só entra o que é seguro em sinal:
//! - chamadas de sistema (`open`, `write`, `read`, `close`, `readlink`, `clock_gettime`, `prctl`, `sigaction`, `raise`);
//! - o `backtrace`/`backtrace_symbols_fd` da glibc. A primeira chamada do `backtrace` abre a libgcc (malloc e dlopen),
//!   por isso ela é feita no `instalar`.
//!
//! Nada de alocação nem de trava.

use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use libc::{c_int, c_void};

const SINAIS: [(c_int, &str); 5] =
    [(libc::SIGSEGV, "SIGSEGV"), (libc::SIGBUS, "SIGBUS"), (libc::SIGILL, "SIGILL"), (libc::SIGFPE, "SIGFPE"), (libc::SIGABRT, "SIGABRT")];
/// Rastros guardados (os mais antigos saem).
const MANTER: usize = 20;
/// Quadros da pilha gravados.
const QUADROS: usize = 64;
/// Pilha alternativa da thread principal: a do Rust é pequena para o `backtrace` num estouro de pilha.
const PILHA_ALT: usize = 64 * 1024;

struct Estado {
    /// `<pasta>/falha-` (sem o NUL).
    prefixo: Vec<u8>,
    /// Tratadores de antes, devolvidos depois de gravar.
    anteriores: [libc::sigaction; SINAIS.len()],
}

static ESTADO: OnceLock<Estado> = OnceLock::new();

pub fn pasta_padrao() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/mine-rs/falhas")
}

/// Liga o rastro na pasta padrão. Chamar uma vez, no começo do `main`, na thread principal.
pub fn instalar() {
    instalar_em(&pasta_padrao());
}

pub fn instalar_em(pasta: &Path) {
    if let Err(e) = std::fs::create_dir_all(pasta) {
        eprintln!("rastro de falha desligado ({}: {e})", pasta.display());
        return;
    }
    podar(pasta, MANTER - 1);
    let mut prefixo = pasta.as_os_str().as_bytes().to_vec();
    prefixo.extend_from_slice(b"/falha-");
    // O caminho inteiro (com o número e ".txt") cabe no buffer do tratador.
    if prefixo.len() > CAP - 32 {
        eprintln!("rastro de falha desligado (caminho longo demais)");
        return;
    }
    // SAFETY: chamadas da libc com ponteiros para variáveis locais válidas; o tratador só é registrado depois do
    // `ESTADO` pronto, e o `ESTADO` nunca muda depois disso.
    unsafe {
        let mut b = [std::ptr::null_mut::<c_void>(); 4];
        libc::backtrace(b.as_mut_ptr(), b.len() as c_int);
        let mut anteriores: [libc::sigaction; SINAIS.len()] = std::mem::zeroed();
        for (i, (s, _)) in SINAIS.iter().enumerate() {
            libc::sigaction(*s, std::ptr::null(), &mut anteriores[i]);
        }
        if ESTADO.set(Estado { prefixo, anteriores }).is_err() {
            return;
        }
        let pilha: &'static mut [u8] = Box::leak(vec![0u8; PILHA_ALT].into_boxed_slice());
        let ss = libc::stack_t { ss_sp: pilha.as_mut_ptr().cast(), ss_flags: 0, ss_size: pilha.len() };
        libc::sigaltstack(&ss, std::ptr::null_mut());
        let mut novo: libc::sigaction = std::mem::zeroed();
        novo.sa_sigaction = tratar as extern "C" fn(c_int, *mut libc::siginfo_t, *mut c_void) as usize;
        novo.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
        libc::sigemptyset(&mut novo.sa_mask);
        for (s, _) in SINAIS {
            libc::sigaction(s, &novo, std::ptr::null_mut());
        }
    }
}

/// Deixa só os `max` rastros mais novos (o nome leva o horário em ms).
fn podar(pasta: &Path, max: usize) {
    let Ok(rd) = std::fs::read_dir(pasta) else { return };
    let mut v: Vec<(u64, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let nome = e.file_name();
            let ms = nome.to_str()?.strip_prefix("falha-")?.strip_suffix(".txt")?.parse().ok()?;
            Some((ms, e.path()))
        })
        .collect();
    if v.len() <= max {
        return;
    }
    v.sort();
    for (_, p) in &v[..v.len() - max] {
        let _ = std::fs::remove_file(p);
    }
}

/// Texto montado num buffer emprestado, sem alocar (o que passa da capacidade é cortado).
struct Texto<'a> {
    buf: &'a mut [u8],
    n: usize,
}

impl<'a> Texto<'a> {
    fn em(buf: &'a mut [u8]) -> Self {
        Self { buf, n: 0 }
    }

    fn txt(&mut self, b: &[u8]) -> &mut Self {
        let k = b.len().min(self.buf.len() - self.n);
        self.buf[self.n..self.n + k].copy_from_slice(&b[..k]);
        self.n += k;
        self
    }

    fn num(&mut self, v: i64) -> &mut Self {
        if v < 0 {
            self.txt(b"-");
        }
        let mut d = [0u8; 20];
        let (mut x, mut i) = (v.unsigned_abs(), d.len());
        loop {
            i -= 1;
            d[i] = b'0' + (x % 10) as u8;
            x /= 10;
            if x == 0 {
                break;
            }
        }
        self.txt(&d[i..])
    }

    fn hex(&mut self, v: u64) -> &mut Self {
        let mut d = [0u8; 16];
        let (mut x, mut i) = (v, d.len());
        loop {
            i -= 1;
            d[i] = b"0123456789abcdef"[(x & 15) as usize];
            x >>= 4;
            if x == 0 {
                break;
            }
        }
        self.txt(b"0x").txt(&d[i..])
    }

    fn bytes(&self) -> &[u8] {
        &self.buf[..self.n]
    }
}

/// SAFETY do chamador: `fd` aberto.
unsafe fn escrever(fd: c_int, mut b: &[u8]) {
    while !b.is_empty() {
        let w = libc::write(fd, b.as_ptr().cast(), b.len());
        if w <= 0 {
            return;
        }
        b = &b[w as usize..];
    }
}

/// Copia um arquivo (o `/proc/self/maps`) para `fd` em pedaços de `buf`.
unsafe fn copiar(caminho: &std::ffi::CStr, fd: c_int, buf: &mut [u8]) {
    let src = libc::open(caminho.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
    if src < 0 {
        return;
    }
    loop {
        let r = libc::read(src, buf.as_mut_ptr().cast(), buf.len());
        if r <= 0 {
            break;
        }
        escrever(fd, &buf[..r as usize]);
    }
    libc::close(src);
}

/// Memória do relatório, fora da pilha: a pilha alternativa das threads do Rust tem só 8 KB, e o tratador roda
/// nela (no build de teste os buffers locais já estouravam).
struct Area {
    caminho: [u8; CAP],
    linha: [u8; CAP],
    quadros: [*mut c_void; QUADROS],
}

const CAP: usize = 512;

struct AreaUnica(UnsafeCell<Area>);

// SAFETY: só a thread que ganha o `OCUPADO` mexe na área, e uma vez só.
unsafe impl Sync for AreaUnica {}

static AREA: AreaUnica = AreaUnica(UnsafeCell::new(Area { caminho: [0; CAP], linha: [0; CAP], quadros: [std::ptr::null_mut(); QUADROS] }));
/// A primeira falha grava. As outras (outra thread caindo junto, ou o abort que o Rust chama depois do aviso de
/// estouro de pilha) só seguem para o tratador de antes, quase sem usar pilha.
static OCUPADO: AtomicBool = AtomicBool::new(false);

extern "C" fn tratar(sig: c_int, info: *mut libc::siginfo_t, _ctx: *mut c_void) {
    let Some(e) = ESTADO.get() else { return };
    let i = SINAIS.iter().position(|(s, _)| *s == sig).unwrap_or(0);
    // SAFETY: só funções seguras em sinal (ver o topo); `info` vem do kernel com SA_SIGINFO; a área é exclusiva de
    // quem ganhou o `OCUPADO`.
    unsafe {
        if !OCUPADO.swap(true, Ordering::AcqRel) {
            relatar(&mut *AREA.0.get(), &e.prefixo, sig, SINAIS[i].1.as_bytes(), info);
        }
        if (*info).si_code > 0 {
            // Falha de verdade: se repete ao voltar e cai no tratador de antes (o do Rust avisa o estouro de pilha).
            libc::sigaction(sig, &e.anteriores[i], std::ptr::null_mut());
        } else {
            // Mandado por kill/raise/abort: não se repete, e o tratador do Rust só desarma e volta (o processo
            // seguiria rodando). Vai de novo com o padrão do sistema, e chega quando este tratador voltar.
            libc::signal(sig, libc::SIG_DFL);
            libc::raise(sig);
        }
    }
}

#[inline(never)]
unsafe fn relatar(a: &mut Area, prefixo: &[u8], sig: c_int, nome_sinal: &[u8], info: *const libc::siginfo_t) {
    let mut ts: libc::timespec = std::mem::zeroed();
    libc::clock_gettime(libc::CLOCK_REALTIME, &mut ts);
    let ms = ts.tv_sec * 1000 + ts.tv_nsec / 1_000_000;
    let mut caminho = Texto::em(&mut a.caminho);
    caminho.txt(prefixo).num(ms).txt(b".txt\0");
    let fd = libc::open(caminho.bytes().as_ptr().cast(), libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_CLOEXEC, 0o644);
    if fd < 0 {
        return;
    }
    let mut nome = [0u8; 17];
    libc::prctl(libc::PR_GET_NAME, nome.as_mut_ptr());
    let nome = &nome[..nome.iter().position(|&c| c == 0).unwrap_or(16)];
    let mut t = Texto::em(&mut a.linha);
    t.txt(b"# rastro de falha do mine-rs ").txt(env!("CARGO_PKG_VERSION").as_bytes()).txt(b"\n");
    t.txt(b"# simbolizar: addr2line -f -C -e <binario> <deslocamento +0x...>\n");
    t.txt(b"sinal ").num(sig as i64).txt(b" ").txt(nome_sinal);
    t.txt(b" codigo ").num((*info).si_code as i64).txt(b" endereco ").hex((*info).si_addr() as u64);
    t.txt(b" thread ").txt(nome).txt(b" pid ").num(libc::getpid() as i64).txt(b"\nbinario ");
    escrever(fd, t.bytes());
    let k = libc::readlink(c"/proc/self/exe".as_ptr(), a.linha.as_mut_ptr().cast(), CAP).max(0) as usize;
    escrever(fd, &a.linha[..k]);
    escrever(fd, b"\n\n# pilha\n");
    let n = libc::backtrace(a.quadros.as_mut_ptr(), QUADROS as c_int);
    libc::backtrace_symbols_fd(a.quadros.as_ptr(), n, fd);
    escrever(fd, b"\n# mapa da memoria (/proc/self/maps)\n");
    copiar(c"/proc/self/maps", fd, &mut a.linha);
    libc::close(fd);
    let mut m = Texto::em(&mut a.linha);
    m.txt(b"\nO jogo caiu (").txt(nome_sinal).txt(b"). Rastro gravado em ");
    m.txt(&caminho.bytes()[..caminho.n.saturating_sub(1)]).txt(b"\n");
    escrever(2, m.bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    fn filho(modo: &str) -> (std::process::Output, Vec<String>) {
        let pasta = std::env::temp_dir().join(format!("mine-rs-falha-{}-{modo}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pasta);
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["rastro_falha::tests::filho_que_cai", "--exact", "--nocapture", "--test-threads=1"])
            .env("MINE_RS_FALHA_FILHO", &pasta)
            .env("MINE_RS_FALHA_MODO", modo)
            .output()
            .unwrap();
        let rastros = std::fs::read_dir(&pasta).map(|rd| rd.flatten().map(|e| std::fs::read_to_string(e.path()).unwrap()).collect()).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&pasta);
        (out, rastros)
    }

    /// Só faz algo quando chamado por `filho`: liga o rastro e cai.
    #[test]
    fn filho_que_cai() {
        let Some(p) = std::env::var_os("MINE_RS_FALHA_FILHO") else { return };
        instalar_em(Path::new(&p));
        match std::env::var("MINE_RS_FALHA_MODO").as_deref() {
            Ok("abort") => std::process::abort(),
            Ok("pilha") => {
                fn fundo(n: u64) -> u64 {
                    let b = std::hint::black_box([n; 64]);
                    b[0] + fundo(n + 1)
                }
                // Thread com a pilha alternativa pequena do Rust (não a da thread principal).
                let _ = std::thread::spawn(|| std::hint::black_box(fundo(0))).join();
            }
            Ok("kill") => {
                // SAFETY: sinal para o próprio processo, num processo filho.
                unsafe { libc::kill(libc::getpid(), libc::SIGSEGV) };
                // Sem o padrão do sistema depois do rastro, o tratador do Rust engoliria o sinal e chegaria aqui.
                std::thread::sleep(std::time::Duration::from_secs(5));
                std::process::exit(3);
            }
            Ok("thread") => {
                // SAFETY: defeito provocado de propósito, num processo filho.
                let _ = std::thread::spawn(|| unsafe { std::ptr::write_volatile(16 as *mut u8, 1) }).join();
            }
            _ => {}
        }
        // Endereço baixo nunca mapeado: falha de página de verdade (código > 0).
        // SAFETY: não é; é o defeito que o teste quer provocar, num processo filho.
        unsafe { std::ptr::write_volatile(16 as *mut u8, 1) };
    }

    #[test]
    fn falha_de_memoria_grava_o_rastro_e_morre_com_o_mesmo_sinal() {
        let (out, rastros) = filho("segv");
        assert_eq!(out.status.signal(), Some(libc::SIGSEGV), "{out:?}");
        assert_eq!(rastros.len(), 1);
        let r = &rastros[0];
        assert!(r.contains("sinal 11 SIGSEGV codigo 1 endereco 0x10 thread "), "{r}");
        assert!(r.contains("# pilha\n") && r.contains("(+0x") && r.contains("# mapa da memoria") && r.contains("r-xp"), "{r}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("O jogo caiu (SIGSEGV). Rastro gravado em "), "{out:?}");
    }

    #[test]
    fn segv_mandado_por_kill_grava_e_termina_em_vez_de_seguir_rodando() {
        let (out, rastros) = filho("kill");
        assert_eq!(out.status.signal(), Some(libc::SIGSEGV), "{out:?}");
        assert_eq!(rastros.len(), 1);
        assert!(rastros[0].contains("sinal 11 SIGSEGV codigo 0 "), "{}", rastros[0]);
    }

    #[test]
    fn abort_grava_o_rastro_e_termina_com_sigabrt() {
        let (out, rastros) = filho("abort");
        assert_eq!(out.status.signal(), Some(libc::SIGABRT), "{out:?}");
        assert_eq!(rastros.len(), 1);
        assert!(rastros[0].contains("sinal 6 SIGABRT codigo -6"), "{}", rastros[0]);
    }

    #[test]
    fn falha_numa_thread_secundaria_tambem_grava_a_pilha_inteira() {
        // A pilha alternativa dessa thread é a pequena do Rust (8 KB), não a da thread principal.
        let (out, rastros) = filho("thread");
        assert_eq!(out.status.signal(), Some(libc::SIGSEGV), "{out:?}");
        assert_eq!(rastros.len(), 1);
        assert!(rastros[0].contains("endereco 0x10") && rastros[0].contains("(+0x") && rastros[0].contains("r-xp"), "{}", rastros[0]);
    }

    #[test]
    fn estouro_de_pilha_numa_thread_ainda_mostra_o_aviso_do_rust() {
        let (out, rastros) = filho("pilha");
        assert_eq!(out.status.signal(), Some(libc::SIGABRT), "{out:?}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("has overflowed its stack"), "{err}");
        assert_eq!(rastros.len(), 1);
        assert!(rastros[0].contains("sinal 11 SIGSEGV codigo"), "{}", rastros[0]);
    }

    #[test]
    fn poda_deixa_os_mais_novos_e_nao_mexe_no_resto() {
        let pasta = std::env::temp_dir().join(format!("mine-rs-falha-poda-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pasta);
        std::fs::create_dir_all(&pasta).unwrap();
        // 9 e 10 dígitos misturados: a ordem é pelo número, não pelo texto.
        for ms in (999_999_990u64..1_000_000_015).collect::<Vec<_>>() {
            std::fs::write(pasta.join(format!("falha-{ms}.txt")), "x").unwrap();
        }
        std::fs::write(pasta.join("outro.txt"), "x").unwrap();
        podar(&pasta, 19);
        let mut ficou: Vec<String> = std::fs::read_dir(&pasta).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        ficou.sort();
        assert_eq!(ficou.len(), 20);
        assert!(ficou.contains(&"outro.txt".to_string()) && ficou.contains(&"falha-1000000014.txt".to_string()));
        assert!(!ficou.contains(&"falha-999999995.txt".to_string()) && ficou.contains(&"falha-999999996.txt".to_string()));
        let _ = std::fs::remove_dir_all(&pasta);
    }

    #[test]
    fn texto_corta_no_limite_e_formata_numeros() {
        let mut b = [0u8; CAP];
        let mut t = Texto::em(&mut b);
        t.num(-42).txt(b" ").num(0).txt(b" ").hex(0).txt(b" ").hex(0xdead_beef).txt(b" ").num(i64::MIN);
        assert_eq!(t.bytes(), b"-42 0 0x0 0xdeadbeef -9223372036854775808");
        let mut t = Texto::em(&mut b);
        t.txt(&[b'a'; CAP + 10]).num(7);
        assert_eq!(t.n, CAP);
    }
}
