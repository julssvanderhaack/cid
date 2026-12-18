//! Las herramientas de PDF de Cid para los agentes de IA, como servidor MCP
//! (Model Context Protocol) por la entrada y la salida: `cid --mcp-pdf`.
//! Lo lanza el agente del panel (Claude, Copilot, OpenCode…) si está
//! activado en Ajustes; no abre ningún puerto ni ventana y acaba cuando el
//! agente se va.
//!
//! Trabaja con ficheros: lee, busca, dibuja una página, ordena páginas,
//! junta y parte, cambia las propiedades, anota (también resaltando un
//! texto con solo decir cuál), responde y quita comentarios, rellena
//! formularios, protege con contraseña y saca o mete adjuntos. Al cambiar
//! un PDF, lo nuevo se añade al final del fichero (sus bytes de antes no se
//! tocan) y se escribe de forma atómica; con `out`, se deja en otro.
//! Con `--root <carpeta>`, solo se leen y escriben ficheros dentro de ella.

use crate::pdfops::{self, NewAnnot, Tool};
use lopdf::{Document, ObjectId};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// Lo que cada llamada necesita: dónde se puede tocar.
struct Server {
    root: Option<PathBuf>,
}

/// Arranca el servidor (no vuelve hasta que el agente cierra la entrada).
pub fn run(args: &[String]) -> i32 {
    let root = args.iter().position(|a| a == "--root").and_then(|i| args.get(i + 1)).map(|r| std::fs::canonicalize(r).unwrap_or_else(|_| PathBuf::from(r)));
    let srv = Server { root };
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => srv.handle(&msg),
            Err(e) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": e.to_string()}})),
        };
        if let Some(r) = reply {
            if writeln!(out, "{r}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
    0
}

impl Server {
    fn handle(&self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        // Las notificaciones no llevan respuesta.
        let id = id?;
        let result = match method {
            "initialize" => {
                let version = msg.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18");
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "cid-pdf", "title": "Cid · PDF", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "Herramientas de PDF de Cid Text Editor. Las páginas se cuentan desde 1. Al cambiar un PDF sin `out`, se cambia ese fichero (añadiendo al final, sin reescribirlo). Si el PDF está abierto en Cid, este lo vuelve a leer al cambiar."
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => {
                let name = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or("");
                let args = msg.pointer("/params/arguments").cloned().unwrap_or(json!({}));
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.call(name, &args))).unwrap_or_else(|_| Err("la herramienta falló".into()));
                Ok(match r {
                    Ok(text) => json!({"content": [{"type": "text", "text": text}], "isError": false}),
                    Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
                })
            }
            _ => Err(json!({"code": -32601, "message": format!("no existe el método {method}")})),
        };
        Some(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}),
        })
    }

    /// Una ruta que se puede usar (dentro de la raíz, si la hay).
    fn path(&self, args: &Value, key: &str) -> Result<PathBuf, String> {
        let p = args.get(key).and_then(Value::as_str).ok_or_else(|| format!("falta «{key}»"))?;
        self.check(Path::new(p))
    }

    fn check(&self, p: &Path) -> Result<PathBuf, String> {
        let p = if p.is_absolute() { p.to_path_buf() } else { std::env::current_dir().map_err(|e| e.to_string())?.join(p) };
        if let Some(root) = &self.root {
            // Lo que aún no existe (lo que se va a escribir), por su carpeta.
            let real = std::fs::canonicalize(&p).or_else(|_| p.parent().map(std::fs::canonicalize).unwrap_or(Ok(p.clone())).map(|d| d.join(p.file_name().unwrap_or_default())));
            let real = real.map_err(|e| e.to_string())?;
            if !real.starts_with(root) {
                return Err(format!("{} está fuera de {}", p.display(), root.display()));
            }
        }
        Ok(p)
    }

    fn out(&self, args: &Value) -> Result<Option<PathBuf>, String> {
        match args.get("out").and_then(Value::as_str) {
            Some(o) if !o.is_empty() => self.check(Path::new(o)).map(Some),
            _ => Ok(None),
        }
    }

    fn call(&self, name: &str, a: &Value) -> Result<String, String> {
        let pw = a.get("password").and_then(Value::as_str).map(str::to_string);
        let pw = pw.as_deref();
        match name {
            "pdf_info" => {
                let path = self.path(a, "path")?;
                let doc = pdfops::load(&path, pw)?;
                let orig = std::fs::read(&path).map_err(|e| e.to_string())?;
                let p = crate::pdfmeta::props(&doc, &orig, doc.encryption_state.as_ref(), pw);
                let labels = crate::pdfmeta::page_labels(&doc);
                Ok(json!({
                    "pages": p.pages, "page_size": p.page_size, "version": p.version,
                    "title": p.info.title, "author": p.info.author, "subject": p.info.subject, "keywords": p.info.keywords,
                    "creator": p.creator, "producer": p.producer, "created": p.created, "modified": p.modified,
                    "tagged": p.tagged, "form_fields": p.fields, "signatures": p.signatures, "layers": p.layers, "attachments": p.attachments,
                    "page_labels": labels, "fonts": p.fonts.iter().map(|f| json!({"name": f.0, "type": f.1, "embedded": f.2})).collect::<Vec<_>>(),
                    "security": p.security.iter().map(|s| format!("{}: {}", s.0, s.1)).collect::<Vec<_>>(),
                    "file_size": p.file_size, "saved_revisions": p.revisions,
                })
                .to_string())
            }
            "pdf_text" => {
                let path = self.path(a, "path")?;
                let plain = Plain::new(&path, pw)?;
                let n = crate::pdf::info(plain.path())?.0;
                let pages = match a.get("pages").and_then(Value::as_str) {
                    Some(s) if !s.trim().is_empty() => crate::pdftools::parse_pages(s, n)?,
                    _ => (1..=n).collect(),
                };
                let mut out = String::new();
                for p in pages {
                    out.push_str(&format!("--- página {p} ---\n{}\n", page_text(plain.path(), p)));
                }
                Ok(out)
            }
            "pdf_find" => {
                let path = self.path(a, "path")?;
                let q = a.get("query").and_then(Value::as_str).ok_or("falta «query»")?;
                let plain = Plain::new(&path, pw)?;
                let n = crate::pdf::info(plain.path())?.0;
                let mut hits = Vec::new();
                for p in 1..=n {
                    let t = page_text(plain.path(), p);
                    for line in t.lines().filter(|l| fold(l).contains(&fold(q))) {
                        hits.push(json!({"page": p, "line": line}));
                        if hits.len() >= 200 {
                            break;
                        }
                    }
                }
                Ok(json!({"matches": hits.len(), "hits": hits}).to_string())
            }
            "pdf_render" => {
                let path = self.path(a, "path")?;
                let out = self.out(a)?.ok_or("falta «out» (el PNG)")?;
                let page = a.get("page").and_then(Value::as_u64).unwrap_or(1) as usize;
                let width = a.get("width").and_then(Value::as_u64).unwrap_or(1200).clamp(64, 6000) as u32;
                let plain = Plain::new(&path, pw)?;
                let img = crate::pdf::render_page(plain.path(), page, width)?;
                let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                let [w, h] = img.resolution().map(|x| x as u32);
                image::save_buffer(&out, &rgba, w, h, image::ExtendedColorType::Rgba8).map_err(|e| e.to_string())?;
                Ok(format!("Página {page} guardada en {} ({w}×{h})", out.display()))
            }
            "pdf_outline" => {
                let path = self.path(a, "path")?;
                let doc = pdfops::load(&path, pw)?;
                let index: std::collections::HashMap<ObjectId, usize> = pdfops::pages(&doc).into_iter().enumerate().map(|(i, p)| (p, i + 1)).collect();
                fn walk(doc: &Document, n: &[crate::pdfmeta::Node], index: &std::collections::HashMap<ObjectId, usize>) -> Vec<Value> {
                    n.iter()
                        .map(|m| {
                            let page = m.dest.as_ref().or(m.action.as_ref()).and_then(|d| crate::pdfmeta::dest_page(doc, d, 0)).and_then(|p| index.get(&p).copied());
                            json!({"title": m.title, "page": page, "children": walk(doc, &m.kids, index)})
                        })
                        .collect()
                }
                Ok(Value::Array(walk(&doc, &crate::pdfmeta::read_outline(&doc), &index)).to_string())
            }
            "pdf_pages" => {
                let path = self.path(a, "path")?;
                let mut doc = pdfops::load(&path, pw)?;
                let n = pdfops::pages(&doc).len();
                let which = |k: &str| a.get(k).and_then(Value::as_str).map(|s| crate::pdftools::parse_pages(s, n)).transpose();
                let action = a.get("action").and_then(Value::as_str).ok_or("falta «action»")?;
                let pages = which("pages")?.unwrap_or_default();
                let msg = match action {
                    "rotate" => {
                        let deg = a.get("degrees").and_then(Value::as_i64).unwrap_or(90);
                        pdfops::rotate(&mut doc, &pages, deg)?;
                        format!("{} páginas giradas {deg}°", pages.len())
                    }
                    "delete" => {
                        if pages.len() >= n {
                            return Err("no se pueden borrar todas las páginas".into());
                        }
                        pdfops::delete(&mut doc, &pages)?;
                        format!("{} páginas borradas", pages.len())
                    }
                    "move" => {
                        let before = a.get("before").and_then(Value::as_u64).ok_or("falta «before»")? as usize;
                        pdfops::move_to(&mut doc, &pages, before)?;
                        format!("{} páginas movidas", pages.len())
                    }
                    "insert_blank" => {
                        let after = a.get("after").and_then(Value::as_u64).unwrap_or(n as u64) as usize;
                        pdfops::insert_blank(&mut doc, after)?;
                        format!("Página en blanco detrás de la {after}")
                    }
                    _ => return Err(format!("acción desconocida «{action}» (rotate, delete, move, insert_blank)")),
                };
                finish(&path, pw, doc, self.out(a)?)?;
                Ok(msg)
            }
            "pdf_extract" => {
                let path = self.path(a, "path")?;
                let out = self.out(a)?.ok_or("falta «out»")?;
                let doc = pdfops::load(&path, pw)?;
                let n = pdfops::pages(&doc).len();
                let pages = crate::pdftools::parse_pages(a.get("pages").and_then(Value::as_str).ok_or("falta «pages»")?, n)?;
                let mut ex = pdfops::extract(&doc, &pages)?;
                ex.encryption_state = None;
                pdfops::write(&mut ex, &out)?;
                Ok(format!("{} páginas en {}", pages.len(), out.display()))
            }
            "pdf_split" => {
                let path = self.path(a, "path")?;
                let dir = self.path(a, "out_dir")?;
                let doc = pdfops::load(&path, pw)?;
                let n = pdfops::pages(&doc).len();
                let plan = match (a.get("every").and_then(Value::as_u64), a.get("before").and_then(Value::as_str)) {
                    (Some(e), _) => crate::pdftools::split_plan(n, Some(e as usize), &[]),
                    (None, Some(b)) => crate::pdftools::split_plan(n, None, &crate::pdftools::parse_pages(b, n)?),
                    _ => return Err("di «every» (cada cuántas páginas) o «before» (delante de qué páginas)".into()),
                };
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "documento".into());
                let mut made = Vec::new();
                for (k, r) in plan.iter().enumerate() {
                    let mut ex = pdfops::extract(&doc, r)?;
                    ex.encryption_state = None;
                    let to = dir.join(format!("{stem}-{}.pdf", k + 1));
                    pdfops::write(&mut ex, &to)?;
                    made.push(to.display().to_string());
                }
                Ok(json!({"files": made}).to_string())
            }
            "pdf_combine" => {
                let out = self.out(a)?.ok_or("falta «out»")?;
                let paths = a.get("paths").and_then(Value::as_array).ok_or("falta «paths»")?;
                let mut docs = Vec::new();
                for p in paths {
                    let p = self.check(Path::new(p.as_str().ok_or("«paths» lleva rutas")?))?;
                    let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    let mut d = pdfops::load(&p, None).map_err(|e| format!("{}: {e}", p.display()))?;
                    d.encryption_state = None;
                    docs.push((name, d));
                }
                let mut d = pdfops::combine(docs)?;
                let n = pdfops::pages(&d).len();
                pdfops::write(&mut d, &out)?;
                Ok(format!("{n} páginas en {}", out.display()))
            }
            "pdf_set_metadata" => {
                let path = self.path(a, "path")?;
                let mut doc = pdfops::load(&path, pw)?;
                let cur = crate::pdfmeta::props(&doc, &[], None, None).info;
                let get = |k: &str, d: &str| a.get(k).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| d.to_string());
                let info = crate::pdfmeta::Info { title: get("title", &cur.title), author: get("author", &cur.author), subject: get("subject", &cur.subject), keywords: get("keywords", &cur.keywords) };
                crate::pdfmeta::set_info(&mut doc, &info)?;
                finish(&path, pw, doc, self.out(a)?)?;
                Ok("Propiedades cambiadas".into())
            }
            "pdf_annotations" => {
                let path = self.path(a, "path")?;
                let doc = pdfops::load(&path, pw)?;
                let list: Vec<Value> = pdfops::read_annots(&doc)
                    .into_iter()
                    .map(|x| json!({"id": format!("{} {}", x.id.0, x.id.1), "page": x.page, "type": x.kind, "text": x.text, "author": x.author, "date": x.date, "reply_to": x.reply_to.map(|r| format!("{} {}", r.0, r.1))}))
                    .collect();
                Ok(Value::Array(list).to_string())
            }
            "pdf_annotate" => {
                let path = self.path(a, "path")?;
                let mut doc = pdfops::load(&path, pw)?;
                let kind = a.get("type").and_then(Value::as_str).unwrap_or("highlight");
                let tool = match kind {
                    "highlight" => Tool::Highlight,
                    "underline" => Tool::Underline,
                    "strikeout" => Tool::Strike,
                    "note" => Tool::Note,
                    "text" => Tool::Text,
                    "rectangle" => Tool::Rect,
                    "ellipse" => Tool::Ellipse,
                    _ => return Err(format!("tipo desconocido «{kind}» (highlight, underline, strikeout, note, text, rectangle, ellipse)")),
                };
                let color = a.get("color").and_then(Value::as_str).map(hex).unwrap_or(match tool {
                    Tool::Highlight => [1.0, 0.86, 0.0],
                    Tool::Strike => [0.92, 0.2, 0.2],
                    _ => [0.25, 0.55, 1.0],
                });
                let text = a.get("text").and_then(Value::as_str).unwrap_or("").to_string();
                let author = a.get("author").and_then(Value::as_str).unwrap_or("").to_string();
                let mut targets: Vec<(usize, Vec<[f64; 4]>)> = Vec::new();
                if let Some(q) = a.get("find").and_then(Value::as_str) {
                    // Donde está ese texto (en todas las páginas, o en la dicha).
                    let plain = Plain::new(&path, pw)?;
                    let n = crate::pdf::info(plain.path())?.0;
                    let only = a.get("page").and_then(Value::as_u64).map(|p| p as usize);
                    for p in (1..=n).filter(|p| only.is_none_or(|o| o == *p)) {
                        for rects in find_rects(plain.path(), p, q) {
                            targets.push((p, rects));
                        }
                    }
                    if targets.is_empty() {
                        return Err(format!("no se encuentra «{q}»"));
                    }
                } else {
                    let p = a.get("page").and_then(Value::as_u64).ok_or("di «find» (el texto) o «page» y «rect»")? as usize;
                    let r: Vec<f64> = a.get("rect").and_then(Value::as_array).map(|v| v.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
                    if r.len() != 4 {
                        return Err("«rect» son 4 números: x0, y0, x1, y1 en puntos, desde arriba a la izquierda".into());
                    }
                    targets.push((p, vec![[r[0], r[1], r[2], r[3]]]));
                }
                let max = a.get("max").and_then(Value::as_u64).unwrap_or(100) as usize;
                let mut done = 0;
                for (page, rects) in targets.into_iter().take(max) {
                    let rects = if matches!(tool, Tool::Highlight | Tool::Underline | Tool::Strike) { rects } else { vec![union(&rects)] };
                    let na = NewAnnot { page, tool, rects, strokes: vec![], color, width: 1.5, text: text.clone(), size: 12.0, author: author.clone() };
                    pdfops::add_annot(&mut doc, &na)?;
                    done += 1;
                }
                finish(&path, pw, doc, self.out(a)?)?;
                Ok(format!("{done} anotaciones puestas"))
            }
            "pdf_reply" | "pdf_delete_annotation" => {
                let path = self.path(a, "path")?;
                let mut doc = pdfops::load(&path, pw)?;
                let id = parse_id(a.get("id").and_then(Value::as_str).ok_or("falta «id» (como lo da pdf_annotations)")?)?;
                let page = pdfops::read_annots(&doc).into_iter().find(|x| x.id == id).map(|x| x.page).ok_or("no existe esa anotación")?;
                let msg = if name == "pdf_reply" {
                    let text = a.get("text").and_then(Value::as_str).ok_or("falta «text»")?;
                    let author = a.get("author").and_then(Value::as_str).unwrap_or("");
                    pdfops::add_reply(&mut doc, page, id, text, author)?;
                    "Respuesta puesta"
                } else {
                    pdfops::delete_annot(&mut doc, page, id)?;
                    "Anotación quitada (con sus respuestas)"
                };
                finish(&path, pw, doc, self.out(a)?)?;
                Ok(msg.into())
            }
            "pdf_form_fields" => {
                let path = self.path(a, "path")?;
                let plain = Plain::new(&path, pw)?;
                let s = crate::pdfdoc::read(plain.path())?;
                let list: Vec<Value> = s
                    .fields
                    .iter()
                    .filter(|f| !matches!(f.kind, crate::pdfdoc::Kind::Sig))
                    .map(|f| {
                        let (kind, options) = match &f.kind {
                            crate::pdfdoc::Kind::Text { .. } => ("text", vec![]),
                            crate::pdfdoc::Kind::Check => ("checkbox", vec![]),
                            crate::pdfdoc::Kind::Radio => ("radio", vec![]),
                            crate::pdfdoc::Kind::Choice { options, .. } => ("choice", options.iter().map(|o| o.0.clone()).collect()),
                            crate::pdfdoc::Kind::Sig => ("signature", vec![]),
                        };
                        let on: Vec<String> = s.widgets.iter().filter(|w| s.fields.get(w.field).is_some_and(|x| x.id == f.id) && !w.on.is_empty()).map(|w| w.on.clone()).collect();
                        json!({"name": f.name, "type": kind, "value": f.value, "readonly": f.readonly, "options": if options.is_empty() { on } else { options }, "tooltip": f.tip})
                    })
                    .collect();
                Ok(Value::Array(list).to_string())
            }
            "pdf_fill_form" => {
                let path = self.path(a, "path")?;
                let values = a.get("values").and_then(Value::as_object).ok_or("falta «values» (nombre → valor)")?;
                let plain = Plain::new(&path, pw)?;
                let mut s = crate::pdfdoc::read(plain.path())?;
                let mut changed = std::collections::HashSet::new();
                let mut unknown = Vec::new();
                for (k, v) in values {
                    let v = match v {
                        Value::Bool(true) => "Yes".to_string(),
                        Value::Bool(false) => String::new(),
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    match s.fields.iter().position(|f| f.name == *k) {
                        Some(i) => {
                            // Una casilla: su valor de «marcada» (el que tenga).
                            let v = match s.fields[i].kind {
                                crate::pdfdoc::Kind::Check if v == "Yes" => s.widgets.iter().find(|w| w.field == i && !w.on.is_empty()).map(|w| w.on.clone()).unwrap_or(v),
                                crate::pdfdoc::Kind::Check | crate::pdfdoc::Kind::Radio if v == "Off" => String::new(),
                                _ => v,
                            };
                            s.fields[i].value = v;
                            changed.insert(i);
                        }
                        None => unknown.push(k.clone()),
                    }
                }
                let tmp = std::env::temp_dir().join(format!("cid-mcp-{}-{}.pdf", std::process::id(), stamp()));
                crate::pdfdoc::save(plain.path(), &tmp, &s.fields, &s.widgets, &changed, &[])?;
                let doc = pdfops::load(&tmp, None);
                let _ = std::fs::remove_file(&tmp);
                finish(&path, pw, doc?, self.out(a)?)?;
                let mut msg = format!("{} campos rellenados", changed.len());
                if !unknown.is_empty() {
                    msg.push_str(&format!("; no existen: {}", unknown.join(", ")));
                }
                Ok(msg)
            }
            "pdf_protect" => {
                let path = self.path(a, "path")?;
                let out = self.out(a)?.unwrap_or_else(|| path.clone());
                let mut doc = pdfops::load(&path, pw)?;
                doc.encryption_state = None;
                let b = |k: &str, d: bool| a.get(k).and_then(Value::as_bool).unwrap_or(d);
                let p = pdfops::Protect {
                    user: a.get("user_password").and_then(Value::as_str).unwrap_or("").to_string(),
                    owner: a.get("owner_password").and_then(Value::as_str).unwrap_or("").to_string(),
                    print: b("allow_print", true),
                    copy: b("allow_copy", true),
                    edit: b("allow_edit", false),
                    annotate: b("allow_annotate", true),
                };
                pdfops::protect(&mut doc, &p)?;
                pdfops::write(&mut doc, &out)?;
                Ok(format!("Protegido con AES-256: {}", out.display()))
            }
            "pdf_attachments" => {
                let path = self.path(a, "path")?;
                let doc = pdfops::load(&path, pw)?;
                let list: Vec<Value> = crate::pdfmeta::attachments(&doc).into_iter().map(|x| json!({"name": x.name, "description": x.desc, "size": x.size, "page": x.page})).collect();
                Ok(Value::Array(list).to_string())
            }
            "pdf_attachment_extract" => {
                let path = self.path(a, "path")?;
                let out = self.out(a)?.ok_or("falta «out»")?;
                let want = a.get("name").and_then(Value::as_str).ok_or("falta «name»")?;
                let doc = pdfops::load(&path, pw)?;
                let att = crate::pdfmeta::attachments(&doc).into_iter().find(|x| x.name == want).ok_or_else(|| format!("no hay ningún adjunto «{want}»"))?;
                let bytes = crate::pdfmeta::attachment_bytes(&doc, &att.at)?;
                crate::fsutil::write_atomic(&out, &bytes).map_err(|e| e.to_string())?;
                Ok(format!("{} ({} bytes) en {}", att.name, bytes.len(), out.display()))
            }
            "pdf_attach" => {
                let path = self.path(a, "path")?;
                let file = self.path(a, "file")?;
                let mut doc = pdfops::load(&path, pw)?;
                let bytes = std::fs::read(&file).map_err(|e| e.to_string())?;
                let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "adjunto".into());
                crate::pdfmeta::add_attachment(&mut doc, &name, &bytes)?;
                finish(&path, pw, doc, self.out(a)?)?;
                Ok(format!("Adjuntado {name}"))
            }
            _ => Err(format!("no existe la herramienta «{name}»")),
        }
    }
}

