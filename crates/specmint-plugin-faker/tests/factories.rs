use serde_json::json;
use specmint::plugin::run_plugin;
use specmint::testing::{
    AWKWARD_NAMES, DISCRIMINATORS, PARITY, TINY, config, one_file, one_file_with_defaults,
    propagated_spec, spec,
};
use specmint_plugin_faker::{FakerOptions, FakerPlugin};

#[test]
fn factories_import_the_english_faker_instance_by_default() {
    let factories = one_file(
        &FakerPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "faker": true } })),
    );
    assert!(
        factories.starts_with("import { fakerEN as faker } from '@faker-js/faker';\n"),
        "{factories}"
    );
}

#[test]
fn a_locale_makes_the_factories_import_that_locales_faker_instance() {
    for (locale, instance) in [
        ("de", "fakerDE"),
        ("fr", "fakerFR"),
        ("nl", "fakerNL"),
        ("de_AT", "fakerDE_AT"),
        ("sr_RS_latin", "fakerSR_RS_latin"),
    ] {
        let factories = one_file(
            &FakerPlugin,
            &spec(TINY),
            &config(json!({ "plugins": { "faker": { "locale": locale } } })),
        );
        assert!(
            factories.starts_with(&format!(
                "import {{ {instance} as faker }} from '@faker-js/faker';\n"
            )),
            "{locale}:\n{factories}"
        );
    }
}

#[test]
fn an_unknown_locale_is_a_config_error_that_lists_the_valid_locales() {
    let err = FakerOptions::from_config(&config(
        json!({ "plugins": { "faker": { "locale": "xx" } } }),
    ))
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("plugins.faker.locale: unknown variant `xx`, expected one of"),
        "{err}"
    );
    for valid in ["`de`", "`fr`", "`nl`", "`en`", "`de_AT`", "`zu_ZA`"] {
        assert!(err.contains(valid), "{valid} missing from: {err}");
    }
    assert!(!err.contains("`base`"), "{err}");
}

#[test]
fn a_locale_keeps_the_seed_so_output_stays_reproducible() {
    let cfg = config(json!({ "plugins": { "faker": { "seed": 7, "locale": "de" } } }));
    let first = one_file(&FakerPlugin, &spec(TINY), &cfg);
    let second = one_file(&FakerPlugin, &spec(TINY), &cfg);
    assert_eq!(first, second);
    let import = first.find("import { fakerDE as faker }").unwrap();
    let seed = first.find("\nfaker.seed(7);\n").unwrap();
    let factory = first.find("export function create").unwrap();
    assert!(import < seed && seed < factory, "{first}");
}

fn factory_body<'a>(factories: &'a str, name: &str) -> &'a str {
    let start = factories
        .find(&format!("export function {name}("))
        .or_else(|| factories.find(&format!("export function {name}<")))
        .unwrap_or_else(|| panic!("no {name} in\n{factories}"));
    let len = factories[start..].find("\n}\n").unwrap();
    &factories[start..start + len]
}

#[test]
fn writes_a_seeded_factory_per_schema() {
    let factories = one_file(
        &FakerPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "faker": { "seed": 2 } } })),
    );

    assert!(factories.contains("export function createPet<TData extends Partial<Pet> = object>("));
    assert!(factories.contains("export function createAccountTypeEnum("));
    assert!(factories.contains("configureFaker"));
    let seed_lines: Vec<&str> = factories
        .lines()
        .filter(|l| l.contains("faker.seed(2)"))
        .collect();
    assert_eq!(
        seed_lines,
        vec!["faker.seed(2);"],
        "expected exactly one unindented, module-level faker.seed(2):\n{factories}"
    );
    let seed_offset = factories.find("faker.seed(2);").unwrap();
    let first_factory_offset = factories.find("export function create").unwrap();
    assert!(
        seed_offset < first_factory_offset,
        "faker.seed must run before any factory is defined:\n{factories}"
    );
    assert!(factories.contains("arrayOf(() =>"));
    assert!(factories.contains("min: 1, max: 3"));
    assert!(
        !factories.contains("function maybeNull"),
        "Kubb v5 ignores nullable for factory values, so there is no maybeNull helper:\n{factories}"
    );
    assert!(!factories.contains("maybeNull("));
    assert!(!factories.contains("depthStub<"));
    assert!(!factories.contains("__ctx"));
    assert!(!factories.contains("maxDepth"));
    assert!(
        !factories.contains("if (value === undefined) continue;"),
        "an explicit undefined override must clear the default, not be skipped like Object.assign:\n{factories}"
    );
    assert!(factories.contains("createPet()"));
    assert!(factories.contains("createAccountTypeEnum()"));
    assert!(
        !factories.contains("} as Pet;"),
        "defaults are typed with `const defaults: Pet =`, not cast with a trailing `}} as Pet`:\n{factories}"
    );
    assert!(!factories.contains("} as Announcement;"));
    assert!(factories.contains("} satisfies Pet;"));
}

