//! Adivinar el lenguaje de un texto sin nombre (lo pegado en un documento
//! nuevo): por su primera línea (#!, <?xml) y, si no, por las construcciones
//! típicas de cada lenguaje. Devuelve una extensión, que es lo que
//! `Syntaxes::detect` sabe convertir en una gramática.

use regex::Regex;
use std::sync::OnceLock;

struct Lang {
    ext: &'static str,
    /// (patrón, peso): cada línea que casa suma su peso.
    rules: Vec<(Regex, i32)>,
}

fn langs() -> &'static [Lang] {
    static L: OnceLock<Vec<Lang>> = OnceLock::new();
    L.get_or_init(|| {
        let l = |ext: &'static str, rules: &[(&str, i32)]| Lang { ext, rules: rules.iter().map(|(r, w)| (Regex::new(r).expect("patrón"), *w)).collect() };
        vec![
            l("rs", &[(r"^\s*(pub(\(crate\))?\s+)?fn\s+\w+", 3), (r"^\s*let\s+(mut\s+)?\w+", 1), (r"^\s*use\s+(std|crate|super)::", 4), (r"^\s*impl(<.*>)?\s+\w+", 3), (r"\w+!\(", 1), (r"->\s*(Self|Option|Result|Vec|&|\w+)\s*\{?$", 1), (r"^\s*#\[(derive|test|cfg)", 4), (r"&mut\s", 2), (r"^\s*(pub\s+)?(struct|enum|trait|mod)\s+\w+", 2)]),
            l("py", &[(r"^\s*def\s+\w+\(.*\)\s*(->\s*.+)?:\s*$", 4), (r"^\s*(from\s+[\w.]+\s+)?import\s+\w+", 2), (r"^\s*(if|elif|while|for|with|try|except|else)\b.*:\s*$", 1), (r"\bself\.", 1), (r"^\s*class\s+\w+(\(.*\))?:\s*$", 4), (r"^\s*print\(", 1), (r"^\s*elif\b", 3), (r"\bNone\b|\bTrue\b|\bFalse\b", 1)]),
            l("c", &[(r"^\s*#\s*include\s*<\w+\.h>", 4), (r"^\s*(int|void|char|static|unsigned|long|double|float)\s+\**\w+\s*\(", 2), (r"\bprintf\s*\(", 2), (r"\bmalloc\s*\(|\bfree\s*\(", 2), (r"^\s*#\s*define\s", 2), (r"->\w+", 1), (r"\bNULL\b", 1)]),
            l("cpp", &[(r"^\s*#\s*include\s*<(iostream|vector|string|map|memory|algorithm)>", 5), (r"\bstd::", 3), (r"^\s*(class|namespace|template)\b", 2), (r"\bcout\s*<<|\bcin\s*>>", 4), (r"\bnullptr\b|\bauto\b", 1), (r"^\s*public:|^\s*private:", 3)]),
            l("java", &[(r"^\s*(public|private|protected)\s+(static\s+)?(final\s+)?[\w<>\[\]]+\s+\w+\s*\(", 3), (r"^\s*(public\s+)?class\s+\w+", 2), (r"System\.out\.print", 4), (r"^\s*import\s+java\.", 5), (r"^\s*package\s+[\w.]+;", 4), (r"@Override", 3)]),
            l("go", &[(r"^\s*package\s+\w+\s*$", 4), (r"^\s*func\s+(\(.*\)\s*)?\w+\(", 4), (r":=", 1), (r"\bfmt\.", 3), (r"^\s*import\s+\(", 3), (r"\berr\s*!=\s*nil\b", 4)]),
            l("js", &[(r"^\s*(const|let|var)\s+\w+\s*=", 2), (r"^\s*function\s+\w+\s*\(", 3), (r"=>\s*\{?", 1), (r"console\.log\(", 4), (r"\brequire\(|^\s*module\.exports", 3), (r"^\s*export\s+(default\s+)?(function|const|class)", 2), (r"\bdocument\.|\bwindow\.", 3), (r"===|!==", 2)]),
            l("ts", &[(r":\s*(string|number|boolean|void|any)\b", 3), (r"^\s*(export\s+)?(interface|type)\s+\w+", 3), (r"^\s*import\s+.*\s+from\s+['\x22]", 1), (r"<\w+>\(|\bas\s+\w+", 1)]),
            l("sh", &[(r"^\s*(if|while)\s+\[\[?\s", 3), (r"^\s*(fi|done|esac)\s*$", 4), (r"^\s*echo\s", 2), (r"\$\(|\$\{\w+", 2), (r"^\s*export\s+\w+=", 3), (r";\s*then\s*$|^\s*then\s*$", 3)]),
            l("sql", &[(r"(?i)^\s*select\s.+\sfrom\s", 5), (r"(?i)^\s*(insert\s+into|update\s+\w+\s+set|delete\s+from)\b", 5), (r"(?i)^\s*create\s+(table|index|view)\b", 5), (r"(?i)\b(where|group by|order by|join)\b", 1)]),
            l("html", &[(r"(?i)<!doctype\s+html", 8), (r"(?i)</?(html|head|body|div|span|p|a|ul|li|script|style)\b[^>]*>", 2)]),
            l("css", &[(r"^\s*[.#]?[\w-]+(\s*[,>+~]?\s*[.#]?[\w-]+)*\s*\{\s*$", 2), (r"^\s*[\w-]+\s*:\s*[^;]+;\s*$", 2), (r"@media|@import|!important", 3)]),
            l("json", &[]),
            l("yaml", &[(r"^\s*[\w-]+:\s+\S", 1), (r"^\s*-\s+\w", 1), (r"^---\s*$", 3), (r"^\s*[\w-]+:\s*$", 1)]),
            l("toml", &[(r"^\s*\[[\w.\-]+\]\s*$", 3), (r#"^\s*[\w-]+\s*=\s*("|\d|\[|true|false|\{)"#, 2)]),
            l("md", &[(r"^#{1,6}\s+\S", 3), (r"^\s*[-*]\s+\S", 1), (r"^```", 4), (r"\*\*\S.*\S\*\*|\[.+\]\(.+\)", 2), (r"^>\s", 1)]),
            l("adb", &[(r"(?i)^\s*(procedure|function)\s+\w+.*\bis\s*$", 5), (r"(?i)^\s*with\s+[\w.]+;", 3), (r"(?i)^\s*end\s+\w*;\s*$", 3), (r"(?i)^\s*begin\s*$", 2), (r"(?i)\bpackage\s+(body\s+)?\w+\s+is\b", 5)]),
            l("php", &[(r"<\?php", 10), (r"\$\w+\s*=", 1)]),
            l("rb", &[(r"^\s*def\s+\w+(\(.*\))?\s*$", 2), (r"^\s*end\s*$", 1), (r"^\s*require\s+['\x22]", 2), (r"\bputs\s", 3), (r"\bdo\s*\|\w+\|", 4)]),
            l("lua", &[(r"^\s*local\s+\w+\s*=", 3), (r"^\s*(local\s+)?function\s+[\w.:]+\(", 2), (r"\bthen\s*$", 1), (r"~=", 2)]),
        ]
    })
}

/// La extensión del lenguaje que parece `text`, si lo parece claramente.
pub fn guess(text: &str) -> Option<&'static str> {
    let t = text.trim();
    if t.len() < 8 {
        return None;
    }
    let first = t.lines().next().unwrap_or("");
    if first.starts_with("#!") {
        let interp = first.rsplit(['/', ' ']).next().unwrap_or("");
        return Some(match interp {
            i if i.starts_with("python") => "py",
            i if i.starts_with("node") => "js",
            "ruby" => "rb",
            "lua" => "lua",
            _ => "sh",
        });
    }
    if first.starts_with("<?xml") {
        return Some("xml");
    }
    let wrapped = (t.starts_with('{') && t.ends_with('}')) || (t.starts_with('[') && t.ends_with(']'));
    if wrapped && serde_json::from_str::<serde_json::Value>(t).is_ok() {
        return Some("json");
    }
    let lines: Vec<&str> = t.lines().take(400).collect();
    let mut best: Option<(&'static str, i32)> = None;
    let mut scores: Vec<(&'static str, i32)> = Vec::new();
    for lang in langs() {
        let mut score = 0;
        for line in &lines {
            for (re, w) in &lang.rules {
                if re.is_match(line) {
                    score += w;
                }
            }
        }
        scores.push((lang.ext, score));
    }
    // C++ lleva casi todo lo de C, y TypeScript lo de JavaScript: se suman.
    let get = |e: &str, s: &[(&str, i32)]| s.iter().find(|x| x.0 == e).map(|x| x.1).unwrap_or(0);
    let c = get("c", &scores);
    let js = get("js", &scores);
    for s in scores.iter_mut() {
        if s.0 == "cpp" && s.1 > 0 {
            s.1 += c;
        }
        if s.0 == "ts" && s.1 > 0 {
            s.1 += js;
        }
    }
    for (ext, score) in scores {
        if best.is_none_or(|b| score > b.1) {
            best = Some((ext, score));
        }
    }
    // Hace falta algo de seguridad: varias pistas, no una línea suelta.
    best.filter(|b| b.1 >= 5 || (lines.len() <= 3 && b.1 >= 3)).map(|b| b.0)
}

#[cfg(test)]
mod tests {
    use super::guess;

    #[test]
    fn adivina() {
        assert_eq!(guess("use std::io;\n\nfn main() {\n    let mut x = 1;\n    println!(\"{x}\");\n}\n"), Some("rs"));
        assert_eq!(guess("import os\n\ndef main():\n    if True:\n        print(os.getcwd())\n"), Some("py"));
        assert_eq!(guess("#include <stdio.h>\n\nint main(void) {\n    printf(\"hola\\n\");\n    return 0;\n}\n"), Some("c"));
        assert_eq!(guess("#include <iostream>\nint main() {\n  std::cout << \"hola\";\n}\n"), Some("cpp"));
        assert_eq!(guess("const x = require('fs');\nfunction f(a) {\n  console.log(a === 1);\n}\n"), Some("js"));
        assert_eq!(guess("SELECT nombre, edad FROM personas WHERE edad > 30 ORDER BY edad;"), Some("sql"));
        assert_eq!(guess("{\"a\": 1, \"b\": [true, null]}"), Some("json"));
        assert_eq!(guess("#!/bin/bash\necho hola\n"), Some("sh"));
        assert_eq!(guess("# Título\n\nUn párrafo con **negrita** y un [enlace](http://x.y).\n\n- uno\n- dos\n"), Some("md"));
        assert_eq!(guess("package main\n\nimport \"fmt\"\n\nfunc main() {\n\tfmt.Println(\"hola\")\n}\n"), Some("go"));
        // Prosa normal: nada.
        assert_eq!(guess("Querida Ana: te escribo para contarte que el viaje fue muy bien y que volvemos el martes."), None);
    }
}
