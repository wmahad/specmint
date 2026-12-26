use serde_json::json;
use specmint::testing::{config, one_file, spec};
use specmint_plugin_ts::TsPlugin;

const SPEC: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /node:
    get:
      operationId: getNode
      responses:
        "200":
          description: ok
          content: { application/xml: { schema: { $ref: "#/components/schemas/Node" } } }
        "404":
          description: missing
          content: { text/plain: { schema: { type: object, properties: { a: { type: string } } } } }
        "500":
          description: broken
          content:
            application/json: { schema: { $ref: "#/components/schemas/Node" } }
            application/xml: { schema: { $ref: "#/components/schemas/Node" } }
components:
  schemas:
    Node: { type: object, properties: { id: { type: string } } }
"##;

#[test]
fn a_status_that_only_arrives_as_text_is_typed_as_a_string() {
    let types = one_file(
        &TsPlugin,
        &spec(SPEC),
        &config(json!({ "plugins": { "ts": true } })),
    );
    for line in [
        "export type GetNodeStatus200 = string;",
        "export type GetNodeStatus404 = string;",
        "export type GetNodeStatus500 = Node | string;",
        "export type GetNodeResponse = GetNodeStatus200;",
    ] {
        assert!(types.contains(line), "{line}\n{types}");
    }
}
