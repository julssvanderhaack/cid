//! Los esqueletos de código de cada lenguaje: un `switch`, un bucle, una
//! función... `\t` es una sangría (la del fichero) y `$0`, donde queda el cursor.

pub struct Snippet {
    pub label: &'static str,
    pub body: &'static str,
}

const fn s(label: &'static str, body: &'static str) -> Snippet {
    Snippet { label, body }
}

const C: &[Snippet] = &[
    s("if", "if ($0) {\n\t\n}"),
    s("if / else", "if ($0) {\n\t\n} else {\n\t\n}"),
    s("switch / case", "switch ($0) {\ncase 1:\n\tbreak;\ncase 2:\n\tbreak;\ndefault:\n\tbreak;\n}"),
    s("for", "for (int i = 0; i < $0; i++) {\n\t\n}"),
    s("while", "while ($0) {\n\t\n}"),
    s("do / while", "do {\n\t\n} while ($0);"),
    s("función", "void nombre($0)\n{\n\t\n}"),
    s("main", "int main(int argc, char **argv)\n{\n\t$0\n\treturn 0;\n}"),
    s("struct", "typedef struct {\n\t$0\n} Nombre;"),
    s("enum", "typedef enum {\n\t$0\n} Nombre;"),
    s("guarda de cabecera", "#ifndef NOMBRE_H\n#define NOMBRE_H\n\n$0\n\n#endif /* NOMBRE_H */"),
    s("#include", "#include <$0>"),
];

const CPP: &[Snippet] = &[
    s("if", "if ($0) {\n\t\n}"),
    s("if / else", "if ($0) {\n\t\n} else {\n\t\n}"),
    s("switch / case", "switch ($0) {\ncase 1:\n\tbreak;\ncase 2:\n\tbreak;\ndefault:\n\tbreak;\n}"),
    s("for", "for (int i = 0; i < $0; i++) {\n\t\n}"),
    s("for de rango", "for (const auto &x : $0) {\n\t\n}"),
    s("while", "while ($0) {\n\t\n}"),
    s("do / while", "do {\n\t\n} while ($0);"),
    s("función", "void nombre($0)\n{\n\t\n}"),
    s("main", "int main(int argc, char **argv)\n{\n\t$0\n\treturn 0;\n}"),
    s("class", "class Nombre {\npublic:\n\tNombre();\n\t~Nombre();\n\nprivate:\n\t$0\n};"),
    s("struct", "struct Nombre {\n\t$0\n};"),
    s("enum class", "enum class Nombre {\n\t$0\n};"),
    s("namespace", "namespace nombre {\n\n$0\n\n} // namespace nombre"),
    s("try / catch", "try {\n\t$0\n} catch (const std::exception &e) {\n\t\n}"),
    s("lambda", "auto f = [&]($0) {\n\t\n};"),
    s("guarda de cabecera", "#pragma once\n\n$0"),
];

const RUST: &[Snippet] = &[
    s("if", "if $0 {\n\t\n}"),
    s("if / else", "if $0 {\n\t\n} else {\n\t\n}"),
    s("if let", "if let Some(x) = $0 {\n\t\n}"),
    s("match", "match $0 {\n\tSome(x) => {}\n\tNone => {}\n}"),
    s("for", "for x in $0 {\n\t\n}"),
    s("while", "while $0 {\n\t\n}"),
    s("loop", "loop {\n\t$0\n}"),
    s("fn", "fn nombre($0) {\n\t\n}"),
    s("fn con Result", "fn nombre($0) -> Result<(), Error> {\n\tOk(())\n}"),
    s("struct", "#[derive(Debug, Clone)]\npub struct Nombre {\n\t$0\n}"),
    s("enum", "#[derive(Debug, Clone, Copy, PartialEq)]\npub enum Nombre {\n\t$0\n}"),
    s("impl", "impl Nombre {\n\tpub fn new() -> Self {\n\t\t$0\n\t}\n}"),
    s("trait", "pub trait Nombre {\n\tfn metodo(&self)$0;\n}"),
    s("módulo de tests", "#[cfg(test)]\nmod tests {\n\tuse super::*;\n\n\t#[test]\n\tfn prueba() {\n\t\t$0\n\t}\n}"),
    s("main", "fn main() {\n\t$0\n}"),
];

