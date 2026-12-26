use serde_json::{Map, Value, json};

use crate::adapter::validate::{
    SpecFindings, SpecNote, SpecProblem, index, key, operation_location,
};

const METHODS: [&str; 7] = ["get", "put", "post", "delete", "options", "head", "patch"];

const SCHEMA_KEYWORDS: [&str; 16] = [
    "type",
    "format",
    "items",
    "default",
    "maximum",
    "exclusiveMaximum",
    "minimum",
    "exclusiveMinimum",
    "maxLength",
    "minLength",
    "pattern",
    "maxItems",
    "minItems",
    "uniqueItems",
    "enum",
    "multipleOf",
];

const LOCATIONS: [(&str, &str); 4] = [
    ("components.schemas", "definitions"),
    ("components.parameters", "parameters"),
    ("components.responses", "responses"),
    ("components.securitySchemes", "securityDefinitions"),
];

pub(crate) fn is_swagger(doc: &Value) -> bool {
    doc.get("swagger").is_some() && doc.get("openapi").is_none()
}

pub(crate) fn swagger_location(location: &str) -> String {
    for (openapi, swagger) in LOCATIONS {
        if let Some(rest) = location.strip_prefix(openapi)
            && (rest.is_empty() || rest.starts_with('.') || rest.starts_with('['))
        {
            return format!("{swagger}{rest}");
        }
    }
    location.to_string()
}

pub(crate) fn convert_swagger(doc: &Value) -> (Value, SpecFindings) {
    let empty = Map::new();
    let root = doc.as_object().unwrap_or(&empty);
    let mut converter = Converter {
        root,
        findings: SpecFindings::default(),
    };
    let converted = converter.document();
    (converted, converter.findings)
}

struct Converter<'a> {
    root: &'a Map<String, Value>,
    findings: SpecFindings,
}

#[derive(Clone)]
struct Param<'a> {
    value: &'a Map<String, Value>,
    location: String,
}

impl<'a> Param<'a> {
    fn name(&self) -> &'a str {
        self.value.get("name").and_then(Value::as_str).unwrap_or("")
    }

    fn place(&self) -> &'a str {
        self.value.get("in").and_then(Value::as_str).unwrap_or("")
    }

    fn is_body(&self) -> bool {
        matches!(self.place(), "body" | "formData")
    }
}

enum Entry<'a> {
    Param(Param<'a>),
    Ref(Value),
}

impl<'a> Converter<'a> {
    fn problem(&mut self, message: impl Into<String>, location: impl Into<String>) {
        self.findings
            .problems
            .push(SpecProblem::new(message, location));
    }

    fn note(&mut self, message: impl Into<String>, location: impl Into<String>) {
        self.findings.notes.push(SpecNote::new(message, location));
    }

    fn document(&mut self) -> Value {
        let root = self.root;
        let version = root.get("swagger");
        if version.and_then(Value::as_str) != Some("2.0") {
            let shown = version.map_or_else(String::new, |value| match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            });
            self.problem(
                format!("unsupported swagger version `{shown}` (expected 2.0)"),
                "swagger",
            );
        }

        let mut out = Map::new();
        out.insert("openapi".into(), json!("3.0.0"));
        out.insert(
            "info".into(),
            root.get("info").cloned().unwrap_or_else(|| json!({})),
        );
        let servers = self.servers(root.get("schemes"));
        if !servers.is_empty() {
            out.insert("servers".into(), Value::Array(servers));
        }
        for name in ["security", "tags", "externalDocs"] {
            if let Some(value) = root.get(name) {
                out.insert(name.into(), value.clone());
            }
        }

        let paths = self.paths();
        out.insert("paths".into(), Value::Object(paths));

