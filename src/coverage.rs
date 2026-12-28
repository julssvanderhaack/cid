//! Cobertura de código: qué líneas recorren las pruebas. Cada lenguaje con
//! su herramienta de siempre, y Cid lee lo que deja:
//!
//! - Ada (y C/C++ en proyectos `.gpr`): GNATcoverage. Se instrumenta el
//!   proyecto (`gnatcov instrument`), se compila con su runtime, se ejecutan
//!   los programas de pruebas (cada uno deja una traza `.srctrace`) y
//!   `gnatcov coverage --annotate=xcov+` escribe un `.xcov` por fichero: cada
//!   línea con su marca (`+` cubierta, `-` no, `!` en parte) y, debajo, por
//!   qué. Va a `<carpeta de objetos>/cid-cobertura`.
//!   Sin gnatcov, con gcov (viene con GNAT): se compila aparte con
//!   `--coverage`, se ejecutan los programas y Cid lee lo que dice gcov.
//! - C y C++ con CMake: lo mismo, con las pruebas de CTest y el gcov del
//!   compilador que haya elegido CMake.
//! - Rust: sin instalar nada: `cargo test` con `-C instrument-coverage` (de
//!   rustc) y Cid junta las trazas con el llvm-cov de rustc o del sistema.
//! - Python: coverage.py si ya está; si no, un rastreador propio de Cid
//!   (`cobertura.py`, solo con la biblioteca estándar).
//! - JavaScript/TypeScript: jest y `node --test` la traen; vitest, con su
//!   extensión si está o, si no, con la de V8 (`NODE_V8_COVERAGE`), que Cid
//!   convierte.
//! - Go: `go test -coverprofile`.
//!
//! Lo que hace falta después de las pruebas (juntar trazas, convertir) lo
//! hace el propio Cid: `cid --cid-cobertura …` (ver [`helper`]).
//! - Y cualquier `lcov.info` que haya en el proyecto (de la CI, de gcov…).
//!
//! El editor colorea las líneas y el panel Pruebas da el tanto por ciento.

use crate::ada::{self, Gpr, Tool};
use crate::app::App;
use crate::fsutil::have;
use crate::i18n::tr;
use crate::run::{q, CD};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Los niveles de gnatcov que se ofrecen.
pub const LEVELS: [&str; 3] = ["stmt", "stmt+decision", "stmt+mcdc"];

/// Lo de un fichero.
#[derive(Clone, Debug, Default)]
pub struct FileCov {
    pub path: PathBuf,
    /// (línea desde 0, marca: `+`, `-`, `!`…) de las que tienen código, en orden.
    pub lines: Vec<(usize, u8)>,
    /// Por qué no está cubierta del todo una línea.
    pub notes: HashMap<usize, Vec<String>>,
    pub covered: usize,
    pub total: usize,
}

impl FileCov {
    fn new(path: PathBuf, mut lines: Vec<(usize, u8)>, notes: HashMap<usize, Vec<String>>) -> Self {
        lines.sort_by_key(|x| x.0);
        lines.dedup_by_key(|x| x.0);
        let covered = lines.iter().filter(|(_, c)| *c == b'+').count();
        let total = lines.iter().filter(|(_, c)| matches!(c, b'+' | b'-' | b'!')).count();
        FileCov { path, lines, notes, covered, total }
    }

    pub fn percent(&self) -> f32 {
        if self.total == 0 {
            100.0
        } else {
            self.covered as f32 * 100.0 / self.total as f32
        }
    }

    /// La primera línea sin cubrir (o en parte).
    pub fn first_gap(&self) -> usize {
        self.lines.iter().find(|(_, c)| matches!(c, b'-' | b'!')).or(self.lines.first()).map(|x| x.0).unwrap_or(0)
    }
}

/// Cómo está escrito un informe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    /// Una carpeta con un `.xcov` por fichero (gnatcov).
    Xcov,
    Lcov,
    GoProfile,
}

/// Dónde estará un informe: formato, fichero o carpeta, y desde dónde se
/// leen sus rutas relativas.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub format: Format,
    pub at: PathBuf,
    pub base: PathBuf,
}

/// Con qué se mide.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Gnatcov(Gpr),
    /// Ada sin gnatcov: gcov.
    AdaGcov(Gpr),
    /// C y C++ con CMake y CTest: gcov.
    Cmake,
    Rust,
    Python,
    Vitest,
    Jest,
    Node,
    Go,
}

/// Una forma de medir la cobertura de una parte del proyecto.
#[derive(Clone, Debug, PartialEq)]
pub struct Backend {
    pub kind: Kind,
    pub dir: PathBuf,
}

impl Backend {
    /// «gnatcov (pilas.gpr)», «cargo llvm-cov (cid)»…
    pub fn label(&self) -> String {
        let name = self.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match &self.kind {
            Kind::Gnatcov(g) => format!("gnatcov ({})", g.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            Kind::AdaGcov(g) => format!("gcov ({})", g.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            Kind::Cmake => format!("ctest ({name})"),
            Kind::Rust => format!("cargo test ({name})"),
            Kind::Python => format!("Python ({name})"),
            Kind::Vitest => format!("vitest ({name})"),
            Kind::Jest => format!("jest ({name})"),
            Kind::Node => format!("node --test ({name})"),
            Kind::Go => format!("go test ({name})"),
        }
    }

    /// Las extensiones de sus pruebas (para marcarlas en marcha).
    fn exts(&self) -> &'static [&'static str] {
        match self.kind {
            Kind::Gnatcov(_) | Kind::AdaGcov(_) => &["adb"],
            Kind::Cmake => &["txt"],
            Kind::Rust => &["rs"],
            Kind::Python => &["py"],
            Kind::Vitest | Kind::Jest | Kind::Node => &["js", "mjs", "cjs", "ts", "tsx", "jsx", "mts"],
            Kind::Go => &["go"],
        }
    }

    /// Las del código que mide.
    pub fn measures(&self) -> &'static [&'static str] {
        match self.kind {
            Kind::Gnatcov(_) | Kind::AdaGcov(_) => &["adb", "ads", "c", "h", "cpp", "cc", "cxx", "hpp"],
            Kind::Cmake => &["c", "h", "cpp", "cc", "cxx", "hpp", "hh", "hxx", "inl"],
            _ => self.exts(),
        }
    }

    /// Dónde deja el informe.
    pub fn report(&self) -> Report {
        match &self.kind {
            Kind::Gnatcov(g) => Report { format: Format::Xcov, at: g.obj_dir.join("cid-cobertura"), base: g.dir.clone() },
            Kind::Go => Report { format: Format::GoProfile, at: cache_dir(&self.dir).join("cover.out"), base: self.dir.clone() },
            _ => Report { format: Format::Lcov, at: cache_dir(&self.dir).join("lcov.info"), base: self.dir.clone() },
        }
    }

