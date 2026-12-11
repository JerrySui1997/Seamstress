//! Bounded command lookup shared by offline CLI and live hosts.
use super::{CommandSchema, contracts, definitions, legacy};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Host {
    Offline,
    Native { asset: bool },
    Unattended { asset: bool },
}

#[derive(Clone, Copy)]
enum Route {
    Shared(&'static CommandSchema, &'static str),
    Native(&'static legacy::LegacyCommand),
    UnattendedClose,
}

impl Route {
    fn method(self) -> &'static str {
        match self {
            Self::Shared(_, method) => method,
            Self::Native(command) => command.0,
            Self::UnattendedClose => "session.close",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Shared(_, "project.load") => {
                "Open a .twproj archive using the project.open compatibility alias."
            }
            Self::Shared(command, _) => command.description,
            Self::Native(command) => command.1,
            Self::UnattendedClose => "Close this unattended editor at the observed revision.",
        }
    }

    fn read_only(self) -> bool {
        match self {
            Self::Shared(command, _) => command.read_only,
            Self::Native(command) => command.2,
            Self::UnattendedClose => false,
        }
    }

    fn availability(self) -> Value {
        match self {
            Self::Shared(command, _) => {
                let mut availability = contracts::availability(command);
                availability.as_object_mut().unwrap().remove("notes");
                availability
            }
            Self::Native((method, _, read_only, _)) => {
                let presentation = matches!(
                    *method,
                    "input.send" | "view.set" | "view.get" | "viewport.capture"
                );
                let both = presentation || matches!(*method, "preset.list" | "diagnostics.get" | "live_link.describe" | "live_link.poll");
                json!({
                    "hosts":["native"], "native_project_kinds":if both {json!(["asset","tile"])} else if *method == "live_link.mesh" {json!(["asset"])} else {json!(["tile"])},
                    "unattended_project_kinds":[], "allowed_read_only":*read_only || presentation || *method == "project.load"
                })
            }
            Self::UnattendedClose => json!({
                "hosts":["unattended"],"native_project_kinds":[],"unattended_project_kinds":["asset","tile"],"allowed_read_only":true
            }),
        }
    }

    fn matches_host(self, host: Host) -> bool {
        let (key, asset) = match host {
            Host::Offline => return true,
            Host::Native { asset } => ("native_project_kinds", asset),
            Host::Unattended { asset } => ("unattended_project_kinds", asset),
        };
        let kind = if asset { "asset" } else { "tile" };
        self.availability()[key]
            .as_array()
            .is_some_and(|kinds| kinds.iter().any(|v| v == kind))
    }

    fn input(self) -> Value {
        match self {
            Self::Shared(command, _) => command.input_schema(),
            Self::Native((_, _, _, fields)) => json!({
                "properties": fields.iter().map(|(key, schema, _)| (key.to_string(), schema.clone())).collect::<Map<_,_>>(),
                "required": fields.iter().filter_map(|(key, _, required)| required.then_some(key)).collect::<Vec<_>>(),
            }),
            Self::UnattendedClose => json!({
                "properties":{"expected_revision":{"type":"integer","minimum":0}},"required":["expected_revision"]
            }),
        }
    }

    fn field_names(self) -> Vec<&'static str> {
        match self {
            Self::Shared(command, _) => command.input["properties"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(key, _)| key.as_str())
                .collect(),
            Self::Native((_, _, _, fields)) => fields.iter().map(|(key, _, _)| *key).collect(),
            Self::UnattendedClose => vec!["expected_revision"],
        }
    }

    fn examples(self) -> Vec<Value> {
        match self {
            Self::Shared(command, _) => contracts::examples(command),
            Self::Native((method, _, read_only, _)) => {
                legacy::example(method, *read_only).into_iter().collect()
            }
            Self::UnattendedClose => vec![json!({
                "name":"default","params":{"expected_revision":0},"context":"Use the observed project revision."
            })],
        }
    }

    fn receipt(self) -> Value {
        match self {
            Self::Shared(command, _) => {
                let output = contracts::output_schema(command);
                let root = dereference(&output, &output);
                json!(
                    root["properties"]
                        .as_object()
                        .map(|fields| fields.keys().collect::<Vec<_>>())
                )
            }
            Self::Native((method, _, _, _)) => legacy::receipt(method),
            Self::UnattendedClose => json!(["closed"]),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Shared(..) => "shared",
            Self::Native(_) => "native",
            Self::UnattendedClose => "unattended",
        }
    }
}