        let mut components = Map::new();
        if let Some(definitions) = root.get("definitions").and_then(Value::as_object) {
            let schemas = definitions
                .iter()
                .map(|(name, schema)| (name.clone(), convert_schema(schema)))
                .collect();
            components.insert("schemas".into(), Value::Object(schemas));
        }
        let parameters = self.component_parameters();
        if !parameters.is_empty() {
            components.insert("parameters".into(), Value::Object(parameters));
        }
        if let Some(responses) = root.get("responses").and_then(Value::as_object) {
            let produces = self.produces(None);
            let converted = responses
                .iter()
                .map(|(name, response)| {
                    let location = key("responses", name);
                    (name.clone(), self.response(response, &produces, &location))
                })
                .collect();
            components.insert("responses".into(), Value::Object(converted));
        }
        if let Some(schemes) = root.get("securityDefinitions").and_then(Value::as_object) {
            let converted = schemes
                .iter()
                .filter_map(|(name, scheme)| {
                    let location = key("securityDefinitions", name);
                    Some((name.clone(), self.security_scheme(scheme, &location)?))
                })
                .collect();
            components.insert("securitySchemes".into(), Value::Object(converted));
        }
        if !components.is_empty() {
            out.insert("components".into(), Value::Object(components));
        }

        for (name, value) in root {
            if name.starts_with("x-") {
                out.insert(name.clone(), value.clone());
            } else if !matches!(
                name.as_str(),
                "swagger"
                    | "info"
                    | "host"
                    | "basePath"
                    | "schemes"
                    | "consumes"
                    | "produces"
                    | "paths"
                    | "definitions"
                    | "parameters"
                    | "responses"
                    | "securityDefinitions"
                    | "security"
                    | "tags"
                    | "externalDocs"
            ) {
                self.note(
                    format!("`{name}` is not a Swagger 2.0 field; specmint ignores it"),
                    key("", name),
                );
            }
        }
        Value::Object(out)
    }

    fn servers(&self, schemes: Option<&Value>) -> Vec<Value> {
        let base_path = self
            .root
            .get("basePath")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim_end_matches('/');
        match self.root.get("host").and_then(Value::as_str) {
            Some(host) => {
                let schemes: Vec<&str> = schemes
                    .and_then(Value::as_array)
                    .map(|schemes| schemes.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_else(|| vec![""]);
                schemes
                    .into_iter()
                    .map(|scheme| {
                        let prefix = if scheme.is_empty() {
                            String::new()
                        } else {
                            format!("{scheme}:")
                        };
                        json!({ "url": format!("{prefix}//{host}{base_path}") })
                    })
                    .collect()
            }
            None if !base_path.is_empty() => vec![json!({ "url": base_path })],
            None => Vec::new(),
        }
    }

    fn component_parameters(&mut self) -> Map<String, Value> {
        let mut out = Map::new();
        let Some(parameters) = self.root.get("parameters").and_then(Value::as_object) else {
            return out;
        };
        for (name, value) in parameters {
            let location = key("parameters", name);
            let Some(map) = value.as_object() else {
                self.problem("a parameter must be an object", location);
                continue;
            };
            let param = Param {
                value: map,
                location,
            };
            if param.is_body() {
                continue;
            }
            if let Some(converted) = self.parameter(&param) {
                out.insert(name.clone(), converted);
            }
        }
        out
    }

    fn entries(&mut self, list: Option<&'a Value>, location: &str) -> Vec<Entry<'a>> {
        let Some(items) = list.and_then(Value::as_array) else {
            return Vec::new();
        };
        let parameters = self.root.get("parameters").and_then(Value::as_object);
        let mut out = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let at = index(location, i);
            if let Some(reference) = item.get("$ref").and_then(Value::as_str) {
                match reference.strip_prefix("#/parameters/") {
                    Some(name) => {
                        let target = parameters
                            .and_then(|parameters| parameters.get(&unescape(name)))
                            .and_then(Value::as_object);
                        match target {
                            Some(map)
                                if matches!(
                                    map.get("in").and_then(Value::as_str),
                                    Some("body" | "formData")
                                ) =>
                            {
                                out.push(Entry::Param(Param {
                                    value: map,
                                    location: key("parameters", &unescape(name)),
                                }));
                            }
                            _ => out.push(Entry::Ref(
                                json!({ "$ref": format!("#/components/parameters/{name}") }),
                            )),
                        }
                    }
                    None => out.push(Entry::Ref(item.clone())),
                }
                continue;
            }
            match item.as_object() {
                Some(map) => out.push(Entry::Param(Param {
                    value: map,
                    location: at,
                })),
                None => self.problem("a parameter must be an object", at),
            }
        }
        out
    }

    fn paths(&mut self) -> Map<String, Value> {
        let mut out = Map::new();
        let Some(paths) = self.root.get("paths").and_then(Value::as_object) else {
            return out;
        };
        for (path, item) in paths {
            let location = key("paths", path);
            let Some(item) = item.as_object() else {
                self.problem("a path item must be an object", location);
                continue;
            };
            let mut converted = Map::new();
            let shared = self.entries(item.get("parameters"), &key(&location, "parameters"));
            let (shared_bodies, shared_params): (Vec<_>, Vec<_>) = shared
                .into_iter()
                .partition(|entry| matches!(entry, Entry::Param(param) if param.is_body()));
            let shared_bodies: Vec<Param> = shared_bodies
                .into_iter()
                .filter_map(|entry| match entry {
                    Entry::Param(param) => Some(param),
                    Entry::Ref(_) => None,
                })
                .collect();
            let shared_converted = self.parameters(shared_params);
            if !shared_converted.is_empty() {
                converted.insert("parameters".into(), Value::Array(shared_converted));
            }
            for (name, value) in item {
                let at = key(&location, name);
                if METHODS.contains(&name.as_str()) {
                    match value.as_object() {
                        Some(operation) => {
                            let op = self.operation(path, name, operation, &shared_bodies);
                            converted.insert(name.clone(), op);
                        }
                        None => self.problem("an operation must be an object", at),
                    }
                } else if name == "$ref" || name.starts_with("x-") {
                    converted.insert(name.clone(), value.clone());
                } else if name != "parameters" {
                    self.note(
                        format!(
                            "`{name}` is not a Swagger 2.0 path item field; specmint ignores it"
                        ),
                        at,
                    );
                }
            }
            out.insert(path.clone(), Value::Object(converted));
        }
        out
    }

    fn parameters(&mut self, entries: Vec<Entry<'a>>) -> Vec<Value> {
        entries
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::Ref(reference) => Some(reference),
                Entry::Param(param) => self.parameter(&param),
            })
            .collect()
    }

    fn operation(
        &mut self,
        path: &str,
        method: &str,
        operation: &'a Map<String, Value>,
        shared_bodies: &[Param<'a>],
    ) -> Value {
        let location = operation_location(path, method);
        let mut out = Map::new();
        for name in [
            "tags",
            "summary",
            "description",
            "externalDocs",
            "operationId",
        ] {
            if let Some(value) = operation.get(name) {
                out.insert(name.into(), value.clone());
            }
        }

        let entries = self.entries(operation.get("parameters"), &key(&location, "parameters"));
        let mut own_bodies = Vec::new();
        let mut params = Vec::new();
        for entry in entries {
            match entry {
                Entry::Param(param) if param.is_body() => own_bodies.push(param),
                other => params.push(other),
            }
        }
        let mut bodies: Vec<Param> = shared_bodies
            .iter()
            .filter(|shared| {
                !own_bodies
                    .iter()
                    .any(|own| own.name() == shared.name() && own.place() == shared.place())
            })
            .cloned()
            .collect();
        bodies.extend(own_bodies);
        let converted = self.parameters(params);
        if !converted.is_empty() {
            out.insert("parameters".into(), Value::Array(converted));
        }
        if let Some(body) = self.request_body(operation, &bodies, &location) {
            out.insert("requestBody".into(), body);
        }

        let produces = self.produces(operation.get("produces"));
        let mut responses = Map::new();
        if let Some(listed) = operation.get("responses").and_then(Value::as_object) {
            for (status, response) in listed {
                let at = key(&key(&location, "responses"), status);
                if status.starts_with("x-") {
                    continue;
                }
                responses.insert(status.clone(), self.response(response, &produces, &at));
            }
        }
        out.insert("responses".into(), Value::Object(responses));

        if let Some(schemes) = operation.get("schemes") {
            let servers = self.servers(Some(schemes));
            if servers.is_empty() {
                self.note(
                    "operation `schemes` need a `host` to become servers; specmint ignores them",
                    key(&location, "schemes"),
                );
            } else {
                out.insert("servers".into(), Value::Array(servers));
            }
        }
        for name in ["deprecated", "security"] {
            if let Some(value) = operation.get(name) {
                out.insert(name.into(), value.clone());
            }
        }
        for (name, value) in operation {
            if name.starts_with("x-") {
                out.insert(name.clone(), value.clone());
            } else if !matches!(
                name.as_str(),
                "tags"
                    | "summary"
                    | "description"
                    | "externalDocs"
                    | "operationId"
                    | "consumes"
                    | "produces"
                    | "parameters"
                    | "responses"
                    | "schemes"
                    | "deprecated"
                    | "security"
            ) {
                self.note(
                    format!("`{name}` is not a Swagger 2.0 operation field; specmint ignores it"),
                    key(&location, name),
                );
            }
        }
        Value::Object(out)
    }

    fn consumes(&self, operation: &Map<String, Value>) -> Vec<String> {
        media_types(
            operation
                .get("consumes")
                .or_else(|| self.root.get("consumes")),
        )
    }

    fn produces(&self, listed: Option<&Value>) -> Vec<String> {
        let types = media_types(listed.or_else(|| self.root.get("produces")));
        if types.is_empty() {
            vec!["*/*".into()]
        } else {
            types
        }
    }

    fn request_body(
        &mut self,
        operation: &Map<String, Value>,
        bodies: &[Param<'a>],
        location: &str,
    ) -> Option<Value> {
        let body: Vec<&Param> = bodies.iter().filter(|p| p.place() == "body").collect();
        let form: Vec<&Param> = bodies.iter().filter(|p| p.place() == "formData").collect();
        let consumes = self.consumes(operation);

        if let Some(first) = body.first() {
            for extra in &body[1..] {
                self.problem(
                    "an operation can have only one body parameter; specmint uses the first",
                    extra.location.clone(),
                );
            }
            for field in &form {
                self.problem(
                    "an operation cannot have both body and formData parameters; specmint uses the body",
                    field.location.clone(),
                );
            }
            let schema = match first.value.get("schema") {
                Some(schema) => convert_schema(schema),
                None => {
                    self.problem("a body parameter needs a `schema`", first.location.clone());
                    json!({})
                }
            };
            let types = if consumes.is_empty() {
                vec!["application/json".to_string()]
            } else {
                consumes
            };
            let content: Map<String, Value> = types
                .into_iter()
                .map(|media| (media, json!({ "schema": schema.clone() })))
                .collect();
            let mut out = Map::new();
            if let Some(description) = first.value.get("description") {
                out.insert("description".into(), description.clone());
            }
            out.insert("content".into(), Value::Object(content));
            if first.value.get("required").and_then(Value::as_bool) == Some(true) {
                out.insert("required".into(), json!(true));
            }
            return Some(Value::Object(out));
        }

        if form.is_empty() {
            return None;
        }
        let has_file = form
            .iter()
            .any(|field| field.value.get("type").and_then(Value::as_str) == Some("file"));
        let multipart = consumes.iter().any(|media| media == "multipart/form-data");
        let urlencoded = consumes
            .iter()
            .any(|media| media == "application/x-www-form-urlencoded");
        let media = if multipart || has_file {
            "multipart/form-data"
        } else {
            "application/x-www-form-urlencoded"
        };
        if has_file && !multipart && !consumes.is_empty() {
            self.note(
                "a file parameter needs `consumes: multipart/form-data`; specmint sends the form as multipart/form-data",
                key(location, "consumes"),
            );
        } else if !consumes.is_empty() && !multipart && !urlencoded {
            self.note(
                format!(
                    "formData parameters need a form media type in `consumes`; specmint sends the form as {media}"
                ),
                key(location, "consumes"),
            );
        }

        let mut properties = Map::new();
        let mut required = Vec::new();
        let mut encoding = Map::new();
        for field in &form {
            let name = field.name().to_string();
            let mut schema = self.parameter_schema(field.value, &field.location);
            if let (Some(description), Value::Object(map)) =
                (field.value.get("description"), &mut schema)
            {
                map.insert("description".into(), description.clone());
            }
            properties.insert(name.clone(), schema);
            if field.value.get("required").and_then(Value::as_bool) == Some(true) {
                required.push(json!(name));
            }
            if field.value.get("type").and_then(Value::as_str) != Some("array") {
                continue;
            }
            let format = collection_format(field.value);
            if format == "multi" {
                continue;
            }
            let style = match format {
                "csv" => Some("form"),
                "ssv" => Some("spaceDelimited"),
                "pipes" => Some("pipeDelimited"),
                _ => None,
            };
            match style {
                Some(style) if media == "application/x-www-form-urlencoded" => {
                    encoding.insert(name, json!({ "style": style, "explode": false }));
                }
                _ => self.note(
                    format!(
                        "collectionFormat `{format}` has no OpenAPI 3 equivalent in a {media} body; specmint sends each item as its own field"
                    ),
                    key(&field.location, "collectionFormat"),
                ),
            }
        }
        let mut schema = Map::new();
        schema.insert("type".into(), json!("object"));
        schema.insert("properties".into(), Value::Object(properties));
        if !required.is_empty() {
            schema.insert("required".into(), Value::Array(required));
        }
        let mut content = Map::new();
        content.insert("schema".into(), Value::Object(schema));
        if !encoding.is_empty() {
            content.insert("encoding".into(), Value::Object(encoding));
        }
        let mut out = Map::new();
        out.insert("content".into(), json!({ media: Value::Object(content) }));
        if form
            .iter()
            .any(|field| field.value.get("required").and_then(Value::as_bool) == Some(true))
        {
            out.insert("required".into(), json!(true));
        }
        Some(Value::Object(out))
    }

    fn parameter(&mut self, param: &Param) -> Option<Value> {
        let place = param.place();
        let location = &param.location;
        if !matches!(place, "query" | "header" | "path") {
            self.problem(
                format!("unknown parameter location `{place}`; specmint skips the parameter"),
                key(location, "in"),
            );
            return None;
        }
        let mut out = Map::new();
        out.insert("name".into(), json!(param.name()));
        out.insert("in".into(), json!(place));
        for name in ["description", "required"] {
            if let Some(value) = param.value.get(name) {
                out.insert(name.into(), value.clone());
            }
        }
        if place == "query"
            && let Some(value) = param.value.get("allowEmptyValue")
        {
            out.insert("allowEmptyValue".into(), value.clone());
        }
        if param.value.get("type").and_then(Value::as_str) == Some("file") {
            self.problem(
                "a file parameter must be a formData parameter",
                key(location, "type"),
            );
        }
        if param.value.get("type").and_then(Value::as_str) == Some("array") {
            let format = collection_format(param.value);
            let style = match (place, format) {
                ("query", "csv") => Some(("form", false)),
                ("query", "multi") => Some(("form", true)),
                ("query", "ssv") => Some(("spaceDelimited", false)),
                ("query", "pipes") => Some(("pipeDelimited", false)),
                (_, "csv") => Some(("simple", false)),
                _ => None,
            };
            match style {
                Some((style, explode)) => {
                    out.insert("style".into(), json!(style));
                    out.insert("explode".into(), json!(explode));
                }
                None if format == "multi" => self.problem(
                    format!(
                        "collectionFormat `multi` is only valid for query and formData parameters; specmint keeps the {place} default"
                    ),
                    key(location, "collectionFormat"),
                ),
                None => self.note(
                    format!(
                        "collectionFormat `{format}` has no OpenAPI 3 equivalent for a {place} parameter; specmint keeps the {place} default"
                    ),
                    key(location, "collectionFormat"),
                ),
            }
        }
        out.insert(
            "schema".into(),
            self.parameter_schema(param.value, location),
        );
        for (name, value) in param.value {
            if name.starts_with("x-") && name != "x-nullable" {
                out.insert(name.clone(), value.clone());
            }
        }
        Some(Value::Object(out))
    }

    fn parameter_schema(&mut self, value: &Map<String, Value>, location: &str) -> Value {
        let mut out = Map::new();
        for name in SCHEMA_KEYWORDS {
            let Some(field) = value.get(name) else {
                continue;
            };
            if name == "items" {
                let items_location = key(location, "items");
                let converted = match field.as_object() {
                    Some(items) => {
                        if items.get("type").and_then(Value::as_str) == Some("array")
                            && collection_format(items) != "csv"
                        {
                            self.note(
                                format!(
                                    "nested collectionFormat `{}` has no OpenAPI 3 equivalent; specmint ignores it",
                                    collection_format(items)
                                ),
                                key(&items_location, "collectionFormat"),
                            );
                        }
                        self.parameter_schema(items, &items_location)
                    }
                    None => convert_schema(field),
                };
                out.insert("items".into(), converted);
            } else {
                out.insert(name.into(), field.clone());
            }
        }
        if let Some(nullable) = value.get("x-nullable").and_then(Value::as_bool) {
            out.insert("nullable".into(), json!(nullable));
        }
        if out.get("type").and_then(Value::as_str) == Some("file") {
            out.insert("type".into(), json!("string"));
            out.insert("format".into(), json!("binary"));
        }
        Value::Object(out)
    }

    fn response(&mut self, response: &Value, produces: &[String], location: &str) -> Value {
        if let Some(reference) = response.get("$ref").and_then(Value::as_str) {
            let rewritten = match reference.strip_prefix("#/responses/") {
                Some(name) => format!("#/components/responses/{name}"),
                None => reference.to_string(),
            };
            return json!({ "$ref": rewritten });
        }
        let Some(map) = response.as_object() else {
            self.problem("a response must be an object", location);
            return json!({ "description": "" });
        };
        let mut out = Map::new();
        out.insert(
            "description".into(),
            map.get("description").cloned().unwrap_or_else(|| json!("")),
        );
        if let Some(headers) = map.get("headers").and_then(Value::as_object) {
            let converted: Map<String, Value> = headers
                .iter()
                .filter_map(|(name, header)| {
                    let at = key(&key(location, "headers"), name);
                    Some((name.clone(), self.header(header.as_object()?, &at)))
                })
                .collect();
            out.insert("headers".into(), Value::Object(converted));
        }
        let examples = map.get("examples").and_then(Value::as_object);
        if let Some(schema) = map.get("schema") {
            let schema = convert_schema(schema);
            let content: Map<String, Value> = produces
                .iter()
                .map(|media| {
                    let mut entry = Map::new();
                    entry.insert("schema".into(), schema.clone());
                    if let Some(example) = examples.and_then(|examples| examples.get(media)) {
                        entry.insert("example".into(), example.clone());
                    }
                    (media.clone(), Value::Object(entry))
                })
                .collect();
            out.insert("content".into(), Value::Object(content));
        }
        for media in examples.into_iter().flat_map(|examples| examples.keys()) {
            if map.get("schema").is_none() || !produces.contains(media) {
                self.note(
                    format!(
                        "the example for `{media}` matches no response content; specmint ignores it"
                    ),
                    key(&key(location, "examples"), media),
                );
            }
        }
        for (name, value) in map {
            if name.starts_with("x-") {
                out.insert(name.clone(), value.clone());
            }
        }
        Value::Object(out)
    }

    fn header(&mut self, header: &Map<String, Value>, location: &str) -> Value {
        let mut out = Map::new();
        if let Some(description) = header.get("description") {
            out.insert("description".into(), description.clone());
        }
        if header.get("type").and_then(Value::as_str) == Some("array") {
            let format = collection_format(header);
            if format != "csv" {
                self.note(
                    format!(
                        "collectionFormat `{format}` has no OpenAPI 3 equivalent for a header; specmint keeps the header default"
                    ),
                    key(location, "collectionFormat"),
                );
            }
        }
        out.insert("schema".into(), self.parameter_schema(header, location));
        for (name, value) in header {
            if name.starts_with("x-") && name != "x-nullable" {
                out.insert(name.clone(), value.clone());
            }
        }
        Value::Object(out)
    }

    fn security_scheme(&mut self, scheme: &Value, location: &str) -> Option<Value> {
        let map = scheme.as_object()?;
        let mut out = Map::new();
        match map.get("type").and_then(Value::as_str) {
            Some("basic") => {
                out.insert("type".into(), json!("http"));
                out.insert("scheme".into(), json!("basic"));
            }
            Some("apiKey") => {
                out.insert("type".into(), json!("apiKey"));
                for name in ["name", "in"] {
                    if let Some(value) = map.get(name) {
                        out.insert(name.into(), value.clone());
                    }
                }
            }
            Some("oauth2") => {
                let flow = map.get("flow").and_then(Value::as_str).unwrap_or("");
                let flow_name = match flow {
                    "implicit" => "implicit",
                    "password" => "password",
                    "application" => "clientCredentials",
                    "accessCode" => "authorizationCode",
                    other => {
                        self.problem(
                            format!("unknown oauth2 flow `{other}`; specmint skips the scheme"),
                            key(location, "flow"),
                        );
                        return None;
                    }
                };
                let mut converted = Map::new();
                for name in ["authorizationUrl", "tokenUrl"] {
                    if let Some(value) = map.get(name) {
                        converted.insert(name.into(), value.clone());
                    }
                }
                converted.insert(
                    "scopes".into(),
                    map.get("scopes").cloned().unwrap_or_else(|| json!({})),
                );
                out.insert("type".into(), json!("oauth2"));
                out.insert("flows".into(), json!({ flow_name: converted }));
            }
            other => {
                self.problem(
                    format!(
                        "unknown security scheme type `{}`; specmint skips the scheme",
                        other.unwrap_or("")
                    ),
                    key(location, "type"),
                );
                return None;
            }
        }
        for (name, value) in map {
            if name == "description" || name.starts_with("x-") {
                out.insert(name.clone(), value.clone());
            }
        }
        Some(Value::Object(out))
    }
}

fn collection_format(value: &Map<String, Value>) -> &str {
    value
        .get("collectionFormat")
        .and_then(Value::as_str)
        .unwrap_or("csv")
}

fn media_types(listed: Option<&Value>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for media in listed
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !out.iter().any(|seen| seen == media) {
            out.push(media.to_string());
        }
    }
    out
}

