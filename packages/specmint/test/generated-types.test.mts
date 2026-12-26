import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const spec = `openapi: 3.0.3
info: { title: inline enums, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema:
                type: object
                properties:
                  kind: { type: string, enum: [cat, dog] }
                  tags:
                    type: array
                    items: { type: string, enum: [small, large] }
        "201":
          description: nested
          content:
            application/json:
              schema:
                type: object
                properties:
                  a:
                    type: object
                    properties:
                      b:
                        type: object
                        properties:
                          status: { type: string, enum: [open, closed] }
                  maybe: { type: string, nullable: true, enum: [yes, no] }
        "202":
          description: union
          content:
            application/json:
              schema:
                oneOf:
                  - type: object
                    properties:
                      level: { type: string, enum: [low, high] }
                  - type: object
                    properties:
                      list:
                        type: array
                        items: { type: string, enum: [x, y] }
                  - type: object
                    properties:
                      note: { type: string }
        "400":
          description: bad request
          content:
            application/json:
              schema:
                type: object
                required: [error_code]
                properties:
                  error_code: { type: string, enum: [invalid_input, not_found] }
                  detail: { type: string }
  /people:
    get:
      operationId: listPeople
      responses:
        "200":
          description: a page of people
          content:
            application/json:
              schema:
                $ref: "#/components/schemas/PersonPage"
  /constrained:
    get:
      operationId: getConstrained
      responses:
        "200":
          description: constrained
          content:
            application/json:
              schema:
                $ref: "#/components/schemas/Constrained"
components:
  schemas:
    Constrained:
      type: object
      properties:
        code: { type: string, pattern: '^[A-Z]{3}-\\d{4}$' }
        path: { type: string, pattern: "^[a-z0-9]+/[a-z]{2}$" }
        step: { type: integer, multipleOf: 5, minimum: 10, maximum: 100 }
        gridInt: { type: integer, multipleOf: 3, minimum: 1, exclusiveMinimum: true, maximum: 30, exclusiveMaximum: true }
        price: { type: number, multipleOf: 0.01, minimum: 1, maximum: 50 }
        quarter: { type: number, multipleOf: 0.25, minimum: 0, exclusiveMinimum: true, maximum: 2 }
        open: { type: number, minimum: 0, exclusiveMinimum: true }
        narrow: { type: number, minimum: 0, exclusiveMinimum: true, maximum: 0.01, exclusiveMaximum: true }
        box: { type: integer, minimum: 0, exclusiveMinimum: true, maximum: 3, exclusiveMaximum: true }
        firstName: { type: string, minLength: 12, maxLength: 20 }
        lastName: { type: string, maxLength: 3 }
        nick: { type: string, minLength: 5, maxLength: 5 }
        token: { type: string, format: jwt }
        ulid: { type: string, format: ulid }
        iban: { type: string, format: iban }
        span: { type: string, format: duration }
        b64: { type: string, format: base64 }
        b64url: { type: string, format: base64url }
        small: { type: string, format: int32 }
        big: { type: string, format: int64 }
        amount: { type: string, format: decimal }
        wallet_address: { type: string }
        mac_address: { type: string }
        ip_address: { type: string }
    Person:
      type: object
      properties:
        firstName: { type: string }
        lastName: { type: string }
        email_address: { type: string }
        rating: { type: integer, minimum: 1, maximum: 5 }
    PersonPage:
      type: object
      required: [results, _meta]
      properties:
        results: { type: array, items: { $ref: "#/components/schemas/Person" } }
        _meta:
          type: object
          required: [pagination]
          properties:
            pagination:
              type: object
              required: [count, page, pages, page_size]
              properties:
                count: { type: integer }
                page: { type: integer }
                pages: { type: integer }
                page_size: { type: integer }
    PersonList:
      type: object
      required: [items, total, per_page, total_pages]
      properties:
        items: { type: array, items: { $ref: "#/components/schemas/Person" } }
        total: { type: integer }
        per_page: { type: integer }
        total_pages: { type: integer }
`;

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-generated-")));
after(() => rmSync(dir, { recursive: true, force: true }));
writeFileSync(path.join(dir, "spec.yaml"), spec);
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");