#[test]
fn cycles_and_all_of_merges_from_the_parity_fixture() {
    let factories = one_file(
        &FakerPlugin,
        &spec(PARITY),
        &config(json!({ "plugins": {
            "ts": { "enum": { "type": "enum" }, "stripReadonly": true, "compact": true },
            "faker": { "seed": 2 }
        } })),
    );
    assert!(factories.contains("export function createNode<"));
    assert!(factories.contains("export function createNodeChild<"));
    assert!(
        factories.contains("undefined")
            || factories.contains("get ")
            || factories.contains("Object.defineProperty"),
        "cycle graphs should break materialization:\n{factories}"
    );
    assert!(
        factories.contains("Object.assign") || factories.contains("first:"),
        "allOf factories should merge arms:\n{factories}"
    );
}

#[test]
fn enum_factories_match_the_enum_style_the_types_plugin_writes() {
    let factories_for = |types: serde_json::Value| {
        one_file(
            &FakerPlugin,
            &spec(TINY),
            &config(json!({ "plugins": { "ts": types } })),
        )
    };

    let enums = factories_for(json!({ "enum": { "type": "enum" } }));
    assert!(
        enums.contains(
            "faker.helpers.arrayElement<AccountTypeEnum>(['free', 'paid'] as AccountTypeEnum[])"
        ),
        "a TypeScript enum needs its string literals cast to the enum type:\n{enums}"
    );

    let literals = factories_for(json!({ "enum": { "type": "literal" } }));
    assert!(
        literals.contains("faker.helpers.arrayElement<AccountTypeEnum>(['free', 'paid']);"),
        "{literals}"
    );

    for as_const in [
        factories_for(json!({ "enum": { "type": "asConst" } })),
        factories_for(json!({})),
    ] {
        assert!(
            as_const.contains(
                "export function createAccountTypeEnum(value?: AccountTypeEnumKey): AccountTypeEnumKey {\n  return value ?? faker.helpers.arrayElement<AccountTypeEnumKey>(['free', 'paid']);"
            ),
            "an as-const enum's factory returns its Key type:\n{as_const}"
        );
        assert!(as_const.contains("  AccountTypeEnumKey,\n"), "{as_const}");
    }

    let mixed = factories_for(json!({
        "enum": { "type": "enum" },
        "overrides": [{
            "match": { "kind": "schemaName", "pattern": "^AccountTypeEnum$" },
            "enum": { "type": "literal" }
        }]
    }));
    assert!(
        mixed.contains("arrayElement<AccountTypeEnum>(['free', 'paid']);"),
        "{mixed}"
    );
    assert!(mixed.contains("as AdditivesEnum[])"), "{mixed}");
}

#[test]
fn string_list_property_names_only_fill_string_arrays_with_strings() {
    let factories = one_file_with_defaults(
        &FakerPlugin,
        r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Tag:
      type: object
      properties:
        name: { type: string }
    Pet:
      type: object
      properties:
        tags: { type: array, items: { $ref: "#/components/schemas/Tag" } }
        roles: { type: array, items: { type: string } }
        scopes: { type: array, items: { type: integer } }
"##,
    );

    assert!(
        factories.contains("    tags: arrayOf(() => (createTag())),"),
        "{factories}"
    );
    assert!(
        factories.contains(
            "    roles: arrayOf(() => (faker.string.alphanumeric({ length: { min: 8, max: 16 } }))),"
        ),
        "{factories}"
    );
    assert!(
        factories
            .contains("    scopes: arrayOf(() => (faker.number.int({ min: 0, max: 10_000 }))),"),
        "{factories}"
    );
}

#[test]
fn factories_pass_their_own_type_to_apply_overrides_so_narrowed_defaults_still_accept_overrides() {
    let factories = one_file_with_defaults(
        &FakerPlugin,
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Flag:
      type: [boolean, "null"]
    Settings:
      type: object
      properties:
        enabled: { type: boolean, nullable: true }
"#,
    );

    assert!(
        factories.contains(
            "export function createFlag(data?: Flag): Flag {\n  const defaults: Flag = faker.datatype.boolean();\n  return data === undefined ? defaults : data;"
        ),
        "a scalar factory returns `null` when the caller passes it:\n{factories}"
    );
    assert!(
        factories.contains(
            "  return (data === undefined ? defaults : { ...defaults, ...data }) as Omit<typeof defaults, keyof NoInfer<TData>> & NoInfer<TData>;"
        ),
        "{factories}"
    );
}

