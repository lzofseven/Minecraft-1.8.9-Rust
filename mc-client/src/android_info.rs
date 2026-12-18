//! Android: diagnóstico do aparelho no F3 (aparelho, painel, calor, energia e CPU), para entender FPS, calor e
//! imagem num celular que não está na mão. Só é lido com o F3 aberto, no máximo a cada 2 s, numa thread à parte: a
//! leitura passa pelo `binder` do sistema (bateria, temperatura) e lê o `smaps` do processo (memória).

use jni::objects::{JObject, JObjectArray, JString, JValue};
use jni::JNIEnv;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

/// Aparelho e sistema: não mudam com o jogo aberto.
static APARELHO: OnceLock<String> = OnceLock::new();
/// A última leitura e se há uma em andamento.
static PRONTO: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LENDO: AtomicBool = AtomicBool::new(false);

/// Pede uma leitura nova numa thread à parte (a da memória lê o `smaps` inteiro, dezenas de ms) e devolve a última
/// pronta, sem travar o quadro.
pub fn pedir(janela: (u32, u32)) -> Vec<String> {
    if !LENDO.swap(true, Ordering::AcqRel) {
        let r = std::thread::Builder::new().name("f3-android".into()).spawn(move || {
            let l = linhas(janela);
            if let Ok(mut p) = PRONTO.lock() {
                *p = l;
            }
            LENDO.store(false, Ordering::Release);
        });
        if r.is_err() {
            LENDO.store(false, Ordering::Release);
        }
    }
    PRONTO.lock().map(|p| p.clone()).unwrap_or_default()
}

/// As linhas do F3. `janela` é o tamanho da superfície do jogo (o que a GPU desenha).
fn linhas(janela: (u32, u32)) -> Vec<String> {
    let Some(app) = crate::android_app() else { return Vec::new() };
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(app.vm_as_ptr() as *mut jni::sys::JavaVM) }) else { return Vec::new() };
    let Ok(mut env) = vm.attach_current_thread_permanently() else { return Vec::new() };
    // Referência global da própria activity (não é nossa: não apagar).
    let act = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
    let sdk = seguro(&mut env, |e| e.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()).unwrap_or(0);
    let mut l = vec![APARELHO.get_or_init(|| seguro(&mut env, |e| aparelho(e, sdk)).unwrap_or_else(|| "Aparelho: ?".into())).clone()];
    l.extend(seguro(&mut env, |e| painel(e, &act, janela)));
    l.extend(seguro(&mut env, |e| calor(e, &act, sdk)));
    l.extend(seguro(&mut env, |e| energia(e, &act, sdk)));
    l.push(cpu());
    l.push(rss());
    l.extend(seguro(&mut env, memoria));
    l
}

/// "RSS 812 MB: anônima 600, arquivos 150, compartilhada 62" (`/proc/self/status`, o mesmo número do "Mem" do F3).
fn rss() -> String {
    let st = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mb = |k: &str| st.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) / 1024;
    format!("RSS {} MB: anônima {}, arquivos {}, compartilhada {}", mb("VmRSS:"), mb("RssAnon:"), mb("RssFile:"), mb("RssShmem:"))
}

/// "RAM (PSS) 700 MB: gráficos 300, nativo 200, código 80, Java 20, pilha 2, sistema 50, outros 48" — a mesma
/// divisão do `dumpsys meminfo`. "Gráficos" é a memória da GPU (texturas, malhas, telas) que no celular sai da RAM.
fn memoria(env: &mut JNIEnv) -> jni::errors::Result<String> {
    let mi = env.new_object("android/os/Debug$MemoryInfo", "()V", &[])?;
    env.call_static_method("android/os/Debug", "getMemoryInfo", "(Landroid/os/Debug$MemoryInfo;)V", &[JValue::Object(&mi)])?;
    let mut kb = |k: &str| -> jni::errors::Result<u64> {
        let n = env.new_string(k)?;
        let v = env.call_method(&mi, "getMemoryStat", "(Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&n)])?.l()?;
        if v.is_null() {
            return Ok(0);
        }
        let s: String = env.get_string(&JString::from(v))?.into();
        Ok(s.trim().parse().unwrap_or(0))
    };
    let mut c = [0u64; 8];
    for (i, k) in ["total-pss", "graphics", "native-heap", "code", "java-heap", "stack", "system", "private-other"].iter().enumerate() {
        c[i] = kb(&format!("summary.{k}"))? / 1024;
    }
    Ok(format!(
        "RAM (PSS) {} MB: gráficos {}, nativo {}, código {}, Java {}, pilha {}, sistema {}, outros {}",
        c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]
    ))
}

/// Roda `f` num quadro local de referências e limpa a exceção Java de um método que faltar no aparelho.
fn seguro<T>(env: &mut JNIEnv, f: impl FnOnce(&mut JNIEnv) -> jni::errors::Result<T>) -> Option<T> {
    let r = env.with_local_frame(32, f);
    if r.is_err() {
        let _ = env.exception_clear();
    }
    r.ok()
}

