//! `config show [section] [--raw]`.

use library::config::schema::SECTIONS;
use library::config::show;
use library::config::typed::{self, to_yaml, Order, Typed};

use crate::error::AppError;
use crate::project::{Library, Outcome, Project};
use client_args::Flags;

/// A configuration, or a section of it: as JSON (keys sorted) and as the
/// YAML text (sorted for the whole document, in the order of its record's
/// fields for a section).
pub struct ConfigShown {
    pub json: serde_json::Value,
    pub text: String,
}

impl Library {
    /// `config show [section] [--raw]`.
    pub fn config_show(
        &self,
        flags: &Flags,
        section: Option<&str>,
        raw: bool,
    ) -> Outcome<ConfigShown> {
        self.run(flags, |p| p.config_show(section, raw))
    }

    /// `config show <section>` names every section when it is not one.
    pub fn config_sections() -> &'static [&'static str] {
        &SECTIONS
    }
}

impl Project {
    fn config_show(&self, section: Option<&str>, raw: bool) -> Result<ConfigShown, AppError> {
        let graph = if raw {
            self.config.raw.said_graph()
        } else {
            self.config.evaluated.graph()
        };
        let Some(section) = section else {
            let shown = typed::sourced(
                &show::config_leaves(graph, None).map_err(AppError::cause)?,
                Order::Sorted,
            );
            return Ok(ConfigShown {
                json: json(&shown),
                text: to_yaml(&shown),
            });
        };
        let head = section.split('.').next().unwrap_or(section);
        if !SECTIONS.contains(&head) {
            return Err(AppError::UnknownSection {
                section: section.to_string(),
                available: SECTIONS.join(", "),
            });
        }
        let leaves = show::config_leaves(graph, Some(section)).map_err(AppError::cause)?;
        if leaves.is_empty() {
            return Ok(ConfigShown {
                json: json(&empty_section(head)),
                text: to_yaml(&empty_section(head)),
            });
        }
        Ok(ConfigShown {
            json: json(&typed::sourced(&leaves, Order::Sorted)),
            text: to_yaml(&typed::sourced(&leaves, Order::Fields)),
        })
    }
}

/// A configuration document (or a section of it) as `config show` prints
/// it from its JSON: YAML, every mapping's keys sorted (step 10a U2: the
/// text is drawn from the read's message, which holds no written order;
/// owner ruling 2026-11-17, text prints canonical forms).
pub fn config_yaml(json: &serde_json::Value) -> String {
    to_yaml(&typed_of(json))
}

/// A JSON value as the typed value it prints as, keys sorted.
fn typed_of(json: &serde_json::Value) -> Typed {
    match json {
        serde_json::Value::Null => Typed::Null,
        serde_json::Value::Bool(b) => Typed::Bool(*b),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(whole) => Typed::Int(whole),
            None => match n.as_f64() {
                Some(x) if x.fract() == 0.0 && x.abs() < 9.0e15 => Typed::Int(x as i64),
                Some(x) => Typed::Float(x),
                None => Typed::Str(n.to_string()),
            },
        },
        serde_json::Value::String(text) => Typed::Str(text.clone()),
        serde_json::Value::Array(items) => Typed::Seq(items.iter().map(typed_of).collect()),
        serde_json::Value::Object(fields) if sourced_leaf(fields) => {
            let (value, source) = (&fields["value"], &fields["source"]);
            Typed::Sourced(
                Box::new(typed_of(value)),
                source.as_str().unwrap_or_default().to_string(),
            )
        }
        serde_json::Value::Object(fields) => {
            let mut entries: Vec<(String, Typed)> = fields
                .iter()
                .map(|(key, field)| (key.clone(), typed_of(field)))
                .collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Typed::Map(entries)
        }
    }
}

/// Whether a JSON object is a leaf with its layer (`{"value": .., "source":
/// ".."}`): exactly those two keys, the source a string. A mapping of the
/// configuration that holds both keys holds a mapping or a leaf under
/// `source`, never a string.
fn sourced_leaf(fields: &serde_json::Map<String, serde_json::Value>) -> bool {
    fields.len() == 2
        && fields.contains_key("value")
        && fields.get("source").is_some_and(|s| s.is_string())
}

/// What a section that is not set shows: its record's zero.
fn empty_section(section: &str) -> Typed {
    match section {
        "companions" => Typed::Seq(Vec::new()),
        "editor" | "config" | "sync" | "agents" | "permissions" | "delegation"
        | "shell_timeout" | "ui" => Typed::Map(Vec::new()),
        _ => Typed::Str(String::new()),
    }
}

/// A typed value as JSON.
fn json(value: &Typed) -> serde_json::Value {
    match value {
        Typed::Null => serde_json::Value::Null,
        Typed::Bool(b) => serde_json::Value::Bool(*b),
        Typed::Int(n) => serde_json::Value::from(*n),
        Typed::Float(x) => serde_json::Number::from_f64(*x)
            .map_or(serde_json::Value::Null, serde_json::Value::Number),
        Typed::Str(s) => serde_json::Value::String(s.clone()),
        Typed::Sourced(inner, layer) => {
            serde_json::json!({ "value": json(inner), "source": layer })
        }
        Typed::Seq(items) => serde_json::Value::Array(items.iter().map(json).collect()),
        // Sorted by key, whatever serde_json's map keeps (its
        // `preserve_order` would keep the document's order).
        Typed::Map(entries) => serde_json::Value::Object(
            entries
                .iter()
                .map(|(k, v)| (k.clone(), json(v)))
                .collect::<std::collections::BTreeMap<_, _>>()
                .into_iter()
                .collect(),
        ),
    }
}