#[test]
fn response_factories_leave_out_write_only_properties_and_request_factories_keep_them() {
    let factories = one_file_with_defaults(
        &FakerPlugin,
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /secrets:
    post:
      operationId: createSecret
      requestBody:
        required: true
        content:
          application/json:
            schema:
              type: object
              properties:
                public_id: { type: string }
                password: { type: string, writeOnly: true }
      responses:
        "201":
          description: created
          content:
            application/json:
              schema:
                type: object
                properties:
                  public_id: { type: string }
                  password: { type: string, writeOnly: true }
"#,
    );

    let response = factory_body(&factories, "createCreateSecretStatus201");
    assert!(response.contains("public_id:"), "{response}");
    assert!(!response.contains("password"), "{response}");
    let request = factory_body(&factories, "createCreateSecretBody");
    assert!(request.contains("password:"), "{request}");
}

#[test]
fn an_override_with_the_wrong_kind_is_an_error() {
    let cfg = config(json!({ "plugins": { "faker": {
        "overrides": [{
            "match": { "kind": "operationId", "pattern": "^listPets$" },
            "naming": { "prefix": "make" }
        }]
    } } }));
    let err = run_plugin(&FakerPlugin, &cfg, &spec(TINY))
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("plugins.faker.overrides: `kind: \"operationId\"` never applies here"),
        "{err}"
    );
}

#[test]
fn an_alias_of_a_nullable_as_const_enum_keeps_a_null_value_it_is_given() {
    let factories = one_file(
        &FakerPlugin,
        &spec(
            r##"
openapi: 3.0.3
info: { title: nullable enum, version: "1" }
paths: {}
components:
  schemas:
    NullableKind:
      type: string
      nullable: true
      enum: [a, b, null]
    KindAlias:
      $ref: "#/components/schemas/NullableKind"
"##,
        ),
        &config(json!({ "plugins": { "ts": true } })),
    );

    assert!(
        factory_body(&factories, "createKindAlias")
            .contains("  return value === undefined ? createNullableKind() : value;"),
        "{factories}"
    );
    assert!(
        factory_body(&factories, "createNullableKind")
            .contains("(value?: NullableKindKey): NullableKindKey"),
        "{factories}"
    );
}

#[test]
fn an_inline_enum_casts_its_values_to_the_property_type_under_every_enum_style() {
    let source = r##"
openapi: 3.0.3
info: { title: inline enum, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      responses:
        "400":
          description: bad request
          content:
            application/json:
              schema:
                type: object
                required: [error_code]
                properties:
                  error_code: { type: string, enum: [invalid_input, not_found] }
                  tags:
                    type: array
                    items: { type: string, enum: [small, large] }
"##;
    for style in ["asConst", "enum", "literal"] {
        let factories = one_file(
            &FakerPlugin,
            &spec(source),
            &config(json!({ "plugins": { "ts": { "enum": { "type": style } } } })),
        );
        assert!(
            factories.contains(
                "error_code: faker.helpers.arrayElement(['invalid_input', 'not_found'] as Array<Extract<NonNullable<ListPetsStatus400>['error_code'], 'invalid_input' | 'not_found'>>)"
            ),
            "{style}:\n{factories}"
        );
        assert!(
            factories.contains(
                "arrayOf(() => (faker.helpers.arrayElement(['small', 'large'] as Array<Extract<NonNullable<NonNullable<ListPetsStatus400>['tags']>[number], 'small' | 'large'>>)))"
            ),
            "{style}:\n{factories}"
        );
    }
}

#[test]
fn awkward_names_give_valid_factory_keys_and_type_names() {
    let factories = one_file_with_defaults(&FakerPlugin, AWKWARD_NAMES);
    assert!(factories.contains("    'x-total': "), "{factories}");
    assert!(factories.contains("    'it\\'s': "), "{factories}");
    assert!(factories.contains("    ñandú: "), "{factories}");
    assert!(
        factories.contains("export function create409(data?: _409): _409 {"),
        "{factories}"
    );
    assert!(
        factories.contains("export function createDate(data?: _Date): _Date {"),
        "{factories}"
    );
}

fn property_line<'a>(factory: &'a str, property: &str) -> &'a str {
    let needle = format!("\n    {property}: ");
    let start = factory
        .find(&needle)
        .unwrap_or_else(|| panic!("no {property} in\n{factory}"))
        + 5;
    let len = factory[start..].find('\n').unwrap_or(factory.len() - start);
    &factory[start..start + len]
}

