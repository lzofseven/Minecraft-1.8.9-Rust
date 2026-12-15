//! Pré-processador dos shaders do pack: `#include`, opções do usuário (`<pack>.txt`), comentários e
//! condicionais (`#if/#ifdef/#elif/#else/#endif`). Os `#define` ativos ficam no texto para o
//! pré-processador do naga expandir; aqui só se decide quais linhas existem, para o tradutor ver
//! as declarações reais (uniforms dentro de `#ifdef` etc.).

use std::collections::HashMap;

use super::pack::{normalize, PackFs};

/// Macros que o OptiFine 1.8.9 define antes do fonte do pack.
pub fn optifine_defines() -> Vec<(String, String)> {
    [
        ("MC_VERSION", "10809"),
        ("MC_GL_VERSION", "320"),
        ("MC_GLSL_VERSION", "150"),
        ("MC_OS_LINUX", "1"),
        ("MC_GL_VENDOR_INTEL", "1"),
        ("MC_GL_RENDERER_INTEL", "1"),
        ("MC_RENDER_QUALITY", "1.0"),
        ("MC_SHADOW_QUALITY", "1.0"),
        ("MC_HAND_DEPTH", "0.125"),
        ("MC_OLD_HAND_LIGHT", "1"),
        ("MC_OLD_LIGHTING", "1"),
    ]
    .into_iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect()
}

/// Valores das opções, como no `<pack>.txt` do OptiFine (`NOME=valor`, `true`/`false` nos booleanos).
pub type Options = HashMap<String, String>;

pub fn parse_options_txt(txt: &str) -> Options {
    txt.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect()
}

/// Lê `rel`, expande os `#include` (recursivo) e aplica as opções. Linhas de `#line` não são geradas.
pub fn load(fs: &PackFs, rel: &str, opts: &Options) -> Result<String, String> {
    let mut out = String::new();
    include(fs, rel, opts, &mut out, 0)?;
    Ok(out)
}

fn include(fs: &PackFs, rel: &str, opts: &Options, out: &mut String, depth: u32) -> Result<(), String> {
    if depth > 32 {
        return Err(format!("{rel}: #include recursivo demais"));
    }
    let src = fs.read_text(rel).ok_or_else(|| format!("arquivo não encontrado: {rel}"))?;
    let dir = rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    for line in src.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("#include") {
            let rest = rest.trim();
            let name = rest.trim_matches(|c| c == '"' || c == '<' || c == '>');
            let target = if let Some(abs) = name.strip_prefix('/') {
                normalize(abs)
            } else {
                normalize(&format!("{dir}/{name}"))
            }
            .ok_or_else(|| format!("{rel}: #include fora do pack: {name}"))?;
            include(fs, &target, opts, out, depth + 1)?;
            continue;
        }
        out.push_str(&apply_option(line, opts));
        out.push('\n');
    }
    Ok(())
}

/// Opções booleanas do pack como o OptiFine as vê: todo `#define NOME` sem valor, comentado ou não, em
/// qualquer arquivo (mesmo dentro de um `#ifdef` inativo). `true` = descomentado em algum lugar.
pub fn bool_options(src: &str, out: &mut HashMap<String, bool>) {
    for line in src.lines() {
        let t = line.trim_start();
        let (commented, body) = match t.strip_prefix("//") {
            Some(b) => (true, b.trim_start()),
            None => (false, t),
        };
        let Some(rest) = body.strip_prefix("#define") else { continue };
        if !rest.starts_with([' ', '\t']) {
            continue;
        }
        let rest = rest.trim_start();
        let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        let after = rest[name.len()..].trim_start();
        if name.is_empty() || !(after.is_empty() || after.starts_with("//")) {
            continue;
        }
        *out.entry(name).or_insert(false) |= !commented;
    }
}

/// O OptiFine troca o valor de `#define NOME valor` e comenta/descomenta `#define NOME` conforme a opção.
fn apply_option(line: &str, opts: &Options) -> String {
    if opts.is_empty() {
        return line.to_string();
    }
    let t = line.trim_start();
    let (commented, body) = match t.strip_prefix("//") {
        Some(b) => (true, b.trim_start()),
        None => (false, t),
    };
    let Some(rest) = body.strip_prefix("#define") else { return line.to_string() };
    if !rest.starts_with([' ', '\t']) {
        return line.to_string();
    }
    let rest = rest.trim_start();
    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    let Some(val) = opts.get(&name) else { return line.to_string() };
    let after = &rest[name.len()..];
    // Valor = primeira palavra depois do nome (o resto é o comentário com a lista de valores).
    let after_trim = after.trim_start();
    let has_value = !after_trim.is_empty() && !after_trim.starts_with("//");
    match val.as_str() {
        "true" if !has_value => format!("#define {name}{after}"),
        "false" if !has_value => format!("//#define {name}{after}"),
        v if has_value && !commented => {
            let old_len = after_trim.find(|c: char| c.is_whitespace()).unwrap_or(after_trim.len());
            format!("#define {name} {v}{}", &after_trim[old_len..])
        }
        _ => line.to_string(),
    }
}