fn texto(env: &mut JNIEnv, classe: &str, campo: &str) -> jni::errors::Result<String> {
    let o = env.get_static_field(classe, campo, "Ljava/lang/String;")?.l()?;
    if o.is_null() {
        return Ok(String::new());
    }
    Ok(env.get_string(&JString::from(o))?.into())
}

fn servico<'l>(env: &mut JNIEnv<'l>, act: &JObject, nome: &str) -> jni::errors::Result<JObject<'l>> {
    let n = env.new_string(nome)?;
    env.call_method(act, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&n)])?.l()
}

/// "Aparelho: Xiaomi 24117RK2CG, Android 15 (API 35), SoC Mediatek MT6899".
fn aparelho(env: &mut JNIEnv, sdk: i32) -> jni::errors::Result<String> {
    let fab = texto(env, "android/os/Build", "MANUFACTURER")?;
    let modelo = texto(env, "android/os/Build", "MODEL")?;
    let versao = texto(env, "android/os/Build$VERSION", "RELEASE")?;
    // SOC_MODEL e SOC_MANUFACTURER: Android 12+.
    let soc = if sdk >= 31 {
        let (f, m) = (texto(env, "android/os/Build", "SOC_MANUFACTURER")?, texto(env, "android/os/Build", "SOC_MODEL")?);
        let s = [f, m].into_iter().filter(|s| !s.is_empty() && s != "unknown").collect::<Vec<_>>().join(" ");
        if s.is_empty() { String::new() } else { format!(", SoC {s}") }
    } else {
        texto(env, "android/os/Build", "HARDWARE").map(|h| format!(", hw {h}"))?
    };
    Ok(format!("Aparelho: {fab} {modelo}, Android {versao} (API {sdk}){soc}"))
}

/// "Painel: 2712x1220 @120 Hz (modos 60/90/120), 446 ppi; janela 2582x1220 (95% x 100%)".
fn painel(env: &mut JNIEnv, act: &JObject, janela: (u32, u32)) -> jni::errors::Result<String> {
    let wm = env.call_method(act, "getWindowManager", "()Landroid/view/WindowManager;", &[])?.l()?;
    let tela = env.call_method(&wm, "getDefaultDisplay", "()Landroid/view/Display;", &[])?.l()?;
    let modo = env.call_method(&tela, "getMode", "()Landroid/view/Display$Mode;", &[])?.l()?;
    let pw = env.call_method(&modo, "getPhysicalWidth", "()I", &[])?.i()?;
    let ph = env.call_method(&modo, "getPhysicalHeight", "()I", &[])?.i()?;
    let hz = env.call_method(&modo, "getRefreshRate", "()F", &[])?.f()?;
    let modos = JObjectArray::from(env.call_method(&tela, "getSupportedModes", "()[Landroid/view/Display$Mode;", &[])?.l()?);
    let mut taxas = Vec::new();
    for i in 0..env.get_array_length(&modos)? {
        let m = env.get_object_array_element(&modos, i)?;
        taxas.push(env.call_method(&m, "getRefreshRate", "()F", &[])?.f()?.round() as i32);
        env.delete_local_ref(m)?;
    }
    taxas.sort_unstable();
    taxas.dedup();
    let dm = env.new_object("android/util/DisplayMetrics", "()V", &[])?;
    env.call_method(&tela, "getRealMetrics", "(Landroid/util/DisplayMetrics;)V", &[JValue::Object(&dm)])?;
    let xdpi = env.get_field(&dm, "xdpi", "F")?.f()?;
    let densidade = env.get_field(&dm, "densityDpi", "I")?.i()?;
    // O modo vem na orientação natural (retrato); o jogo roda deitado.
    let (pw, ph) = (pw.max(ph) as u32, pw.min(ph) as u32);
    let pct = |a: u32, b: u32| if b == 0 { 0 } else { a * 100 / b };
    let taxas = taxas.iter().map(|t| t.to_string()).collect::<Vec<_>>().join("/");
    Ok(format!(
        "Painel: {pw}x{ph} @{hz:.0} Hz (modos {taxas}), {xdpi:.0} ppi, dens. {densidade}; janela {}x{} ({}% x {}%)",
        janela.0,
        janela.1,
        pct(janela.0, pw),
        pct(janela.1, ph),
    ))
}