    /// La orden que pasa las pruebas midiendo la cobertura (desde `dir`).
    /// Falla si falla alguna prueba, pero el informe sale igual.
    pub fn command(&self, level: &str) -> Result<String, String> {
        let dir = q(&self.dir);
        let rep = self.report();
        let out = q(&rep.at);
        // Primero las pruebas y luego el informe, pase lo que pase con ellas.
        let then = |tests: String, report: String| {
            if cfg!(windows) {
                format!("{CD} {dir} && {tests} & {report}")
            } else {
                format!("{CD} {dir} && {{ {tests}; f=$?; {report} || exit 1; exit $f; }}")
            }
        };
        match &self.kind {
            Kind::Gnatcov(g) => gnatcov_command(g, level),
            Kind::AdaGcov(g) => ada_gcov_command(g, &rep.at),
            Kind::Cmake => {
                // Compilado aparte: el `build` de siempre no se toca.
                let at = cache_dir(&self.dir).join("cmake");
                let build = q(&at);
                let make = format!("cmake -S . -B {build} -DCMAKE_BUILD_TYPE=Debug -DCMAKE_C_FLAGS=--coverage -DCMAKE_CXX_FLAGS=--coverage && cmake --build {build}");
                let tests = format!("ctest --test-dir {build} --output-on-failure");
                let helper = format!("{} --cid-cobertura gcov {build} {dir} {out}", q(cid_exe()));
                // Sin lo que contaron las de la vez anterior.
                if cfg!(windows) {
                    Ok(format!("{CD} {dir} && {make} && (del /s /q {} >nul 2>nul & {tests} & {helper})", q(at.join("*.gcda"))))
                } else {
                    Ok(format!("{CD} {dir} && {make} && {{ find {build} -name '*.gcda' -delete; {tests}; f=$?; {helper} || exit 1; exit $f; }}"))
                }
            }
            Kind::Rust => {
                // Las trazas y lo compilado con instrumentos, en la caché (no
                // se toca el `target` de siempre).
                let cache = cache_dir(&self.dir);
                let prof = cache.join("trazas");
                let _ = std::fs::remove_dir_all(&prof);
                let _ = std::fs::create_dir_all(&prof);
                let cid = q(cid_exe());
                let target = q(cache.join("target"));
                let pattern = q(prof.join("%p-%m.profraw"));
                let helper = format!("{cid} --cid-cobertura rust {} {out}", q(&cache));
                if cfg!(windows) {
                    Ok(format!("{CD} {dir} && set \"RUSTFLAGS=-C instrument-coverage\" && set CARGO_INCREMENTAL=0 && set \"CARGO_TARGET_DIR={}\" && set \"LLVM_PROFILE_FILE={}\" && cargo test & {helper}", cache.join("target").display(), prof.join("%p-%m.profraw").display()))
                } else {
                    Ok(then(format!("RUSTFLAGS='-C instrument-coverage' CARGO_INCREMENTAL=0 CARGO_TARGET_DIR={target} LLVM_PROFILE_FILE={pattern} cargo test"), helper))
                }
            }
            Kind::Python => {
                let env = crate::pyenv::of(&self.dir, &self.dir);
                let (py, runner) = (&env.cmd, env.tests(&self.dir));
                if env.has("coverage") {
                    return Ok(then(format!("{py} -m coverage run {runner}"), format!("{py} -m coverage lcov -o {out}")));
                }
                // El rastreador de Cid.
                let script = cache_dir(&self.dir).join("cobertura.py");
                let _ = std::fs::create_dir_all(script.parent().unwrap_or(Path::new(".")));
                std::fs::write(&script, include_str!("cobertura.py")).map_err(|e| e.to_string())?;
                Ok(format!("{CD} {dir} && {py} {} {out} {dir} {runner}", q(&script)))
            }
            Kind::Vitest => {
                let has = self.dir.join("node_modules/@vitest/coverage-v8").is_dir() || self.dir.join("node_modules/@vitest/coverage-istanbul").is_dir();
                if has {
                    return Ok(format!(
                        "{CD} {dir} && npx vitest run --coverage.enabled --coverage.reporter=lcov --coverage.reportsDirectory={}",
                        q(rep.at.parent().unwrap_or(&self.dir))
                    ));
                }
                // Sin su extensión: la cobertura de V8, que Cid convierte.
                let v8 = cache_dir(&self.dir).join("v8");
                let _ = std::fs::remove_dir_all(&v8);
                let helper = format!("{} --cid-cobertura v8 {} {dir} {out}", q(cid_exe()), q(&v8));
                if cfg!(windows) {
                    Ok(format!("{CD} {dir} && set \"NODE_V8_COVERAGE={}\" && npx vitest run & {helper}", v8.display()))
                } else {
                    Ok(then(format!("NODE_V8_COVERAGE={} npx vitest run", q(&v8)), helper))
                }
            }
            Kind::Jest => Ok(format!("{CD} {dir} && npx jest --coverage --coverageReporters=lcov --coverageDirectory={}", q(rep.at.parent().unwrap_or(&self.dir)))),
            Kind::Node => Ok(format!(
                "{CD} {dir} && node --test --experimental-test-coverage --test-reporter=spec --test-reporter-destination=stdout --test-reporter=lcov --test-reporter-destination={out}"
            )),
            Kind::Go => Ok(format!("{CD} {dir} && go test -v -coverprofile={out} ./...")),
        }
    }
}

/// Este mismo programa (para lo que se hace después de las pruebas).
fn cid_exe() -> PathBuf {
    #[cfg(all(test, unix))]
    if let Some(p) = tests::stand_in() {
        return p;
    }
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("cid"))
}

/// Donde dejan el informe las herramientas que no tienen sitio propio.
fn cache_dir(dir: &Path) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    dir.hash(&mut h);
    let base = crate::sys::cache_base().unwrap_or_else(std::env::temp_dir);
    base.join("cid").join("cobertura").join(format!("{:016x}", h.finish()))
}

/// gnatcov: instrumentar, compilar, ejecutar los programas y sacar el informe.
fn gnatcov_command(g: &Gpr, level: &str) -> Result<String, String> {
    if g.mains.is_empty() {
        return Err(format!("{} {}", tr("El proyecto no dice qué programas tiene («for Main use»):"), g.file.display()));
    }
    let alire = ada::tool(g) == Tool::Alire;
    let pre = if alire { "alr exec -- " } else { "" };
    if !alire && !have("gnatcov") {
        return Err(tr("No está gnatcov: instala GNATcoverage (por ejemplo, «alr install gnatcov») y vuelve a probar").into_owned());
    }
    if !alire && !have("gprbuild") {
        return Err(tr("gnatcov necesita gprbuild para compilar el proyecto instrumentado, y no está").into_owned());
    }
    let out = g.obj_dir.join("cid-cobertura");
    let traces = out.join("trazas");
    let gpr = q(&g.file);
    let lv = q(level);
    let instrument = format!("{pre}gnatcov instrument -P {gpr} --level={lv} --dump-trigger=atexit");
    let build = format!("{pre}gprbuild -p -P {gpr} --src-subdirs=gnatcov-instr --implicit-with=gnatcov_rts");
    let runs: Vec<String> = g.mains.iter().map(|m| q(ada::exe(g, m))).collect();
    if cfg!(windows) {
        let list = out.join("trazas.txt");
        Ok(format!(
            "{CD} {dir} && (if exist {o} rmdir /s /q {o}) & mkdir {t} && {instrument} && {build} && set \"GNATCOV_TRACE_FILE={tt}\\\" && ({runs} & ver>nul) & dir /b /s {t}\\*.srctrace > {l} & {pre}gnatcov coverage -P {gpr} --level={lv} --annotate=xcov+ --output-dir={o} @{l}",
            dir = q(&g.dir),
            o = q(&out),
            t = q(&traces),
            tt = traces.display(),
            l = q(&list),
            runs = runs.join(" & "),
        ))
    } else {
        let trace = q(format!("{}/", traces.display()));
        let runs: Vec<String> = runs.iter().map(|r| format!("{{ GNATCOV_TRACE_FILE={trace} {r}; }} || f=1")).collect();
        Ok(format!(
            "{CD} {dir} && rm -rf {o} && mkdir -p {t} && {instrument} && {build} && {{ f=0; {runs}; {pre}gnatcov coverage -P {gpr} --level={lv} --annotate=xcov+ --output-dir={o} {t}/*.srctrace || exit 1; exit $f; }}",
            dir = q(&g.dir),
            o = q(&out),
            t = q(&traces),
            runs = runs.join("; "),
        ))
    }
}

