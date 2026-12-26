//! Plantillas para los ficheros nuevos (al crearlos desde el explorador):
//! una cabecera con la licencia, si se ha elegido una en Ajustes, y lo de
//! siempre de cada lenguaje (el `main` de C, la guarda de un `.h`…). Las
//! propias van en `~/.config/cid/plantillas/`: `plantilla.<ext>` para una
//! extensión o el nombre entero (`Makefile`, `README.md`). Variables:
//! `${nombre}`, `${fichero}`, `${fecha}`, `${año}`, `${autor}`, `${licencia}`,
//! `${GUARDA}` y `${cursor}` (donde se queda el cursor).

use std::path::{Path, PathBuf};
use std::process::Stdio;

/// Lo que viene con Cid, por extensión.
pub(crate) fn builtin(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "c" => "#include <stdio.h>\n\nint main(void)\n{\n    ${cursor}\n    return 0;\n}\n",
        "cpp" | "cc" | "cxx" => "#include <iostream>\n\nint main()\n{\n    ${cursor}\n    return 0;\n}\n",
        "h" | "hpp" | "hh" => "#ifndef ${GUARDA}\n#define ${GUARDA}\n\n${cursor}\n\n#endif /* ${GUARDA} */\n",
        "py" => "def main():\n    ${cursor}\n\n\nif __name__ == \"__main__\":\n    main()\n",
        "go" => "package main\n\nimport \"fmt\"\n\nfunc main() {\n\tfmt.Println(\"${cursor}\")\n}\n",
        "sh" | "bash" => "#!/usr/bin/env bash\nset -euo pipefail\n\n${cursor}\n",
        "java" => "public class ${nombre} {\n    public static void main(String[] args) {\n        ${cursor}\n    }\n}\n",
        "html" | "htm" => "<!DOCTYPE html>\n<html lang=\"es\">\n<head>\n  <meta charset=\"utf-8\">\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n  <title>${nombre}</title>\n</head>\n<body>\n  ${cursor}\n</body>\n</html>\n",
        "md" => "# ${nombre}\n\n${cursor}\n",
        "adb" => "procedure ${nombre} is\nbegin\n   ${cursor}\n   null;\nend ${nombre};\n",
        "ads" => "package ${nombre} is\n\n   ${cursor}\n\nend ${nombre};\n",
        "gpr" => "project ${nombre} is\n   for Source_Dirs use (\"src\");\n   for Object_Dir use \"obj\";\n   for Exec_Dir use \"bin\";\n   for Main use (\"${cursor}main.adb\");\nend ${nombre};\n",
        "f90" | "f95" | "f03" | "f08" => "program ${nombre}\n    implicit none\n    ${cursor}\nend program ${nombre}\n",
        "tex" => "\\documentclass[a4paper,12pt]{article}\n\\usepackage[utf8]{inputenc}\n\\usepackage[T1]{fontenc}\n\\usepackage[spanish]{babel}\n\\usepackage{amsmath}\n\\usepackage{graphicx}\n\\usepackage{hyperref}\n\n\\title{${nombre}}\n\\author{${autor}}\n\\date{\\today}\n\n\\begin{document}\n\n\\maketitle\n\n\\section{Introducción}\n\n${cursor}\n\n\\end{document}\n",
        "zig" => "const std = @import(\"std\");\n\npub fn main() !void {\n    ${cursor}\n}\n",
        _ => return None,
    })
}

/// Cómo se comenta una línea en ese lenguaje (para la cabecera).
fn comment(ext: &str) -> Option<(&'static str, &'static str)> {
    Some(match ext {
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "rs" | "go" | "java" | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "kt" | "swift" | "zig"
        | "cs" | "dart" | "scala" => ("// ", ""),
        "py" | "sh" | "bash" | "zsh" | "rb" | "pl" | "r" | "toml" | "yaml" | "yml" | "cmake" | "nix" | "jl" | "ex" | "exs" => ("# ", ""),
        "lua" | "sql" | "hs" | "adb" | "ads" | "gpr" | "vhd" => ("-- ", ""),
        "tex" | "sty" | "cls" | "bib" => ("% ", ""),
        "f90" | "f95" | "f03" | "f08" => ("! ", ""),
        "css" | "scss" => ("/* ", " */"),
        "html" | "htm" | "xml" | "svg" | "vue" => ("<!-- ", " -->"),
        _ => return None,
    })
}

fn user_dir() -> Option<PathBuf> {
    Some(crate::sys::config_base()?.join("cid").join("plantillas"))
}