const PYTHON: &[Snippet] = &[
    s("if", "if $0:\n\tpass"),
    s("if / elif / else", "if $0:\n\tpass\nelif cond:\n\tpass\nelse:\n\tpass"),
    s("match / case", "match $0:\n\tcase 1:\n\t\tpass\n\tcase 2:\n\t\tpass\n\tcase _:\n\t\tpass"),
    s("for", "for x in $0:\n\tpass"),
    s("while", "while $0:\n\tpass"),
    s("def", "def nombre($0):\n\tpass"),
    s("class", "class Nombre:\n\tdef __init__(self$0):\n\t\tpass"),
    s("try / except", "try:\n\t$0\nexcept Exception as e:\n\traise"),
    s("with open", "with open($0) as f:\n\tpass"),
    s("main", "def main():\n\t$0\n\n\nif __name__ == \"__main__\":\n\tmain()"),
    s("lista por comprensión", "[x for x in $0 if x]"),
];

const JS: &[Snippet] = &[
    s("if", "if ($0) {\n\t\n}"),
    s("if / else", "if ($0) {\n\t\n} else {\n\t\n}"),
    s("switch / case", "switch ($0) {\n\tcase 1:\n\t\tbreak;\n\tcase 2:\n\t\tbreak;\n\tdefault:\n\t\tbreak;\n}"),
    s("for", "for (let i = 0; i < $0; i++) {\n\t\n}"),
    s("for of", "for (const x of $0) {\n\t\n}"),
    s("while", "while ($0) {\n\t\n}"),
    s("function", "function nombre($0) {\n\t\n}"),
    s("función flecha", "const nombre = ($0) => {\n\t\n};"),
    s("async function", "async function nombre($0) {\n\t\n}"),
    s("class", "class Nombre {\n\tconstructor($0) {\n\t\t\n\t}\n}"),
    s("try / catch", "try {\n\t$0\n} catch (e) {\n\t\n}"),
    s("import", "import { $0 } from \"\";"),
];

const JAVA: &[Snippet] = &[
    s("if", "if ($0) {\n\t\n}"),
    s("if / else", "if ($0) {\n\t\n} else {\n\t\n}"),
    s("switch / case", "switch ($0) {\n\tcase 1:\n\t\tbreak;\n\tcase 2:\n\t\tbreak;\n\tdefault:\n\t\tbreak;\n}"),
    s("for", "for (int i = 0; i < $0; i++) {\n\t\n}"),
    s("for each", "for (var x : $0) {\n\t\n}"),
    s("while", "while ($0) {\n\t\n}"),
    s("método", "public void nombre($0) {\n\t\n}"),
    s("class", "public class Nombre {\n\t$0\n}"),
    s("interface", "public interface Nombre {\n\t$0\n}"),
    s("try / catch", "try {\n\t$0\n} catch (Exception e) {\n\t\n}"),
    s("main", "public static void main(String[] args) {\n\t$0\n}"),
];

const GO: &[Snippet] = &[
    s("if", "if $0 {\n\t\n}"),
    s("if err", "if err != nil {\n\treturn $0err\n}"),
    s("switch / case", "switch $0 {\ncase 1:\n\t\ncase 2:\n\t\ndefault:\n\t\n}"),
    s("for", "for i := 0; i < $0; i++ {\n\t\n}"),
    s("for range", "for i, x := range $0 {\n\t\n}"),
    s("func", "func nombre($0) {\n\t\n}"),
    s("struct", "type Nombre struct {\n\t$0\n}"),
    s("interface", "type Nombre interface {\n\t$0\n}"),
    s("main", "package main\n\nfunc main() {\n\t$0\n}"),
];

const SHELL: &[Snippet] = &[
    s("if", "if [[ $0 ]]; then\n\t\nfi"),
    s("if / else", "if [[ $0 ]]; then\n\t\nelse\n\t\nfi"),
    s("case", "case \"$0\" in\n\tuno)\n\t\t;;\n\tdos)\n\t\t;;\n\t*)\n\t\t;;\nesac"),
    s("for", "for x in $0; do\n\t\ndone"),
    s("while", "while $0; do\n\t\ndone"),
    s("while read", "while IFS= read -r linea; do\n\t$0\ndone < fichero"),
    s("función", "nombre() {\n\t$0\n}"),
    s("cabecera", "#!/usr/bin/env bash\nset -euo pipefail\n\n$0"),
];

