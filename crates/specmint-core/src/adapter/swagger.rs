use std::collections::BTreeSet;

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

const PARAMETER_FIELDS: [&str; 22] = [
    "name",
    "in",
    "description",
    "required",
    "type",
    "format",
    "items",
    "collectionFormat",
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
    "allowEmptyValue",
];

const BODY_FIELDS: [&str; 5] = ["name", "in", "description", "required", "schema"];

const RESPONSE_FIELDS: [&str; 4] = ["description", "schema", "headers", "examples"];

pub(crate) fn is_swagger(doc: &Value) -> bool {
    doc.get("swagger").is_some() && doc.get("openapi").is_none()
}

pub(crate) fn convert_swagger(doc: &Value) -> (Value, SpecFindings) {
    let empty = Map::new();
    let root = doc.as_object().unwrap_or(&empty);
    let mut converter = Converter {
        root,
        findings: SpecFindings::default(),
        used_bodies: BTreeSet::new(),
    };
    let converted = converter.document();
    let mut findings = converter.findings;
    findings.dedup();
    (converted, findings)
}

struct Converter<'a> {
    root: &'a Map<String, Value>,
    findings: SpecFindings,
    used_bodies: BTreeSet<String>,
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
    Ref(Value, String),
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

    fn record(&mut self, converted: impl Into<String>, source: impl Into<String>) {
        self.findings.origins.record(converted, source);
    }

    fn unknown_fields(
        &mut self,
        map: &Map<String, Value>,
        known: &[&str],
        what: &str,
        location: &str,
    ) {
        for name in map.keys() {
            if !name.starts_with("x-") && !known.contains(&name.as_str()) {
                self.note(
                    format!(
                        "`{name}` is not a Swagger 2.0 {}field; specmint ignores it",
                        if what == "root" {
                            String::new()
                        } else {
                            format!("{what} ")
                        }
                    ),
                    key(location, name),
                );
            }
        }
    }

    fn object(
        &mut self,
        value: Option<&'a Value>,
        name: &str,
        location: &str,
    ) -> Option<&'a Map<String, Value>> {
        let value = value?;
        if !value.is_object() {
            self.problem(format!("`{name}` must be an object"), location);
        }
        value.as_object()
    }

    fn strings(&mut self, value: &'a Value, name: &str, location: &str) -> Vec<&'a str> {
        let listed = value.as_array();
        let strings: Vec<&str> = listed
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if listed.is_none_or(|listed| listed.len() != strings.len()) {
            self.problem(format!("`{name}` must be an array of strings"), location);
        }
        strings
    }

    fn string(&mut self, name: &str) -> Option<&'a str> {
        let value = self.root.get(name)?;
        if !value.is_string() {
            self.problem(format!("`{name}` must be a string"), key("", name));
        }
        value.as_str()
    }

    fn document(&mut self) -> Value {
        let root = self.root;
        let version = root.get("swagger");
        let is_2_0 = version.is_some_and(|version| {
            version.as_str() == Some("2.0") || version.as_f64() == Some(2.0)
        });
        if !is_2_0 {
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
        let host = self.string("host");
        let base_path = self.string("basePath").unwrap_or("").trim_end_matches('/');
        let schemes = self.schemes(root.get("schemes"), host, "schemes");
        let servers = servers(host, base_path, schemes.as_deref());
        if !servers.is_empty() {
            out.insert("servers".into(), Value::Array(servers));
        }
        for name in ["security", "tags", "externalDocs"] {
            if let Some(value) = root.get(name) {
                out.insert(name.into(), value.clone());
            }
        }
        for name in ["consumes", "produces"] {
            if let Some(value) = root.get(name) {
                self.strings(value, name, name);
            }
        }

        let paths = self.paths(host, base_path);
        out.insert("paths".into(), Value::Object(paths));

        self.record("components.securitySchemes", "securityDefinitions");
        let mut components = Map::new();
        if let Some(definitions) =
            self.object(root.get("definitions"), "definitions", "definitions")
        {
            self.record("components.schemas", "definitions");
            let mut schemas = Map::new();
            for (name, schema) in definitions {
                let source = key("definitions", name);
                self.record(key("components.schemas", name), source.clone());
                self.record(format!("components.schemas[{name:?}]"), source.clone());
                schemas.insert(name.clone(), self.schema(schema, &source));
            }
            components.insert("schemas".into(), Value::Object(schemas));
        }
        let parameters = self.component_parameters();
        if !parameters.is_empty() {
            components.insert("parameters".into(), Value::Object(parameters));
        }
        if let Some(responses) = self.object(root.get("responses"), "responses", "responses") {
            let produces = self.produces(None);
            let mut converted = Map::new();
            for (name, response) in responses {
                let response = self.response(
                    response,
                    &produces,
                    &key("responses", name),
                    &key("components.responses", name),
                );
                converted.insert(name.clone(), response);
            }
            components.insert("responses".into(), Value::Object(converted));
        }
        if let Some(schemes) = self.object(
            root.get("securityDefinitions"),
            "securityDefinitions",
            "securityDefinitions",
        ) {
            let mut converted = Map::new();
            for (name, scheme) in schemes {
                let location = key("securityDefinitions", name);
                self.record(key("components.securitySchemes", name), location.clone());
                if let Some(scheme) = self.security_scheme(scheme, &location) {
                    converted.insert(name.clone(), scheme);
                }
            }
            components.insert("securitySchemes".into(), Value::Object(converted));
        }
        if !components.is_empty() {
            out.insert("components".into(), Value::Object(components));
        }

        copy_extensions(root, &mut out);
        self.unknown_fields(
            root,
            &[
                "swagger",
                "info",
                "host",
                "basePath",
                "schemes",
                "consumes",
                "produces",
                "paths",
                "definitions",
                "parameters",
                "responses",
                "securityDefinitions",
                "security",
                "tags",
                "externalDocs",
            ],
            "root",
            "",
        );
        Value::Object(out)
    }

    fn schemes(
        &mut self,
        listed: Option<&'a Value>,
        host: Option<&str>,
        location: &str,
    ) -> Option<Vec<&'a str>> {
        let schemes = self.strings(listed?, "schemes", location);
        if host.is_none() {
            self.note(
                "`schemes` need a `host` to become servers; specmint ignores them",
                location,
            );
        }
        Some(schemes)
    }

    fn component_parameters(&mut self) -> Map<String, Value> {
        let mut out = Map::new();
        let Some(parameters) = self.object(self.root.get("parameters"), "parameters", "parameters")
        else {
            return out;
        };
        for (name, value) in parameters {
            let location = key("parameters", name);
            let converted_location = key("components.parameters", name);
            let Some(map) = value.as_object() else {
                self.problem("a parameter must be an object", location);
                continue;
            };
            let param = Param {
                value: map,
                location,
            };
            if param.is_body() {
                if !self.used_bodies.contains(name) {
                    self.unused_body(&param);
                }
                continue;
            }
            if let Some(converted) = self.parameter(&param, &converted_location) {
                out.insert(name.clone(), converted);
            }
        }
        out
    }

    fn unused_body(&mut self, param: &Param) {
        let (kind, known): (&str, &[&str]) = if param.place() == "body" {
            ("body", &BODY_FIELDS)
        } else {
            ("formData", &PARAMETER_FIELDS)
        };
        self.note(
            format!("no operation uses this shared {kind} parameter; specmint ignores it"),
            param.location.clone(),
        );
        self.unknown_fields(
            param.value,
            known,
            &format!("{kind} parameter"),
            &param.location,
        );
    }

    fn entries(&mut self, list: Option<&'a Value>, location: &str) -> Vec<Entry<'a>> {
        let Some(list) = list else {
            return Vec::new();
        };
        let Some(items) = list.as_array() else {
            self.problem("`parameters` must be an array", location);
            return Vec::new();
        };
        let parameters = self.root.get("parameters").and_then(Value::as_object);
        let mut out = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let at = index(location, i);
            if let Some(reference) = item.get("$ref").and_then(Value::as_str) {
                if let Some(map) = item.as_object() {
                    self.unknown_fields(map, &["$ref"], "reference", &at);
                }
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
                                self.used_bodies.insert(unescape(name));
                                out.push(Entry::Param(Param {
                                    value: map,
                                    location: key("parameters", &unescape(name)),
                                }));
                            }
                            _ => out.push(Entry::Ref(
                                json!({ "$ref": format!("#/components/parameters/{name}") }),
                                at,
                            )),
                        }
                    }
                    None => out.push(Entry::Ref(item.clone(), at)),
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

    fn paths(&mut self, host: Option<&str>, base_path: &str) -> Map<String, Value> {
        let mut out = Map::new();
        let Some(paths) = self.object(self.root.get("paths"), "paths", "paths") else {
            return out;
        };
        for (path, item) in paths {
            let location = key("paths", path);
            if path.starts_with("x-") {
                out.insert(path.clone(), item.clone());
                continue;
            }
            let Some(item) = item.as_object() else {
                self.problem("a path item must be an object", location);
                continue;
            };
            let mut converted = Map::new();
            let parameters_location = key(&location, "parameters");
            let shared = self.entries(item.get("parameters"), &parameters_location);
            let (shared_bodies, shared_params): (Vec<_>, Vec<_>) = shared
                .into_iter()
                .partition(|entry| matches!(entry, Entry::Param(param) if param.is_body()));
            let shared_bodies: Vec<Param> = shared_bodies
                .into_iter()
                .filter_map(|entry| match entry {
                    Entry::Param(param) => Some(param),
                    Entry::Ref(..) => None,
                })
                .collect();
            let shared_converted = self.parameters(shared_params, &parameters_location);
            if !shared_converted.is_empty() {
                converted.insert("parameters".into(), Value::Array(shared_converted));
            }
            for (name, value) in item {
                let at = key(&location, name);
                if METHODS.contains(&name.as_str()) {
                    match value.as_object() {
                        Some(operation) => {
                            let mut op = self.operation(path, name, operation, &shared_bodies);
                            if let Some(schemes) = operation.get("schemes") {
                                let schemes =
                                    self.schemes(Some(schemes), host, &key(&at, "schemes"));
                                let servers = servers(host, base_path, schemes.as_deref());
                                if host.is_some() && !servers.is_empty() {
                                    self.record(key(&at, "servers"), key(&at, "schemes"));
                                    op.insert("servers".into(), Value::Array(servers));
                                }
                            }
                            converted.insert(name.clone(), Value::Object(op));
                        }
                        None => self.problem("an operation must be an object", at),
                    }
                } else if name == "$ref" {
                    converted.insert(name.clone(), value.clone());
                }
            }
            copy_extensions(item, &mut converted);
            let mut known = METHODS.to_vec();
            known.extend(["$ref", "parameters"]);
            self.unknown_fields(item, &known, "path item", &location);
            out.insert(path.clone(), Value::Object(converted));
        }
        out
    }

    fn parameters(&mut self, entries: Vec<Entry<'a>>, location: &str) -> Vec<Value> {
        let mut out = Vec::new();
        for entry in entries {
            let converted_location = index(location, out.len());
            match entry {
                Entry::Ref(reference, source) => {
                    self.record(converted_location, source);
                    out.push(reference);
                }
                Entry::Param(param) => {
                    out.extend(self.parameter(&param, &converted_location));
                }
            }
        }
        out
    }

    fn operation(
        &mut self,
        path: &str,
        method: &str,
        operation: &'a Map<String, Value>,
        shared_bodies: &[Param<'a>],
    ) -> Map<String, Value> {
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

        for name in ["consumes", "produces"] {
            if let Some(value) = operation.get(name) {
                self.strings(value, name, &key(&location, name));
            }
        }
        let parameters_location = key(&location, "parameters");
        let entries = self.entries(operation.get("parameters"), &parameters_location);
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
        let converted = self.parameters(params, &parameters_location);
        if !converted.is_empty() {
            out.insert("parameters".into(), Value::Array(converted));
        }
        if let Some(body) = self.request_body(operation, &bodies, &location) {
            out.insert("requestBody".into(), body);
        }

        let produces = self.produces(operation.get("produces"));
        let mut responses = Map::new();
        let responses_location = key(&location, "responses");
        if let Some(listed) =
            self.object(operation.get("responses"), "responses", &responses_location)
        {
            for (status, response) in listed {
                if status.starts_with("x-") {
                    responses.insert(status.clone(), response.clone());
                    continue;
                }
                let at = key(&responses_location, status);
                let converted = match self.overridden_response(response, &produces) {
                    Some((name, shared)) => {
                        if let Some(map) = response.as_object() {
                            self.unknown_fields(map, &["$ref"], "reference", &at);
                        }
                        let source = key("responses", &name);
                        self.response(shared, &produces, &source, &at)
                    }
                    None => self.response(response, &produces, &at, &at),
                };
                responses.insert(status.clone(), converted);
            }
        }
        out.insert("responses".into(), Value::Object(responses));

        for name in ["deprecated", "security"] {
            if let Some(value) = operation.get(name) {
                out.insert(name.into(), value.clone());
            }
        }
        copy_extensions(operation, &mut out);
        self.unknown_fields(
            operation,
            &[
                "tags",
                "summary",
                "description",
                "externalDocs",
                "operationId",
                "consumes",
                "produces",
                "parameters",
                "responses",
                "schemes",
                "deprecated",
                "security",
            ],
            "operation",
            &location,
        );
        out
    }

    fn overridden_response(
        &self,
        response: &Value,
        produces: &[String],
    ) -> Option<(String, &'a Value)> {
        let name = unescape(
            response
                .get("$ref")?
                .as_str()?
                .strip_prefix("#/responses/")?,
        );
        let shared = self.root.get("responses")?.get(&name)?;
        (shared.get("schema").is_some() && produces != self.produces(None))
            .then_some((name, shared))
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

        let converted_location = key(location, "requestBody");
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
            self.unknown_fields(first.value, &BODY_FIELDS, "body parameter", &first.location);
            let mut schema = match first.value.get("schema") {
                Some(schema) => self.schema(schema, &key(&first.location, "schema")),
                None => {
                    self.problem("a body parameter needs a `schema`", first.location.clone());
                    json!({})
                }
            };
            match first.value.get("x-nullable") {
                Some(Value::Bool(true)) => schema = nullable(schema),
                Some(Value::Bool(false)) | None => {}
                Some(_) => self.problem(
                    "`x-nullable` must be a boolean",
                    key(&first.location, "x-nullable"),
                ),
            }
            let types = if consumes.is_empty() {
                vec!["application/json".to_string()]
            } else {
                consumes
            };
            self.record(converted_location.clone(), first.location.clone());
            let mut content = Map::new();
            for media in types {
                self.record(
                    key(&key(&converted_location, "content"), &media),
                    first.location.clone(),
                );
                content.insert(media, json!({ "schema": schema.clone() }));
            }
            let mut out = Map::new();
            if let Some(description) = first.value.get("description") {
                out.insert("description".into(), description.clone());
            }
            out.insert("content".into(), Value::Object(content));
            if self.required(first) {
                out.insert("required".into(), json!(true));
            }
            copy_extensions(first.value, &mut out);
            out.shift_remove("x-nullable");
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

        self.record(converted_location.clone(), key(location, "parameters"));
        let content_location = key(&key(&converted_location, "content"), media);
        let properties_location = key(&key(&content_location, "schema"), "properties");
        let mut properties = Map::new();
        let mut required = Vec::new();
        let mut encoding = Map::new();
        for field in &form {
            let name = field.name().to_string();
            self.record(key(&properties_location, &name), field.location.clone());
            self.record(
                key(&key(&content_location, "encoding"), &name),
                field.location.clone(),
            );
            self.unknown_fields(
                field.value,
                &PARAMETER_FIELDS,
                "formData parameter",
                &field.location,
            );
            let mut schema = self.parameter_schema(field.value, &field.location);
            if let Some(description) = field.value.get("description") {
                schema.insert("description".into(), description.clone());
            }
            copy_extensions(field.value, &mut schema);
            schema.shift_remove("x-nullable");
            properties.insert(name.clone(), Value::Object(schema));
            if field.value.contains_key("allowEmptyValue") {
                self.note(
                    "`allowEmptyValue` has no OpenAPI 3 equivalent in a form body; specmint ignores it",
                    key(&field.location, "allowEmptyValue"),
                );
            }
            if self.required(field) {
                required.push(json!(name));
            }
            if field.value.get("type").and_then(Value::as_str) != Some("array") {
                continue;
            }
            let format = self.collection_format(field.value, &field.location);
            if format == "multi" {
                continue;
            }
            match style_of(format) {
                Some((style, explode)) if media == "application/x-www-form-urlencoded" => {
                    encoding.insert(name, json!({ "style": style, "explode": explode }));
                }
                _ => self.note(
                    format!(
                        "collectionFormat `{format}` has no OpenAPI 3 equivalent in a {media} body; specmint sends each item as its own field"
                    ),
                    key(&field.location, "collectionFormat"),
                ),
            }
        }
        let has_required = !required.is_empty();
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
        if has_required {
            out.insert("required".into(), json!(true));
        }
        Some(Value::Object(out))
    }

    fn required(&mut self, param: &Param) -> bool {
        match param.value.get("required") {
            Some(Value::Bool(required)) => *required,
            Some(_) => {
                self.problem(
                    "`required` must be a boolean",
                    key(&param.location, "required"),
                );
                false
            }
            None => false,
        }
    }

    fn collection_format(&mut self, value: &'a Map<String, Value>, location: &str) -> &'a str {
        if value
            .get("collectionFormat")
            .is_some_and(|format| !format.is_string())
        {
            self.problem(
                "`collectionFormat` must be a string",
                key(location, "collectionFormat"),
            );
        }
        collection_format(value)
    }

    fn parameter(&mut self, param: &Param<'a>, converted_location: &str) -> Option<Value> {
        let place = param.place();
        let location = &param.location;
        if !matches!(place, "query" | "header" | "path") {
            self.problem(
                format!("unknown parameter location `{place}`; specmint skips the parameter"),
                key(location, "in"),
            );
            return None;
        }
        self.record(converted_location, location.clone());
        self.record(key(converted_location, "schema"), location.clone());
        self.unknown_fields(param.value, &PARAMETER_FIELDS, "parameter", location);
        if place != "query" && param.value.contains_key("allowEmptyValue") {
            self.note(
                "`allowEmptyValue` only applies to query and formData parameters; specmint ignores it",
                key(location, "allowEmptyValue"),
            );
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
            let format = self.collection_format(param.value, location);
            let style = if place == "query" {
                style_of(format)
            } else {
                (format == "csv").then_some(("simple", false))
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
        let schema = self.parameter_schema(param.value, location);
        out.insert("schema".into(), Value::Object(schema));
        copy_extensions(param.value, &mut out);
        out.shift_remove("x-nullable");
        Some(Value::Object(out))
    }

    fn parameter_schema(
        &mut self,
        value: &'a Map<String, Value>,
        location: &str,
    ) -> Map<String, Value> {
        let mut out = Map::new();
        for name in SCHEMA_KEYWORDS {
            let Some(field) = value.get(name) else {
                continue;
            };
            if name == "items" {
                let items_location = key(location, "items");
                let converted = match field.as_object() {
                    Some(items) => {
                        if items.get("type").and_then(Value::as_str) == Some("array") {
                            let format = self.collection_format(items, &items_location);
                            if format != "csv" {
                                self.note(
                                    format!(
                                        "nested collectionFormat `{format}` has no OpenAPI 3 equivalent; specmint ignores it"
                                    ),
                                    key(&items_location, "collectionFormat"),
                                );
                            }
                        }
                        let mut known = SCHEMA_KEYWORDS.to_vec();
                        known.push("collectionFormat");
                        self.unknown_fields(items, &known, "items", &items_location);
                        let mut converted = self.parameter_schema(items, &items_location);
                        copy_extensions(items, &mut converted);
                        converted.shift_remove("x-nullable");
                        Value::Object(converted)
                    }
                    None => self.schema(field, &items_location),
                };
                out.insert("items".into(), converted);
            } else {
                out.insert(name.into(), field.clone());
            }
        }
        match value.get("x-nullable") {
            Some(Value::Bool(nullable)) => {
                out.insert("nullable".into(), json!(nullable));
            }
            Some(_) => self.problem(
                "`x-nullable` must be a boolean",
                key(location, "x-nullable"),
            ),
            None => {}
        }
        file_as_binary(&mut out);
        out
    }

    fn response(
        &mut self,
        response: &'a Value,
        produces: &[String],
        location: &str,
        converted_location: &str,
    ) -> Value {
        self.record(converted_location, location);
        if let Some(reference) = response.get("$ref").and_then(Value::as_str) {
            if let Some(map) = response.as_object() {
                self.unknown_fields(map, &["$ref"], "reference", location);
            }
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
        self.unknown_fields(map, &RESPONSE_FIELDS, "response", location);
        let mut out = Map::new();
        out.insert(
            "description".into(),
            map.get("description").cloned().unwrap_or_else(|| json!("")),
        );
        let headers_location = key(location, "headers");
        if let Some(headers) = self.object(map.get("headers"), "headers", &headers_location) {
            let mut converted = Map::new();
            for (name, header) in headers {
                let at = key(&headers_location, name);
                let converted_header = key(&key(converted_location, "headers"), name);
                self.record(converted_header.clone(), at.clone());
                self.record(key(&converted_header, "schema"), at.clone());
                match header.as_object() {
                    Some(header) => {
                        converted.insert(name.clone(), self.header(header, &at));
                    }
                    None => self.problem("a header must be an object", at),
                }
            }
            out.insert("headers".into(), Value::Object(converted));
        }
        let examples_location = key(location, "examples");
        let examples = self.object(map.get("examples"), "examples", &examples_location);
        if let Some(schema) = map.get("schema") {
            let schema = self.schema(schema, &key(location, "schema"));
            let mut content = Map::new();
            for media in produces {
                let entry_location = key(&key(converted_location, "content"), media);
                self.record(entry_location.clone(), location);
                self.record(key(&entry_location, "schema"), key(location, "schema"));
                let mut entry = Map::new();
                entry.insert("schema".into(), schema.clone());
                if let Some(example) = examples.and_then(|examples| examples.get(media)) {
                    self.record(
                        key(&entry_location, "example"),
                        key(&examples_location, media),
                    );
                    entry.insert("example".into(), example.clone());
                }
                content.insert(media.clone(), Value::Object(entry));
            }
            out.insert("content".into(), Value::Object(content));
        }
        for media in examples.into_iter().flat_map(|examples| examples.keys()) {
            if map.get("schema").is_none() || !produces.contains(media) {
                self.note(
                    format!(
                        "the example for `{media}` matches no response content; specmint ignores it"
                    ),
                    key(&examples_location, media),
                );
            }
        }
        copy_extensions(map, &mut out);
        Value::Object(out)
    }

    fn header(&mut self, header: &'a Map<String, Value>, location: &str) -> Value {
        let mut known = SCHEMA_KEYWORDS.to_vec();
        known.extend(["description", "collectionFormat"]);
        self.unknown_fields(header, &known, "header", location);
        let mut out = Map::new();
        if let Some(description) = header.get("description") {
            out.insert("description".into(), description.clone());
        }
        if header.get("type").and_then(Value::as_str) == Some("array") {
            let format = self.collection_format(header, location);
            if format != "csv" {
                self.note(
                    format!(
                        "collectionFormat `{format}` has no OpenAPI 3 equivalent for a header; specmint keeps the header default"
                    ),
                    key(location, "collectionFormat"),
                );
            }
        }
        let schema = self.parameter_schema(header, location);
        out.insert("schema".into(), Value::Object(schema));
        copy_extensions(header, &mut out);
        out.shift_remove("x-nullable");
        Value::Object(out)
    }

    fn schema(&mut self, schema: &Value, location: &str) -> Value {
        let Some(map) = schema.as_object() else {
            return schema.clone();
        };
        let mut out = Map::new();
        for (name, value) in map {
            let at = key(location, name);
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
                "x-nullable" => {
                    self.problem("`x-nullable` must be a boolean", at);
                    value.clone()
                }
                "discriminator" => match value.as_str() {
                    Some(property) => json!({ "propertyName": property }),
                    None => value.clone(),
                },
                "properties" => match value.as_object() {
                    Some(properties) => {
                        let mut converted = Map::new();
                        for (name, schema) in properties {
                            converted.insert(name.clone(), self.schema(schema, &key(&at, name)));
                        }
                        Value::Object(converted)
                    }
                    None => value.clone(),
                },
                "items" | "additionalProperties" | "not" => self.schema(value, &at),
                "allOf" | "anyOf" | "oneOf" => match value.as_array() {
                    Some(items) => Value::Array(
                        items
                            .iter()
                            .enumerate()
                            .map(|(i, item)| self.schema(item, &index(&at, i)))
                            .collect(),
                    ),
                    None => value.clone(),
                },
                _ => value.clone(),
            };
            out.insert(name.clone(), converted);
        }
        file_as_binary(&mut out);
        if out.contains_key("$ref") && out.get("nullable") == Some(&json!(true)) {
            return nullable(Value::Object(out));
        }
        Value::Object(out)
    }

    fn security_scheme(&mut self, scheme: &'a Value, location: &str) -> Option<Value> {
        let Some(map) = scheme.as_object() else {
            self.problem("a security scheme must be an object", location);
            return None;
        };
        let mut known = vec!["type", "description"];
        let mut out = Map::new();
        match map.get("type").and_then(Value::as_str) {
            Some("basic") => {
                out.insert("type".into(), json!("http"));
                out.insert("scheme".into(), json!("basic"));
            }
            Some("apiKey") => {
                known.extend(["name", "in"]);
                out.insert("type".into(), json!("apiKey"));
                for name in ["name", "in"] {
                    if let Some(value) = map.get(name) {
                        out.insert(name.into(), value.clone());
                    }
                }
            }
            Some("oauth2") => {
                let flow = map.get("flow").and_then(Value::as_str).unwrap_or("");
                let (flow_name, urls): (&str, &[&str]) = match flow {
                    "implicit" => ("implicit", &["authorizationUrl"]),
                    "password" => ("password", &["tokenUrl"]),
                    "application" => ("clientCredentials", &["tokenUrl"]),
                    "accessCode" => ("authorizationCode", &["authorizationUrl", "tokenUrl"]),
                    other => {
                        self.problem(
                            format!("unknown oauth2 flow `{other}`; specmint skips the scheme"),
                            key(location, "flow"),
                        );
                        return None;
                    }
                };
                known.extend(["flow", "scopes"]);
                known.extend(urls);
                let mut converted = Map::new();
                for name in urls {
                    if let Some(value) = map.get(*name) {
                        converted.insert((*name).into(), value.clone());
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
        self.unknown_fields(map, &known, "security scheme", location);
        if let Some(description) = map.get("description") {
            out.insert("description".into(), description.clone());
        }
        copy_extensions(map, &mut out);
        Some(Value::Object(out))
    }
}

fn servers(host: Option<&str>, base_path: &str, schemes: Option<&[&str]>) -> Vec<Value> {
    match host {
        Some(host) => schemes
            .unwrap_or(&[""])
            .iter()
            .map(|scheme| {
                let prefix = if scheme.is_empty() {
                    String::new()
                } else {
                    format!("{scheme}:")
                };
                json!({ "url": format!("{prefix}//{host}{base_path}") })
            })
            .collect(),
        None if !base_path.is_empty() => vec![json!({ "url": base_path })],
        None => Vec::new(),
    }
}

fn copy_extensions(from: &Map<String, Value>, into: &mut Map<String, Value>) {
    for (name, value) in from {
        if name.starts_with("x-") {
            into.insert(name.clone(), value.clone());
        }
    }
}

fn style_of(collection_format: &str) -> Option<(&'static str, bool)> {
    match collection_format {
        "csv" => Some(("form", false)),
        "multi" => Some(("form", true)),
        "ssv" => Some(("spaceDelimited", false)),
        "pipes" => Some(("pipeDelimited", false)),
        _ => None,
    }
}

fn file_as_binary(schema: &mut Map<String, Value>) {
    if schema.get("type").and_then(Value::as_str) == Some("file") {
        schema.insert("type".into(), json!("string"));
        schema.insert("format".into(), json!("binary"));
    }
}

fn nullable(schema: Value) -> Value {
    match schema {
        Value::Object(mut map) => {
            if let Some(reference) = map.shift_remove("$ref") {
                map.insert("allOf".into(), json!([{ "$ref": reference }]));
            }
            map.insert("nullable".into(), json!(true));
            Value::Object(map)
        }
        other => other,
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