/// O que o OptiFine lê de dentro dos comentários: `DRAWBUFFERS:`/`RENDERTARGETS:` e as `const` de
/// configuração (`const int colortex0Format = RGBA16F;`). Vira uma linha `#mc ...` (passa pelas
/// condicionais como o resto e o tradutor recolhe).
fn config_in_comment(text: &str, out: &mut String) {
    for l in text.lines() {
        let t = l.trim();
        let keep = t.starts_with("DRAWBUFFERS:") || t.starts_with("RENDERTARGETS:") || (t.starts_with("const ") && t.contains('='));
        if keep {
            out.push_str("\n#mc ");
            out.push_str(t);
            out.push('\n');
        }
    }
}

/// Tira comentários (preservando as quebras de linha) e junta linhas terminadas em `\`.
pub fn strip_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let mut start = 0;
    while i < b.len() {
        if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            out.push_str(&src[start..i]);
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            start = i;
        } else if b[i] == b'/' && i + 1 < b.len() && b[i + 1] == b'*' {
            out.push_str(&src[start..i]);
            out.push(' ');
            i += 2;
            let body_start = i;
            let mut lines = 0;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                if b[i] == b'\n' {
                    lines += 1;
                }
                i += 1;
            }
            let mut cfg = String::new();
            config_in_comment(&src[body_start..i.min(b.len())], &mut cfg);
            // As linhas extras do `#mc` descontam as quebras do comentário quando dá.
            let extra = cfg.matches('\n').count();
            out.push_str(&cfg);
            for _ in extra..lines.max(extra) {
                out.push('\n');
            }
            i = (i + 2).min(b.len());
            start = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&src[start..]);
    out.replace("\\\r\n", "").replace("\\\n", "")
}

#[derive(Clone)]
struct Macro {
    params: Option<Vec<String>>,
    body: String,
}

/// Avalia as condicionais e devolve só as linhas ativas (sem `#version`, `#extension`, `#pragma`, `#line`).
/// Os `#define`/`#undef` ativos continuam no texto. `predef` entra antes de tudo, no mapa e no texto.
pub fn conditionals(src: &str, predef: &[(String, String)]) -> Result<(String, HashMap<String, String>), String> {
    let mut defs: HashMap<String, Macro> = HashMap::new();
    let mut out = String::with_capacity(src.len());
    for (k, v) in predef {
        defs.insert(k.clone(), Macro { params: None, body: v.clone() });
        out.push_str(&format!("#define {k} {v}\n"));
    }
    // Pilha: (ativo agora, algum ramo já foi tomado, o pai estava ativo).
    let mut stack: Vec<(bool, bool, bool)> = Vec::new();
    let active = |s: &Vec<(bool, bool, bool)>| s.last().map_or(true, |t| t.0);
    for (n, line) in src.lines().enumerate() {
        let t = line.trim_start();
        let Some(d) = t.strip_prefix('#') else {
            if active(&stack) {
                out.push_str(line);
            }
            out.push('\n');
            continue;
        };
        let d = d.trim_start();
        let word: String = d.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        let rest = d[word.len()..].trim();
        let err = |m: &str| format!("linha {}: {m}", n + 1);
        match word.as_str() {
            "if" | "ifdef" | "ifndef" => {
                let parent = active(&stack);
                let v = parent
                    && match word.as_str() {
                        "ifdef" => defs.contains_key(first_ident(rest)),
                        "ifndef" => !defs.contains_key(first_ident(rest)),
                        _ => eval(rest, &defs).map_err(|e| err(&e))? != 0.0,
                    };
                stack.push((v, v, parent));
            }
            "elif" => {
                let top = stack.last_mut().ok_or_else(|| err("#elif sem #if"))?;
                if top.1 || !top.2 {
                    top.0 = false;
                } else {
                    let v = eval(rest, &defs).map_err(|e| err(&e))? != 0.0;
                    top.0 = v;
                    top.1 = v;
                }
            }
            "else" => {
                let top = stack.last_mut().ok_or_else(|| err("#else sem #if"))?;
                top.0 = !top.1 && top.2;
                top.1 = true;
            }
            "endif" => {
                stack.pop().ok_or_else(|| err("#endif sem #if"))?;
            }
            _ if !active(&stack) => {}
            "define" => {
                let name = first_ident(rest).to_string();
                let after = &rest[name.len()..];
                let m = if let Some(p) = after.strip_prefix('(') {
                    let close = p.find(')').ok_or_else(|| err("macro sem )"))?;
                    let params = p[..close].split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                    Macro { params: Some(params), body: p[close + 1..].trim().to_string() }
                } else {
                    Macro { params: None, body: after.trim().to_string() }
                };
                defs.insert(name, m);
                out.push_str(line.trim_start());
            }
            "undef" => {
                defs.remove(first_ident(rest));
                out.push_str(line.trim_start());
            }
            "error" => return Err(err(&format!("#error {rest}"))),
            "mc" => out.push_str(line.trim_start()),
            // Já tratados ou sem efeito no naga.
            "version" | "extension" | "pragma" | "line" | "include" | "" => {}
            other => return Err(err(&format!("diretiva desconhecida #{other}"))),
        }
        out.push('\n');
    }
    if !stack.is_empty() {
        return Err("#if sem #endif".into());
    }
    let simple = defs.into_iter().filter(|(_, m)| m.params.is_none()).map(|(k, m)| (k, m.body)).collect();
    Ok((out, simple))
}

