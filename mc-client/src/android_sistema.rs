//! Android: o que no PC sai por `xdg-open` (que não existe no celular). Links vão para o navegador com um `Intent`
//! comum; pastas do jogo abrem no app Arquivos pela `Jogo.abrirPasta` (mc-android/java), que usa o `PastaProvider`.

use jni::objects::{JObject, JValue};
use jni::JNIEnv;
use std::path::Path;

/// Roda `f` com o JNI da thread atual e a activity; a exceção Java que sobrar vira `None`.
fn com_activity<T>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<T>) -> Option<T> {
    let app = crate::android_app()?;
    let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr() as *mut jni::sys::JavaVM) }.ok()?;
    let mut env = vm.attach_current_thread_permanently().ok()?;
    // Referência global da própria activity (não é nossa: não apagar).
    let act = unsafe { JObject::from_raw(app.activity_as_ptr() as jni::sys::jobject) };
    let r = env.with_local_frame(16, |e| f(e, &act));
    if r.is_err() && env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    r.ok()
}

/// `openWebLink`: o link no navegador (ou no app que o Android escolher para ele).
pub fn abrir_link(url: &str) -> bool {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return false;
    }
    com_activity(|e, act| {
        let u = e.new_string(url)?;
        let uri = e.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&u)])?.l()?;
        let acao = e.new_string("android.intent.action.VIEW")?;
        let i = e.new_object("android/content/Intent", "(Ljava/lang/String;Landroid/net/Uri;)V", &[JValue::Object(&acao), JValue::Object(&uri)])?;
        const FLAG_ACTIVITY_NEW_TASK: i32 = 0x1000_0000;
        e.call_method(&i, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(FLAG_ACTIVITY_NEW_TASK)])?;
        e.call_method(act, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&i)])?;
        Ok(())
    })
    .is_some()
}

/// Abre `dir` (dentro da pasta do jogo) no app Arquivos. `false`: nenhum app aceitou (a pasta ainda aparece no menu
/// lateral do Arquivos, com o nome do app).
pub fn abrir_pasta(dir: &Path) -> bool {
    let _ = std::fs::create_dir_all(dir);
    let Some(caminho) = dir.to_str() else { return false };
    com_activity(|e, act| {
        let c = e.new_string(caminho)?;
        e.call_method(act, "abrirPasta", "(Ljava/lang/String;)Z", &[JValue::Object(&c)])?.z()
    })
    .unwrap_or(false)
}