#[test]
fn person_names_get_the_matching_faker_name_in_camel_and_snake_case() {
    let factories = one_file_with_defaults(
        &FakerPlugin,
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Person:
      type: object
      properties:
        firstName: { type: string }
        lastName: { type: string }
        first_name: { type: string }
        last_name: { type: string }
        fullName: { type: string }
        emailAddress: { type: string }
        phoneNumber: { type: string }
"#,
    );
    let person = factory_body(&factories, "createPerson");
    for (property, expr) in [
        ("firstName", "faker.person.firstName(),"),
        ("lastName", "faker.person.lastName(),"),
        ("first_name", "faker.person.firstName(),"),
        ("last_name", "faker.person.lastName(),"),
        ("fullName", "faker.person.fullName(),"),
        ("emailAddress", "faker.internet.email(),"),
        ("phoneNumber", "faker.phone.number(),"),
    ] {
        assert_eq!(
            property_line(person, property),
            format!("{property}: {expr}")
        );
    }
}

#[test]
fn field_rules_written_for_one_product_no_longer_apply() {
    let factories = one_file_with_defaults(
        &FakerPlugin,
        r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    ApplicationForm:
      type: object
      properties:
        step: { type: integer }
    ApplicationDocument:
      type: object
      properties:
        file: { type: string }
    Product:
      type: object
      properties:
        id: { type: string }
        portfolio_product_id: { type: string }
        gtin: { type: string }
        price: { type: string, format: decimal }
        is_highlighted: { type: boolean }
        unable_to_comply: { type: boolean }
        can_access_admin_dashboard: { type: boolean }
        page: { type: integer }
        page_size: { type: integer }
        count: { type: integer }
        total: { type: integer }
        signatory_place: { type: string }
        name: { type: string }
        attachment:
          oneOf:
            - $ref: "#/components/schemas/ApplicationForm"
            - $ref: "#/components/schemas/ApplicationDocument"
    Settings:
      type: object
      properties:
        modules: { type: array, items: { type: string, format: email } }
"##,
    );
    let product = factory_body(&factories, "createProduct");
    let alphanumeric = "faker.string.alphanumeric({ length: { min: 8, max: 16 } }),";
    let int = "faker.number.int({ min: 0, max: 10_000 }),";
    for (property, expr) in [
        ("id", alphanumeric),
        ("portfolio_product_id", alphanumeric),
        ("gtin", alphanumeric),
        (
            "price",
            "faker.number.float({ min: 0, max: 10_000, fractionDigits: 2 }).toString(),",
        ),
        ("is_highlighted", "faker.datatype.boolean(),"),
        ("unable_to_comply", "faker.datatype.boolean(),"),
        ("can_access_admin_dashboard", "faker.datatype.boolean(),"),
        ("page", int),
        ("page_size", int),
        ("count", int),
        ("total", int),
        ("signatory_place", alphanumeric),
        ("name", alphanumeric),
        (
            "attachment",
            "faker.helpers.arrayElement([() => (createApplicationForm()), () => (createApplicationDocument())])(),",
        ),
    ] {
        assert_eq!(
            property_line(product, property),
            format!("{property}: {expr}")
        );
    }
    assert!(!product.contains("withSyncedPagination"), "{product}");
    assert_eq!(
        property_line(factory_body(&factories, "createSettings"), "modules"),
        "modules: arrayOf(() => (faker.internet.email())),"
    );
}

#[test]
fn the_schema_wins_over_a_property_name() {
    let factories = one_file_with_defaults(
        &FakerPlugin,
        r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Place:
      type: object
      properties:
        email: { type: string, format: uuid }
        city: { type: string, maxLength: 4 }
        firstName: { type: string, minLength: 3, maxLength: 50 }
        lastName: { type: string, pattern: "^[A-Z]{2}$" }
        wallet_address: { type: string }
        latitude: { type: number, minimum: 10, maximum: 20 }
        rating: { type: integer, minimum: 1, maximum: 5 }
        floor: { type: integer, exclusiveMinimum: true, minimum: 0, exclusiveMaximum: true, maximum: 10 }
        score: { type: number, minimum: 50000 }
        debt: { type: integer, maximum: -5 }
"#,
    );
    let place = factory_body(&factories, "createPlace");
    for (property, expr) in [
        ("email", "faker.string.uuid(),"),
        ("city", "faker.location.city().slice(0, 4),"),
        (
            "latitude",
            "faker.number.float({ min: 10, max: 20, fractionDigits: 2 }),",
        ),
        (
            "firstName",
            "faker.person.firstName().slice(0, 50).padEnd(3, 'x'),",
        ),
        ("lastName", "faker.helpers.fromRegExp(/^[A-Z]{2}$/),"),
        (
            "wallet_address",
            "faker.string.alphanumeric({ length: { min: 8, max: 16 } }),",
        ),
        ("rating", "faker.number.int({ min: 1, max: 5 }),"),
        ("floor", "faker.number.int({ min: 1, max: 9 }),"),
        (
            "score",
            "faker.number.float({ min: 50000, max: 60000, fractionDigits: 2 }),",
        ),
        ("debt", "faker.number.int({ min: -10005, max: -5 }),"),
    ] {
        assert_eq!(
            property_line(place, property),
            format!("{property}: {expr}")
        );
    }
}