/// El nombre de quien escribe: el de git, o el del usuario.
fn author(dir: &Path) -> String {
    crate::sys::command("git")
        .args(["config", "user.name"])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("USER").ok().or_else(|| std::env::var("USERNAME").ok()))
        .unwrap_or_default()
}

pub(crate) fn today() -> (String, String) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    // Días desde 1970 → fecha (algoritmo de Howard Hinnant), en UTC.
    let z = now.div_euclid(86400) + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (format!("{y:04}-{m:02}-{d:02}"), y.to_string())
}

/// La plantilla propia de una extensión (`plantilla.<ext>`), si la hay.
pub fn user_template(ext: &str) -> Option<String> {
    std::fs::read_to_string(user_dir()?.join(format!("plantilla.{ext}"))).ok()
}

/// El texto de un fichero nuevo y dónde va el cursor (en caracteres), o nada.
#[cfg(test)]
pub fn for_new(path: &Path, license: &str) -> Option<(String, usize)> {
    for_new_with(path, license, None)
}

/// Igual, con una plantilla dada (la elegida en Plantillas…).
pub fn for_new_with(path: &Path, license: &str, given: Option<String>) -> Option<(String, usize)> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let user = match &given {
        Some(_) => None,
        None => {
            user_dir().and_then(|d| std::fs::read_to_string(d.join(&name)).ok().or_else(|| std::fs::read_to_string(d.join(format!("plantilla.{ext}"))).ok()))
        }
    };
    let body = given.or_else(|| user.clone()).or_else(|| builtin(&ext).map(String::from));
    let license = license.trim();
    let header = match (comment(&ext), license.is_empty()) {
        (Some((a, b)), false) if user.is_none() => {
            let mut h = format!("{a}SPDX-License-Identifier: ${{licencia}}{b}\n{a}Copyright (c) ${{año}} ${{autor}}{b}\n");
            // El #! tiene que ir el primero.
            if body.as_deref().is_some_and(|t| t.starts_with("#!")) {
                h = format!("\n{}", h.trim_end());
            }
            Some(h)
        }
        _ => None,
    };
    if body.is_none() && header.is_none() {
        return None;
    }
    let mut text = match (header, body) {
        (Some(h), Some(b)) if b.starts_with("#!") => {
            let (first, rest) = b.split_once('\n').unwrap_or((&b, ""));
            format!("{first}{h}\n{rest}")
        }
        (Some(h), Some(b)) => format!("{h}\n{b}"),
        (Some(h), None) => format!("{h}\n${{cursor}}"),
        (None, Some(b)) => b,
        (None, None) => unreachable!(),
    };
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let guard: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect();
    let (date, year) = today();
    let dir = path.parent().unwrap_or(Path::new("."));
    for (k, v) in
        [("${nombre}", stem.as_str()), ("${fichero}", name.as_str()), ("${fecha}", &date), ("${año}", &year), ("${licencia}", license), ("${GUARDA}", &guard)]
    {
        text = text.replace(k, v);
    }
    if text.contains("${autor}") {
        text = text.replace("${autor}", &author(dir));
    }
    let at = text.find("${cursor}").map(|b| text[..b].chars().count()).unwrap_or_else(|| text.chars().count());
    Some((text.replacen("${cursor}", "", 1), at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_templates() {
        let (t, at) = for_new(Path::new("/tmp/x/lista.h"), "").unwrap();
        assert!(t.starts_with("#ifndef LISTA_H\n#define LISTA_H\n"), "{t}");
        assert_eq!(&t.chars().skip(at).take(10).collect::<String>(), "\n\n#endif /");
        let (t, _) = for_new(Path::new("/tmp/x/run.sh"), "MIT").unwrap();
        assert!(t.starts_with("#!/usr/bin/env bash\n# SPDX-License-Identifier: MIT\n# Copyright (c) 20"), "{t}");
        let (t, _) = for_new(Path::new("/tmp/x/Hola.java"), "").unwrap();
        assert!(t.contains("public class Hola {"));
        assert!(for_new(Path::new("/tmp/x/datos.csv"), "GPL-3.0-or-later").is_none());
        let (t, at) = for_new(Path::new("/tmp/x/lib.rs"), "GPL-3.0-or-later").unwrap();
        assert!(t.starts_with("// SPDX-License-Identifier: GPL-3.0-or-later\n"));
        assert_eq!(at, t.chars().count());
        assert_eq!(today().0.len(), 10);
    }
}