/// Un `.xcov`: (la ruta de la cabecera, si la hay; las marcas; las notas).
pub fn parse_xcov(text: &str) -> (Option<String>, Vec<(usize, u8)>, HashMap<usize, Vec<String>>) {
    let mut head = None;
    let mut lines = Vec::new();
    let mut notes: HashMap<usize, Vec<String>> = HashMap::new();
    let mut last: Option<usize> = None;
    for raw in text.lines() {
        // «  12 +: código»: número, espacio, marca y dos puntos.
        let t = raw.trim_start();
        let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
        let b = t.as_bytes();
        if digits > 0 && b.len() >= digits + 3 && b[digits] == b' ' && b[digits + 2] == b':' {
            let n: usize = t[..digits].parse().unwrap_or(0);
            let mark = b[digits + 1];
            if n > 0 {
                if mark != b'.' {
                    lines.push((n - 1, mark));
                }
                last = Some(n - 1);
                continue;
            }
        }
        match last {
            // Lo de debajo de una línea: por qué no está cubierta.
            Some(l) => {
                let note = raw.trim();
                if !note.is_empty() {
                    notes.entry(l).or_default().push(note.to_string());
                }
            }
            None => {
                if head.is_none() {
                    let h = raw.trim();
                    if let Some(p) = h.strip_suffix(':').filter(|p| (!p.is_empty() && !p.contains(' ')) || Path::new(p).is_absolute()) {
                        head = Some(p.to_string());
                    }
                }
            }
        }
    }
    (head, lines, notes)
}

/// Un informe LCOV: por fichero (tal como viene), las marcas y las notas.
/// Una línea ejecutada con alguna rama sin tomar queda «en parte».
pub fn parse_lcov(text: &str) -> Vec<(String, Vec<(usize, u8)>, HashMap<usize, Vec<String>>)> {
    let mut out = Vec::new();
    let mut file: Option<String> = None;
    let mut hits: HashMap<usize, u64> = HashMap::new();
    let mut branches: HashMap<usize, (usize, usize)> = HashMap::new();
    let mut flush = |file: &mut Option<String>, hits: &mut HashMap<usize, u64>, branches: &mut HashMap<usize, (usize, usize)>| {
        if let Some(f) = file.take() {
            let mut notes: HashMap<usize, Vec<String>> = HashMap::new();
            let lines = hits
                .drain()
                .map(|(l, n)| {
                    let mark = match branches.get(&l) {
                        _ if n == 0 => b'-',
                        Some((total, taken)) if taken < total => {
                            notes.entry(l).or_default().push(format!("{taken} {} {total} {}", tr("de"), tr("ramas tomadas")));
                            b'!'
                        }
                        _ => b'+',
                    };
                    (l, mark)
                })
                .collect();
            branches.clear();
            out.push((f, lines, notes));
        }
    };
    for raw in text.lines() {
        let l = raw.trim();
        if let Some(p) = l.strip_prefix("SF:") {
            flush(&mut file, &mut hits, &mut branches);
            file = Some(p.to_string());
        } else if let Some(d) = l.strip_prefix("DA:") {
            let mut it = d.split(',');
            if let (Some(Ok(n)), Some(Ok(c))) = (it.next().map(str::parse::<usize>), it.next().map(|c| c.parse::<f64>())) {
                if n > 0 {
                    *hits.entry(n - 1).or_insert(0) += c.max(0.0) as u64;
                }
            }
        } else if let Some(d) = l.strip_prefix("BRDA:") {
            let parts: Vec<&str> = d.split(',').collect();
            if parts.len() >= 4 {
                if let Ok(n) = parts[0].parse::<usize>() {
                    let e = branches.entry(n.saturating_sub(1)).or_insert((0, 0));
                    e.0 += 1;
                    if parts[3] != "-" && parts[3] != "0" {
                        e.1 += 1;
                    }
                }
            }
        } else if l == "end_of_record" {
            flush(&mut file, &mut hits, &mut branches);
        }
    }
    flush(&mut file, &mut hits, &mut branches);
    out
}

/// Un perfil de `go test -coverprofile`: «paquete/f.go:3.14,5.2 2 1».
pub fn parse_go(text: &str) -> Vec<(String, Vec<(usize, u8)>)> {
    let mut files: HashMap<String, HashMap<usize, bool>> = HashMap::new();
    for l in text.lines().skip_while(|l| l.starts_with("mode:")) {
        let Some((file, rest)) = l.rsplit_once(':') else { continue };
        let mut parts = rest.split_whitespace();
        let (Some(range), _, Some(count)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let Some((a, b)) = range.split_once(',') else { continue };
        let line = |s: &str| s.split('.').next().and_then(|n| n.parse::<usize>().ok());
        let (Some(a), Some(b)) = (line(a), line(b)) else { continue };
        let hit = count.parse::<u64>().unwrap_or(0) > 0;
        let f = files.entry(file.to_string()).or_default();
        for n in a..=b {
            let e = f.entry(n.saturating_sub(1)).or_insert(false);
            *e |= hit;
        }
    }
    let mut out: Vec<(String, Vec<(usize, u8)>)> = files.into_iter().map(|(f, m)| (f, m.into_iter().map(|(l, hit)| (l, if hit { b'+' } else { b'-' })).collect())).collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// La ruta de un fichero del informe: absoluta, relativa a `base`, o por el
/// nombre entre los del proyecto.
fn resolve(name: &str, base: &Path, root: &Path, project: &mut Option<Vec<PathBuf>>) -> Option<PathBuf> {
    let p = PathBuf::from(name);
    if p.is_absolute() {
        return p.is_file().then_some(p);
    }
    for b in [base, root] {
        let j = b.join(&p);
        if j.is_file() {
            return Some(j);
        }
    }
    let fname = p.file_name()?.to_string_lossy().into_owned();
    let files = project.get_or_insert_with(|| crate::index::project_files(root));
    let mut found = files
        .iter()
        .filter(|f| f.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&fname)))
        .filter(|f| !f.components().any(|c| c.as_os_str() == "gnatcov-instr"));
    // El que mejor casa por el final de la ruta.
    let tail: String = name.replace('\\', "/");
    let all: Vec<&PathBuf> = found.by_ref().collect();
    all.iter().find(|f| f.to_string_lossy().replace('\\', "/").ends_with(&tail)).or(all.first()).map(|f| (*f).clone())
}

/// El módulo de un go.mod («module ejemplo.com/x»).
fn go_module(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("go.mod")).ok()?;
    text.lines().find_map(|l| l.trim().strip_prefix("module ").map(|m| m.trim().to_string()))
}

/// Lee un informe y lo casa con los ficheros del proyecto.
pub fn load(rep: &Report, root: &Path) -> Vec<FileCov> {
    let mut project: Option<Vec<PathBuf>> = None;
    let mut out: Vec<FileCov> = Vec::new();
    match rep.format {
        Format::Xcov => {
            let mut xcovs: Vec<PathBuf> = std::fs::read_dir(&rep.at).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "xcov")).collect();
            xcovs.sort();
            for x in xcovs {
                let Ok(text) = std::fs::read_to_string(&x) else { continue };
                let (head, lines, notes) = parse_xcov(&text);
                let base = x.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let name = head.unwrap_or(base);
                if let Some(path) = resolve(&name, &rep.base, root, &mut project) {
                    out.push(FileCov::new(path, lines, notes));
                }
            }
        }
        Format::Lcov => {
            let Ok(text) = std::fs::read_to_string(&rep.at) else { return vec![] };
            for (name, lines, notes) in parse_lcov(&text) {
                if let Some(path) = resolve(&name, &rep.base, root, &mut project) {
                    out.push(FileCov::new(path, lines, notes));
                }
            }
        }
        Format::GoProfile => {
            let Ok(text) = std::fs::read_to_string(&rep.at) else { return vec![] };
            let module = go_module(&rep.base);
            for (name, lines) in parse_go(&text) {
                let rel = module.as_ref().and_then(|m| name.strip_prefix(&format!("{m}/"))).unwrap_or(&name).to_string();
                if let Some(path) = resolve(&rel, &rep.base, root, &mut project) {
                    out.push(FileCov::new(path, lines, HashMap::new()));
                }
            }
        }
    }
    // Lo de fuera del proyecto (bibliotecas) no interesa.
    out.retain(|f| f.path.starts_with(root));
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup_by(|a, b| a.path == b.path);
    out
}

