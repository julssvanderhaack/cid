//! Los cálculos de los formularios PDF, sin un motor de JavaScript entero:
//! las funciones de Acrobat que usan casi todos (AFSimple_Calculate para
//! sumar, multiplicar o la media; AFNumber_Format y AFPercent_Format para
//! enseñar los números; AFNumber_Keystroke para que solo se escriban
//! números) y un intérprete pequeño para los guiones sencillos de siempre:
//!
//! ```js
//! var a = this.getField("Cantidad").value;
//! event.value = a * AFMakeNumber(getField("Precio").value);
//! ```
//!
//! Lo que no entiende (un `if`, una función propia…) no lo toca: el campo
//! se queda como estaba.

use crate::pdfdoc::Field;
use std::collections::HashMap;

/// Un número escrito como sea: «1.234,56», «1,234.56», «12,5», «7 €».
pub fn number(s: &str) -> Option<f64> {
    let t: String = s.chars().filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+' | 'e' | 'E')).collect();
    let t = t.trim_matches(|c: char| c == 'e' || c == 'E');
    if t.is_empty() || !t.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let neg = s.trim_start().starts_with('-') || (s.trim_start().starts_with('(') && s.trim_end().ends_with(')'));
    let t = t.trim_start_matches(['-', '+']);
    let (dot, comma) = (t.rfind('.'), t.rfind(','));
    let normal = match (dot, comma) {
        // Las dos: la última es la de los decimales.
        (Some(d), Some(c)) if c > d => t.replace('.', "").replace(',', "."),
        (Some(_), Some(_)) => t.replace(',', ""),
        // Solo comas: decimales, salvo que sean miles («1,234,567»).
        (None, Some(_)) if t.matches(',').count() > 1 => t.replace(',', ""),
        (None, Some(_)) => t.replace(',', "."),
        (Some(_), None) if t.matches('.').count() > 1 => t.replace('.', ""),
        _ => t.to_string(),
    };
    let v: f64 = normal.parse().ok()?;
    Some(if neg { -v } else { v })
}

/// Un número como lo escribe JavaScript (sin «.0» en los enteros).
fn js_num(v: f64) -> String {
    if v.is_nan() || v.is_infinite() {
        return String::new();
    }
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    let s = format!("{v}");
    // Los restos de la coma flotante (0.1 + 0.2): como mucho 10 decimales.
    if s.len() > 17 {
        let r = format!("{v:.10}");
        return r.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    s
}

/// Los argumentos de una llamada `nombre(...)` en un guion, como texto.
fn call_args(script: &str, name: &str) -> Option<Vec<String>> {
    let at = script.find(&format!("{name}("))? + name.len() + 1;
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0;
    for c in script[at..].chars() {
        match (quote, c) {
            (Some(q), c) if c == q => {
                quote = None;
                cur.push(c);
            }
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                cur.push(c);
            }
            (None, '(') => {
                depth += 1;
                cur.push(c);
            }
            (None, ')') if depth == 0 => {
                if !cur.trim().is_empty() {
                    args.push(cur.trim().to_string());
                }
                return Some(args);
            }
            (None, ')') => {
                depth -= 1;
                cur.push(c);
            }
            (None, ',') if depth == 0 => args.push(std::mem::take(&mut cur).trim().to_string()),
            (None, c) => cur.push(c),
        }
    }
    None
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches(|c| c == '"' || c == '\'').to_string()
}

/// Un número con sus decimales y su separador de miles, como en Acrobat:
/// `sep` 0 «1,234.56», 1 «1234.56», 2 «1.234,56», 3 «1234,56», 4 «1'234.56».
pub fn format_number(v: f64, dec: usize, sep: u8) -> String {
    // Redondeo hacia arriba en los medios (como toFixed), no al par.
    let k = 10f64.powi(dec as i32);
    let s = format!("{:.*}", dec, (v.abs() * k + 1e-9).round() / k);
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let (thousands, point) = match sep {
        1 => ("", "."),
        2 => (".", ","),
        3 => ("", ","),
        4 => ("'", "."),
        _ => (",", "."),
    };
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push_str(thousands);
        }
        grouped.push(c);
    }
    if !frac.is_empty() {
        grouped.push_str(point);
        grouped.push_str(frac);
    }
    grouped
}