fn first_ident(s: &str) -> &str {
    let s = s.trim_start();
    let end = s.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(s.len());
    &s[..end]
}

// ---- expressões do #if -------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Id(String),
    Op(&'static str),
}

const OPS: [&str; 24] = [
    "&&", "||", "==", "!=", "<=", ">=", "<<", ">>", "(", ")", "!", "~", "*", "/", "%", "+", "-", "<", ">", "&", "^", "|", "?", ":",
];

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let mut v = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    'outer: while i < b.len() {
        let c = b[i] as char;
        if c.is_whitespace() || c == ',' {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && i + 1 < b.len() && (b[i + 1] as char).is_ascii_digit()) {
            let st = i;
            while i < b.len() {
                let ch = b[i] as char;
                if ch.is_ascii_alphanumeric() || ch == '.' || ((ch == '+' || ch == '-') && matches!(b[i - 1], b'e' | b'E') && !s[st..].starts_with("0x")) {
                    i += 1;
                } else {
                    break;
                }
            }
            let t = s[st..i].trim_end_matches(['u', 'U', 'f', 'F', 'l', 'L']);
            let n = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                i64::from_str_radix(h, 16).map_err(|_| format!("número inválido {t}"))? as f64
            } else {
                t.parse::<f64>().map_err(|_| format!("número inválido {t}"))?
            };
            v.push(Tok::Num(n));
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let st = i;
            while i < b.len() && ((b[i] as char).is_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            v.push(Tok::Id(s[st..i].to_string()));
            continue;
        }
        for op in OPS {
            if s[i..].starts_with(op) {
                v.push(Tok::Op(op));
                i += op.len();
                continue 'outer;
            }
        }
        return Err(format!("caractere inesperado {c:?} no #if"));
    }
    Ok(v)
}

/// Expande macros (só as sem parâmetro; as com parâmetro valem 0 como no cpp sem chamada) e `defined`.
fn expand(toks: Vec<Tok>, defs: &HashMap<String, Macro>, depth: u32) -> Result<Vec<Tok>, String> {
    if depth > 64 {
        return Err("macro recursiva no #if".into());
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Id(id) if id == "defined" => {
                let (name, skip) = match (toks.get(i + 1), toks.get(i + 2)) {
                    (Some(Tok::Op("(")), Some(Tok::Id(n))) => (n.clone(), 4),
                    (Some(Tok::Id(n)), _) => (n.clone(), 2),
                    _ => return Err("defined sem nome".into()),
                };
                out.push(Tok::Num(if defs.contains_key(&name) { 1.0 } else { 0.0 }));
                i += skip;
            }
            Tok::Id(id) => {
                match defs.get(id) {
                    Some(Macro { params: None, body }) => {
                        let inner = if body.is_empty() { vec![Tok::Num(0.0)] } else { lex(body)? };
                        let mut sub = HashMap::new();
                        for (k, m) in defs {
                            if k != id {
                                sub.insert(k.clone(), m.clone());
                            }
                        }
                        out.push(Tok::Op("("));
                        out.extend(expand(inner, &sub, depth + 1)?);
                        out.push(Tok::Op(")"));
                    }
                    _ => out.push(Tok::Num(0.0)),
                }
                i += 1;
            }
            t => {
                out.push(t.clone());
                i += 1;
            }
        }
    }
    Ok(out)
}

pub(crate) fn eval_with(expr: &str, defs: &HashMap<String, String>) -> Result<f64, String> {
    let m = defs.iter().map(|(k, v)| (k.clone(), Macro { params: None, body: v.clone() })).collect();
    eval(expr, &m)
}