#[test]
fn pagination_fields_sync_only_inside_a_paginated_list() {
    let factories = one_file_with_defaults(
        &FakerPlugin,
        r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Pet:
      type: object
      properties:
        name: { type: string }
    Pagination:
      type: object
      properties:
        count: { type: integer }
        page: { type: integer }
        pages: { type: integer }
        page_size: { type: integer }
    PetPage:
      type: object
      properties:
        results: { type: array, items: { $ref: "#/components/schemas/Pet" } }
        _meta:
          type: object
          properties:
            pagination: { $ref: "#/components/schemas/Pagination" }
    PetList:
      type: object
      properties:
        items: { type: array, items: { $ref: "#/components/schemas/Pet" } }
        totalCount: { type: integer }
        currentPage: { type: integer }
        perPage: { type: integer }
        totalPages: { type: integer }
        offset: { type: integer }
    Stats:
      type: object
      properties:
        page: { type: integer }
        count: { type: integer }
"##,
    );

    let page = factory_body(&factories, "createPetPage");
    assert!(
        page.contains(
            "withSyncedPagination((data === undefined ? defaults : { ...defaults, ...data }) as Omit<typeof defaults, keyof NoInfer<TData>> & NoInfer<TData>, { list: ['results'], count: [['_meta', 'pagination', 'count']], page: [['_meta', 'pagination', 'page']], pages: [['_meta', 'pagination', 'pages']], pageSize: [['_meta', 'pagination', 'page_size']], offset: [] }"
        ),
        "{page}"
    );
    let list = factory_body(&factories, "createPetList");
    assert!(
        list.contains(
            "withSyncedPagination((data === undefined ? defaults : { ...defaults, ...data }) as Omit<typeof defaults, keyof NoInfer<TData>> & NoInfer<TData>, { list: ['items'], count: [['totalCount']], page: [['currentPage']], pages: [['totalPages']], pageSize: [['perPage']], offset: [['offset']] }"
        ),
        "{list}"
    );
    assert!(
        !factory_body(&factories, "createStats").contains("withSyncedPagination"),
        "{factories}"
    );
    assert!(
        !factory_body(&factories, "createPagination").contains("withSyncedPagination"),
        "{factories}"
    );
}

#[test]
fn the_prelude_names_no_product() {
    let factories = one_file(
        &FakerPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "faker": true } })),
    );
    assert!(!factories.contains("_meta"), "{factories}");
    assert!(!factories.contains("LinearProgress"), "{factories}");
}

fn discriminator_factories(spec: &specmint::adapter::ParsedSpec, ts: serde_json::Value) -> String {
    one_file(
        &FakerPlugin,
        spec,
        &config(json!({ "plugins": { "ts": ts, "faker": true } })),
    )
}

#[test]
fn a_discriminated_union_factory_sets_the_tag_of_the_member_it_picks() {
    let factories = discriminator_factories(&spec(DISCRIMINATORS), json!({}));
    for line in [
        "faker.helpers.arrayElement([() => ({ ...createCardPayment(), method: 'card' as const }), () => ({ ...createWalletPayment(), method: 'wallet' as const })])()",
        "faker.helpers.arrayElement([() => ({ ...createDog(), 'pet-type': 'Dog' as const }), () => ({ ...createCat(), 'pet-type': 'Cat' as const })])()",
        "faker.helpers.arrayElement([() => (createCircle()), () => (createSquare()), () => ({ ...createTriangle(), shape: 'tri' as const })])()",
    ] {
        assert!(
            factories.contains(line),
            "missing {line:?} in:\n{factories}"
        );
    }
}

#[test]
fn a_member_whose_tag_conflicts_is_never_picked() {
    let factories = discriminator_factories(&spec(DISCRIMINATORS), json!({}));
    let note = factories
        .split("export function createNote(")
        .nth(1)
        .and_then(|rest| rest.split("export function").next())
        .unwrap();
    assert!(!note.contains("createMemo"), "{note}");
    assert!(
        note.contains("() => ({ ...createLabel(), kind: 'label' as const })"),
        "{note}"
    );
}