/// Lo que se enseña de un campo: su valor con el formato que pide el PDF.
pub fn shown(f: &Field) -> String {
    let Some(script) = f.format.as_deref() else { return f.value.clone() };
    let Some(v) = number(&f.value) else { return f.value.clone() };
    if let Some(a) = call_args(script, "AFNumber_Format") {
        let dec = a.first().and_then(|x| x.parse::<usize>().ok()).unwrap_or(2).min(10);
        let sep = a.get(1).and_then(|x| x.parse::<u8>().ok()).unwrap_or(0);
        let neg = a.get(2).and_then(|x| x.parse::<u8>().ok()).unwrap_or(0);
        let cur = a.get(4).map(|x| unquote(x)).unwrap_or_default();
        let prepend = a.get(5).is_some_and(|x| x.trim() == "true" || x.trim() == "1");
        let mut s = format_number(v, dec, sep);
        if !cur.is_empty() {
            s = if prepend { format!("{cur}{s}") } else { format!("{s}{cur}") };
        }
        let negative = v < 0.0 && format_number(v, dec, sep).chars().any(|c| c.is_ascii_digit() && c != '0');
        if negative {
            s = if neg >= 2 { format!("({s})") } else { format!("-{s}") };
        }
        return s;
    }
    if let Some(a) = call_args(script, "AFPercent_Format") {
        let dec = a.first().and_then(|x| x.parse::<usize>().ok()).unwrap_or(0).min(10);
        let sep = a.get(1).and_then(|x| x.parse::<u8>().ok()).unwrap_or(0);
        let s = format_number(v * 100.0, dec, sep);
        return format!("{}{s}%", if v < 0.0 { "-" } else { "" });
    }
    f.value.clone()
}

/// Lo que se deja escribir en un campo (en uno de números, solo números).
pub fn filter_keys(f: &Field, v: String) -> String {
    match f.keystroke.as_deref() {
        Some(k) if k.contains("AFNumber_Keystroke") || k.contains("AFPercent_Keystroke") => {
            v.chars().filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | ' ')).collect()
        }
        _ => v,
    }
}

/// Vuelve a calcular los campos que se calculan, en su orden. Devuelve los
/// que han cambiado.
pub fn recalc(fields: &mut [Field], order: &[lopdf::ObjectId]) -> Vec<usize> {
    let mut list: Vec<usize> = order.iter().filter_map(|id| fields.iter().position(|f| f.id == *id)).filter(|i| fields[*i].calc.is_some()).collect();
    for (i, f) in fields.iter().enumerate() {
        if f.calc.is_some() && !list.contains(&i) {
            list.push(i);
        }
    }
    let mut changed = Vec::new();
    for i in list {
        let Some(script) = fields[i].calc.clone() else { continue };
        let Some(v) = run(&script, fields, i) else { continue };
        if v != fields[i].value {
            fields[i].value = v;
            changed.push(i);
        }
    }
    changed
}

/// Ejecuta un guion de cálculo del campo `me`: el nuevo valor, o nada si
/// no lo entiende.
pub fn run(script: &str, fields: &[Field], me: usize) -> Option<String> {
    let toks = lex(script)?;
    let mut it = Interp { toks, i: 0, fields, vars: HashMap::new(), event: V::Str(fields.get(me)?.value.clone()), set: false };
    it.program()?;
    if !it.set {
        return None;
    }
    Some(match &it.event {
        V::Num(n) => js_num(*n),
        V::Str(s) => s.clone(),
        V::Bool(b) => b.to_string(),
        _ => String::new(),
    })
}