fn routes() -> impl Iterator<Item = Route> {
    let archive_alias = definitions()
        .iter()
        .find(|command| command.method == "project.open")
        .map(|command| Route::Shared(command, "project.load"));
    definitions()
        .iter()
        .map(|command| Route::Shared(command, command.method))
        .chain(archive_alias)
        .chain(legacy::definitions().iter().map(Route::Native))
        .chain(std::iter::once(Route::UnattendedClose))
}

fn normalize(value: &str) -> String {
    value
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn terms(method: &str) -> &'static str {
    match method {
        "asset.layer.update" => {
            "change layer opacity change transparency hide layer show layer layer visibility disable layer enable layer"
        }
        "asset.capture" => {
            "capture material preview render preview review image screenshot material"
        }
        "asset.export" => "export normal map export textures material maps deliver unity png",
        "paint.stroke" => "uv brush stroke paint brush pressure draw dab",
        "reconstruction.analyze" => "analyze reconstruction find pieces identify regions",
        "render.export" => "export seamless tile export image png",
        "project.get" => "current revision inspect layers project status",
        _ => "",
    }
}

fn rank(route: Route, query: &str, words: &[&str]) -> u32 {
    if route.method().eq_ignore_ascii_case(query) {
        return u32::MAX;
    }
    let name = normalize(route.method());
    let aliases = terms(route.method());
    let description = normalize(route.description());
    let fields = route.field_names();
    let text = words.join(" ");
    let phrase = if name == text {
        200
    } else if aliases.contains(&text) {
        100
    } else if name.contains(&text) {
        60
    } else {
        0
    };
    phrase
        + words
            .iter()
            .map(|word| {
                if name.split_whitespace().any(|part| part == *word) {
                    12
                } else if aliases.split_whitespace().any(|part| part == *word) {
                    9
                } else if !matches!(*word, "id" | "revision" | "request" | "session")
                    && fields
                        .iter()
                        .any(|field| field.split('_').any(|part| part == *word))
                {
                    6
                } else if description.split_whitespace().any(|part| part == *word) {
                    2
                } else {
                    0
                }
            })
            .sum::<u32>()
}

pub(crate) fn find(query: &str, host: Host) -> Result<Value, String> {
    if query.len() > 256 {
        return Err("Search phrase must be at most 256 bytes".into());
    }
    let normalized = normalize(query);
    let words = normalized.split_whitespace().collect::<Vec<_>>();
    if words.is_empty() {
        return Err("Provide a command name or search phrase".into());
    }
    let mut families = BTreeSet::new();
    let mut best = BTreeMap::new();
    for route in routes().filter(|route| route.matches_host(host)) {
        let method = route.method();
        families.insert(method.split('.').next().unwrap());
        let score = rank(route, query.trim(), &words);
        if score > 0 {
            let entry = best.entry(method).or_insert((score, route));
            if entry.0 < score {
                *entry = (score, route);
            }
        }
    }
    let mut ranked = best.into_values().collect::<Vec<_>>();
    ranked.sort_by_key(|(score, route)| (std::cmp::Reverse(*score), route.method()));
    let matches = ranked.iter().take(5).map(|(_, route)| {
        let mut native = BTreeSet::new();
        let mut unattended = BTreeSet::new();
        for equivalent in routes().filter(|candidate| candidate.method() == route.method()) {
            let availability = equivalent.availability();
            for (key, kinds) in [("native_project_kinds", &mut native), ("unattended_project_kinds", &mut unattended)] {
                kinds.extend(availability[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned));
            }
        }
        json!({
            "method":route.method(),"description":route.description().chars().take(160).collect::<String>(),
            "read_only":route.read_only(),"native":native,"unattended":unattended
        })
    }).collect::<Vec<_>>();
    if matches.is_empty() {
        Ok(json!({"matches":[],"families":families}))
    } else {
        Ok(json!({"matches":matches}))
    }
}

fn dereference<'a>(root: &'a Value, schema: &'a Value) -> &'a Value {
    schema["$ref"]
        .as_str()
        .and_then(|path| path.strip_prefix('#'))
        .and_then(|path| root.pointer(path))
        .unwrap_or(schema)
}

fn children<'a>(
    root: &'a Value,
    schema: &'a Value,
    field: &str,
    depth: usize,
    matches: &mut Vec<&'a Value>,
) {
    if depth == 16 {
        return;
    }
    let schema = dereference(root, schema);
    let child = if field == "[]" {
        schema.get("items")
    } else if let Some(property) = schema["properties"].get(field) {
        Some(property)
    } else {
        let names = &schema["propertyNames"]["enum"];
        schema.get("additionalProperties").filter(|value| {
            value.is_object()
                && names
                    .as_array()
                    .is_none_or(|values| values.iter().any(|name| name == field))
        })
    };
    if let Some(value) = child {
        matches.push(value);
    }
    for keyword in ["oneOf", "anyOf", "allOf"] {
        for branch in schema[keyword].as_array().into_iter().flatten() {
            children(root, branch, field, depth + 1, matches);
        }
    }
    for keyword in ["then", "else"] {
        if let Some(branch) = schema.get(keyword) {
            children(root, branch, field, depth + 1, matches);
        }
    }
}