/// Si se puede usar gnatcov en ese proyecto: está en el equipo o, con Alire,
/// entre lo que pide el proyecto (tener Alire no es tener gnatcov).
fn has_gnatcov(g: &Gpr) -> bool {
    have("gnatcov") || (ada::tool(g) == Tool::Alire && std::fs::read_to_string(g.dir.join("alire.toml")).is_ok_and(|t| t.contains("gnatcov")))
}

/// El CMakeLists.txt de esa carpeta tiene pruebas.
fn has_ctest(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("CMakeLists.txt")).is_ok_and(|t| {
        let t = t.to_lowercase();
        t.contains("enable_testing") || t.contains("include(ctest)") || t.contains("include( ctest )")
    })
}

#[derive(Default)]
pub struct Coverage {
    pub files: Vec<FileCov>,
    /// Colorear el editor.
    pub show: bool,
    /// En marcha: el informe que dejará.
    pub running: Option<Report>,
    /// La ha pedido el agente: al usuario no se le cambia nada de lo que ve.
    pub quiet: bool,
    /// De dónde salió lo que hay.
    pub from: Option<String>,
    /// Plegado en el panel.
    pub folded: bool,
    /// Ya se ha mirado si había un informe de antes (para esta carpeta).
    pub looked: Option<PathBuf>,
    /// Cómo se puede medir en este proyecto.
    pub backends: Vec<Backend>,
    /// El informe en HTML que haya es de una medida anterior a la que se
    /// enseña: hay que rehacerlo antes de abrirlo.
    pub html_old: bool,
}

impl Coverage {
    pub fn file(&self, path: &Path) -> Option<&FileCov> {
        self.files.iter().find(|f| f.path == path)
    }

    pub fn totals(&self) -> (usize, usize) {
        self.files.iter().fold((0, 0), |(a, b), f| (a + f.covered, b + f.total))
    }
}

impl App {
    /// Cómo se puede medir la cobertura aquí: por cada sitio con pruebas
    /// (y cada proyecto de Ada), su herramienta.
    pub fn find_backends(&self) -> Vec<Backend> {
        let root = &self.root;
        let mut out: Vec<Backend> = Vec::new();
        let mut push = |b: Backend| {
            if !out.contains(&b) {
                out.push(b);
            }
        };
        // Ada: el proyecto de las pruebas de AUnit, el de la carpeta y los demás.
        let mut gprs: Vec<Gpr> = Vec::new();
        for f in self.tests.project.iter().filter(|f| f.path.extension().is_some_and(|e| e == "adb")) {
            if let Some(g) = ada::find_gpr(&f.path, root) {
                gprs.push(g);
            }
        }
        if gprs.is_empty() {
            gprs.extend(ada::find_gpr(root, root));
        }
        if gprs.is_empty() {
            gprs.extend(self.tests.gprs.iter().filter_map(|p| ada::parse_gpr(p)).filter(|g| !g.mains.is_empty()).take(1));
        }
        // Con gnatcov si está; si no, con gcov (viene con GNAT).
        for g in gprs {
            let dir = g.dir.clone();
            let kind = if has_gnatcov(&g) { Kind::Gnatcov(g) } else { Kind::AdaGcov(g) };
            push(Backend { kind, dir });
        }
        // C y C++: lo que se configura desde la raíz, o desde donde estén las pruebas.
        let tops = self.tests.project.iter().filter(|f| f.path.file_name().is_some_and(|n| n == "CMakeLists.txt")).filter_map(|f| crate::testrun::cmake_top(&f.path, root));
        for dir in std::iter::once(root.as_path()).filter(|d| has_ctest(d)).chain(tops) {
            push(Backend { kind: Kind::Cmake, dir: dir.to_path_buf() });
        }
        let up = |p: &Path, marker: &str| p.ancestors().skip(1).take_while(|d| d.starts_with(root)).find(|d| d.join(marker).is_file()).map(Path::to_path_buf);
        let ext_of = |p: &Path| p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        for f in &self.tests.project {
            match ext_of(&f.path).as_str() {
                "rs" => {
                    if let Some(c) = up(&f.path, "Cargo.toml") {
                        push(Backend { kind: Kind::Rust, dir: c });
                    }
                }
                "py" => push(Backend { kind: Kind::Python, dir: up(&f.path, "pyproject.toml").or_else(|| up(&f.path, "setup.py")).unwrap_or_else(|| root.clone()) }),
                "go" => {
                    if let Some(d) = up(&f.path, "go.mod") {
                        push(Backend { kind: Kind::Go, dir: d });
                    }
                }
                "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "mts" => {
                    let dir = up(&f.path, "package.json").unwrap_or_else(|| root.clone());
                    let pkg = std::fs::read_to_string(dir.join("package.json")).unwrap_or_default();
                    let kind = if pkg.contains("\"vitest\"") {
                        Kind::Vitest
                    } else if pkg.contains("\"jest\"") {
                        Kind::Jest
                    } else {
                        Kind::Node
                    };
                    push(Backend { kind, dir });
                }
                _ => {}
            }
        }
        out
    }

    /// Pasa las pruebas midiendo la cobertura con la herramienta `which` (o
    /// la única que hay; si hay varias, pregunta con un menú).
    pub fn run_coverage(&mut self, which: Option<usize>, at: Option<egui::Pos2>, ctx: &egui::Context) {
        self.coverage.backends = self.find_backends();
        let n = self.coverage.backends.len();
        let pick = match (which, n) {
            (_, 0) => {
                self.say(tr("No hay pruebas con las que medir la cobertura (ni un proyecto de Ada)").into_owned(), true);
                return;
            }
            (Some(i), _) if i < n => i,
            (_, 1) => 0,
            _ => {
                use crate::app::Action;
                use crate::dialogs::{Menu, MenuItem};
                let items = self.coverage.backends.iter().enumerate().map(|(i, b)| MenuItem::new(&format!("{} {}", tr("Con"), b.label()), "", Action::RunCoverage(Some(i)))).collect();
                let at = at.unwrap_or_else(|| ctx.input(|i| i.pointer.hover_pos()).unwrap_or_default());
                self.menu = Some(Menu::new(at, items));
                return;
            }
        };
        let b = self.coverage.backends[pick].clone();
        if let Err(e) = self.start_coverage(&b, ctx) {
            self.say(e, true);
        }
    }

    /// Pasa las pruebas con esa herramienta, en el panel «Salida».
    pub fn start_coverage(&mut self, b: &Backend, ctx: &egui::Context) -> Result<(), String> {
        let level = if LEVELS.contains(&self.settings.coverage_level.as_str()) { self.settings.coverage_level.clone() } else { "stmt+decision".into() };
        let cmd = b.command(&level)?;
        let rep = b.report();
        // Que no se lea un informe viejo si esta vez no sale.
        if rep.format != Format::Xcov {
            let _ = std::fs::remove_file(&rep.at);
            if let Some(d) = rep.at.parent() {
                let _ = std::fs::create_dir_all(d);
            }
        }
        let exts = b.exts();
        let which: Vec<(PathBuf, String)> = self
            .tests
            .project
            .iter()
            .filter(|f| f.path.starts_with(&b.dir) && f.path.extension().is_some_and(|e| exts.contains(&e.to_string_lossy().as_ref())))
            .flat_map(|f| f.items.iter().map(|t| (f.path.clone(), t.name.clone())))
            .collect();
        let title = match &b.kind {
            Kind::Gnatcov(_) => format!("{} · {} · {level}", tr("Cobertura"), b.label()),
            _ => format!("{} · {}", tr("Cobertura"), b.label()),
        };
        if which.is_empty() {
            self.run_task(title, cmd, ctx);
        } else {
            self.start_tests(which, title, cmd, ctx);
        }
        self.coverage.from = Some(b.label());
        self.coverage.running = Some(rep);
        Ok(())
    }

    /// Dónde va el informe en HTML: `<proyecto>/.cid/cobertura.html`.
    pub fn coverage_html_path(&self) -> PathBuf {
        self.root.join(".cid").join("cobertura.html")
    }

    /// Escribe el informe en HTML de lo que se tiene.
    pub fn write_coverage_html(&mut self) {
        if self.coverage.files.is_empty() {
            return;
        }
        let path = self.coverage_html_path();
        let from = self.coverage.from.clone().unwrap_or_default();
        let html = html_report(&self.coverage.files, &self.root, &from);
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")));
        match std::fs::write(&path, html) {
            Ok(()) => self.coverage.html_old = false,
            Err(e) => self.say(format!("{}: {e}", tr("No se pudo escribir el informe HTML")), true),
        }
    }

    /// Al acabar la tarea: el informe que haya dejado.
    pub fn coverage_finished(&mut self) {
        let Some(rep) = self.coverage.running.take() else { return };
        let files = load(&rep, &self.root);
        if std::mem::take(&mut self.coverage.quiet) {
            self.coverage.html_old |= !files.is_empty();
            self.coverage.files = files;
            return;
        }
        if files.is_empty() {
            self.say(tr("No ha salido informe de cobertura: mira la salida").into_owned(), true);
            return;
        }
        self.coverage.files = files;
        self.coverage.show = true;
        self.coverage.folded = false;
        self.write_coverage_html();
        let (a, b) = self.coverage.totals();
        let pct = if b == 0 { 100.0 } else { a as f32 * 100.0 / b as f32 };
        self.say(format!("{} {pct:.0} % ({a}/{b})", tr("Cobertura:")), false);
    }

    /// Al abrir el panel la primera vez: las herramientas, y el informe más
    /// reciente que ya hubiera (de Cid, o un `lcov.info` del proyecto).
    pub fn coverage_autoload(&mut self) {
        if self.coverage.looked.as_ref() == Some(&self.root) || self.tests.scan.is_some() || self.tests.scanned.is_none() {
            return;
        }
        self.coverage.looked = Some(self.root.clone());
        self.coverage.files.clear();
        self.coverage.from = None;
        self.coverage.backends = self.find_backends();
        let mut cands: Vec<(Report, String)> = self.coverage.backends.iter().map(|b| (b.report(), b.label())).collect();
        for p in ["lcov.info", "coverage/lcov.info", "coverage/lcov/lcov.info"] {
            cands.push((Report { format: Format::Lcov, at: self.root.join(p), base: self.root.clone() }, p.to_string()));
        }
        let mtime = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        cands.retain(|(r, _)| r.at.exists());
        cands.sort_by_key(|(r, _)| std::cmp::Reverse(mtime(&r.at)));
        for (rep, label) in cands {
            let files = load(&rep, &self.root);
            if !files.is_empty() {
                self.coverage.html_old = mtime(&self.coverage_html_path()) < mtime(&rep.at);
                self.coverage.files = files;
                self.coverage.from = Some(label);
                break;
            }
        }
    }

    /// Las marcas del fichero activo, para el editor.
    pub fn coverage_marks(&self) -> Vec<(usize, u8)> {
        if !self.coverage.show {
            return vec![];
        }
        let Some(path) = self.doc().and_then(|d| d.path.clone()) else { return vec![] };
        self.coverage.file(&path).map(|f| f.lines.clone()).unwrap_or_default()
    }

    /// Lo que se sabe de una línea del fichero activo: su marca y sus notas.
    pub fn coverage_note(&self, line: usize) -> Option<String> {
        if !self.coverage.show {
            return None;
        }
        let path = self.doc()?.path.clone()?;
        let f = self.coverage.file(&path)?;
        let k = f.lines.binary_search_by_key(&line, |x| x.0).ok()?;
        let what = match f.lines[k].1 {
            b'+' => tr("Cubierta por las pruebas"),
            b'-' => tr("Ninguna prueba pasa por aquí"),
            b'!' => tr("Cubierta solo en parte"),
            b'#' | b'*' => tr("Exenta"),
            _ => tr("Cobertura sin determinar"),
        };
        let mut s = what.into_owned();
        for n in f.notes.get(&line).into_iter().flatten() {
            s.push('\n');
            s.push_str(n);
        }
        Some(s)
    }

    /// El menú del nivel de gnatcov.
    pub fn coverage_level_menu(&mut self, at: egui::Pos2) {
        use crate::app::Action;
        use crate::dialogs::{Menu, MenuItem};
        let items = LEVELS
            .iter()
            .map(|l| {
                let mark = if self.settings.coverage_level == *l { "✓" } else { "" };
                MenuItem::new(l, mark, Action::SetCoverageLevel(l.to_string()))
            })
            .collect();
        self.menu = Some(Menu::new(at, items));
    }
}