#[test]
fn a_tag_on_a_typescript_enum_property_is_cast_to_the_enum_member() {
    let factories =
        discriminator_factories(&spec(DISCRIMINATORS), json!({ "enum": { "type": "enum" } }));
    assert!(
        factories.contains("() => ({ ...createTriangle(), shape: 'tri' as ShapeKind.tri })"),
        "{factories}"
    );
}

#[test]
fn a_shared_property_beside_a_discriminated_union_does_not_overwrite_the_tag() {
    let factories = discriminator_factories(&spec(DISCRIMINATORS), json!({}));
    let event = factories
        .split("export function createEvent(")
        .nth(1)
        .and_then(|rest| rest.split("export function").next())
        .unwrap();
    let shared = event.find("id: ").expect(event);
    let union = event
        .find("faker.helpers.arrayElement([() => ({ ...createClick()")
        .expect(event);
    assert!(shared < union, "the union must come last:\n{event}");
}

#[test]
fn propagate_leaves_the_tag_to_each_members_own_factory() {
    let factories = discriminator_factories(&propagated_spec(DISCRIMINATORS), json!({}));
    assert!(
        factories.contains("faker.helpers.arrayElement([() => (createCardPayment()), () => (createWalletPayment())])()"),
        "{factories}"
    );
}

#[test]
fn binary_request_bodies_and_binary_multipart_parts_are_blobs_and_a_body_without_a_schema_gets_no_factory()
 {
    let factories = one_file_with_defaults(
        &FakerPlugin,
        r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /upload:
    post:
      operationId: upload
      requestBody:
        content:
          multipart/form-data:
            schema: { type: object, required: [file], properties: { file: { type: string, format: binary } } }
      responses: { "204": { description: none } }
  /raw:
    put:
      operationId: putRaw
      requestBody:
        content:
          application/octet-stream: { schema: { type: string, format: binary } }
      responses: { "204": { description: none } }
  /any:
    put:
      operationId: putAny
      requestBody:
        content:
          image/png: {}
      responses: { "204": { description: none } }
"##,
    );
    assert!(
        factories.contains("    file: new Blob([faker.string.alphanumeric(24)]),\n"),
        "{factories}"
    );
    assert!(
        factories.contains(
            "  const defaults: PutRawBody = new Blob([faker.string.alphanumeric(24)]);\n"
        ),
        "{factories}"
    );
    assert!(!factories.contains("PutAnyBody"), "{factories}");
}

#[test]
fn a_referenced_multipart_schema_gets_blobs_and_a_shared_one_is_reported() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    post:
      operationId: send
      requestBody:
        content:
          multipart/form-data: { schema: { $ref: "#/components/schemas/Upload" } }
      responses: { "204": { description: none } }
components:
  schemas:
    Upload: { type: object, required: [file], properties: { file: { type: string, format: binary } } }
"##;
    let factories = one_file_with_defaults(&FakerPlugin, yaml);
    assert!(
        factories.contains("file: new Blob([faker.string.alphanumeric(24)]),"),
        "{factories}"
    );

    let shared = yaml.replace(
        "responses: { \"204\": { description: none } }",
        "responses: { \"200\": { description: ok, content: { application/json: { schema: { $ref: \"#/components/schemas/Upload\" } } } } }",
    );
    let factories = one_file_with_defaults(&FakerPlugin, &shared);
    assert!(
        factories.contains("const defaults = {\n    file: new Blob("),
        "{factories}"
    );

    let parsed = specmint::testing::spec(&shared);
    let cfg = specmint::testing::config(
        serde_json::json!({ "plugins": { "ts": { "stripReadonly": false }, "faker": true } }),
    );
    let naming = specmint::naming::Naming::new(cfg.naming.clone()).unwrap();
    let ctx = specmint::plugin::PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &parsed,
    };
    assert_eq!(
        specmint::plugin::Plugin::warnings(&FakerPlugin, &ctx, &["ts", "faker"]).unwrap(),
        [
            "the request body of send refers to Upload, which JSON also uses, so its factory fills the binary properties with strings"
        ]
    );
}

