//! Formularios de ACP. Las etiquetas son para la pantalla, los valores para la CLI.
use super::*;

#[derive(Clone, Debug)]
pub(super) struct Form {
    fields: Vec<Field>,
}

#[derive(Clone, Debug)]
struct Field {
    key: String,
    spec: Value,
    required: bool,
    options: Vec<(Value, String, String)>,
    selected: Vec<Value>,
    text: String,
}

impl Field {
    fn new(key: &str, spec: &Value, required: bool) -> Option<Self> {
        let kind = spec["type"].as_str()?;
        let mut options = vec![];
        match kind {
            "boolean" => {
                options.push((json!(true), tr("Sí").into_owned(), String::new()));
                options.push((json!(false), tr("No").into_owned(), String::new()));
            }
            "string" | "array" => {
                let items = if kind == "array" { &spec["items"] } else { spec };
                if let Some(choices) = items.get("oneOf").or_else(|| items.get("anyOf")).or_else(|| items.get("enum")) {
                    for (i, choice) in choices.as_array()?.iter().enumerate() {
                        let value = choice.get("const").unwrap_or(choice).as_str()?;
                        let title = choice["title"].as_str().or_else(|| items["enumNames"][i].as_str()).unwrap_or(value);
                        options.push((json!(value), title.into(), choice["description"].as_str().unwrap_or("").into()));
                    }
                    if options.is_empty() {
                        return None;
                    }
                } else if kind == "array" {
                    return None;
                }
            }
            "number" | "integer" => {}
            _ => return None,
        }
        let default = &spec["default"];
        let selected = options
            .iter()
            .filter(|(v, _, _)| v == default || default.as_array().is_some_and(|a| a.contains(v)))
            .map(|o| o.0.clone())
            .collect();
        let text = match default {
            Value::String(s) if options.is_empty() => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => String::new(),
        };
        Some(Self {
            key: key.into(),
            spec: spec.clone(),
            required,
            options,
            selected,
            text,
        })
    }

    fn value(&self) -> Result<Option<Value>, &'static str> {
        let s = &self.spec;
        if self.selected.is_empty() && self.text.trim().is_empty() {
            return if self.required { Err("Obligatorio") } else { Ok(None) };
        }
        let within = |n: u64, min: &str, max: &str| s[min].as_u64().is_none_or(|m| n >= m) && s[max].as_u64().is_none_or(|m| n <= m);
        let value = if s["type"] == "array" {
            if !within(self.selected.len() as u64, "minItems", "maxItems") {
                return Err("Revisa el número de opciones");
            }
            json!(self.selected)
        } else if let Some(v) = self.selected.first() {
            v.clone()
        } else if s["type"] == "string" {
            if !within(self.text.chars().count() as u64, "minLength", "maxLength") {
                return Err("Revisa la longitud del texto");
            }
            json!(self.text)
        } else {
            let n: serde_json::Number = self.text.trim().parse().map_err(|_| "Número no válido")?;
            let x = n.as_f64().ok_or("Número no válido")?;
            if (s["type"] == "integer" && !n.is_i64() && !n.is_u64())
                || s["minimum"].as_f64().is_some_and(|m| x < m)
                || s["maximum"].as_f64().is_some_and(|m| x > m)
            {
                return Err("Número no válido");
            }
            Value::Number(n)
        };
        Ok(Some(value))
    }
}

pub(super) fn answer_box(ui: &mut Ui, text: &mut String, multiline: bool, hint: &str) {
    let edit = if multiline { egui::TextEdit::multiline(text).desired_rows(2) } else { egui::TextEdit::singleline(text) };
    let response = ui.add(edit.desired_width(f32::INFINITY).hint_text(tr(hint)));
    let id = response.id;
    crate::widgets::text_edit_context_menu(response, id, text);
}

impl Form {
    pub(super) fn parse(p: &Value) -> Option<Self> {
        if p.get("mode").is_some_and(|m| m != "form") {
            return None;
        }
        let schema = &p["requestedSchema"];
        let props = schema["properties"].as_object()?;
        if schema["type"] != "object" || props.is_empty() {
            return None;
        }
        let required = schema["required"].as_array().map(Vec::as_slice).unwrap_or_default();
        if required.iter().any(|k| !k.as_str().is_some_and(|k| props.contains_key(k))) {
            return None;
        }
        let fields = props
            .iter()
            .map(|(key, spec)| Field::new(key, spec, required.iter().any(|v| v == key)))
            .collect::<Option<_>>()?;
        Some(Self { fields })
    }

    pub(super) fn response(&self, submit: bool) -> Option<Value> {
        if !submit {
            return Some(json!({"action":"decline"}));
        }
        let mut content = serde_json::Map::new();
        for f in &self.fields {
            if let Some(v) = f.value().ok()? {
                content.insert(f.key.clone(), v);
            }
        }
        Some(json!({"action":"accept", "content":content}))
    }