fn eval(expr: &str, defs: &HashMap<String, Macro>) -> Result<f64, String> {
    let toks = expand(lex(expr)?, defs, 0)?;
    let mut p = Parser { t: &toks, i: 0 };
    let v = p.ternary()?;
    if p.i != toks.len() {
        return Err(format!("sobrou expressão no #if: {expr}"));
    }
    Ok(v)
}

struct Parser<'a> {
    t: &'a [Tok],
    i: usize,
}

fn prec(op: &str) -> Option<u8> {
    Some(match op {
        "||" => 1,
        "&&" => 2,
        "|" => 3,
        "^" => 4,
        "&" => 5,
        "==" | "!=" => 6,
        "<" | ">" | "<=" | ">=" => 7,
        "<<" | ">>" => 8,
        "+" | "-" => 9,
        "*" | "/" | "%" => 10,
        _ => return None,
    })
}

impl Parser<'_> {
    fn ternary(&mut self) -> Result<f64, String> {
        let c = self.binary(0)?;
        if self.t.get(self.i) == Some(&Tok::Op("?")) {
            self.i += 1;
            let a = self.ternary()?;
            if self.t.get(self.i) != Some(&Tok::Op(":")) {
                return Err("? sem :".into());
            }
            self.i += 1;
            let b = self.ternary()?;
            return Ok(if c != 0.0 { a } else { b });
        }
        Ok(c)
    }

    fn binary(&mut self, min: u8) -> Result<f64, String> {
        let mut l = self.unary()?;
        while let Some(Tok::Op(op)) = self.t.get(self.i) {
            let Some(p) = prec(op) else { break };
            if p <= min {
                break;
            }
            self.i += 1;
            let r = self.binary(p)?;
            let b = |x: bool| if x { 1.0 } else { 0.0 };
            l = match *op {
                "||" => b(l != 0.0 || r != 0.0),
                "&&" => b(l != 0.0 && r != 0.0),
                "|" => ((l as i64) | (r as i64)) as f64,
                "^" => ((l as i64) ^ (r as i64)) as f64,
                "&" => ((l as i64) & (r as i64)) as f64,
                "==" => b(l == r),
                "!=" => b(l != r),
                "<" => b(l < r),
                ">" => b(l > r),
                "<=" => b(l <= r),
                ">=" => b(l >= r),
                "<<" => ((l as i64) << (r as i64)) as f64,
                ">>" => ((l as i64) >> (r as i64)) as f64,
                "+" => l + r,
                "-" => l - r,
                "*" => l * r,
                "/" => {
                    if r == 0.0 {
                        return Err("divisão por zero no #if".into());
                    }
                    if l.fract() == 0.0 && r.fract() == 0.0 { (l / r).trunc() } else { l / r }
                }
                "%" => l % r,
                _ => unreachable!(),
            };
        }
        Ok(l)
    }

    fn unary(&mut self) -> Result<f64, String> {
        match self.t.get(self.i).cloned() {
            Some(Tok::Op("!")) => {
                self.i += 1;
                Ok(if self.unary()? == 0.0 { 1.0 } else { 0.0 })
            }
            Some(Tok::Op("-")) => {
                self.i += 1;
                Ok(-self.unary()?)
            }
            Some(Tok::Op("+")) => {
                self.i += 1;
                self.unary()
            }
            Some(Tok::Op("~")) => {
                self.i += 1;
                Ok(!(self.unary()? as i64) as f64)
            }
            Some(Tok::Op("(")) => {
                self.i += 1;
                let v = self.ternary()?;
                if self.t.get(self.i) != Some(&Tok::Op(")")) {
                    return Err("falta ) no #if".into());
                }
                self.i += 1;
                Ok(v)
            }
            Some(Tok::Num(n)) => {
                self.i += 1;
                Ok(n)
            }
            t => Err(format!("token inesperado no #if: {t:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn condicionais_e_opcoes() {
        let src = "#define A 2\n#if A > 1 && !defined(B)\nsim\n#elif 1\nnao\n#else\nnao\n#endif\n#ifdef B\nnao\n#endif\n";
        let (out, _) = conditionals(&strip_comments(src), &[]).unwrap();
        assert!(out.contains("sim") && !out.contains("nao"), "{out}");
        let mut o = Options::new();
        o.insert("Q".into(), "3".into());
        o.insert("F".into(), "false".into());
        o.insert("T".into(), "true".into());
        assert_eq!(apply_option("#define Q 1 // [1 2 3]", &o), "#define Q 3 // [1 2 3]");
        assert_eq!(apply_option("#define F // liga", &o), "//#define F // liga");
        assert_eq!(apply_option("//#define T", &o), "#define T");
        assert_eq!(eval_with("(1 + 2) * 3 == 9 ? 4 : 5", &HashMap::new()).unwrap(), 4.0);
    }
}
