//! El Python de cada proyecto: el de su entorno (`.venv` o `venv`) si lo tiene
//! y, si no, el del sistema; y qué módulos hay en él, para no contar con
//! pytest donde no está. Los módulos se buscan en el disco, sin ejecutar nada
//! del proyecto: un entorno descargado no es de fiar hasta que lo diga el
//! usuario.

use crate::run::q;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;

pub struct Py {
    /// Cómo se escribe en una orden lanzada desde la carpeta del proyecto.
    pub cmd: String,
    /// Tiene entorno propio.
    pub own: bool,
    paths: Vec<PathBuf>,
}

/// Dónde busca sus módulos el Python del sistema (se le pregunta una vez, y
/// desde «/»: con `-c` pone delante la carpeta actual).
fn system() -> &'static [PathBuf] {
    static PATHS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    PATHS.get_or_init(|| {
        let mut c = crate::sys::command(crate::sys::python());
        c.args(["-c", "import sys; print('\\n'.join(sys.path))"]).current_dir("/").stdin(Stdio::null()).stderr(Stdio::null());
        let out = c.output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        out.lines().map(PathBuf::from).filter(|p| p.is_dir() && p.parent().is_some()).collect()
    })
}

/// El entorno del proyecto, de `dir` hacia arriba hasta `root`.
fn env(dir: &Path, root: &Path) -> Option<PathBuf> {
    let bin = if cfg!(windows) { "Scripts/python.exe" } else { "bin/python" };
    let up = dir.ancestors().enumerate().take_while(|(i, d)| *i == 0 || d.starts_with(root)).map(|x| x.1);
    up.flat_map(|d| [d.join(".venv"), d.join("venv")]).find(|v| v.join(bin).is_file())
}

/// El que le toca a lo que se lance desde `dir`.
pub fn of(dir: &Path, root: &Path) -> Py {
    let Some(v) = env(dir, root) else {
        return Py { cmd: crate::sys::python().into(), own: false, paths: system().to_vec() };
    };
    let exe = if cfg!(windows) { v.join("Scripts").join("python.exe") } else { v.join("bin/python") };
    let libs = if cfg!(windows) { v.join("Lib") } else { v.join("lib") };
    let mut paths = vec![libs.join("site-packages")];
    paths.extend(std::fs::read_dir(&libs).into_iter().flatten().flatten().map(|e| e.path().join("site-packages")));
    // También la biblioteca de siempre (`venv`, `unittest`…) y, si lo dice, los del sistema.
    let all = std::fs::read_to_string(v.join("pyvenv.cfg"))
        .is_ok_and(|t| t.lines().any(|l| l.replace(' ', "").eq_ignore_ascii_case("include-system-site-packages=true")));
    paths.extend(system().iter().filter(|p| all || !["site-packages", "dist-packages"].iter().any(|n| p.ends_with(n))).cloned());
    let cmd = exe.strip_prefix(dir).unwrap_or(&exe);
    // Sin comillas si no hacen falta: esta orden se enseña.
    let plain = cmd.to_str().filter(|c| c.chars().all(|c| c.is_ascii_alphanumeric() || "./\\_-:".contains(c)));
    Py { cmd: plain.map_or_else(|| q(cmd), str::to_string), own: true, paths }
}

impl Py {
    pub fn has(&self, module: &str) -> bool {
        self.paths.iter().any(|p| p.join(module).is_dir() || p.join(format!("{module}.py")).is_file())
    }

    /// Con qué se pasan todas las pruebas de `dir`.
    pub fn tests(&self, dir: &Path) -> String {
        if self.has("pytest") {
            return "-m pytest -v".into();
        }
        // `unittest` no entra solo en una carpeta que no sea un paquete.
        let sub = ["tests", "test"].iter().find(|t| dir.join(t).is_dir()).map(|t| format!(" -s {t}")).unwrap_or_default();
        format!("-m unittest discover -v{sub}")
    }
}

/// Desde dónde se lanza una prueba: si está en `tests/`, desde la carpeta de
/// fuera (ahí está lo que importa).
pub fn home(path: &Path, root: &Path) -> PathBuf {
    let dir = path.parent().unwrap_or(root);
    let up = dir.ancestors().take_while(|d| d.starts_with(root) && *d != root);
    let tests = up.filter(|d| d.file_name().is_some_and(|n| n == "tests" || n == "test")).last();
    tests.and_then(Path::parent).unwrap_or(dir).to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_python_del_proyecto() {
        let root = std::env::temp_dir().join(format!("cid-pyenv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("tests/unidad")).unwrap();
        std::fs::create_dir_all(root.join("app")).unwrap();
        assert_eq!(home(&root.join("tests/unidad/test_a.py"), &root), root);
        assert_eq!(home(&root.join("app/test_a.py"), &root), root.join("app"));
        assert_eq!(home(&root.join("test_a.py"), &root), root);
        let sys = of(&root, &root);
        assert_eq!((sys.own, sys.cmd.as_str()), (false, crate::sys::python()));
        if crate::sys::have(crate::sys::python()) {
            assert!(sys.has("unittest") && sys.has("json") && !sys.has("patata_que_no_existe"));
        }
        // Con entorno: el suyo, también desde una carpeta de dentro.
        let (bin, site) =
            if cfg!(windows) { (".venv/Scripts/python.exe", ".venv/Lib/site-packages") } else { (".venv/bin/python", ".venv/lib/python3.14/site-packages") };
        std::fs::create_dir_all(root.join(bin).parent().unwrap()).unwrap();
        std::fs::write(root.join(bin), "").unwrap();
        std::fs::create_dir_all(root.join(site)).unwrap();
        let own = of(&root, &root);
        assert!(own.own && own.cmd.starts_with(".venv") && !own.has("pytest"));
        assert_eq!(own.tests(&root), "-m unittest discover -v -s tests");
        std::fs::create_dir_all(root.join(site).join("pytest")).unwrap();
        let own = of(&root.join("app"), &root);
        assert!(own.has("pytest") && own.cmd.contains(&*root.join(".venv").to_string_lossy()));
        assert_eq!(own.tests(&root), "-m pytest -v");
        let _ = std::fs::remove_dir_all(&root);
    }
}