// ---- el intérprete ------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum T {
    Num(f64),
    Str(String),
    Id(String),
    Op(&'static str),
}

const OPS: &[&str] = &[
    "===", "!==", "==", "!=", "<=", ">=", "&&", "||", "+=", "-=", "*=", "/=", "+", "-", "*", "/", "%", "(", ")", "[", "]", "{", "}", ",", ";", "=", ".", "?",
    ":", "<", ">", "!",
];

fn lex(s: &str) -> Option<Vec<T>> {
    let b: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && b.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                i += 1;
            }
            i += 2;
        } else if c.is_ascii_digit() || (c == '.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let st = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == '.' || ((b[i] == 'e' || b[i] == 'E') && i > st)) {
                i += 1;
            }
            out.push(T::Num(b[st..i].iter().collect::<String>().parse().ok()?));
        } else if c == '"' || c == '\'' {
            i += 1;
            let mut s = String::new();
            while i < b.len() && b[i] != c {
                if b[i] == '\\' && i + 1 < b.len() {
                    i += 1;
                    s.push(match b[i] {
                        'n' => '\n',
                        't' => '\t',
                        o => o,
                    });
                } else {
                    s.push(b[i]);
                }
                i += 1;
            }
            i += 1;
            out.push(T::Str(s));
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let st = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_' || b[i] == '$') {
                i += 1;
            }
            out.push(T::Id(b[st..i].iter().collect()));
        } else {
            let rest: String = b[i..(i + 3).min(b.len())].iter().collect();
            let op = OPS.iter().find(|o| rest.starts_with(**o))?;
            i += op.chars().count();
            out.push(T::Op(op));
        }
    }
    Some(out)
}

#[derive(Clone, Debug)]
enum V {
    Num(f64),
    Str(String),
    Bool(bool),
    Arr(Vec<V>),
    /// Un campo del formulario, por su nombre.
    Field(String),
    /// `this`, `event`, `Math`, `util`, o un método sin llamar.
    Obj(String),
    Undef,
}

impl V {
    fn num(&self) -> f64 {
        match self {
            V::Num(n) => *n,
            V::Str(s) if s.trim().is_empty() => 0.0,
            V::Str(s) => number(s).unwrap_or(f64::NAN),
            V::Bool(b) => *b as u8 as f64,
            _ => f64::NAN,
        }
    }
    fn string(&self) -> String {
        match self {
            V::Num(n) => js_num(*n),
            V::Str(s) => s.clone(),
            V::Bool(b) => b.to_string(),
            V::Arr(a) => a.iter().map(V::string).collect::<Vec<_>>().join(","),
            _ => String::new(),
        }
    }
    fn truthy(&self) -> bool {
        match self {
            V::Num(n) => *n != 0.0 && !n.is_nan(),
            V::Str(s) => !s.is_empty(),
            V::Bool(b) => *b,
            V::Undef => false,
            _ => true,
        }
    }
}

struct Interp<'a> {
    toks: Vec<T>,
    i: usize,
    fields: &'a [Field],
    vars: HashMap<String, V>,
    event: V,
    /// Se ha dado valor a `event.value`.
    set: bool,
}