    pub(super) fn ui(&mut self, ui: &mut Ui) -> bool {
        let mut valid = true;
        for f in &mut self.fields {
            ui.push_id(f.key.clone(), |ui| {
                let title = f.spec["title"].as_str().unwrap_or(&f.key);
                let desc = f.spec["description"].as_str().unwrap_or("");
                let other = f.key.ends_with("_custom") && matches!(desc, "Type your own answer" | "Add your own answer");
                if !other {
                    ui.strong(if f.required { format!("{title} *") } else { title.into() });
                    if !desc.is_empty() && desc != title {
                        ui.label(desc);
                    }
                }
                if f.options.is_empty() {
                    answer_box(ui, &mut f.text, f.spec["type"] == "string", if other { "Otra respuesta…" } else { "Responder…" });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        for (v, label, desc) in &f.options {
                            let mut on = f.selected.contains(v);
                            let multi = f.spec["type"] == "array";
                            let r = if multi {
                                ui.checkbox(&mut on, label)
                            } else {
                                ui.selectable_label(on, label)
                            };
                            if r.clicked() {
                                if !multi {
                                    f.selected.clear();
                                    on = !on;
                                }
                                if on {
                                    f.selected.push(v.clone());
                                } else {
                                    f.selected.retain(|x| x != v);
                                }
                            }
                            if !desc.is_empty() {
                                r.on_hover_text(desc);
                            }
                        }
                    });
                }
                if let Err(e) = f.value() {
                    valid = false;
                    ui.small(tr(e));
                }
            });
        }
        valid
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_respuestas_con_sus_valores() {
        let p = json!({"mode":"form","message":"Questions","requestedSchema":{"type":"object","properties":{
            "q0":{"type":"string","oneOf":[{"const":"rust","title":"Rust estable"}]},
            "q0_custom":{"type":"string"},
            "q1":{"type":"array","items":{"anyOf":[{"const":"a","title":"A"},{"const":"b","title":"B"}]}},
            "q2":{"type":"integer","minimum":1,"maximum":4},
            "q3":{"type":"boolean","default":false},
            "q4":{"type":"string","minLength":2}
        },"required":["q2","q4"]}});
        let mut f = Form::parse(&p).unwrap();
        assert_eq!(f.response(false), Some(json!({"action":"decline"})));
        assert!(f.response(true).is_none());
        for field in &mut f.fields {
            match field.key.as_str() {
                "q0" | "q1" => field.selected = field.options.iter().map(|o| o.0.clone()).collect(),
                "q2" => field.text = "5".into(),
                "q4" => field.text = "uno\ndos".into(),
                _ => {}
            }
        }
        assert!(f.response(true).is_none());
        f.fields.iter_mut().find(|f| f.key == "q2").unwrap().text = "3".into();
        assert_eq!(
            f.response(true),
            Some(json!({"action":"accept","content":{"q0":"rust","q1":["a","b"],"q2":3,"q3":false,"q4":"uno\ndos"}}))
        );
    }

    #[cfg(unix)]
    #[test]
    fn intercambio_acp_con_opencode() {
        // Capturar las líneas que recibiría la CLI, sin usar cuentas ni red.
        let mut child = std::process::Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let mut a = AgentState {
            cur: OPENCODE_ID.into(),
            ..Default::default()
        };
        a.proc = Some(Proc {
            stdin,
            child: Arc::new(Mutex::new(None)),
            key: Key::default(),
            proto: Proto::Acp,
            next: false,
        });
        a.acp_begin(PathBuf::from("/tmp"), &Key::default());
        let request = json!({"jsonrpc":"2.0","id":0,"method":"elicitation/create","params":{
            "mode":"form","sessionId":"s","toolCallId":"call_1","message":"Questions",
            "requestedSchema":{"type":"object","properties":{
                "q0":{"type":"string","title":"Lenguaje","description":"¿Qué lenguaje?","oneOf":[{"const":"Rust","title":"Rust"},{"const":"C","title":"C"}]},
                "q0_custom":{"type":"string","title":"Lenguaje (other)","description":"Type your own answer"}
            },"required":[]}
        }});
        a.handle_acp(&request);
        let form = a.ask.as_mut().unwrap().form.as_mut().unwrap();
        form.fields.iter_mut().find(|f| f.key == "q0").unwrap().selected.push(json!("Rust"));
        a.answer(AskAct::Allow);
        let mut second = request;
        second["id"] = json!("siguiente");
        a.handle_acp(&second);
        a.answer(AskAct::Deny);
        a.proc.take();
        let output = child.wait_with_output().unwrap();
        let messages: Vec<Value> = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0]["params"]["clientCapabilities"]["elicitation"]["form"], json!({}));
        assert_eq!(
            messages[1],
            json!({"jsonrpc":"2.0","id":0,"result":{"action":"accept","content":{"q0":"Rust"}}})
        );
        assert_eq!(messages[2], json!({"jsonrpc":"2.0","id":"siguiente","result":{"action":"decline"}}));
    }

    #[test]
    fn no_aceptar_urls_o_campos_desconocidos() {
        assert!(Form::parse(&json!({"mode":"url","url":"https://example.com"})).is_none());
        assert!(Form::parse(&json!({"requestedSchema":{"type":"object","properties":{"x":{"type":"object"}}}})).is_none());
    }
}