/// Ada con gcov: se compila aparte (en la caché, con `--coverage`), se
/// ejecutan los programas y Cid lee lo que dice gcov.
fn ada_gcov_command(g: &Gpr, out: &Path) -> Result<String, String> {
    if g.mains.is_empty() {
        return Err(format!("{} {}", tr("El proyecto no dice qué programas tiene («for Main use»):"), g.file.display()));
    }
    // Con Alire, su GNAT y su gcov, que pueden no estar en el PATH.
    let pre = if ada::tool(g) == Tool::Alire { "alr exec -- " } else { "" };
    if pre.is_empty() && !have("gprbuild") {
        return Err(tr("Para compilar el proyecto de Ada hace falta gprbuild (viene con GNAT), y no está").into_owned());
    }
    let build = cache_dir(&g.dir).join("gcov");
    let gpr = q(&g.file);
    let runs: Vec<String> = g
        .mains
        .iter()
        .map(|m| {
            let exe = ada::exe(g, m);
            let rel = exe.strip_prefix(&g.dir).map(Path::to_path_buf).unwrap_or_else(|_| exe.file_name().map(PathBuf::from).unwrap_or_default());
            q(build.join(rel))
        })
        .collect();
    let helper = format!("{pre}{} --cid-cobertura gcov {} {} {}", q(cid_exe()), q(&build), q(&g.dir), q(out));
    let compile = format!("{pre}gprbuild -p -P {gpr} --relocate-build-tree={} -cargs --coverage -largs --coverage", q(&build));
    if cfg!(windows) {
        Ok(format!("{CD} {dir} && (if exist {b} rmdir /s /q {b}) & {compile} && ({runs} & ver>nul) & {helper}", dir = q(&g.dir), b = q(&build), runs = runs.join(" & ")))
    } else {
        let runs: Vec<String> = runs.iter().map(|r| format!("{r} || f=1")).collect();
        Ok(format!("{CD} {dir} && rm -rf {b} && {compile} && {{ f=0; {runs}; {helper} || exit 1; exit $f; }}", dir = q(&g.dir), b = q(&build), runs = runs.join("; ")))
    }
}

/// Lo que Cid hace después de las pruebas (`cid --cid-cobertura …`):
///
/// - `rust CACHÉ SALIDA`: junta las trazas de `-C instrument-coverage` con
///   llvm-profdata y saca el lcov con llvm-cov (los de rustc o los del sistema).
/// - `v8 CARPETA RAÍZ SALIDA`: convierte la cobertura de V8 (`NODE_V8_COVERAGE`) a lcov.
/// - `gcov COMPILADO RAÍZ SALIDA`: pasa gcov por lo compilado con `--coverage`.
///
/// Devuelve el código de salida.
pub fn helper(args: &[String]) -> i32 {
    let res = match args.first().map(String::as_str) {
        Some("rust") if args.len() >= 3 => rust_report(Path::new(&args[1]), Path::new(&args[2])),
        Some("v8") if args.len() >= 4 => v8_report(Path::new(&args[1]), Path::new(&args[2])).and_then(|t| std::fs::write(&args[3], t).map_err(|e| e.to_string())),
        Some("gcov") if args.len() >= 4 => gcov_report(Path::new(&args[1]), Path::new(&args[2])).and_then(|t| std::fs::write(&args[3], t).map_err(|e| e.to_string())),
        _ => Err("uso: cid --cid-cobertura rust|v8|gcov …".into()),
    };
    match res {
        Ok(()) => {
            println!("{}", tr("Informe de cobertura listo"));
            0
        }
        Err(e) => {
            eprintln!("cid: {e}");
            1
        }
    }
}