impl Interp<'_> {
    fn peek(&self) -> Option<&T> {
        self.toks.get(self.i)
    }
    fn eat(&mut self, op: &str) -> bool {
        if self.peek() == Some(&T::Op(OPS.iter().find(|o| **o == op).copied().unwrap_or(""))) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, op: &str) -> Option<()> {
        self.eat(op).then_some(())
    }

    /// Los valores de un campo (y de sus hijos, si es un grupo «precio» de «precio.0»…).
    fn field_values(&self, name: &str) -> Vec<&Field> {
        let exact: Vec<&Field> = self.fields.iter().filter(|f| f.name == name).collect();
        if !exact.is_empty() {
            return exact;
        }
        let pre = format!("{name}.");
        self.fields.iter().filter(|f| f.name.starts_with(&pre)).collect()
    }

    fn field_value(&self, name: &str) -> V {
        let Some(f) = self.field_values(name).into_iter().next() else { return V::Undef };
        // Como en Acrobat: si parece un número, es un número.
        match f.value.trim() {
            "" => V::Str(String::new()),
            v => match v.parse::<f64>() {
                Ok(n) => V::Num(n),
                Err(_) => V::Str(f.value.clone()),
            },
        }
    }

    fn program(&mut self) -> Option<()> {
        while self.peek().is_some() {
            if self.eat(";") {
                continue;
            }
            self.statement()?;
        }
        Some(())
    }

    fn statement(&mut self) -> Option<()> {
        if let Some(T::Id(k)) = self.peek() {
            match k.as_str() {
                "var" | "let" | "const" => {
                    self.i += 1;
                    loop {
                        let Some(T::Id(name)) = self.peek().cloned() else { return None };
                        self.i += 1;
                        let v = if self.eat("=") { self.expr()? } else { V::Undef };
                        self.vars.insert(name, v);
                        if !self.eat(",") {
                            break;
                        }
                    }
                    self.eat(";");
                    return Some(());
                }
                "if" | "for" | "while" | "function" | "switch" | "try" | "do" | "return" | "else" => return None,
                _ => {}
            }
        }
        // ¿Una asignación? event.value = …, x = …, x += …
        let save = self.i;
        if let Some(target) = self.target() {
            for op in ["=", "+=", "-=", "*=", "/="] {
                if self.eat(op) {
                    let v = self.expr()?;
                    let old = match &target {
                        Target::Event => self.event.clone(),
                        Target::Var(n) => self.vars.get(n).cloned().unwrap_or(V::Undef),
                    };
                    let v = match op {
                        "+=" => add(&old, &v),
                        "-=" => V::Num(old.num() - v.num()),
                        "*=" => V::Num(old.num() * v.num()),
                        "/=" => V::Num(old.num() / v.num()),
                        _ => v,
                    };
                    match target {
                        Target::Event => {
                            self.event = v;
                            self.set = true;
                        }
                        Target::Var(n) => {
                            self.vars.insert(n, v);
                        }
                    }
                    self.eat(";");
                    return Some(());
                }
            }
        }
        self.i = save;
        self.expr()?;
        self.eat(";");
        Some(())
    }

    /// Lo de la izquierda de una asignación (si lo es).
    fn target(&mut self) -> Option<Target> {
        let Some(T::Id(n)) = self.peek().cloned() else { return None };
        self.i += 1;
        if n == "event" {
            if self.eat(".") && self.peek() == Some(&T::Id("value".into())) {
                self.i += 1;
                return Some(Target::Event);
            }
            return None;
        }
        Some(Target::Var(n))
    }

    fn expr(&mut self) -> Option<V> {
        let c = self.or()?;
        if self.eat("?") {
            let a = self.expr()?;
            self.expect(":")?;
            let b = self.expr()?;
            return Some(if c.truthy() { a } else { b });
        }
        Some(c)
    }
    fn or(&mut self) -> Option<V> {
        let mut a = self.and()?;
        while self.eat("||") {
            let b = self.and()?;
            a = if a.truthy() { a } else { b };
        }
        Some(a)
    }
    fn and(&mut self) -> Option<V> {
        let mut a = self.cmp()?;
        while self.eat("&&") {
            let b = self.cmp()?;
            a = if a.truthy() { b } else { a };
        }
        Some(a)
    }
    fn cmp(&mut self) -> Option<V> {
        let a = self.add()?;
        for op in ["===", "!==", "==", "!=", "<=", ">=", "<", ">"] {
            if self.eat(op) {
                let b = self.add()?;
                let eq = match (&a, &b) {
                    (V::Str(x), V::Str(y)) => x == y,
                    _ => a.num() == b.num(),
                };
                return Some(V::Bool(match op {
                    "===" | "==" => eq,
                    "!==" | "!=" => !eq,
                    "<=" => a.num() <= b.num(),
                    ">=" => a.num() >= b.num(),
                    "<" => a.num() < b.num(),
                    _ => a.num() > b.num(),
                }));
            }
        }
        Some(a)
    }
    fn add(&mut self) -> Option<V> {
        let mut a = self.mul()?;
        loop {
            if self.eat("+") {
                let b = self.mul()?;
                a = add(&a, &b);
            } else if self.eat("-") {
                let b = self.mul()?;
                a = V::Num(a.num() - b.num());
            } else {
                return Some(a);
            }
        }
    }
    fn mul(&mut self) -> Option<V> {
        let mut a = self.unary()?;
        loop {
            if self.eat("*") {
                a = V::Num(a.num() * self.unary()?.num());
            } else if self.eat("/") {
                a = V::Num(a.num() / self.unary()?.num());
            } else if self.eat("%") {
                a = V::Num(a.num() % self.unary()?.num());
            } else {
                return Some(a);
            }
        }
    }
    fn unary(&mut self) -> Option<V> {
        if self.eat("-") {
            return Some(V::Num(-self.unary()?.num()));
        }
        if self.eat("+") {
            return Some(V::Num(self.unary()?.num()));
        }
        if self.eat("!") {
            return Some(V::Bool(!self.unary()?.truthy()));
        }
        self.postfix()
    }

    fn args(&mut self, close: &str) -> Option<Vec<V>> {
        let mut out = Vec::new();
        if self.eat(close) {
            return Some(out);
        }
        loop {
            out.push(self.expr()?);
            if self.eat(close) {
                return Some(out);
            }
            self.expect(",")?;
        }
    }

    fn postfix(&mut self) -> Option<V> {
        let mut v = self.primary()?;
        loop {
            if self.eat(".") {
                let Some(T::Id(m)) = self.peek().cloned() else { return None };
                self.i += 1;
                v = match (&v, m.as_str()) {
                    (V::Field(n), "value") => self.field_value(n),
                    (V::Field(n), "valueAsString") => V::Str(self.field_values(n).first().map(|f| f.value.clone()).unwrap_or_default()),
                    (V::Obj(o), "value") if o == "event" => self.event.clone(),
                    (V::Str(s), "length") => V::Num(s.chars().count() as f64),
                    (V::Arr(a), "length") => V::Num(a.len() as f64),
                    (V::Obj(o), _) => V::Obj(format!("{o}.{m}")),
                    (V::Num(_) | V::Str(_), "toFixed" | "toString") => V::Arr(vec![V::Obj(format!(".{m}")), v.clone()]),
                    _ => return None,
                };
            } else if self.eat("(") {
                let args = self.args(")")?;
                v = self.call(&v, args)?;
            } else if self.eat("[") {
                let k = self.expr()?;
                self.expect("]")?;
                v = match v {
                    V::Arr(a) => a.get(k.num() as usize).cloned().unwrap_or(V::Undef),
                    _ => V::Undef,
                };
            } else {
                return Some(v);
            }
        }
    }

    fn primary(&mut self) -> Option<V> {
        match self.peek().cloned()? {
            T::Num(n) => {
                self.i += 1;
                Some(V::Num(n))
            }
            T::Str(s) => {
                self.i += 1;
                Some(V::Str(s))
            }
            T::Op("(") => {
                self.i += 1;
                let v = self.expr()?;
                self.expect(")")?;
                Some(v)
            }
            T::Op("[") => {
                self.i += 1;
                Some(V::Arr(self.args("]")?))
            }
            T::Id(id) => {
                self.i += 1;
                match id.as_str() {
                    "new" => {
                        let Some(T::Id(c)) = self.peek().cloned() else { return None };
                        self.i += 1;
                        if c != "Array" {
                            return None;
                        }
                        self.expect("(")?;
                        Some(V::Arr(self.args(")")?))
                    }
                    "true" => Some(V::Bool(true)),
                    "false" => Some(V::Bool(false)),
                    "null" | "undefined" => Some(V::Undef),
                    "this" | "event" | "Math" | "util" | "getField" | "AFMakeNumber" | "Number" | "parseFloat" | "parseInt" | "String" | "isNaN"
                    | "AFSimple_Calculate" => Some(V::Obj(id)),
                    _ => Some(self.vars.get(&id).cloned().unwrap_or(V::Undef)),
                }
            }
            _ => None,
        }
    }

    fn call(&mut self, f: &V, args: Vec<V>) -> Option<V> {
        let a0 = args.first().cloned().unwrap_or(V::Undef);
        if let V::Arr(pair) = f {
            // (x).toFixed(n)
            if let (Some(V::Obj(m)), Some(x)) = (pair.first(), pair.get(1)) {
                return Some(match m.as_str() {
                    ".toFixed" => V::Str(format!("{:.*}", a0.num().max(0.0) as usize, x.num())),
                    _ => V::Str(x.string()),
                });
            }
        }
        let V::Obj(name) = f else { return None };
        Some(match name.as_str() {
            "getField" | "this.getField" => V::Field(a0.string()),
            "AFMakeNumber" | "Number" | "parseFloat" => {
                let n = match &a0 {
                    V::Num(n) => Some(*n),
                    V::Str(s) if s.trim().is_empty() && name == "AFMakeNumber" => None,
                    V::Str(s) if s.trim().is_empty() => Some(0.0),
                    other => number(&other.string()),
                };
                match n {
                    Some(n) => V::Num(n),
                    None if name == "AFMakeNumber" => V::Undef,
                    None => V::Num(f64::NAN),
                }
            }
            "parseInt" => V::Num(a0.num().trunc()),
            "String" => V::Str(a0.string()),
            "isNaN" => V::Bool(a0.num().is_nan()),
            "Math.round" => V::Num(a0.num().round()),
            "Math.floor" => V::Num(a0.num().floor()),
            "Math.ceil" => V::Num(a0.num().ceil()),
            "Math.abs" => V::Num(a0.num().abs()),
            "Math.sqrt" => V::Num(a0.num().sqrt()),
            "Math.pow" => V::Num(a0.num().powf(args.get(1).map(V::num).unwrap_or(1.0))),
            "Math.min" => V::Num(args.iter().map(V::num).fold(f64::INFINITY, f64::min)),
            "Math.max" => V::Num(args.iter().map(V::num).fold(f64::NEG_INFINITY, f64::max)),
            "AFSimple_Calculate" => {
                let op = a0.string().to_uppercase();
                let names: Vec<String> = match args.get(1) {
                    Some(V::Arr(a)) => a.iter().map(V::string).collect(),
                    Some(v) => v.string().split(',').map(|s| s.trim().to_string()).collect(),
                    None => Vec::new(),
                };
                let mut vals = Vec::new();
                for n in &names {
                    for f in self.field_values(n) {
                        vals.push(number(&f.value).unwrap_or(0.0));
                    }
                }
                let r = match op.as_str() {
                    "SUM" => vals.iter().sum(),
                    "PRD" => vals.iter().product(),
                    "AVG" if !vals.is_empty() => vals.iter().sum::<f64>() / vals.len() as f64,
                    "MIN" if !vals.is_empty() => vals.iter().copied().fold(f64::INFINITY, f64::min),
                    "MAX" if !vals.is_empty() => vals.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                    _ => 0.0,
                };
                self.event = V::Num(r);
                self.set = true;
                V::Undef
            }
            _ => return None,
        })
    }
}