#[test]
fn factories_write_only_the_helpers_they_call() {
    let factories = one_file(&FakerPlugin, &spec(TINY), &config(json!({})));
    assert!(!factories.contains("withSyncedPagination"), "{factories}");
    assert!(!factories.contains("function readPath"), "{factories}");
    assert!(
        !factories.contains("function applyOverrides<T>"),
        "{factories}"
    );
    assert!(factories.contains("export function configureFaker("));
    let schema_mode = one_file(
        &FakerPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "faker": { "typeMode": "schema" } } })),
    );
    assert!(
        schema_mode.contains("function applyOverrides<T>"),
        "{schema_mode}"
    );

    let enums_only = one_file(
        &FakerPlugin,
        &spec(
            "openapi: 3.0.3\ninfo: { title: t, version: '1' }\npaths: {}\ncomponents:\n  schemas:\n    Kind: { type: string, enum: [a, b] }\n",
        ),
        &config(json!({})),
    );
    for helper in ["arrayOf", "applyOverrides", "withSyncedPagination"] {
        assert!(!enums_only.contains(helper), "{helper}:\n{enums_only}");
    }
}

#[test]
fn a_helper_name_in_an_enum_value_or_property_key_writes_no_helper() {
    let enums_only = one_file(
        &FakerPlugin,
        &spec(
            "openapi: 3.0.3\ninfo: { title: t, version: '1' }\npaths: {}\ncomponents:\n  schemas:\n    Kind: { type: string, enum: [DeepPartial, arrayOf, applyOverrides, withSyncedPagination] }\n",
        ),
        &config(json!({})),
    );
    for helper in [
        "function arrayOf",
        "function applyOverrides",
        "function withSyncedPagination",
        "type PaginationPaths",
    ] {
        assert!(!enums_only.contains(helper), "{helper}:\n{enums_only}");
    }

    let keys = one_file(
        &FakerPlugin,
        &spec(
            "openapi: 3.0.3\ninfo: { title: t, version: '1' }\npaths: {}\ncomponents:\n  schemas:\n    Keys:\n      type: object\n      properties:\n        arrayOf: { type: string }\n        withSyncedPagination: { type: string }\n",
        ),
        &config(json!({})),
    );
    for helper in [
        "function arrayOf",
        "function withSyncedPagination",
        "type PaginationPaths",
    ] {
        assert!(!keys.contains(helper), "{helper}:\n{keys}");
    }
}

const MOCK_OPTIONS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Slug:
      type: object
      required: [slug, born, day, at]
      properties:
        slug: { type: string, pattern: "^[a-z]+(-[a-z]+)?$" }
        born: { type: string, format: date-time }
        day: { type: string, format: date }
        at: { type: string, format: time }
"##;

fn warnings_for(yaml: &str, faker: serde_json::Value) -> Vec<String> {
    let parsed = spec(yaml);
    let cfg = config(json!({ "plugins": { "faker": faker } }));
    let naming = specmint::naming::Naming::new(cfg.naming.clone()).unwrap();
    let ctx = specmint::plugin::PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &parsed,
    };
    specmint::plugin::Plugin::warnings(&FakerPlugin, &ctx, &["ts", "faker"]).unwrap()
}

#[test]
fn an_array_seed_is_passed_to_faker_as_written() {
    let factories = one_file(
        &FakerPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "faker": { "seed": [100, 7] } } })),
    );
    assert!(
        factories.contains("\nfaker.seed([100, 7]);\n"),
        "{factories}"
    );
    assert!(
        factories.contains("configureFaker(opts: { seed?: number | number[] })"),
        "{factories}"
    );
    let err =
        FakerOptions::from_config(&config(json!({ "plugins": { "faker": { "seed": "x" } } })))
            .unwrap_err()
            .to_string();
    assert!(err.contains("plugins.faker.seed"), "{err}");
}

#[test]
fn the_regex_generator_picks_faker_or_randexp_for_patterns() {
    let faker = one_file(&FakerPlugin, &spec(MOCK_OPTIONS), &config(json!({})));
    assert!(
        faker.contains("slug: faker.helpers.fromRegExp(/^[a-z]+(-[a-z]+)?$/),"),
        "{faker}"
    );
    assert!(!faker.contains("randexp"), "{faker}");

    let randexp = one_file(
        &FakerPlugin,
        &spec(MOCK_OPTIONS),
        &config(json!({ "plugins": { "faker": { "regexGenerator": "randexp" } } })),
    );
    assert!(
        randexp.contains("import RandExp from 'randexp';\n"),
        "{randexp}"
    );
    assert!(
        randexp.contains("slug: fromPattern(/^[a-z]+(-[a-z]+)?$/),"),
        "{randexp}"
    );
    assert!(
        randexp.contains("generator.randInt = (min, max) => faker.number.int({ min, max });"),
        "{randexp}"
    );
}