/// Una herramienta de LLVM: la de rustc (`llvm-tools`) o la del sistema
/// (también con el número de versión, `llvm-cov-19`).
pub fn llvm_tool(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    let out = |args: &[&str]| crate::sys::command("rustc").args(args).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let vv = out(&["-vV"]).unwrap_or_default();
    let host = vv.lines().find_map(|l| l.strip_prefix("host: ")).unwrap_or("").trim().to_string();
    if let Some(root) = out(&["--print", "sysroot"]) {
        let p = PathBuf::from(root.trim()).join("lib/rustlib").join(&host).join("bin").join(&exe);
        if p.is_file() {
            return Some(p);
        }
    }
    let path = std::env::var_os("PATH")?;
    let major = vv.lines().find_map(|l| l.strip_prefix("LLVM version: ")).and_then(|v| v.split('.').next()).unwrap_or("").to_string();
    let names = [exe.clone(), format!("{name}-{major}")];
    std::env::split_paths(&path).flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

fn rust_report(cache: &Path, out: &Path) -> Result<(), String> {
    let (Some(profdata), Some(cov)) = (llvm_tool("llvm-profdata"), llvm_tool("llvm-cov")) else {
        return Err(tr("No se encuentra llvm-cov ni llvm-profdata (vienen con LLVM, o con rustup: «rustup component add llvm-tools»)").into_owned());
    };
    let traces: Vec<PathBuf> = std::fs::read_dir(cache.join("trazas")).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "profraw")).collect();
    if traces.is_empty() {
        return Err(tr("Las pruebas no han dejado trazas de cobertura").into_owned());
    }
    let merged = cache.join("datos.profdata");
    let st = crate::sys::command(profdata).arg("merge").arg("-sparse").args(&traces).arg("-o").arg(&merged).status().map_err(|e| e.to_string())?;
    if !st.success() {
        return Err("llvm-profdata merge".into());
    }
    // Los ejecutables de las pruebas: se los pregunta a cargo (ya están
    // compilados, así que es al momento), con lo mismo que al compilarlos.
    let o = crate::sys::command("cargo")
        .args(["test", "--no-run", "--message-format=json"])
        .env("RUSTFLAGS", "-C instrument-coverage")
        .env("CARGO_INCREMENTAL", "0")
        .env("CARGO_TARGET_DIR", cache.join("target"))
        .stderr(std::process::Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    let mut objects: Vec<PathBuf> = Vec::new();
    for line in String::from_utf8_lossy(&o.stdout).lines() {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
            if let Some(exe) = v["executable"].as_str() {
                let p = PathBuf::from(exe);
                if !objects.contains(&p) {
                    objects.push(p);
                }
            }
        }
    }
    if objects.is_empty() {
        return Err(tr("No se encuentran los ejecutables de las pruebas").into_owned());
    }
    let mut c = crate::sys::command(cov);
    c.args(["export", "-format=lcov"]).arg(format!("-instr-profile={}", merged.display()));
    c.arg(r"-ignore-filename-regex=(\.cargo[/\\]registry|[/\\]rustc[/\\]|\.rustup|[/\\]target[/\\])");
    c.arg(&objects[0]);
    for o in &objects[1..] {
        c.arg("-object").arg(o);
    }
    let o = c.output().map_err(|e| e.to_string())?;
    if !o.status.success() && o.stdout.is_empty() {
        return Err(String::from_utf8_lossy(&o.stderr).lines().next().unwrap_or("llvm-cov export").to_string());
    }
    std::fs::write(out, &o.stdout).map_err(|e| e.to_string())
}

fn is_js_test(p: &Path) -> bool {
    let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    n.contains(".test.") || n.contains(".spec.") || p.components().any(|c| c.as_os_str() == "__tests__")
}

/// `file:///ruta%20con%20espacios` → la ruta.
fn file_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let rest = if cfg!(windows) { rest.trim_start_matches('/') } else { rest };
    let b = rest.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        // (`get`: lo que sigue al «%» podría ser media letra)
        if let Some(v) = rest.get(i + 1..i + 3).filter(|_| b[i] == b'%').and_then(|h| u8::from_str_radix(h, 16).ok()) {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    Some(PathBuf::from(String::from_utf8_lossy(&out).into_owned()))
}

/// La cobertura de V8 (los `coverage-*.json` de `NODE_V8_COVERAGE`) → lcov,
/// de los ficheros de `root` (sin `node_modules` ni los de pruebas).
pub fn v8_report(dir: &Path, root: &Path) -> Result<String, String> {
    // Por fichero: los tramos (inicio, fin, veces) de todas las funciones.
    let mut ranges: std::collections::BTreeMap<PathBuf, Vec<(usize, usize, u64)>> = Default::default();
    for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten() {
        let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        for script in v["result"].as_array().into_iter().flatten() {
            let Some(path) = script["url"].as_str().and_then(file_url) else { continue };
            if !path.starts_with(root) || path.components().any(|c| c.as_os_str() == "node_modules") || is_js_test(&path) {
                continue;
            }
            let list = ranges.entry(path).or_default();
            for f in script["functions"].as_array().into_iter().flatten() {
                for r in f["ranges"].as_array().into_iter().flatten() {
                    let (Some(a), Some(b), Some(n)) = (r["startOffset"].as_u64(), r["endOffset"].as_u64(), r["count"].as_u64()) else { continue };
                    list.push((a as usize, b as usize, n));
                }
            }
        }
    }
    let mut out = String::new();
    for (path, list) in ranges {
        let Ok(src) = std::fs::read_to_string(&path) else { continue };
        let lines = v8_lines(&src, &list);
        if lines.is_empty() {
            continue;
        }
        lcov_record(&mut out, &path, &lines);
    }
    Ok(out)
}

/// (línea desde 1, veces) de las líneas con código: lo que dice el tramo más
/// pequeño que contiene su primer carácter. Las posiciones de V8 van en UTF-16.
fn v8_lines(src: &str, ranges: &[(usize, usize, u64)]) -> Vec<(usize, u64)> {
    let mut out: Vec<(usize, u64)> = Vec::new();
    let mut off = 0usize;
    let mut in_block_comment = false;
    for (i, line) in src.split('\n').enumerate() {
        let lead: usize = line.chars().take_while(|c| c.is_whitespace()).map(char::len_utf16).sum();
        let t = line.trim();
        let start = off + lead;
        off += line.chars().map(char::len_utf16).sum::<usize>() + 1;
        if in_block_comment {
            if t.contains("*/") {
                in_block_comment = false;
            }
            continue;
        }
        if t.starts_with("/*") {
            in_block_comment = !t.contains("*/");
            continue;
        }
        if t.is_empty() || t.starts_with("//") || matches!(t, "}" | "};" | "})" | "});" | "{" | ")" | ");" | "]" | "];") {
            continue;
        }
        let best = ranges.iter().filter(|(a, b, _)| *a <= start && start < *b).min_by_key(|(a, b, _)| b - a);
        if let Some(&(_, _, n)) = best {
            match out.last_mut() {
                Some(last) if last.0 == i + 1 => last.1 = last.1.max(n),
                _ => out.push((i + 1, n)),
            }
        }
    }
    out
}

fn lcov_record(out: &mut String, path: &Path, lines: &[(usize, u64)]) {
    use std::fmt::Write;
    let _ = writeln!(out, "SF:{}", path.display());
    for (l, n) in lines {
        let _ = writeln!(out, "DA:{l},{n}");
    }
    let hit = lines.iter().filter(|(_, n)| *n > 0).count();
    let _ = writeln!(out, "LF:{}\nLH:{hit}\nend_of_record", lines.len());
}

