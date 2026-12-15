//! `shaders.properties`: uniforms e variáveis próprios do pack (`uniform.<tipo>.<nome> = <expr>`,
//! `variable.<tipo>.<nome> = <expr>`), com a linguagem de expressões do OptiFine (`CustomUniforms`).

use std::collections::HashMap;

use super::uniforms::UVal;

#[derive(Clone, Debug)]
enum Expr {
    Num(f32),
    Var(String),
    /// `gbufferProjection.1.1` (coluna.linha da matriz) ou `.x`/`.y`... de vetor.
    Member(Box<Expr>, Vec<String>),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

#[derive(Clone, Debug)]
pub struct Custom {
    pub name: String,
    /// `float`, `int`, `bool`, `vec2`, `vec3`, `vec4`.
    pub ty: String,
    /// Uniform (vai para o shader) ou só variável intermediária.
    pub uniform: bool,
    expr: Expr,
}

/// Lê as definições do `shaders.properties` já sem as condicionais (`pre::conditionals`).
pub fn parse_customs(src: &str) -> (Vec<Custom>, Vec<String>) {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for line in src.lines() {
        let line = line.trim();
        let (uniform, rest) = if let Some(r) = line.strip_prefix("uniform.") {
            (true, r)
        } else if let Some(r) = line.strip_prefix("variable.") {
            (false, r)
        } else {
            continue;
        };
        let Some((lhs, rhs)) = rest.split_once('=') else { continue };
        let Some((ty, name)) = lhs.trim().split_once('.') else { continue };
        match parse_expr(rhs.trim()) {
            Ok(expr) => out.push(Custom { name: name.trim().to_string(), ty: ty.to_string(), uniform, expr }),
            Err(e) => errors.push(format!("{}: {e}", name.trim())),
        }
    }
    (out, errors)
}

/// Junta as linhas continuadas com `\` (antes das condicionais).
pub fn join_continuations(src: &str) -> String {
    src.replace("\\\r\n", " ").replace("\\\n", " ")
}

// ---- parser ------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f32),
    Id(String),
    Op(&'static str),
}

const OPS: [&str; 19] = ["&&", "||", "==", "!=", "<=", ">=", "(", ")", ",", "!", "*", "/", "%", "+", "-", "<", ">", ".", "?"];

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let b = s.as_bytes();
    let mut v = Vec::new();
    let mut i = 0;
    'outer: while i < b.len() {
        let c = b[i] as char;
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        // Número (o `.` depois de um identificador é acesso a membro, tratado no parser).
        let after_member = matches!(v.last(), Some(Tok::Op(".")));
        if c.is_ascii_digit() || (c == '.' && i + 1 < b.len() && (b[i + 1] as char).is_ascii_digit() && !matches!(v.last(), Some(Tok::Id(_)) | Some(Tok::Op(")")))) {
            let st = i;
            while i < b.len() && ((b[i] as char).is_ascii_digit() || (b[i] == b'.' && !after_member) || b[i] == b'e' || ((b[i] == b'-' || b[i] == b'+') && matches!(b[i - 1], b'e'))) {
                i += 1;
            }
            let t = &s[st..i];
            if after_member {
                v.push(Tok::Id(t.to_string()));
            } else {
                v.push(Tok::Num(t.trim_end_matches('f').parse().map_err(|_| format!("número {t}"))?));
            }
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let st = i;
            while i < b.len() && ((b[i] as char).is_ascii_alphanumeric() || b[i] == b'_') {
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
        return Err(format!("caractere {c:?}"));
    }
    Ok(v)
}

fn parse_expr(s: &str) -> Result<Expr, String> {
    let t = lex(s)?;
    let mut p = P { t: &t, i: 0 };
    let e = p.bin(0)?;
    if p.i != t.len() {
        return Err(format!("sobrou: {:?}", &t[p.i..]));
    }
    Ok(e)
}

struct P<'a> {
    t: &'a [Tok],
    i: usize,
}

fn prec(op: &str) -> Option<u8> {
    Some(match op {
        "||" => 1,
        "&&" => 2,
        "==" | "!=" => 3,
        "<" | ">" | "<=" | ">=" => 4,
        "+" | "-" => 5,
        "*" | "/" | "%" => 6,
        _ => return None,
    })
}