#[test]
fn a_pattern_the_generator_cannot_produce_is_a_warning_with_its_location() {
    assert_eq!(
        warnings_for(MOCK_OPTIONS, json!(true)),
        [
            "components.schemas.Slug.properties.slug has the pattern `^[a-z]+(-[a-z]+)?$`, which faker.helpers.fromRegExp can't generate (groups), so its factory values may not match it; set plugins.faker.regexGenerator to \"randexp\""
        ]
    );
    assert!(warnings_for(MOCK_OPTIONS, json!({ "regexGenerator": "randexp" })).is_empty());
    let lookahead = MOCK_OPTIONS.replace("^[a-z]+(-[a-z]+)?$", "^(?!x)[a-z]+$");
    assert_eq!(
        warnings_for(&lookahead, json!({ "regexGenerator": "randexp" })),
        [
            "components.schemas.Slug.properties.slug has the pattern `^(?!x)[a-z]+$`, which randexp can't generate (lookarounds), so its factory values may not match it"
        ]
    );
}

#[test]
fn a_date_parser_formats_dates_and_imports_its_library() {
    let faker = one_file(&FakerPlugin, &spec(MOCK_OPTIONS), &config(json!({})));
    assert!(
        faker.contains(
            "born: faker.date.anytime({ refDate: '2025-01-01T00:00:00.000Z' }).toISOString(),"
        ),
        "{faker}"
    );
    for library in ["dayjs", "moment"] {
        let factories = one_file(
            &FakerPlugin,
            &spec(MOCK_OPTIONS),
            &config(json!({ "plugins": { "faker": { "dateParser": library } } })),
        );
        assert!(
            factories.contains(&format!("import {library} from '{library}';\n")),
            "{factories}"
        );
        for line in [
            format!(
                "born: {library}.utc(faker.date.anytime({{ refDate: '2025-01-01T00:00:00.000Z' }})).format('YYYY-MM-DDTHH:mm:ssZ'),"
            ),
            format!(
                "day: {library}.utc(faker.date.anytime({{ refDate: '2025-01-01T00:00:00.000Z' }})).format('YYYY-MM-DD'),"
            ),
            format!(
                "at: {library}.utc(faker.date.anytime({{ refDate: '2025-01-01T00:00:00.000Z' }})).format('HH:mm:ss'),"
            ),
        ] {
            assert!(factories.contains(&line), "{line}\n{factories}");
        }
    }
    let no_dates = one_file(
        &FakerPlugin,
        &spec(TINY),
        &config(json!({ "plugins": { "faker": { "dateParser": "dayjs" } } })),
    );
    assert!(!no_dates.contains("import dayjs"), "{no_dates}");
}

#[test]
fn type_mode_schema_returns_the_declared_type_and_inferred_returns_the_overridden_shape() {
    let inferred = one_file(&FakerPlugin, &spec(MOCK_OPTIONS), &config(json!({})));
    assert!(
        inferred.contains(
            "export function createSlug<TData extends Partial<Slug> = object>(\n  data?: TData,\n) {\n  const defaults = {"
        ),
        "{inferred}"
    );
    assert!(
        inferred.contains("  } satisfies Slug;\n  return (data === undefined ? defaults : { ...defaults, ...data }) as Omit<typeof defaults, keyof NoInfer<TData>> & NoInfer<TData>;"),
        "{inferred}"
    );
    let schema = one_file(
        &FakerPlugin,
        &spec(MOCK_OPTIONS),
        &config(json!({ "plugins": { "faker": { "typeMode": "schema" } } })),
    );
    assert!(
        schema.contains(
            "export function createSlug(\n  data?: Partial<Slug>,\n): Slug {\n  const defaults: Slug = {"
        ),
        "{schema}"
    );
    assert!(
        schema.contains(
            "  return data === undefined ? defaults : applyOverrides<Slug>(defaults, data);"
        ),
        "{schema}"
    );
    let err = FakerOptions::from_config(&config(
        json!({ "plugins": { "faker": { "typeMode": "loose" } } }),
    ))
    .unwrap_err()
    .to_string();
    assert!(err.contains("expected `inferred` or `schema`"), "{err}");
}

#[test]
fn an_all_of_maps_with_different_values_is_an_empty_object() {
    let factories = one_file_with_defaults(
        &FakerPlugin,
        r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Texts: { type: object, additionalProperties: { type: string } }
    Different: { allOf: [ { $ref: "#/components/schemas/Texts" }, { type: object, additionalProperties: { type: number } } ] }
    Same: { allOf: [ { $ref: "#/components/schemas/Texts" }, { type: object, additionalProperties: { type: string } } ] }
"##,
    );
    assert!(
        factories.contains("const defaults: Different = {};"),
        "{factories}"
    );
    assert!(
        factories.contains("const defaults: Same = createTexts();"),
        "{factories}"
    );
}