/// El gcov que entiende lo de ese compilador: `/usr/bin/cc` → `/usr/bin/gcov`,
/// `g++-14` → `gcov-14` y, con clang, `llvm-cov gcov`.
fn gcov_beside(compiler: &Path) -> Option<Vec<PathBuf>> {
    let name = compiler.file_name()?.to_string_lossy().into_owned();
    let exe = |n: String| Some(compiler.with_file_name(n)).filter(|p| p.is_file());
    if name.contains("clang") {
        let ver = name.rsplit_once('-').map(|x| x.1).filter(|v| v.parse::<u32>().is_ok());
        let own = ver.and_then(|v| exe(format!("llvm-cov-{v}"))).or_else(|| exe(if cfg!(windows) { "llvm-cov.exe".into() } else { "llvm-cov".into() }));
        return Some(vec![own.or_else(|| llvm_tool("llvm-cov"))?, "gcov".into()]);
    }
    let own = ["g++", "gcc", "c++", "cc"].iter().filter(|c| name.contains(*c)).find_map(|c| exe(name.replacen(c, "gcov", 1)));
    own.map(|p| vec![p])
}

/// El de lo compilado en `build`: CMake apunta con qué compilador lo ha hecho.
fn gcov_tool(build: &Path) -> Option<Vec<PathBuf>> {
    let cache = std::fs::read_to_string(build.join("CMakeCache.txt")).unwrap_or_default();
    let set = |k: &str| cache.lines().find_map(|l| Some(l.strip_prefix(k)?.strip_prefix(':')?.split_once('=')?.1.trim())).filter(|v| !v.is_empty());
    let used = set("CMAKE_CXX_COMPILER").or_else(|| set("CMAKE_C_COMPILER")).map(PathBuf::from);
    used.and_then(|c| gcov_beside(&c)).or_else(|| have("gcov").then(|| vec!["gcov".into()]))
}

/// gcov por cada objeto de `build`: las líneas de los fuentes de `root`. Los
/// que no ha usado ninguna prueba cuentan también, sin recorrer.
fn gcov_report(build: &Path, root: &Path) -> Result<String, String> {
    let Some(tool) = gcov_tool(build) else {
        return Err(tr("No está gcov (viene con GCC / GNAT)").into_owned());
    };
    let (mut gcnos, mut ran) = (Vec::new(), false);
    let mut todo = vec![build.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|e| e == "gcno") {
                gcnos.push(p);
            } else {
                ran |= p.extension().is_some_and(|e| e == "gcda");
            }
        }
    }
    if !ran {
        return Err(tr("Los programas no han dejado datos de cobertura (.gcda)").into_owned());
    }
    let mut all: std::collections::BTreeMap<PathBuf, std::collections::BTreeMap<usize, u64>> = Default::default();
    for g in &gcnos {
        let obj = g.parent().unwrap_or(build);
        let o = crate::sys::command(&tool[0]).args(&tool[1..]).args(["-t", "-o"]).arg(obj).arg(g).current_dir(root).output().map_err(|e| e.to_string())?;
        for (src, lines) in parse_gcov(&String::from_utf8_lossy(&o.stdout)) {
            let p = if Path::new(&src).is_absolute() { PathBuf::from(&src) } else { root.join(&src) };
            if !p.starts_with(root) || p.starts_with(build) {
                continue;
            }
            let e = all.entry(p).or_default();
            for (l, n) in lines {
                let v = e.entry(l).or_insert(0);
                *v = (*v).max(n);
            }
        }
    }
    let mut out = String::new();
    for (p, lines) in all {
        let v: Vec<(usize, u64)> = lines.into_iter().collect();
        lcov_record(&mut out, &p, &v);
    }
    Ok(out)
}

/// La salida de `gcov -t`: por cada fuente, (línea, veces) de las que tienen código.
pub fn parse_gcov(text: &str) -> Vec<(String, Vec<(usize, u64)>)> {
    let mut out: Vec<(String, Vec<(usize, u64)>)> = Vec::new();
    for raw in text.lines() {
        let mut parts = raw.splitn(3, ':');
        let (Some(count), Some(num), rest) = (parts.next(), parts.next(), parts.next()) else { continue };
        let (count, Ok(num)) = (count.trim(), num.trim().parse::<usize>()) else { continue };
        if num == 0 {
            if let Some(src) = rest.and_then(|r| r.strip_prefix("Source:")) {
                out.push((src.trim().to_string(), Vec::new()));
            }
            continue;
        }
        let Some(cur) = out.last_mut() else { continue };
        let n = match count {
            "-" => continue,
            c if c.starts_with('#') || c.starts_with('=') => 0,
            c => c.trim_end_matches('*').parse().unwrap_or(1),
        };
        cur.1.push((num, n));
    }
    out
}