/// Guarda `doc` (lo cambiado de `path`) en `out` o en el mismo fichero:
/// añadido al final si se puede, si no, entero (y cifrado como estaba).
fn finish(path: &Path, pw: Option<&str>, mut doc: Document, out: Option<PathBuf>) -> Result<(), String> {
    let to = out.unwrap_or_else(|| path.to_path_buf());
    let orig = std::fs::read(path).map_err(|e| e.to_string())?;
    match pdfops::incremental(&orig, pw, &doc) {
        Ok(Some(bytes)) => crate::fsutil::write_atomic(&to, &bytes).map_err(|e| e.to_string()),
        Ok(None) => {
            if to != path {
                crate::fsutil::write_atomic(&to, &orig).map_err(|e| e.to_string())?;
            }
            Ok(())
        }
        Err(_) => {
            if let Some(state) = doc.encryption_state.take() {
                doc.encrypt(&state).map_err(|e| e.to_string())?;
            }
            pdfops::write(&mut doc, &to)
        }
    }
}

/// El PDF sin cifrar, para dibujarlo o leer su texto (con contraseña, una copia temporal).
struct Plain {
    path: PathBuf,
    temp: bool,
}

impl Plain {
    fn new(path: &Path, pw: Option<&str>) -> Result<Plain, String> {
        if pw.is_none() {
            return Ok(Plain { path: path.to_path_buf(), temp: false });
        }
        let mut d = pdfops::load(path, pw)?;
        d.encryption_state = None;
        let tmp = std::env::temp_dir().join(format!("cid-mcp-{}-{}-plano.pdf", std::process::id(), stamp()));
        pdfops::write(&mut d, &tmp)?;
        Ok(Plain { path: tmp, temp: true })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Plain {
    fn drop(&mut self) {
        if self.temp {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn stamp() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            c => c,
        })
        .collect()
}

/// El texto de una página, en líneas.
fn page_text(path: &Path, page: usize) -> String {
    let Some((_, _, ws)) = crate::pdf::page_words(path, page) else { return String::new() };
    let mut out = String::new();
    let mut prev: Option<egui::Rect> = None;
    for (r, s) in ws {
        if let Some(p) = prev {
            let same = (p.center().y - r.center().y).abs() < p.height().min(r.height()).max(1.0) * 0.6;
            out.push(if same { ' ' } else { '\n' });
        }
        out.push_str(&s);
        prev = Some(r);
    }
    out
}

/// Dónde está `q` en la página: por cada vez que sale, sus cajas (una por línea).
fn find_rects(path: &Path, page: usize, q: &str) -> Vec<Vec<[f64; 4]>> {
    let Some((_, _, ws)) = crate::pdf::page_words(path, page) else { return vec![] };
    let clean = |s: &str| fold(s).trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    let toks: Vec<String> = q.split_whitespace().map(clean).filter(|t| !t.is_empty()).collect();
    if toks.is_empty() {
        return vec![];
    }
    let words: Vec<(egui::Rect, String)> = ws.into_iter().map(|(r, s)| (r, clean(&s))).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let ok = if toks.len() == 1 {
            words[i].1.contains(&toks[0])
        } else {
            toks.iter().enumerate().all(|(k, t)| {
                words.get(i + k).is_some_and(|w| match k {
                    0 => w.1.ends_with(t.as_str()),
                    k if k + 1 == toks.len() => w.1.starts_with(t.as_str()),
                    _ => w.1 == *t,
                })
            })
        };
        if !ok {
            i += 1;
            continue;
        }
        // Las palabras, juntas por líneas.
        let mut lines: Vec<egui::Rect> = Vec::new();
        for (r, _) in &words[i..i + toks.len()] {
            match lines.last_mut() {
                Some(l) if (l.center().y - r.center().y).abs() < l.height().min(r.height()) * 0.5 => *l = l.union(*r),
                _ => lines.push(*r),
            }
        }
        out.push(lines.iter().map(|r| [r.left() as f64, r.top() as f64, r.right() as f64, r.bottom() as f64]).collect());
        i += toks.len();
    }
    out
}

fn union(rs: &[[f64; 4]]) -> [f64; 4] {
    rs.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, r| [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])])
}