for (const style of ["asConst", "enum", "literal"]) {
  test(`factories for inline enums pass tsc --strict under the ${style} enum style`, () => {
    const project = path.join(dir, style);
    mkdirSync(project);
    writeFileSync(
      path.join(project, "specmint.config.json"),
      JSON.stringify({
        input: "../spec.yaml",
        output: { path: "gen", defaultBanner: false },
        plugins: { ts: { enum: { type: style } }, faker: true },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);

    const checked = spawnSync(
      tsc,
      [
        "--noEmit",
        "--strict",
        "--module", "esnext",
        "--moduleResolution", "bundler",
        "--target", "es2023",
        "--skipLibCheck",
        "--types", "",
        "--pretty", "false",
        path.join(project, "gen", "types.ts"),
        path.join(project, "gen", "factories.ts"),
      ],
      { cwd: project, encoding: "utf8" },
    );
    assert.equal(checked.stdout + checked.stderr, "");
    assert.equal(checked.status, 0);
  });
}

const collidingSpec = `openapi: 3.0.3
info: { title: collisions, version: "1" }
paths:
  /things:
    get:
      operationId: listThings
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Pet-x" }
components:
  schemas:
    Date:
      type: object
      properties:
        day: { type: string }
    _Date:
      type: object
      properties:
        inner: { $ref: "#/components/schemas/Date" }
    PetX:
      type: object
      properties:
        when: { $ref: "#/components/schemas/Date" }
    Pet-x:
      type: object
      properties:
        other: { $ref: "#/components/schemas/PetX" }
        stamp: { $ref: "#/components/schemas/_Date" }
    Kind:
      type: string
      enum: [a, b]
    _Kind:
      type: string
      enum: [c, d]
`;

test("schemas that sanitise to one identifier are suffixed, reported, and pass tsc --strict in every plugin", () => {
  const project = path.join(dir, "collisions");
  mkdirSync(project);
  writeFileSync(path.join(project, "spec.yaml"), collidingSpec);
  writeFileSync(path.join(project, "stubs.d.ts"), [
      "declare module 'zod';",
      "declare module 'msw' {",
      "  export type HttpHandler = object;",
      "  export type Info = { request: Request; params: Record<string, string> };",
      "  export const http: { get(path: string, resolver: (info: Info) => Response | Promise<Response>): HttpHandler };",
      "  export const HttpResponse: { json(body: unknown, init?: { status?: number }): Response };",
      "  export function delay(ms?: number): Promise<void>;",
      "}",
      "",
    ].join("\n"));
  writeFileSync(
    path.join(project, "specmint.config.json"),
    JSON.stringify({
      input: "spec.yaml",
      output: { path: "gen", defaultBanner: false },
      plugins: { ts: true, zod: true, faker: true, msw: true },
    }),
  );
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  assert.match(generated.stderr, /schemas `Date` and `_Date` both name the identifier `_Date`/);
  assert.match(generated.stderr, /schemas `PetX` and `Pet-x`/);
  assert.match(generated.stderr, /schemas `Kind` and `_Kind`/);

  const checked = spawnSync(
    tsc,
    [
      "--noEmit",
      "--strict",
      "--module", "esnext",
      "--moduleResolution", "bundler",
      "--target", "es2023",
      "--skipLibCheck",
      "--types", "",
      "--pretty", "false",
      path.join(project, "stubs.d.ts"),
      ...["types", "zod", "factories", "handlers"].map((name) => path.join(project, "gen", `${name}.ts`)),
    ],
    { cwd: project, encoding: "utf8" },
  );
  assert.equal(checked.stdout + checked.stderr, "");
  assert.equal(checked.status, 0);
});

test("names that meet only under a plugin's configured naming are suffixed, reported, and pass tsc --strict", () => {
  const project = path.join(dir, "configured-collisions");
  mkdirSync(project);
  writeFileSync(path.join(project, "spec.yaml"), `openapi: 3.0.3
info: { title: configured, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { $ref: "#/components/schemas/APet" }
components:
  schemas:
    Pet: { type: object, properties: { id: { type: string } } }
    APet: { type: object, properties: { pet: { $ref: "#/components/schemas/Pet" } } }
    string: { type: object, properties: { id: { type: string } } }
`);
  writeFileSync(path.join(project, "stubs.d.ts"), "declare module 'zod';\n");
  writeFileSync(
    path.join(project, "specmint.config.json"),
    JSON.stringify({
      input: "spec.yaml",
      output: { path: "gen", defaultBanner: false },
      naming: { schema: { case: "CamelCase" } },
      plugins: {
        ts: true,
        zod: { naming: { case: "SnakeCase" } },
        faker: { overrides: [{ match: { kind: "schemaName", pattern: "^Pet$" }, naming: { prefix: "createA" } }] },
      },
    }),
  );
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  assert.match(generated.stderr, /schemas `Pet` and `APet` both name the identifier `createAPet`/);
  const factories = readFileSync(path.join(project, "gen", "factories.ts"), "utf8");
  assert.match(factories, /export function createAPet_2\(/);
  assert.match(factories, /export function createString\(/);

  const checked = spawnSync(
    tsc,
    [
      "--noEmit",
      "--strict",
      "--module", "esnext",
      "--moduleResolution", "bundler",
      "--target", "es2023",
      "--skipLibCheck",
      "--types", "",
      "--pretty", "false",
      path.join(project, "stubs.d.ts"),
      ...["types", "zod", "factories"].map((name) => path.join(project, "gen", `${name}.ts`)),
    ],
    { cwd: project, encoding: "utf8" },
  );
  assert.equal(checked.stdout + checked.stderr, "");
  assert.equal(checked.status, 0);
});

test("a paginated list factory counts its own items and keeps the counts a caller sets", async () => {
  const project = path.join(dir, "asConst");
  const factories = await import(path.join(project, "gen", "factories.ts"));
  const page = factories.createPersonPage();
  assert.equal(page._meta.pagination.count, page.results.length);
  assert.equal(page._meta.pagination.page, 1);
  assert.equal(page._meta.pagination.pages, 1);
  const two = factories.createPersonPage({ results: [factories.createPerson(), factories.createPerson()] });
  assert.equal(two._meta.pagination.count, 2);
  const fixed = factories.createPersonPage({ _meta: { pagination: { count: 40, page: 3, pages: 0, page_size: 10 } } });
  assert.deepEqual(fixed._meta.pagination, { count: 40, page: 3, pages: 0, page_size: 10 });
  const list = factories.createPersonList({ total: 40, per_page: 10 });
  assert.equal(list.total_pages, 4);
  const person = factories.createPerson();
  assert.ok(person.rating >= 1 && person.rating <= 5);
  assert.match(person.email_address, /@/);
});

test("generated values satisfy the pattern, multipleOf, bounds, lengths and formats the schema sets", async () => {
  const project = path.join(dir, "asConst");
  const factories = await import(path.join(project, "gen", "factories.ts"));
  const multipleOf = (value: number, step: number) => {
    const ratio = value / step;
    return Math.abs(ratio - Math.round(ratio)) < 1e-9;
  };
  for (let run = 0; run < 200; run++) {
    const v = factories.createConstrained();
    assert.match(v.code, /^[A-Z]{3}-\d{4}$/);
    assert.match(v.path, /^[a-z0-9]+\/[a-z]{2}$/);
    assert.ok(Number.isInteger(v.step) && multipleOf(v.step, 5) && v.step >= 10 && v.step <= 100, `step ${v.step}`);
    assert.ok(Number.isInteger(v.gridInt) && v.gridInt % 3 === 0 && v.gridInt > 1 && v.gridInt < 30, `gridInt ${v.gridInt}`);
    assert.ok(multipleOf(v.price, 0.01) && v.price >= 1 && v.price <= 50, `price ${v.price}`);
    assert.ok(multipleOf(v.quarter, 0.25) && v.quarter > 0 && v.quarter <= 2, `quarter ${v.quarter}`);
    assert.ok(v.open > 0, `open ${v.open}`);
    assert.ok(v.narrow > 0 && v.narrow < 0.01, `narrow ${v.narrow}`);
    assert.ok(Number.isInteger(v.box) && v.box > 0 && v.box < 3, `box ${v.box}`);
    assert.ok(v.firstName.length >= 12 && v.firstName.length <= 20, `firstName ${v.firstName}`);
    assert.ok(v.lastName.length <= 3, `lastName ${v.lastName}`);
    assert.equal(v.nick.length, 5);
    assert.match(v.token, /^[\w-]+\.[\w-]+\.[\w-]+$/);
    assert.match(v.ulid, /^[0-9A-HJKMNP-TV-Z]{26}$/i);
    assert.match(v.iban, /^[A-Z]{2}\d{2}[A-Z0-9]+$/);
    assert.match(v.span, /^P(?!$)(\d+Y)?(\d+M)?(\d+W)?(\d+D)?(T(\d+H)?(\d+M)?(\d+S)?)?$/);
    assert.match(v.b64, /^[A-Za-z0-9+/]+={0,2}$/);
    assert.match(v.b64url, /^[A-Za-z0-9_-]+$/);
    assert.match(v.small, /^-?\d+$/);
    assert.ok(Math.abs(Number(v.small)) <= 2147483647);
    assert.match(v.big, /^-?\d+$/);
    assert.match(v.amount, /^\d+(\.\d+)?$/);
    assert.doesNotMatch(v.mac_address, /^\d+ /);
    assert.match(v.mac_address, /^([0-9a-f]{2}:){5}[0-9a-f]{2}$/i);
    assert.match(v.ip_address, /^\d+\.\d+\.\d+\.\d+$/);
  }
});

const enumKindsSpec = `openapi: 3.0.3
info: { title: enum kinds, version: "1" }
paths:
  /things:
    get:
      operationId: findThings
      parameters:
        - { name: on, in: query, schema: { type: boolean, enum: [true, false] } }
        - { name: size, in: query, schema: { type: integer, enum: [1, 2] } }
        - { name: word, in: query, schema: { type: string, enum: [a, b] } }
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Holder" }
components:
  schemas:
    Word: { type: string, enum: [a, b] }
    Count: { type: integer, enum: [1, 2, -3] }
    Ratio: { type: number, enum: [0.5, 1.5] }
    Flag: { type: boolean, enum: [true] }
    Toggle: { type: boolean, enum: [true, false] }
    Nothing: { nullable: true, enum: [null] }
    MaybeWord: { type: string, nullable: true, enum: [a, null] }
    MaybeFlag: { type: boolean, nullable: true, enum: [false, null] }
    Mixed: { nullable: true, enum: [a, 1, true, null] }
    Bag:
      type: array
      items:
        oneOf:
          - { $ref: "#/components/schemas/Bag" }
          - { $ref: "#/components/schemas/Flag" }
          - { $ref: "#/components/schemas/Toggle" }
          - { $ref: "#/components/schemas/Count" }
    Holder:
      type: object
      required: [word, count, flag, mixed]
      properties:
        word: { $ref: "#/components/schemas/Word" }
        count: { $ref: "#/components/schemas/Count" }
        ratio: { $ref: "#/components/schemas/Ratio" }
        flag: { $ref: "#/components/schemas/Flag" }
        toggle: { $ref: "#/components/schemas/Toggle" }
        nothing: { $ref: "#/components/schemas/Nothing" }
        maybeWord: { $ref: "#/components/schemas/MaybeWord" }
        maybeFlag: { $ref: "#/components/schemas/MaybeFlag" }
        mixed: { $ref: "#/components/schemas/Mixed" }
        bag: { $ref: "#/components/schemas/Bag" }
        flags: { type: array, items: { $ref: "#/components/schemas/Flag" } }
        inlineFlag: { type: boolean, enum: [true] }
        inlineMixed: { enum: [a, 2, false] }
`;

for (const style of ["asConst", "enum", "constEnum", "literal", "inlineLiteral"]) {
  test(`string, number, boolean, null and mixed enums pass tsc --strict in types, zod and factories under the ${style} enum style`, () => {
    const project = path.join(dir, `enum-kinds-${style}`);
    mkdirSync(project);
    writeFileSync(path.join(project, "spec.yaml"), enumKindsSpec);
    writeFileSync(
      path.join(project, "specmint.config.json"),
      JSON.stringify({
        input: "spec.yaml",
        output: { path: "gen", defaultBanner: false },
        plugins: { ts: { enum: { type: style } }, zod: true, faker: true },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);
    const fellBack = [...generated.stderr.matchAll(/^warning: (.+?) has a boolean value, which a TypeScript `enum` member cannot hold/gm)].map((m) => m[1]);
    const expected = {
      asConst: [],
      enum: ["schema `Flag`", "schema `Toggle`", "schema `MaybeFlag`", "schema `Mixed`", "inline enum on operation `findThings` parameter `on`"],
      constEnum: ["schema `Flag`", "schema `Toggle`", "schema `MaybeFlag`", "schema `Mixed`", "inline enum on operation `findThings` parameter `on`"],
      literal: [],
      inlineLiteral: [],
    }[style];
    assert.deepEqual(fellBack, expected, generated.stderr);

    const checked = spawnSync(
      tsc,
      [
        "--noEmit",
        "--strict",
        "--module", "esnext",
        "--moduleResolution", "bundler",
        "--target", "es2023",
        "--skipLibCheck",
        "--types", "",
        "--pretty", "false",
        ...["types", "zod", "factories"].map((name) => path.join(project, "gen", `${name}.ts`)),
      ],
      { cwd: project, encoding: "utf8" },
    );
    assert.equal(checked.stdout + checked.stderr, "");
    assert.equal(checked.status, 0);
  });
}

const awkward = "it's a \\ back\nslash\u2028line";
const awkwardSpec = {
  openapi: "3.0.3",
  info: { title: "awkward strings", version: "1" },
  paths: {
    [`/it's/back\\slash\u2028/{id}`]: {
      get: {
        operationId: "getAwkward",
        parameters: [
          { name: "id", in: "path", required: true, schema: { type: "string" } },
          { name: "X-It's", in: "header", schema: { type: "string", enum: [awkward, "plain"] } },
        ],
        responses: {
          "200": {
            description: "ok",
            content: {
              "application/json": { schema: { $ref: "#/components/schemas/Awkward" } },
            },
          },
        },
      },
    },
  },
  components: {
    schemas: {
      Mood: { type: "string", enum: [awkward, "ok"], default: awkward, example: awkward },
      Single: { type: "string", enum: [awkward] },
      Mixed: { enum: [awkward, 1] },
      Cat: {
        type: "object",
        required: ["it's"],
        properties: { "it's": { type: "string", enum: ["c'at"] } },
      },
      Dog: {
        type: "object",
        required: ["it's"],
        properties: { "it's": { type: "string", enum: ["d\\og"] } },
      },
      Pet: {
        oneOf: [{ $ref: "#/components/schemas/Cat" }, { $ref: "#/components/schemas/Dog" }],
        discriminator: {
          propertyName: "it's",
          mapping: { "c'at": "#/components/schemas/Cat", "d\\og": "#/components/schemas/Dog" },
        },
      },
      Awkward: {
        type: "object",
        required: ["mood", "inline"],
        properties: {
          mood: { $ref: "#/components/schemas/Mood" },
          single: { $ref: "#/components/schemas/Single" },
          mixed: { $ref: "#/components/schemas/Mixed" },
          pet: { $ref: "#/components/schemas/Pet" },
          inline: { type: "string", enum: [awkward, "b"], default: awkward },
          text: { type: "string", default: awkward, example: awkward, pattern: "^it's\\\\d\n$" },
          [awkward]: { type: "string", example: awkward },
        },
      },
    },
  },
};

for (const style of ["asConst", "enum", "literal"]) {
  test(`strings with quotes, backslashes and line terminators pass tsc --strict in every plugin under the ${style} enum style`, () => {
    const project = path.join(dir, `awkward-${style}`);
    mkdirSync(project);
    writeFileSync(path.join(project, "spec.json"), JSON.stringify(awkwardSpec));
    writeFileSync(path.join(project, "stubs.d.ts"), [
        "declare module 'zod';",
        "declare module 'msw' {",
        "  export type HttpHandler = object;",
        "  export type Info = { request: Request; params: Record<string, string> };",
        "  export const http: { get(path: string, resolver: (info: Info) => Response | Promise<Response>): HttpHandler };",
        "  export const HttpResponse: { json(body: unknown, init?: { status?: number }): Response };",
        "  export function delay(ms?: number): Promise<void>;",
        "}",
        "",
      ].join("\n"));
    writeFileSync(
      path.join(project, "specmint.config.json"),
      JSON.stringify({
        input: "spec.json",
        output: { path: "gen", defaultBanner: false },
        plugins: { ts: { enum: { type: style } }, zod: { regexType: style === "enum" ? "constructor" : "literal" }, faker: true, msw: true },
      }),
    );
    const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
    assert.equal(generated.status, 0, generated.stderr);

    const checked = spawnSync(
      tsc,
      [
        "--noEmit",
        "--strict",
        "--module", "esnext",
        "--moduleResolution", "bundler",
        "--target", "es2023",
        "--skipLibCheck",
        "--types", "",
        "--pretty", "false",
        path.join(project, "stubs.d.ts"),
        ...["types", "zod", "factories", "handlers"].map((name) => path.join(project, "gen", `${name}.ts`)),
      ],
      { cwd: project, encoding: "utf8" },
    );
    assert.equal(checked.stdout + checked.stderr, "");
    assert.equal(checked.status, 0);
  });
}