const HTML: &[Snippet] = &[
    s("documento", "<!DOCTYPE html>\n<html lang=\"es\">\n<head>\n\t<meta charset=\"utf-8\">\n\t<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\t<title>$0</title>\n</head>\n<body>\n\t\n</body>\n</html>"),
    s("div", "<div class=\"$0\">\n\t\n</div>"),
    s("enlace", "<a href=\"$0\"></a>"),
    s("imagen", "<img src=\"$0\" alt=\"\">"),
    s("lista", "<ul>\n\t<li>$0</li>\n\t<li></li>\n</ul>"),
    s("tabla", "<table>\n\t<thead>\n\t\t<tr><th>$0</th></tr>\n\t</thead>\n\t<tbody>\n\t\t<tr><td></td></tr>\n\t</tbody>\n</table>"),
    s("formulario", "<form action=\"$0\" method=\"post\">\n\t<label for=\"campo\">Campo</label>\n\t<input type=\"text\" id=\"campo\" name=\"campo\">\n\t<button type=\"submit\">Enviar</button>\n</form>"),
    s("script", "<script>\n\t$0\n</script>"),
    s("hoja de estilos", "<link rel=\"stylesheet\" href=\"$0\">"),
];

const CSS: &[Snippet] = &[
    s("regla", "$0 {\n\t\n}"),
    s("media query", "@media (max-width: $0) {\n\t\n}"),
    s("flex", "display: flex;\nalign-items: center;\njustify-content: $0;"),
    s("grid", "display: grid;\ngrid-template-columns: $0;\ngap: 1rem;"),
    s("variables", ":root {\n\t--$0: ;\n}"),
    s("keyframes", "@keyframes $0 {\n\tfrom {\n\t\t\n\t}\n\tto {\n\t\t\n\t}\n}"),
];

const PHP: &[Snippet] = &[
    s("if", "if ($0) {\n\t\n}"),
    s("if / else", "if ($0) {\n\t\n} else {\n\t\n}"),
    s("switch / case", "switch ($0) {\n\tcase 1:\n\t\tbreak;\n\tcase 2:\n\t\tbreak;\n\tdefault:\n\t\tbreak;\n}"),
    s("foreach", "foreach ($0 as $clave => $valor) {\n\t\n}"),
    s("for", "for ($i = 0; $i < $0; $i++) {\n\t\n}"),
    s("function", "function nombre($0)\n{\n\t\n}"),
    s("class", "class Nombre\n{\n\tpublic function __construct($0)\n\t{\n\t\t\n\t}\n}"),
    s("try / catch", "try {\n\t$0\n} catch (Exception $e) {\n\t\n}"),
];

const CSHARP: &[Snippet] = &[
    s("if", "if ($0)\n{\n\t\n}"),
    s("if / else", "if ($0)\n{\n\t\n}\nelse\n{\n\t\n}"),
    s("switch / case", "switch ($0)\n{\n\tcase 1:\n\t\tbreak;\n\tcase 2:\n\t\tbreak;\n\tdefault:\n\t\tbreak;\n}"),
    s("for", "for (int i = 0; i < $0; i++)\n{\n\t\n}"),
    s("foreach", "foreach (var x in $0)\n{\n\t\n}"),
    s("while", "while ($0)\n{\n\t\n}"),
    s("método", "public void Nombre($0)\n{\n\t\n}"),
    s("class", "public class Nombre\n{\n\t$0\n}"),
    s("try / catch", "try\n{\n\t$0\n}\ncatch (Exception e)\n{\n\t\n}"),
];

const LUA: &[Snippet] = &[
    s("if", "if $0 then\n\t\nend"),
    s("if / else", "if $0 then\n\t\nelse\n\t\nend"),
    s("for", "for i = 1, $0 do\n\t\nend"),
    s("for pairs", "for k, v in pairs($0) do\n\t\nend"),
    s("while", "while $0 do\n\t\nend"),
    s("function", "local function nombre($0)\n\t\nend"),
];

const ADA: &[Snippet] = &[
    s("if", "if $0 then\n\t\nend if;"),
    s("if / else", "if $0 then\n\t\nelse\n\t\nend if;"),
    s("case", "case $0 is\n\twhen 1 =>\n\t\tnull;\n\twhen others =>\n\t\tnull;\nend case;"),
    s("for", "for I in $0 loop\n\t\nend loop;"),
    s("while", "while $0 loop\n\t\nend loop;"),
    s("procedure", "procedure Nombre ($0) is\nbegin\n\tnull;\nend Nombre;"),
    s("function", "function Nombre ($0) return Integer is\nbegin\n\treturn 0;\nend Nombre;"),
    s("package", "package Nombre is\n\t$0\nend Nombre;"),
    s("package body", "package body Nombre is\n\t$0\nend Nombre;"),
    s("record", "type Nombre is record\n\t$0\nend record;"),
    s("declare", "declare\n\t$0\nbegin\n\tnull;\nend;"),
    s("exception", "exception\n\twhen E : others =>\n\t\t$0"),
    s("Put_Line", "Ada.Text_IO.Put_Line ($0);"),
];