/// «#ffcc00» → color.
fn hex(s: &str) -> [f32; 3] {
    let s = s.trim_start_matches('#');
    let c = |i: usize| s.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(0) as f32 / 255.0;
    if s.len() >= 6 {
        [c(0), c(2), c(4)]
    } else {
        [1.0, 0.86, 0.0]
    }
}

/// «12 0» → el objeto 12, generación 0.
fn parse_id(s: &str) -> Result<ObjectId, String> {
    let mut it = s.split_whitespace();
    let n = it.next().and_then(|x| x.parse::<u32>().ok()).ok_or("«id» no es válido")?;
    let g = it.next().and_then(|x| x.parse::<u16>().ok()).unwrap_or(0);
    Ok((n, g))
}

/// Las herramientas y lo que piden (JSON Schema).
fn tools() -> Value {
    let path = json!({"type": "string", "description": "Ruta del PDF"});
    let pw = json!({"type": "string", "description": "Contraseña, si el PDF la pide"});
    let out = json!({"type": "string", "description": "Dónde guardar el resultado (si no se da, se cambia el mismo PDF)"});
    let pages = json!({"type": "string", "description": "Páginas, desde 1: «1,3,5-8»"});
    let t = |name: &str, desc: &str, props: Value, req: &[&str], read_only: bool| {
        json!({"name": name, "description": desc, "inputSchema": {"type": "object", "properties": props, "required": req}, "annotations": {"readOnlyHint": read_only}})
    };
    json!([
        t("pdf_info", "Propiedades de un PDF: páginas, tamaño, título, autor, fuentes (si van incrustadas), campos, capas, adjuntos, numeración de páginas y seguridad.", json!({"path": path, "password": pw}), &["path"], true),
        t("pdf_text", "El texto de un PDF (o de unas páginas), en orden de lectura.", json!({"path": path, "pages": pages, "password": pw}), &["path"], true),
        t("pdf_find", "Busca un texto en un PDF (sin tildes ni mayúsculas): las líneas y sus páginas.", json!({"path": path, "query": {"type": "string"}, "password": pw}), &["path", "query"], true),
        t("pdf_render", "Dibuja una página como PNG (para verla).", json!({"path": path, "page": {"type": "integer"}, "width": {"type": "integer", "description": "Ancho en píxeles (1200 si no)"}, "out": {"type": "string", "description": "El PNG"}, "password": pw}), &["path", "page", "out"], true),
        t("pdf_outline", "El índice (marcadores) de un PDF, con la página de cada entrada.", json!({"path": path, "password": pw}), &["path"], true),
        t("pdf_pages", "Ordena las páginas: girar («rotate», con «degrees»), borrar («delete»), mover delante de «before» («move») o meter una en blanco detrás de «after» («insert_blank»).", json!({"path": path, "action": {"type": "string", "enum": ["rotate", "delete", "move", "insert_blank"]}, "pages": pages, "degrees": {"type": "integer"}, "before": {"type": "integer"}, "after": {"type": "integer"}, "out": out, "password": pw}), &["path", "action"], false),
        t("pdf_extract", "Guarda unas páginas en otro PDF (con sus enlaces, campos, capas y adjuntos).", json!({"path": path, "pages": pages, "out": {"type": "string"}, "password": pw}), &["path", "pages", "out"], false),
        t("pdf_split", "Parte un PDF cada «every» páginas o delante de las páginas «before», en la carpeta «out_dir».", json!({"path": path, "every": {"type": "integer"}, "before": pages, "out_dir": {"type": "string"}, "password": pw}), &["path", "out_dir"], false),
        t("pdf_combine", "Junta varios PDF en uno, cada uno con una entrada en el índice y su propio índice dentro.", json!({"paths": {"type": "array", "items": {"type": "string"}}, "out": {"type": "string"}}), &["paths", "out"], false),
        t("pdf_set_metadata", "Cambia el título, el autor, el asunto o las palabras clave.", json!({"path": path, "title": {"type": "string"}, "author": {"type": "string"}, "subject": {"type": "string"}, "keywords": {"type": "string"}, "out": out, "password": pw}), &["path"], false),
        t("pdf_annotations", "Los comentarios y anotaciones de un PDF (con su id, y a cuál responde cada respuesta).", json!({"path": path, "password": pw}), &["path"], true),
        t("pdf_annotate", "Anota un PDF. Con «find», resalta (o subraya, tacha, comenta…) cada vez que sale ese texto; si no, en «page» y «rect» ([x0,y0,x1,y1] en puntos desde arriba a la izquierda). «text» es el comentario.", json!({"path": path, "type": {"type": "string", "enum": ["highlight", "underline", "strikeout", "note", "text", "rectangle", "ellipse"]}, "find": {"type": "string"}, "page": {"type": "integer"}, "rect": {"type": "array", "items": {"type": "number"}}, "text": {"type": "string"}, "color": {"type": "string", "description": "#rrggbb"}, "author": {"type": "string"}, "max": {"type": "integer"}, "out": out, "password": pw}), &["path"], false),
        t("pdf_reply", "Responde a un comentario (por su id).", json!({"path": path, "id": {"type": "string"}, "text": {"type": "string"}, "author": {"type": "string"}, "out": out, "password": pw}), &["path", "id", "text"], false),
        t("pdf_delete_annotation", "Quita una anotación (por su id) y sus respuestas.", json!({"path": path, "id": {"type": "string"}, "out": out, "password": pw}), &["path", "id"], false),
        t("pdf_form_fields", "Los campos del formulario: nombre, tipo, valor y opciones.", json!({"path": path, "password": pw}), &["path"], true),
        t("pdf_fill_form", "Rellena el formulario: «values» es {nombre del campo: valor} (true/false en las casillas).", json!({"path": path, "values": {"type": "object"}, "out": out, "password": pw}), &["path", "values"], false),
        t("pdf_protect", "Protege el PDF con contraseña (AES de 256 bits) y permisos.", json!({"path": path, "user_password": {"type": "string"}, "owner_password": {"type": "string"}, "allow_print": {"type": "boolean"}, "allow_copy": {"type": "boolean"}, "allow_edit": {"type": "boolean"}, "allow_annotate": {"type": "boolean"}, "out": out, "password": pw}), &["path"], false),
        t("pdf_attachments", "Los ficheros adjuntos de un PDF.", json!({"path": path, "password": pw}), &["path"], true),
        t("pdf_attachment_extract", "Saca un adjunto (por su nombre) a un fichero.", json!({"path": path, "name": {"type": "string"}, "out": {"type": "string"}, "password": pw}), &["path", "name", "out"], false),
        t("pdf_attach", "Mete un fichero en el PDF como adjunto.", json!({"path": path, "file": {"type": "string"}, "out": out, "password": pw}), &["path", "file"], false),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(srv: &Server, name: &str, args: Value) -> Value {
        srv.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}})).unwrap()
    }

    #[test]
    fn herramientas_de_pdf_para_agentes() {
        let dir = std::env::temp_dir().join(format!("cid-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("a.pdf");
        std::fs::write(&src, crate::pdfdoc::tests::sample()).unwrap();
        let srv = Server { root: Some(std::fs::canonicalize(&dir).unwrap()) };
        let init = srv.handle(&json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}})).unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "cid-pdf");
        assert!(srv.handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
        let list = srv.handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).unwrap();
        assert!(list["result"]["tools"].as_array().unwrap().len() >= 15);
        let p = src.to_string_lossy().to_string();
        let info = call(&srv, "pdf_info", json!({"path": p}));
        assert_eq!(info["result"]["isError"], false, "{info}");
        let v: Value = serde_json::from_str(info["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(v["pages"], 2);
        // Rellenar, cambiar el título y girar: todo añadido al final.
        let before = std::fs::read(&src).unwrap();
        let r = call(&srv, "pdf_fill_form", json!({"path": p, "values": {"nombre": "Ana"}}));
        assert_eq!(r["result"]["isError"], false, "{r}");
        let r = call(&srv, "pdf_set_metadata", json!({"path": p, "title": "Informe"}));
        assert_eq!(r["result"]["isError"], false, "{r}");
        let r = call(&srv, "pdf_pages", json!({"path": p, "action": "rotate", "pages": "2", "degrees": 90}));
        assert_eq!(r["result"]["isError"], false, "{r}");
        assert!(std::fs::read(&src).unwrap().starts_with(&before));
        let fields = call(&srv, "pdf_form_fields", json!({"path": p}));
        assert!(fields["result"]["content"][0]["text"].as_str().unwrap().contains("Ana"));
        // Anotar y responder.
        let r = call(&srv, "pdf_annotate", json!({"path": p, "type": "note", "page": 1, "rect": [10, 10, 30, 30], "text": "¿Esto?"}));
        assert_eq!(r["result"]["isError"], false, "{r}");
        let l = call(&srv, "pdf_annotations", json!({"path": p}));
        let anns: Value = serde_json::from_str(l["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        let id = anns[0]["id"].as_str().unwrap().to_string();
        let r = call(&srv, "pdf_reply", json!({"path": p, "id": id, "text": "Sí"}));
        assert_eq!(r["result"]["isError"], false, "{r}");
        let l = call(&srv, "pdf_annotations", json!({"path": p}));
        assert!(l["result"]["content"][0]["text"].as_str().unwrap().contains("reply_to\":\""));
        // Fuera de la carpeta, no.
        let r = call(&srv, "pdf_info", json!({"path": "/etc/passwd"}));
        assert_eq!(r["result"]["isError"], true);
        // Partir y juntar.
        let parts = dir.join("partes");
        let r = call(&srv, "pdf_split", json!({"path": p, "every": 1, "out_dir": parts.to_string_lossy()}));
        assert_eq!(r["result"]["isError"], false, "{r}");
        let out = dir.join("junto.pdf");
        let r = call(&srv, "pdf_combine", json!({"paths": [parts.join("a-1.pdf").to_string_lossy(), parts.join("a-2.pdf").to_string_lossy()], "out": out.to_string_lossy()}));
        assert_eq!(r["result"]["isError"], false, "{r}");
        assert_eq!(crate::pdf::info(&out).unwrap().0, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