fn unescape(segment: &str) -> String {
    segment.replace("~1", "/").replace("~0", "~")
}

fn convert_schema(schema: &Value) -> Value {
    let Some(map) = schema.as_object() else {
        return schema.clone();
    };
    let mut out = Map::new();
    for (name, value) in map {
        let converted = match name.as_str() {
            "$ref" => match value
                .as_str()
                .and_then(|r| r.strip_prefix("#/definitions/"))
            {
                Some(rest) => json!(format!("#/components/schemas/{rest}")),
                None => value.clone(),
            },
            "x-nullable" if value.is_boolean() => {
                out.insert("nullable".into(), value.clone());
                continue;
            }
            "discriminator" => match value.as_str() {
                Some(property) => json!({ "propertyName": property }),
                None => value.clone(),
            },
            "properties" => match value.as_object() {
                Some(properties) => Value::Object(
                    properties
                        .iter()
                        .map(|(name, schema)| (name.clone(), convert_schema(schema)))
                        .collect(),
                ),
                None => value.clone(),
            },
            "items" | "additionalProperties" | "not" => convert_schema(value),
            "allOf" | "anyOf" | "oneOf" => match value.as_array() {
                Some(items) => Value::Array(items.iter().map(convert_schema).collect()),
                None => value.clone(),
            },
            _ => value.clone(),
        };
        out.insert(name.clone(), converted);
    }
    if out.get("type").and_then(Value::as_str) == Some("file") {
        out.insert("type".into(), json!("string"));
        out.insert("format".into(), json!("binary"));
    }
    Value::Object(out)
}