/// "Calor: normal (0), folga 0.42, bateria 36.5 °C".
fn calor(env: &mut JNIEnv, act: &JObject, sdk: i32) -> jni::errors::Result<String> {
    let pm = servico(env, act, "power")?;
    let estado = if sdk >= 29 { env.call_method(&pm, "getCurrentThermalStatus", "()I", &[])?.i()? } else { -1 };
    // Previsão para agora: 1.0 = no limite em que o sistema começa a reduzir o desempenho. NaN se pedida de novo em
    // menos de 1 s.
    let folga = if sdk >= 30 { env.call_method(&pm, "getThermalHeadroom", "(I)F", &[JValue::Int(0)])?.f()? } else { f32::NAN };
    let nome = match estado {
        0 => "normal",
        1 => "leve",
        2 => "moderado",
        3 => "grave",
        4 => "crítico",
        5 => "emergência",
        6 => "desligando",
        _ => "?",
    };
    let (temp, _, _) = bateria(env, act)?;
    let folga = if folga.is_nan() { "?".to_string() } else { format!("{folga:.2}") };
    let temp = if temp < 0 { "?".to_string() } else { format!("{:.1} °C", temp as f32 / 10.0) };
    Ok(format!("Calor: {nome} ({estado}), folga {folga}, bateria {temp}"))
}

/// Temperatura (décimos de °C), carga (%) e se está na tomada, do aviso fixo `ACTION_BATTERY_CHANGED`.
fn bateria(env: &mut JNIEnv, act: &JObject) -> jni::errors::Result<(i32, i32, bool)> {
    let acao = env.new_string("android.intent.action.BATTERY_CHANGED")?;
    let filtro = env.new_object("android/content/IntentFilter", "(Ljava/lang/String;)V", &[JValue::Object(&acao)])?;
    // Receptor nulo: só devolve o último aviso, sem registrar nada.
    let nulo = JObject::null();
    let intent = env
        .call_method(
            act,
            "registerReceiver",
            "(Landroid/content/BroadcastReceiver;Landroid/content/IntentFilter;)Landroid/content/Intent;",
            &[JValue::Object(&nulo), JValue::Object(&filtro)],
        )?
        .l()?;
    if intent.is_null() {
        return Ok((-1, -1, false));
    }
    let mut extra = |nome: &str| -> jni::errors::Result<i32> {
        let n = env.new_string(nome)?;
        env.call_method(&intent, "getIntExtra", "(Ljava/lang/String;I)I", &[JValue::Object(&n), JValue::Int(-1)])?.i()
    };
    Ok((extra("temperature")?, extra("level")?, extra("plugged")? > 0))
}

/// "Energia: economia não, modo de jogo padrão, bateria 80% na tomada".
fn energia(env: &mut JNIEnv, act: &JObject, sdk: i32) -> jni::errors::Result<String> {
    let pm = servico(env, act, "power")?;
    let economia = env.call_method(&pm, "isPowerSaveMode", "()Z", &[])?.z()?;
    // GameManager: Android 12+. O modo que o usuário escolheu no painel de jogos do sistema.
    let modo = if sdk >= 31 {
        let gm = servico(env, act, "game")?;
        if gm.is_null() { -1 } else { env.call_method(&gm, "getGameMode", "()I", &[])?.i()? }
    } else {
        -1
    };
    let modo = match modo {
        0 => "sem suporte",
        1 => "padrão",
        2 => "desempenho",
        3 => "economia",
        4 => "personalizado",
        _ => "?",
    };
    let (_, nivel, tomada) = bateria(env, act)?;
    Ok(format!(
        "Energia: economia {}, modo de jogo {modo}, bateria {nivel}%{}",
        if economia { "SIM" } else { "não" },
        if tomada { " na tomada" } else { "" },
    ))
}

/// "CPU MHz: 1800/2000 2400/3000 3250/3250" (atual/máximo de cada grupo de núcleos), do `cpufreq`.
fn cpu() -> String {
    let ler = |p: &str| std::fs::read_to_string(p).ok().and_then(|s| s.trim().parse::<u64>().ok());
    let mut grupos: Vec<(u32, String)> = Vec::new();
    if let Ok(d) = std::fs::read_dir("/sys/devices/system/cpu/cpufreq") {
        for e in d.flatten() {
            let nome = e.file_name().to_string_lossy().to_string();
            let Some(n) = nome.strip_prefix("policy").and_then(|n| n.parse::<u32>().ok()) else { continue };
            let base = e.path();
            let p = |f: &str| base.join(f).to_string_lossy().to_string();
            let cur = ler(&p("scaling_cur_freq"));
            let max = ler(&p("cpuinfo_max_freq"));
            let txt = match (cur, max) {
                (Some(c), Some(m)) => format!("{}/{}", c / 1000, m / 1000),
                (None, Some(m)) => format!("?/{}", m / 1000),
                _ => "?".into(),
            };
            grupos.push((n, txt));
        }
    }
    if grupos.is_empty() {
        return "CPU MHz: sem acesso".into();
    }
    grupos.sort_by_key(|g| g.0);
    format!("CPU MHz: {}", grupos.into_iter().map(|g| g.1).collect::<Vec<_>>().join(" "))
}