enum Target {
    Event,
    Var(String),
}

/// El + de JavaScript: con un texto, junta; si no, suma.
fn add(a: &V, b: &V) -> V {
    match (a, b) {
        (V::Str(_), _) | (_, V::Str(_)) => V::Str(a.string() + &b.string()),
        _ => V::Num(a.num() + b.num()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdfdoc::Kind;

    fn field(name: &str, value: &str, calc: Option<&str>) -> Field {
        Field {
            id: (fake_id(name), 0),
            name: name.into(),
            tip: None,
            kind: Kind::Text { multi: false, comb: false, max: None, password: false },
            value: value.into(),
            readonly: false,
            size: 0.0,
            align: 0,
            calc: calc.map(String::from),
            format: None,
            keystroke: None,
        }
    }

    fn fake_id(name: &str) -> u32 {
        name.bytes().map(|b| b as u32).sum::<u32>() + name.len() as u32 * 1000
    }

    #[test]
    fn numeros_escritos_de_cualquier_forma() {
        assert_eq!(number("1.234,56"), Some(1234.56));
        assert_eq!(number("1,234.56"), Some(1234.56));
        assert_eq!(number("12,5"), Some(12.5));
        assert_eq!(number("7 €"), Some(7.0));
        assert_eq!(number("-3"), Some(-3.0));
        assert_eq!(number("(4,00)"), Some(-4.0));
        assert_eq!(number("abc"), None);
        assert_eq!(format_number(1234567.891, 2, 2), "1.234.567,89");
        assert_eq!(format_number(1234.5, 0, 0), "1,235");
    }

    #[test]
    fn calculos_de_acrobat() {
        let mut fs = vec![
            field("cantidad", "3", None),
            field("precio", "2,50", None),
            field("linea.0", "10", None),
            field("linea.1", "5", None),
            field("subtotal", "", Some("AFSimple_Calculate(\"SUM\", new Array (\"linea\", \"cantidad\"));")),
            field("importe", "", Some("var a = this.getField(\"cantidad\").value;\nvar b = AFMakeNumber(getField(\"precio\").value);\nevent.value = a * b;")),
            field("iva", "", Some("/** BVCALC importe*0.21 EVCALC **/ event.value = AFMakeNumber(getField(\"importe\").value) * 0.21")),
            field("nada", "x", Some("if (a) { event.value = 1 }")),
            field("texto", "", Some("event.value = \"Total: \" + (this.getField(\"cantidad\").value * 2).toFixed(2);")),
        ];
        let changed = recalc(&mut fs, &[]);
        assert_eq!(fs[4].value, "18");
        assert_eq!(fs[5].value, "7.5");
        assert_eq!(fs[6].value, "1.575");
        assert_eq!(fs[7].value, "x", "lo que no entiende no lo toca");
        assert_eq!(fs[8].value, "Total: 6.00");
        assert_eq!(changed, vec![4, 5, 6, 8]);
        // Con el orden del PDF (/CO): el IVA antes que el importe ve el importe viejo.
        let mut fs2 = fs.clone();
        fs2[0].value = "4".into();
        let order = [fs2[6].id, fs2[5].id];
        recalc(&mut fs2, &order);
        assert_eq!(fs2[5].value, "10");
        assert_eq!(fs2[6].value, "1.575");
    }

    #[test]
    fn formato_y_teclas() {
        let mut f = field("total", "1234.5", None);
        f.format = Some("AFNumber_Format(2, 2, 0, 0, \" €\", false);".into());
        assert_eq!(shown(&f), "1.234,50 €");
        f.format = Some("AFNumber_Format(0, 0, 2, 0, \"$\", true);".into());
        f.value = "-1234.5".into();
        assert_eq!(shown(&f), "($1,235)");
        f.format = Some("AFPercent_Format(1, 0);".into());
        f.value = "0.215".into();
        assert_eq!(shown(&f), "21.5%");
        f.value = "hola".into();
        assert_eq!(shown(&f), "hola");
        f.keystroke = Some("AFNumber_Keystroke(2, 2, 0, 0, \"\", true);".into());
        assert_eq!(filter_keys(&f, "12a,5€".into()), "12,5");
    }
}