const RUBY: &[Snippet] = &[
    s("if", "if $0\n\t\nend"),
    s("if / else", "if $0\n\t\nelse\n\t\nend"),
    s("case / when", "case $0\nwhen 1\n\t\nwhen 2\n\t\nelse\n\t\nend"),
    s("each", "$0.each do |x|\n\t\nend"),
    s("def", "def nombre($0)\n\t\nend"),
    s("class", "class Nombre\n\tdef initialize($0)\n\t\t\n\tend\nend"),
    s("begin / rescue", "begin\n\t$0\nrescue StandardError => e\n\t\nend"),
];

const KOTLIN: &[Snippet] = &[
    s("if", "if ($0) {\n\t\n}"),
    s("if / else", "if ($0) {\n\t\n} else {\n\t\n}"),
    s("when", "when ($0) {\n\t1 -> {}\n\t2 -> {}\n\telse -> {}\n}"),
    s("for", "for (x in $0) {\n\t\n}"),
    s("while", "while ($0) {\n\t\n}"),
    s("fun", "fun nombre($0) {\n\t\n}"),
    s("class", "class Nombre($0) {\n\t\n}"),
    s("data class", "data class Nombre(val $0)"),
    s("main", "fun main() {\n\t$0\n}"),
];

const SQL: &[Snippet] = &[
    s("select", "SELECT $0\nFROM tabla\nWHERE condicion;"),
    s("insert", "INSERT INTO tabla (columna)\nVALUES ($0);"),
    s("update", "UPDATE tabla\nSET columna = $0\nWHERE condicion;"),
    s("delete", "DELETE FROM tabla\nWHERE $0;"),
    s("create table", "CREATE TABLE nombre (\n\tid INTEGER PRIMARY KEY,\n\t$0\n);"),
    s("join", "SELECT a.*, b.*\nFROM a\nJOIN b ON b.a_id = a.id\nWHERE $0;"),
    s("case", "CASE\n\tWHEN $0 THEN 1\n\tELSE 0\nEND"),
];

const MAKE: &[Snippet] = &[
    s("regla", "$0objetivo: dependencias\n\torden"),
    s("phony", ".PHONY: $0"),
    s("patrón %.o", "%.o: %.c\n\t$(CC) $(CFLAGS) -c $< -o $@"),
    s("variables", "CC := gcc\nCFLAGS := -Wall -Wextra -O2\n$0"),
];

const MARKDOWN: &[Snippet] = &[
    s("enlace", "[$0](url)"),
    s("imagen", "![$0](ruta)"),
    s("bloque de código", "```$0\n\n```"),
    s("tabla", "| Columna | Columna |\n|---------|---------|\n| $0 |  |"),
    s("lista de tareas", "- [ ] $0\n- [ ] "),
    s("cita", "> $0"),
];

const LATEX: &[Snippet] = &[
    s("sección", "\\section{$0}\n"),
    s("subsección", "\\subsection{$0}\n"),
    s("lista", "\\begin{itemize}\n\t\\item $0\n\\end{itemize}"),
    s("lista numerada", "\\begin{enumerate}\n\t\\item $0\n\\end{enumerate}"),
    s("entorno", "\\begin{$0}\n\t\n\\end{}"),
    s("ecuación", "\\begin{equation}\n\t$0\n\\end{equation}"),
    s("ecuaciones alineadas", "\\begin{align}\n\t$0 &= \\\\\n\\end{align}"),
    s("fracción", "\\frac{$0}{}"),
    s("figura", "\\begin{figure}[htbp]\n\t\\centering\n\t\\includegraphics[width=0.8\\textwidth]{$0}\n\t\\caption{}\n\t\\label{fig:}\n\\end{figure}"),
    s("tabla", "\\begin{table}[htbp]\n\t\\centering\n\t\\begin{tabular}{lll}\n\t\t\\hline\n\t\t$0 &  &  \\\\\n\t\t\\hline\n\t\\end{tabular}\n\t\\caption{}\n\t\\label{tab:}\n\\end{table}"),
    s("código", "\\begin{verbatim}\n$0\n\\end{verbatim}"),
    s("referencia", "\\ref{$0}"),
    s("cita", "\\cite{$0}"),
    s("negrita", "\\textbf{$0}"),
    s("cursiva", "\\emph{$0}"),
    s("diapositiva", "\\begin{frame}{$0}\n\t\n\\end{frame}"),
];

