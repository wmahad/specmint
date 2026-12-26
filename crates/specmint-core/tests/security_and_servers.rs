use indexmap::IndexMap;
use specmint::adapter::{
    ApiKeyLocation, OAuthFlow, SecurityScheme, parse_and_validate, parse_openapi,
};
use specmint::config::Validation;

const SECURE: &str = r##"
openapi: 3.0.3
info: { title: secure, version: "1" }
servers: [{ url: https://global.example.com }]
security: [{ key_header: [] }]
paths:
  /items:
    get:
      operationId: listItems
      responses: { "200": { description: ok } }
    post:
      operationId: createItem
      security: [{ bearer: [] }, { basic: [], key_query: [] }]
      responses: { "201": { description: made } }
  /public:
    get:
      operationId: getPublic
      security: []
      responses: { "200": { description: ok } }
  /oauth:
    get:
      operationId: getOauth
      security: [{ oauth: [read, write] }]
      responses: { "200": { description: ok } }
  /regional:
    servers:
      - url: "https://{region}.example.com/{version}"
        variables:
          region: { default: eu, enum: [eu, us] }
          version: { default: v2 }
    get:
      operationId: getRegional
      responses: { "200": { description: ok } }
    put:
      operationId: putRegional
      servers: [{ url: /v3 }, { url: /v4 }]
      responses: { "200": { description: ok } }
components:
  securitySchemes:
    key_header: { type: apiKey, in: header, name: X-API-Key }
    key_query: { type: apiKey, in: query, name: api_key }
    key_cookie: { type: apiKey, in: cookie, name: session }
    bearer: { type: http, scheme: bearer, bearerFormat: JWT }
    basic: { type: http, scheme: basic }
    oauth:
      type: oauth2
      flows:
        clientCredentials:
          tokenUrl: https://auth.example.com/token
          scopes: { read: r, write: w }
    oidc: { type: openIdConnect, openIdConnectUrl: https://auth.example.com/.well-known/openid-configuration }
"##;

fn requirement(entries: &[(&str, &[&str])]) -> IndexMap<String, Vec<String>> {
    entries
        .iter()
        .map(|(name, scopes)| {
            (
                name.to_string(),
                scopes.iter().map(|scope| scope.to_string()).collect(),
            )
        })
        .collect()
}

#[test]
fn security_schemes_are_parsed_by_name() {
    let spec = parse_openapi(SECURE.as_bytes()).unwrap();
    let schemes = &spec.security_schemes;
    assert_eq!(
        schemes["key_header"],
        SecurityScheme::ApiKey {
            name: "X-API-Key".into(),
            location: ApiKeyLocation::Header
        }
    );
    assert_eq!(
        schemes["key_cookie"],
        SecurityScheme::ApiKey {
            name: "session".into(),
            location: ApiKeyLocation::Cookie
        }
    );
    assert_eq!(
        schemes["bearer"],
        SecurityScheme::Http {
            scheme: "bearer".into()
        }
    );
    assert_eq!(
        schemes["oauth"],
        SecurityScheme::OAuth2 {
            flows: IndexMap::from([(
                "clientCredentials".to_string(),
                OAuthFlow {
                    authorization_url: None,
                    token_url: Some("https://auth.example.com/token".into()),
                    refresh_url: None,
                }
            )])
        }
    );
    assert_eq!(
        schemes["oidc"],
        SecurityScheme::OpenIdConnect {
            url: "https://auth.example.com/.well-known/openid-configuration".into()
        }
    );
}

#[test]
fn an_operation_takes_its_own_security_or_the_global_one_and_an_empty_list_means_none() {
    let spec = parse_openapi(SECURE.as_bytes()).unwrap();
    let security = |id: &str| {
        spec.operations
            .iter()
            .find(|operation| operation.operation_id == id)
            .unwrap()
            .security
            .clone()
    };
    assert_eq!(security("listItems"), [requirement(&[("key_header", &[])])]);
    assert_eq!(
        security("createItem"),
        [
            requirement(&[("bearer", &[])]),
            requirement(&[("basic", &[]), ("key_query", &[])])
        ]
    );
    assert!(security("getPublic").is_empty());
    assert_eq!(
        security("getOauth"),
        [requirement(&[("oauth", &["read", "write"])])]
    );
}

#[test]
fn an_operation_takes_its_own_servers_or_its_paths_with_variable_defaults() {
    let spec = parse_openapi(SECURE.as_bytes()).unwrap();
    let servers = |id: &str| {
        spec.operations
            .iter()
            .find(|operation| operation.operation_id == id)
            .unwrap()
            .servers
            .clone()
    };
    assert!(servers("listItems").is_empty());
    assert_eq!(servers("getRegional"), ["https://eu.example.com/v2"]);
    assert_eq!(servers("putRegional"), ["/v3", "/v4"]);
}

#[test]
fn a_mutual_tls_scheme_parses_instead_of_failing_the_spec() {
    let yaml = r##"
openapi: 3.1.0
info: { title: tls, version: "1" }
security: [{ tls: [] }]
paths:
  /a:
    get:
      operationId: getA
      responses: { "200": { description: ok } }
components:
  securitySchemes:
    tls: { type: mutualTLS }
"##;
    let spec = parse_openapi(yaml.as_bytes()).unwrap();
    assert_eq!(spec.security_schemes["tls"], SecurityScheme::MutualTls);
    assert_eq!(spec.operations[0].security, [requirement(&[("tls", &[])])]);
}

#[test]
fn a_requirement_naming_an_undeclared_scheme_is_a_spec_problem() {
    let yaml = r##"
openapi: 3.0.3
info: { title: undeclared, version: "1" }
security: [{ nowhere: [] }]
paths:
  /a:
    get:
      operationId: getA
      responses: { "200": { description: ok } }
    put:
      operationId: putA
      security: [{ known: [] }, { known: [], missing: [] }]
      responses: { "200": { description: ok } }
components:
  securitySchemes:
    known: { type: http, scheme: bearer }
"##;
    let (_, findings) = parse_and_validate(yaml.as_bytes(), Validation::Warn).unwrap();
    let problems: Vec<String> = findings.problems.iter().map(ToString::to_string).collect();
    assert_eq!(
        problems,
        [
            "security requirement names the scheme `nowhere`, which components.securitySchemes does not declare (at security[0].nowhere)",
            "security requirement names the scheme `missing`, which components.securitySchemes does not declare (at paths[\"/a\"].put.security[1].missing)",
        ]
    );
}

#[test]
fn servers_after_the_first_are_noted() {
    let (_, findings) = parse_and_validate(SECURE.as_bytes(), Validation::Warn).unwrap();
    let notes: Vec<String> = findings.notes.iter().map(ToString::to_string).collect();
    assert_eq!(
        notes,
        ["only the first of 2 servers, `/v3`, is used (at paths[\"/regional\"].put.servers)"]
    );
    assert!(findings.problems.is_empty(), "{:?}", findings.problems);
}

#[test]
fn path_servers_are_noted_only_when_an_operation_uses_them() {
    let notes = |operation: &str| {
        let yaml = format!(
            r##"
openapi: 3.0.3
info: {{ title: servers, version: "1" }}
servers: [{{ url: /x }}, {{ url: /y }}]
paths:
  /a:
    servers: [{{ url: /v1 }}, {{ url: /v2 }}]
    get:
      operationId: getA
      {operation}
      responses: {{ "200": {{ description: ok }} }}
"##
        );
        let (_, findings) = parse_and_validate(yaml.as_bytes(), Validation::Warn).unwrap();
        findings
            .notes
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        notes(""),
        ["only the first of 2 servers, `/v1`, is used (at paths[\"/a\"].servers)"]
    );
    assert!(notes("servers: [{ url: /own }]").is_empty());
}