fn compact_field(root: &Value, field: &Value) -> Value {
    let schema = dereference(root, field);
    let mut summary = Map::new();
    for key in [
        "type",
        "description",
        "default",
        "x-unit",
        "enum",
        "const",
        "minimum",
        "maximum",
        "pattern",
        "format",
        "additionalProperties",
        "exclusiveMinimum",
        "exclusiveMaximum",
        "minItems",
        "maxItems",
        "minLength",
        "maxLength",
        "required",
    ] {
        if let Some(value) = field.get(key).or_else(|| schema.get(key))
            && (key != "additionalProperties" || value.is_boolean())
        {
            summary.insert(key.to_string(), value.clone());
        }
    }
    if let Some(properties) = schema["properties"].as_object() {
        summary.insert(
            "fields".into(),
            json!(properties.keys().collect::<Vec<_>>()),
        );
    }
    if let Some(items) = schema.get("items") {
        let items = dereference(root, items);
        if let Some(kind) = items.get("type") {
            summary.insert("item_type".into(), kind.clone());
        }
    }
    if ["anyOf", "oneOf", "allOf"]
        .iter()
        .any(|key| schema.get(key).is_some())
    {
        summary.insert("variants".into(), json!(true));
    }
    Value::Object(summary)
}

fn explain_route(route: Route, field: Option<&str>, example: Option<&str>) -> Option<Value> {
    let input = route.input();
    let fields = if let Some(path) = field {
        let mut candidates = vec![&input];
        for segment in path.split('.') {
            let mut next = Vec::new();
            for parent in candidates {
                children(&input, parent, segment, 0, &mut next);
            }
            candidates = next;
        }
        let mut shapes = Vec::new();
        for candidate in candidates {
            let shape = compact_field(&input, candidate);
            if !shapes.contains(&shape) {
                shapes.push(shape);
            }
        }
        match shapes.len() {
            0 => return None,
            1 => json!({path:shapes.remove(0)}),
            _ => json!({path:{"variants":shapes}}),
        }
    } else {
        json!(route.field_names())
    };
    let examples = route.examples();
    let selected = match example {
        Some(name) => Some(examples.iter().find(|example| example["name"] == name)?),
        None => field
            .and_then(|path| path.split('.').next())
            .and_then(|key| {
                examples
                    .iter()
                    .find(|example| example["params"].get(key).is_some())
            })
            .or_else(|| examples.first()),
    };
    let mut description = json!({
        "route":route.name(),"description":route.description(),"read_only":route.read_only(),
        "availability":route.availability(),"required":input["required"],"fields":fields,
        "example_names":examples.iter().filter_map(|sample| sample["name"].as_str()).collect::<Vec<_>>(),
        "example":selected,"receipt_fields":route.receipt(),
    });
    if let Route::Shared(command, method) = route
        && command.method != method
    {
        description["schema_method"] = json!(command.method);
    }
    Some(description)
}

pub(crate) fn explain(
    method: &str,
    field: Option<&str>,
    example: Option<&str>,
    host: Host,
) -> Result<Value, String> {
    let named = routes()
        .filter(|route| route.method() == method)
        .collect::<Vec<_>>();
    if named.is_empty() {
        return Err(format!("Unknown command {method}; use agent find"));
    }
    let available = named
        .into_iter()
        .filter(|route| route.matches_host(host))
        .collect::<Vec<_>>();
    if available.is_empty() {
        return Err(format!("{method} is unavailable in this editor/project"));
    }
    let descriptions = available
        .into_iter()
        .filter_map(|route| explain_route(route, field, example))
        .collect::<Vec<_>>();
    if descriptions.is_empty() {
        return Err(format!(
            "Unknown field or example for {method}; run agent explain {method}"
        ));
    }
    Ok(json!({"method":method,"routes":descriptions}))
}

pub(crate) fn dispatch(method: &str, params: &Value, host: Host) -> Option<Result<Value, String>> {
    if !matches!(method, "capabilities.find" | "capabilities.explain") {
        return None;
    }
    Some((|| {
        super::validate_parameters(method, params, false)?;
        if method == "capabilities.find" {
            find(params["query"].as_str().ok_or("Missing query")?, host)
        } else {
            explain(
                params["command"].as_str().ok_or("Missing command")?,
                params["field"].as_str(),
                params["example"].as_str(),
                host,
            )
        }
    })())
}