impl P<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }

    fn eat(&mut self, op: &str) -> bool {
        if matches!(self.peek(), Some(Tok::Op(o)) if *o == op) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn bin(&mut self, min: u8) -> Result<Expr, String> {
        let mut l = self.unary()?;
        while let Some(Tok::Op(op)) = self.peek() {
            let op: &'static str = op;
            let Some(p) = prec(op) else { break };
            if p <= min {
                break;
            }
            self.i += 1;
            let r = self.bin(p)?;
            l = Expr::Bin(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat("-") {
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        if self.eat("+") {
            return self.unary();
        }
        if self.eat("!") {
            return Ok(Expr::Not(Box::new(self.unary()?)));
        }
        let mut e = self.primary()?;
        // Acesso a membro: `.x`, `.1.1`.
        let mut path = Vec::new();
        while self.eat(".") {
            match self.peek().cloned() {
                Some(Tok::Id(s)) => {
                    self.i += 1;
                    path.push(s);
                }
                Some(Tok::Num(n)) => {
                    self.i += 1;
                    path.push(format!("{}", n as i32));
                }
                t => return Err(format!("membro inválido {t:?}")),
            }
        }
        if !path.is_empty() {
            e = Expr::Member(Box::new(e), path);
        }
        Ok(e)
    }

    fn primary(&mut self) -> Result<Expr, String> {
        match self.peek().cloned() {
            Some(Tok::Num(n)) => {
                self.i += 1;
                Ok(Expr::Num(n))
            }
            Some(Tok::Op("(")) => {
                self.i += 1;
                let e = self.bin(0)?;
                if !self.eat(")") {
                    return Err("falta )".into());
                }
                Ok(e)
            }
            Some(Tok::Id(id)) => {
                self.i += 1;
                if self.eat("(") {
                    let mut args = Vec::new();
                    if !self.eat(")") {
                        loop {
                            args.push(self.bin(0)?);
                            if self.eat(")") {
                                break;
                            }
                            if !self.eat(",") {
                                return Err(format!("{id}: falta , ou )"));
                            }
                        }
                    }
                    return Ok(Expr::Call(id, args));
                }
                Ok(match id.as_str() {
                    "true" => Expr::Num(1.0),
                    "false" => Expr::Num(0.0),
                    "pi" => Expr::Num(std::f32::consts::PI),
                    _ => Expr::Var(id),
                })
            }
            t => Err(format!("token inesperado {t:?}")),
        }
    }
}

// ---- avaliação ---------------------------------------------------------------------------------

/// Valor da expressão: escalar, vetor ou matriz (colunas).
#[derive(Clone, Debug)]
pub enum V {
    S(f32),
    Vec(Vec<f32>),
    Mat([[f32; 4]; 4]),
}

impl V {
    fn s(&self) -> f32 {
        match self {
            V::S(x) => *x,
            V::Vec(v) => v.first().copied().unwrap_or(0.0),
            V::Mat(m) => m[0][0],
        }
    }

    pub fn from_uval(u: UVal) -> V {
        match u {
            UVal::F(x) => V::S(x),
            UVal::I(x) => V::S(x as f32),
            UVal::V2(a) => V::Vec(a.to_vec()),
            UVal::V3(a) => V::Vec(a.to_vec()),
            UVal::V4(a) => V::Vec(a.to_vec()),
            UVal::IV2(a) => V::Vec(a.iter().map(|&x| x as f32).collect()),
            UVal::M3(m) => V::Mat(glam::Mat4::from_mat3(m).to_cols_array_2d()),
            UVal::M4(m) => V::Mat(m.to_cols_array_2d()),
        }
    }

    pub fn to_uval(&self, ty: &str) -> UVal {
        let comp = |k: usize| match self {
            V::S(x) => *x,
            V::Vec(v) => v.get(k).copied().unwrap_or(0.0),
            V::Mat(m) => m[0][k],
        };
        match ty {
            "int" | "bool" => UVal::I(self.s() as i32),
            "vec2" => UVal::V2([comp(0), comp(1)]),
            "vec3" => UVal::V3([comp(0), comp(1), comp(2)]),
            "vec4" => UVal::V4([comp(0), comp(1), comp(2), comp(3)]),
            _ => UVal::F(self.s()),
        }
    }
}

fn map2(a: &V, b: &V, f: impl Fn(f32, f32) -> f32) -> V {
    match (a, b) {
        (V::Vec(x), V::Vec(y)) => V::Vec(x.iter().zip(y).map(|(p, q)| f(*p, *q)).collect()),
        (V::Vec(x), s) => V::Vec(x.iter().map(|p| f(*p, s.s())).collect()),
        (s, V::Vec(y)) => V::Vec(y.iter().map(|q| f(s.s(), *q)).collect()),
        _ => V::S(f(a.s(), b.s())),
    }
}

fn map1(a: &V, f: impl Fn(f32) -> f32) -> V {
    match a {
        V::Vec(x) => V::Vec(x.iter().map(|p| f(*p)).collect()),
        _ => V::S(f(a.s())),
    }
}

fn b(x: bool) -> V {
    V::S(if x { 1.0 } else { 0.0 })
}

/// Avalia com `lookup` para nomes (uniforms do jogo e variáveis já calculadas).
fn eval(e: &Expr, lookup: &dyn Fn(&str) -> Option<V>) -> V {
    match e {
        Expr::Num(n) => V::S(*n),
        Expr::Var(n) => lookup(n).unwrap_or(V::S(0.0)),
        Expr::Neg(x) => map1(&eval(x, lookup), |v| -v),
        Expr::Not(x) => b(eval(x, lookup).s() == 0.0),
        Expr::Member(x, path) => {
            let v = eval(x, lookup);
            let idx = |s: &str| -> usize {
                match s {
                    "x" | "r" | "s" | "0" => 0,
                    "y" | "g" | "t" | "1" => 1,
                    "z" | "b" | "p" | "2" => 2,
                    _ => 3,
                }
            };
            match (&v, path.as_slice()) {
                (V::Mat(m), [c, r]) => V::S(m[idx(c)][idx(r)]),
                (V::Mat(m), [c]) => V::Vec(m[idx(c)].to_vec()),
                (V::Vec(xs), [c]) => V::S(xs.get(idx(c)).copied().unwrap_or(0.0)),
                _ => V::S(v.s()),
            }
        }
        Expr::Bin(op, l, r) => {
            let (a, c) = (eval(l, lookup), eval(r, lookup));
            match *op {
                "+" => map2(&a, &c, |x, y| x + y),
                "-" => map2(&a, &c, |x, y| x - y),
                "*" => map2(&a, &c, |x, y| x * y),
                "/" => map2(&a, &c, |x, y| if y == 0.0 { 0.0 } else { x / y }),
                "%" => map2(&a, &c, |x, y| if y == 0.0 { 0.0 } else { x % y }),
                "<" => b(a.s() < c.s()),
                ">" => b(a.s() > c.s()),
                "<=" => b(a.s() <= c.s()),
                ">=" => b(a.s() >= c.s()),
                "==" => b(a.s() == c.s()),
                "!=" => b(a.s() != c.s()),
                "&&" => b(a.s() != 0.0 && c.s() != 0.0),
                _ => b(a.s() != 0.0 || c.s() != 0.0),
            }
        }
        Expr::Call(f, args) => {
            let a: Vec<V> = if f == "if" { Vec::new() } else { args.iter().map(|x| eval(x, lookup)).collect() };
            let s = |k: usize| a.get(k).map_or(0.0, |v| v.s());
            match f.as_str() {
                // if(c1, v1, c2, v2, ..., senão): avaliação preguiçosa.
                "if" => {
                    let mut k = 0;
                    while k + 1 < args.len() {
                        if eval(&args[k], lookup).s() != 0.0 {
                            return eval(&args[k + 1], lookup);
                        }
                        k += 2;
                    }
                    args.get(k).map_or(V::S(0.0), |x| eval(x, lookup))
                }
                "vec2" | "vec3" | "vec4" => {
                    let n = (f.as_bytes()[3] - b'0') as usize;
                    let mut comps: Vec<f32> = a.iter().flat_map(|v| match v {
                        V::Vec(x) => x.clone(),
                        o => vec![o.s()],
                    }).collect();
                    if comps.len() == 1 {
                        comps = vec![comps[0]; n];
                    }
                    comps.resize(n, 0.0);
                    V::Vec(comps)
                }
                "sin" => map1(&a[0], f32::sin),
                "cos" => map1(&a[0], f32::cos),
                "asin" => map1(&a[0], f32::asin),
                "acos" => map1(&a[0], f32::acos),
                "tan" => map1(&a[0], f32::tan),
                "atan" => map1(&a[0], f32::atan),
                "atan2" => V::S(s(0).atan2(s(1))),
                "torad" => map1(&a[0], f32::to_radians),
                "todeg" => map1(&a[0], f32::to_degrees),
                "abs" => map1(&a[0], f32::abs),
                "floor" => map1(&a[0], f32::floor),
                "ceil" => map1(&a[0], f32::ceil),
                "round" => map1(&a[0], f32::round),
                "frac" => map1(&a[0], f32::fract),
                "signum" => map1(&a[0], f32::signum),
                "sqrt" => map1(&a[0], f32::sqrt),
                "exp" => map1(&a[0], f32::exp),
                "log" => map1(&a[0], f32::ln),
                "exp2" => map1(&a[0], f32::exp2),
                "log2" => map1(&a[0], f32::log2),
                "pow" => map2(&a[0], &a[1], f32::powf),
                "fmod" => map2(&a[0], &a[1], |x, y| if y == 0.0 { 0.0 } else { x.rem_euclid(y) }),
                "min" => a.iter().skip(1).fold(a[0].clone(), |m, v| map2(&m, v, f32::min)),
                "max" => a.iter().skip(1).fold(a[0].clone(), |m, v| map2(&m, v, f32::max)),
                "clamp" => map2(&map2(&a[0], &a[1], f32::max), &a[2], f32::min),
                "lerp" | "mix" => V::S(s(0) + (s(1) - s(0)) * s(2)),
                "between" => b(s(0) >= s(1) && s(0) <= s(2)),
                "equals" => b((s(0) - s(1)).abs() <= s(2)),
                "in" => b(a.iter().skip(1).any(|v| v.s() == s(0))),
                // smooth([id,] valor, subida, descida): sem o estado da suavização, vale o próprio valor.
                "smooth" => V::S(if a.len() >= 4 { s(1) } else { s(0) }),
                "random" => V::S(0.5),
                "length" => V::S(match &a[0] {
                    V::Vec(x) => x.iter().map(|v| v * v).sum::<f32>().sqrt(),
                    o => o.s().abs(),
                }),
                _ => V::S(0.0),
            }
        }
    }
}

/// Calcula todos em ordem; devolve só os `uniform.` (as variáveis ficam no caminho).
pub fn evaluate(customs: &[Custom], builtin: &dyn Fn(&str) -> Option<UVal>) -> HashMap<String, UVal> {
    let mut vars: HashMap<String, V> = HashMap::new();
    let mut out = HashMap::new();
    for c in customs {
        let v = {
            let lookup = |n: &str| vars.get(n).cloned().or_else(|| builtin(n).map(V::from_uval));
            eval(&c.expr, &lookup)
        };
        if c.uniform {
            out.insert(c.name.clone(), v.to_uval(&c.ty));
        }
        vars.insert(c.name.clone(), v);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressoes_do_makeup() {
        let src = "uniform.float.pixelSizeX = 1.0 / viewWidth\nvariable.float.hour = worldTime * 0.001\nuniform.float.dayMoment = hour * 0.04166666666666667\n\
                   uniform.float.mix = if(worldTime >= 0 && worldTime < 12485, 1.0, worldTime > 20000, 0.5, 0.0)\n\
                   uniform.int.frameMod = fmod(frameCounter, 16)\nuniform.float.fovY = gbufferProjection.1.1\nuniform.vec2.o = vec2(-0.5, 1)";
        let (c, e) = parse_customs(src);
        assert!(e.is_empty(), "{e:?}");
        let m = glam::Mat4::from_cols_array_2d(&[[1.0, 0.0, 0.0, 0.0], [0.0, 2.5, 0.0, 0.0], [0.0; 4], [0.0; 4]]);
        let r = evaluate(&c, &|n| match n {
            "viewWidth" => Some(UVal::F(800.0)),
            "worldTime" => Some(UVal::I(6000)),
            "frameCounter" => Some(UVal::I(35)),
            "gbufferProjection" => Some(UVal::M4(m)),
            _ => None,
        });
        let f = |k: &str| match r[k] {
            UVal::F(x) => x,
            UVal::I(x) => x as f32,
            _ => f32::NAN,
        };
        assert!((f("pixelSizeX") - 1.0 / 800.0).abs() < 1e-7);
        assert!((f("dayMoment") - 0.25).abs() < 1e-5);
        assert_eq!(f("mix"), 1.0);
        assert_eq!(f("frameMod"), 3.0);
        assert_eq!(f("fovY"), 2.5);
        assert!(matches!(r["o"], UVal::V2([-0.5, 1.0])));
        assert!(!r.contains_key("hour"));
    }
}