/// El informe en HTML: el resumen y, por fichero, el código con sus líneas
/// coloreadas. Todo en un fichero, sin nada de fuera.
pub fn html_report(files: &[FileCov], root: &Path, from: &str) -> String {
    use std::fmt::Write;
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let rel = |p: &Path| p.strip_prefix(root).unwrap_or(p).display().to_string();
    let (hit, total) = files.iter().fold((0, 0), |(a, b), f| (a + f.covered, b + f.total));
    let pct = |a: usize, b: usize| if b == 0 { 100.0 } else { a as f32 * 100.0 / b as f32 };
    let class = |p: f32| if p >= 80.0 { "alta" } else if p >= 50.0 { "media" } else { "baja" };
    let mut h = String::new();
    let title = format!("{} · {}", tr("Cobertura"), root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let _ = write!(
        h,
        r#"<!DOCTYPE html>
<html lang="es"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{t}</title>
<style>
:root {{ --bg:#14181a; --fg:#d8dee4; --muted:#8a949c; --card:#1d2326; --line:#2a3236; --ok:#3fb950; --no:#f85149; --part:#d29922; }}
@media (prefers-color-scheme: light) {{ :root {{ --bg:#fafbfc; --fg:#1f2328; --muted:#59636e; --card:#fff; --line:#d8dee4; }} }}
* {{ box-sizing:border-box; }}
body {{ margin:0; font:15px/1.5 system-ui,sans-serif; background:var(--bg); color:var(--fg); }}
main {{ max-width:1100px; margin:0 auto; padding:32px 24px 64px; }}
h1 {{ font-size:24px; margin:0 0 4px; }} h2 {{ font-size:17px; margin:0; }}
.sub {{ color:var(--muted); margin-bottom:24px; }}
.total {{ font-size:44px; font-weight:700; }}
table {{ width:100%; border-collapse:collapse; background:var(--card); border:1px solid var(--line); border-radius:8px; overflow:hidden; }}
th, td {{ padding:8px 12px; border-bottom:1px solid var(--line); text-align:left; }} th {{ color:var(--muted); font-weight:600; }}
td.n {{ text-align:right; font-variant-numeric:tabular-nums; }}
.bar {{ width:140px; height:8px; background:var(--line); border-radius:4px; overflow:hidden; }} .bar i {{ display:block; height:100%; }}
.alta {{ color:var(--ok); }} .media {{ color:var(--part); }} .baja {{ color:var(--no); }}
.bar .alta {{ background:var(--ok); }} .bar .media {{ background:var(--part); }} .bar .baja {{ background:var(--no); }}
a {{ color:inherit; }}
section {{ margin-top:36px; }} section header {{ display:flex; gap:12px; align-items:baseline; margin-bottom:8px; }}
pre {{ margin:0; background:var(--card); border:1px solid var(--line); border-radius:8px; overflow:auto; font:13px/1.45 ui-monospace,monospace; }}
pre span {{ display:block; padding:0 12px 0 0; white-space:pre; }} pre b {{ display:inline-block; width:52px; padding-right:12px; text-align:right; color:var(--muted); font-weight:400; user-select:none; }}
.c {{ background:rgba(63,185,80,.13); box-shadow:inset 3px 0 var(--ok); }} .u {{ background:rgba(248,81,73,.15); box-shadow:inset 3px 0 var(--no); }} .p {{ background:rgba(210,153,34,.16); box-shadow:inset 3px 0 var(--part); }}
.why {{ color:var(--part); font-style:italic; }}
</style></head><body><main>
<h1>{t}</h1>
<div class="sub">{from} · {date}</div>
<div class="total {cls}">{p:.1} %</div>
<div class="sub">{hit} {de} {total} {lineas}</div>
<table><tr><th>{fichero}</th><th></th><th class="n">%</th><th class="n">{lineas}</th></tr>
"#,
        t = esc(&title),
        from = esc(from),
        date = crate::templates::today().0,
        cls = class(pct(hit, total)),
        p = pct(hit, total),
        de = tr("de"),
        lineas = tr("líneas"),
        fichero = tr("Fichero"),
    );
    for (i, f) in files.iter().enumerate() {
        let p = f.percent();
        let _ = writeln!(
            h,
            r##"<tr><td><a href="#f{i}">{name}</a></td><td><div class="bar"><i class="{c}" style="width:{p:.0}%"></i></div></td><td class="n {c}">{p:.1}</td><td class="n">{a}/{b}</td></tr>"##,
            name = esc(&rel(&f.path)),
            c = class(p),
            a = f.covered,
            b = f.total
        );
    }
    h.push_str("</table>\n");
    for (i, f) in files.iter().enumerate() {
        let p = f.percent();
        let _ = write!(h, r#"<section id="f{i}"><header><h2>{}</h2><span class="{}">{p:.1} %</span></header><pre>"#, esc(&rel(&f.path)), class(p));
        let marks: HashMap<usize, u8> = f.lines.iter().copied().collect();
        let src = std::fs::read_to_string(&f.path).unwrap_or_default();
        for (n, line) in src.lines().enumerate() {
            let cls = match marks.get(&n) {
                Some(b'+') => " class=\"c\"",
                Some(b'-') => " class=\"u\"",
                Some(b'!') => " class=\"p\"",
                _ => "",
            };
            let why = f.notes.get(&n).map(|v| format!("  <i class=\"why\">← {}</i>", esc(&v.join("; ")))).unwrap_or_default();
            let _ = write!(h, "<span{cls}><b>{}</b>{}{why}</span>", n + 1, esc(line));
        }
        h.push_str("</pre></section>\n");
    }
    h.push_str("</main></body></html>\n");
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    /// En las pruebas no hay un `cid` al que llamar: un guion que lanza estas
    /// mismas pruebas pidiéndoles solo que hagan de él.
    #[cfg(unix)]
    pub(super) fn stand_in() -> Option<PathBuf> {
        use std::os::unix::fs::PermissionsExt;
        static AT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        AT.get_or_init(|| {
            let me = std::env::current_exe().ok()?;
            let p = me.with_extension("ayudante.sh");
            let text = format!("#!/bin/bash\nCID_AYUDANTE=\"$(printf '%s\\037' \"${{@:2}}\")\" exec {} --ignored --exact coverage::tests::hace_de_cid --nocapture\n", q(me));
            std::fs::write(&p, text).ok()?;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).ok()?;
            Some(p)
        })
        .clone()
    }

    #[test]
    #[ignore = "la lanza `stand_in`"]
    fn hace_de_cid() {
        let Ok(a) = std::env::var("CID_AYUDANTE") else { return };
        let a: Vec<String> = a.split('\u{1f}').filter(|a| !a.is_empty()).map(str::to_string).collect();
        assert_eq!(helper(&a), 0);
    }

    #[test]
    fn el_gcov_de_cada_compilador() {
        let d = std::env::temp_dir().join(format!("cid-gcov-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let llvm = if cfg!(windows) { "llvm-cov.exe" } else { "llvm-cov" };
        for f in ["gcov", "gcov-14", "x86_64-w64-mingw32-gcov", llvm] {
            std::fs::write(d.join(f), "").unwrap();
        }
        let is = |c: &str| gcov_beside(&d.join(c)).map(|v| v.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>().join(" "));
        for (c, g) in [("cc", "gcov"), ("g++", "gcov"), ("gcc-14", "gcov-14"), ("x86_64-w64-mingw32-g++", "x86_64-w64-mingw32-gcov"), ("clang++", &format!("{llvm} gcov"))] {
            assert_eq!(is(c).as_deref(), Some(g), "{c}");
        }
        assert_eq!((is("g++-15"), is("tcc-9")), (None, None));
        std::fs::write(d.join("CMakeCache.txt"), format!("# x\nCMAKE_C_COMPILER:FILEPATH={}\nCMAKE_CXX_COMPILER:FILEPATH=\n", d.join("gcc-14").display())).unwrap();
        assert_eq!(gcov_tool(&d), Some(vec![d.join("gcov-14")]));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn lee_un_xcov() {
        let text = "/p/src/pilas.adb:\n67% of 3 lines covered\nCoverage level: stmt+decision\n   1 .: package body Pilas is\n   2 +:    procedure Meter is\n   4 -:       X := 1;\nstatement \"X := 1\" at 4:7 not executed\n   5 !:       if A then\ndecision \"A\" at 5:10 outcome TRUE never exercised\n   6 .:    end Meter;\n";
        let (head, lines, notes) = parse_xcov(text);
        assert_eq!(head.as_deref(), Some("/p/src/pilas.adb"));
        assert_eq!(lines, vec![(1, b'+'), (3, b'-'), (4, b'!')]);
        assert_eq!(notes[&3], vec!["statement \"X := 1\" at 4:7 not executed".to_string()]);
        assert_eq!(notes[&4].len(), 1);
        let f = FileCov::new("/p".into(), lines, notes);
        assert_eq!((f.covered, f.total), (1, 3));
        assert_eq!(f.first_gap(), 3);
        assert!((f.percent() - 33.3).abs() < 0.1);
    }

    #[test]
    fn lee_gcov_y_v8() {
        let g = "        -:    0:Source:src/pilas.adb\n        -:    1:package body Pilas is\n        3:    5:      if X then\n    #####:    6:         null;\n       2*:    8:   end if;\n";
        let r = parse_gcov(g);
        assert_eq!(r[0].0, "src/pilas.adb");
        assert_eq!(r[0].1, vec![(5, 3), (6, 0), (8, 2)]);
        let src = "function f(x) {\n  if (x) {\n    return 1;\n  }\n  return 2;\n}\nf(0);\n";
        // El script entero una vez, f una vez y el bloque del if nunca.
        let ranges = [(0, src.len(), 1), (0, 52, 1), (24, 39, 0)];
        let l = v8_lines(src, &ranges);
        assert_eq!(l, vec![(1, 1), (2, 1), (3, 0), (5, 1), (7, 1)]);
        assert_eq!(file_url("file:///tmp/a%20b/c.js"), Some(PathBuf::from(if cfg!(windows) { "tmp/a b/c.js" } else { "/tmp/a b/c.js" })));
    }

    #[test]
    fn lee_lcov_y_go() {
        let lcov = "TN:\nSF:src/a.rs\nDA:1,3\nDA:2,0\nDA:3,1\nBRDA:3,0,0,1\nBRDA:3,0,1,0\nend_of_record\nSF:/x/b.py\nDA:5,1\nend_of_record\n";
        let r = parse_lcov(lcov);
        assert_eq!(r.len(), 2);
        let (name, mut lines, notes) = r[0].clone();
        lines.sort();
        assert_eq!(name, "src/a.rs");
        assert_eq!(lines, vec![(0, b'+'), (1, b'-'), (2, b'!')]);
        assert!(notes.contains_key(&2));
        let go = "mode: set\nej.com/m/a.go:3.14,5.2 2 1\nej.com/m/a.go:7.1,8.2 1 0\n";
        let g = parse_go(go);
        let mut lines = g[0].1.clone();
        lines.sort();
        assert_eq!(g[0].0, "ej.com/m/a.go");
        assert_eq!(lines, vec![(2, b'+'), (3, b'+'), (4, b'+'), (6, b'-'), (7, b'-')]);
    }
}