/// Los esqueletos del lenguaje con ese nombre de sintaxis.
pub fn for_syntax(name: &str) -> &'static [Snippet] {
    let n = name.to_lowercase();
    match n.as_str() {
        "c" => C,
        "c++" | "objective-c" | "objective-c++" => CPP,
        "rust" => RUST,
        "python" => PYTHON,
        "java" => JAVA,
        "go" => GO,
        "html" => HTML,
        "css" | "scss" | "sass" | "less" => CSS,
        "php" | "php source" => PHP,
        "c#" => CSHARP,
        "lua" => LUA,
        "ruby" => RUBY,
        "ada" => ADA,
        "kotlin" => KOTLIN,
        "sql" => SQL,
        "makefile" => MAKE,
        "markdown" | "multimarkdown" => MARKDOWN,
        "latex" | "tex" => LATEX,
        _ if n.contains("javascript") || n.contains("typescript") || n == "jsx" || n == "tsx" => JS,
        _ if n.contains("bash") || n.contains("shell") || n == "zsh" || n == "fish" => SHELL,
        _ if n.starts_with("html") => HTML,
        _ => &[],
    }
}

/// Los esqueletos propios, de `~/.config/cid/snippets.toml`:
///
/// ```toml
/// [rust]
/// "test" = "#[test]\nfn $0() {\n\t\n}"
/// ```
#[derive(Default)]
pub struct UserSnippets {
    langs: Vec<(String, Vec<(String, String)>)>,
    mtime: Option<std::time::SystemTime>,
    checked: Option<std::time::Instant>,
    pub error: Option<String>,
}

pub const TEMPLATE: &str = r##"# Tus esqueletos de código para Cid / Your own code snippets for Cid.
#
# Cada tabla es un lenguaje (su nombre como sale abajo a la derecha, en
# minúsculas: c, c++, rust, python, javascript, html...). «todos» vale para
# cualquier fichero. En el texto, \t es una sangría y $0 es donde queda el
# cursor. Se recargan solos al guardar este fichero.

[todos]
"aviso TODO" = "TODO($0): "

[c]
"for con puntero" = "for (char *p = $0; *p; p++) {\n\t\n}"

[rust]
"test" = "#[test]\nfn $0() {\n\t\n}"

[python]
"clase de datos" = "@dataclass\nclass $0:\n\tnombre: str"
"##;

pub fn user_path() -> Option<std::path::PathBuf> {
    Some(crate::sys::config_base()?.join("cid").join("snippets.toml"))
}

fn lang_matches(key: &str, lang: &str) -> bool {
    let (k, l) = (key.to_lowercase(), lang.to_lowercase());
    if matches!(k.as_str(), "todos" | "all" | "*") || k == l {
        return true;
    }
    match k.as_str() {
        "cpp" => l == "c++",
        "js" => l.contains("javascript"),
        "ts" => l.contains("typescript"),
        "py" => l == "python",
        "rs" => l == "rust",
        "sh" | "bash" | "shell" => l.contains("bash") || l.contains("shell"),
        "md" => l.contains("markdown"),
        // Como palabra entera: «java» no es «javascript».
        _ => k.len() >= 4 && l.split(|c: char| !c.is_alphanumeric() && c != '+' && c != '#').any(|w| w == k),
    }
}

impl UserSnippets {
    /// Vuelve a leer el fichero si ha cambiado (lo mira una vez por segundo).
    pub fn refresh(&mut self) {
        if self.checked.is_some_and(|at| at.elapsed().as_secs_f32() < 1.0) {
            return;
        }
        self.checked = Some(std::time::Instant::now());
        let Some(path) = user_path() else { return };
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if mtime == self.mtime {
            return;
        }
        self.mtime = mtime;
        self.langs.clear();
        self.error = None;
        let Ok(text) = std::fs::read_to_string(&path) else { return };
        match text.parse::<toml::Table>() {
            Ok(table) => {
                for (lang, v) in table {
                    if let toml::Value::Table(items) = v {
                        let list = items.into_iter().filter_map(|(k, v)| v.as_str().map(|b| (k, b.to_string()))).collect();
                        self.langs.push((lang, list));
                    }
                }
            }
            Err(e) => self.error = Some(e.message().to_string()),
        }
    }

    pub fn for_lang(&self, lang: &str) -> Vec<(String, String)> {
        // Primero los del lenguaje y luego los de todos.
        let mut out = Vec::new();
        for general in [false, true] {
            for (key, list) in &self.langs {
                let all = matches!(key.to_lowercase().as_str(), "todos" | "all" | "*");
                if all == general && lang_matches(key, lang) {
                    out.extend(list.iter().cloned());
                }
            }
        }
        out
    }
}
