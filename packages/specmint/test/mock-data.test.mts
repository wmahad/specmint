import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const packageDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const cli = path.join(packageDir, "dist", "cli.mjs");
const tsc = path.join(packageDir, "node_modules", ".bin", process.platform === "win32" ? "tsc.cmd" : "tsc");

const dir = realpathSync(mkdtempSync(path.join(tmpdir(), "specmint-mock-data-")));
after(() => rmSync(dir, { recursive: true, force: true }));
symlinkSync(path.join(packageDir, "node_modules"), path.join(dir, "node_modules"), "dir");
writeFileSync(path.join(dir, "package.json"), JSON.stringify({ type: "module" }));

const spec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets/{id}:
    get:
      operationId: getPet
      parameters: [{ name: id, in: path, required: true, schema: { type: string } }]
      responses:
        "200":
          description: ok
          headers:
            X-Rate-Limit: { schema: { type: integer }, example: 100 }
            X-Request-Id: { schema: { type: string }, examples: { first: { value: req-1 } } }
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Pet" }
              examples:
                rex:
                  value: { id: 7, slug: rex, code: AB-123, name: Rex, born: "2020-01-02T03:04:05Z", day: "2020-01-02", at: "03:04:05", owner: { name: Ann, age: 30 } }
  /pets:
    get:
      operationId: listPets
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: array, items: { $ref: "#/components/schemas/Pet" } } } } }
  /greeting:
    get:
      operationId: getGreeting
      responses:
        "200": { description: ok, content: { text/plain: { schema: { type: string }, example: hello } } }
        "404": { description: missing, content: { text/plain: { schema: { type: string } } } }
  /count:
    get:
      operationId: getCount
      responses:
        "200": { description: ok, content: { text/plain: { schema: { type: integer } } } }
  /note:
    get:
      operationId: getNote
      responses:
        "200": { description: ok, content: { text/plain: { example: noted } } }
        "201": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Owner" } } } }
        "203": { description: ok, content: { text/html: {} } }
  /owner:
    get:
      operationId: getOwner
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Owner" }, example: { name: 1, age: 2 } } } }
components:
  schemas:
    Pet:
      type: object
      required: [id, slug, code, name, born, day, at, owner]
      properties:
        id: { type: integer }
        slug: { type: string, pattern: "^[a-z]+(-[a-z]+)?$" }
        code: { type: string, pattern: "^[A-Z]{2}-\\\\d{3}$" }
        name: { type: string }
        nick: { type: string }
        born: { type: string, format: date-time }
        day: { type: string, format: date }
        at: { type: string, format: time }
        owner: { $ref: "#/components/schemas/Owner" }
    Owner:
      type: object
      required: [name, age]
      properties: { name: { type: string }, age: { type: integer } }
`;

type Variant = {
  name: string;
  faker: Record<string, unknown>;
  msw: Record<string, unknown>;
  ts?: Record<string, unknown>;
};

const variants: Variant[] = ["faker", "dayjs", "moment"].flatMap((dateParser) =>
  ["inferred", "schema"].map((typeMode) => ({
    name: `${dateParser}-${typeMode}`,
    faker: { dateParser, typeMode, regexGenerator: "randexp", seed: [100, 7] },
    msw: { parser: typeMode === "inferred" ? "faker" : "data" },
  })),
);
variants.push({ name: "faker-regex", faker: { seed: 3 }, msw: { parser: "faker" } });

function tsFiles(root: string): string[] {
  return readdirSync(root, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".ts"))
    .map((file) => path.join(root, file));
}

function generate(variant: Variant, document = spec): { project: string; stderr: string } {
  const project = path.join(dir, variant.name);
  mkdirSync(project, { recursive: true });
  writeFileSync(path.join(project, "spec.yaml"), document);
  writeFileSync(
    path.join(project, "specmint.config.json"),
    JSON.stringify({
      input: "spec.yaml",
      output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" } },
      plugins: { ts: variant.ts ?? true, faker: variant.faker, msw: variant.msw },
    }),
  );
  const generated = spawnSync(process.execPath, [cli, "--force"], { cwd: project, encoding: "utf8" });
  assert.equal(generated.status, 0, generated.stderr);
  return { project, stderr: generated.stderr + generated.stdout };
}

function typecheck(project: string, files: string[]): void {
  const result = spawnSync(
    tsc,
    [
      "--noEmit", "--strict", "--noUnusedLocals", "--noUnusedParameters",
      "--module", "nodenext", "--moduleResolution", "nodenext",
      "--target", "es2023", "--lib", "es2023,dom", "--allowImportingTsExtensions",
      "--skipLibCheck", "--pretty", "false", "--types", "node",
      ...files,
    ],
    { cwd: project, encoding: "utf8" },
  );
  assert.equal(result.status, 0, result.stdout + result.stderr);
}

const generatedVariants = new Map(variants.map((variant) => [variant.name, generate(variant)]));

for (const variant of variants) {
  test(`${variant.name}: factories and handlers type-check with tsc --strict --noUnusedLocals --noUnusedParameters`, () => {
    const { project } = generatedVariants.get(variant.name)!;
    const inferred = variant.faker.typeMode !== "schema";
    writeFileSync(
      path.join(project, "usage.ts"),
      [
        `import type { Pet } from "./gen/types.ts";`,
        `import { createPet, createListPetsResponse } from "./gen/factories.ts";`,
        `export const pet: Pet = createPet({ name: "Fixed" });`,
        `export const pets: Pet[] = createListPetsResponse([createPet()]);`,
        inferred
          ? `export const nick: string = createPet().nick;\nexport const fixed: "Fixed" = createPet({ name: "Fixed" as const }).name;`
          : `export const nick: string | undefined = createPet().nick;`,
        "",
      ].join("\n"),
    );
    typecheck(project, [path.join(project, "usage.ts"), ...tsFiles(path.join(project, "gen"))]);
  });
}

const iso = {
  dateTime: /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{3})?(Z|[+-]\d{2}:\d{2})$/,
  date: /^\d{4}-\d{2}-\d{2}$/,
  time: /^\d{2}:\d{2}:\d{2}$/,
};

for (const variant of variants.filter((variant) => variant.name.endsWith("-inferred"))) {
  const dateParser = String(variant.faker.dateParser);
  test(`${variant.name}: date strings are formatted by ${dateParser} and the factory imports it`, async () => {
    const { project } = generatedVariants.get(variant.name)!;
    const source = readFileSync(path.join(project, "gen", "factories.ts"), "utf8");
    for (const library of ["dayjs", "moment"]) {
      assert.equal(source.includes(`import ${library} from '${library}';`), library === dateParser, source);
    }
    const factories = await import(pathToFileURL(path.join(project, "gen", "factories.ts")).href);
    for (let index = 0; index < 20; index++) {
      const pet = factories.createPet();
      assert.match(pet.born, iso.dateTime);
      assert.ok(!Number.isNaN(Date.parse(pet.born)), pet.born);
      assert.match(pet.day, iso.date);
      assert.ok(!Number.isNaN(Date.parse(pet.day)), pet.day);
      assert.match(pet.at, iso.time);
    }
  });
}

test("patterned strings match their pattern with randexp, which reuses faker's seed", async () => {
  const { project, stderr } = generatedVariants.get("dayjs-inferred")!;
  assert.doesNotMatch(stderr, /can't generate/);
  const source = readFileSync(path.join(project, "gen", "factories.ts"), "utf8");
  assert.match(source, /import RandExp from 'randexp';/);
  const factories = await import(pathToFileURL(path.join(project, "gen", "factories.ts")).href);
  for (let index = 0; index < 50; index++) {
    const pet = factories.createPet();
    assert.match(pet.slug, /^[a-z]+(-[a-z]+)?$/);
    assert.match(pet.code, /^[A-Z]{2}-\d{3}$/);
  }
});

test("faker generates the patterns it can and warns, with the location, about the ones it can't", async () => {
  const { project, stderr } = generatedVariants.get("faker-regex")!;
  assert.match(
    stderr,
    /components\.schemas\.Pet\.properties\.slug has the pattern `\^\[a-z\]\+\(-\[a-z\]\+\)\?\$`, which faker\.helpers\.fromRegExp can't generate \(groups\)/,
  );
  assert.doesNotMatch(stderr, /properties\.code has the pattern/);
  const factories = await import(pathToFileURL(path.join(project, "gen", "factories.ts")).href);
  for (let index = 0; index < 50; index++) {
    assert.match(factories.createPet().code, /^[A-Z]{2}-\d{3}$/);
  }
});

test("an array seed is passed through and keeps output reproducible across runs and reseeds", async () => {
  const { project } = generatedVariants.get("faker-inferred")!;
  const source = readFileSync(path.join(project, "gen", "factories.ts"), "utf8");
  assert.match(source, /\nfaker\.seed\(\[100, 7\]\);\n/);
  const stable = (pet: Record<string, unknown>) => [pet.id, pet.slug, pet.code, pet.name, pet.owner];
  const script = `const f = await import(${JSON.stringify(pathToFileURL(path.join(project, "gen", "factories.ts")).href)}); const p = f.createPet(); console.log(JSON.stringify([p.id, p.slug, p.code, p.name, p.owner]));`;
  const runs = [0, 1].map(() => {
    const run = spawnSync(process.execPath, ["--input-type=module", "-e", script], { cwd: project, encoding: "utf8" });
    assert.equal(run.status, 0, run.stderr);
    return run.stdout;
  });
  assert.equal(runs[0], runs[1]);
  const factories = await import(pathToFileURL(path.join(project, "gen", "factories.ts")).href);
  factories.configureFaker({ seed: [100, 7] });
  const first = stable(factories.createPet());
  factories.configureFaker({ seed: [100, 7] });
  assert.deepEqual(stable(factories.createPet()), first);
  assert.equal(JSON.stringify(first), runs[0].trim());
});

for (const name of ["faker-inferred", "faker-schema"]) {
  test(`${name}: overrides passed as data are applied`, async () => {
    const { project } = generatedVariants.get(name)!;
    const factories = await import(pathToFileURL(path.join(project, "gen", "factories.ts")).href);
    const pet = factories.createPet({ name: "Fixed", owner: { name: "Bo", age: 1 } });
    assert.equal(pet.name, "Fixed");
    assert.deepEqual(pet.owner, { name: "Bo", age: 1 });
    assert.equal(typeof pet.slug, "string");
    assert.deepEqual(factories.createListPetsResponse([pet]), [pet]);
  });
}

for (const name of ["dayjs-inferred", "dayjs-schema"]) {
  test(`${name}: handlers return spec examples with their headers and send text as text`, async () => {
    const { project, stderr } = generatedVariants.get(name)!;
    const faker = name.endsWith("-inferred");
    assert.match(
      stderr,
      new RegExp(
        `the example of the 200 response of getOwner \\(application/json\\) doesn't match its schema \\(\`\\$\\.name\` should be a string\\), so its handler falls back to ${faker ? "faker data" : "the data it is given"}`,
      ),
    );
    const handlers = await import(pathToFileURL(path.join(project, "gen", "handlers.ts")).href);
    const { setupServer } = await import("msw/node");
    const server = setupServer();
    server.listen();
    try {
      server.use(handlers.getPetHandler());
      const pet = await fetch("http://api.test/pets/1");
      assert.equal(pet.status, 200);
      assert.equal(pet.headers.get("content-type"), "application/json");
      assert.equal(pet.headers.get("x-rate-limit"), "100");
      assert.equal(pet.headers.get("x-request-id"), "req-1");
      assert.deepEqual(await pet.json(), {
        id: 7, slug: "rex", code: "AB-123", name: "Rex", born: "2020-01-02T03:04:05Z", day: "2020-01-02", at: "03:04:05", owner: { name: "Ann", age: 30 },
      });

      server.use(handlers.getPetHandler({ id: 1, slug: "a", code: "AB-123", name: "Given", born: "", day: "", at: "", owner: { name: "N", age: 2 } }));
      assert.equal((await (await fetch("http://api.test/pets/1")).json()).name, "Given");

      server.use(handlers.getGreetingHandler());
      const greeting = await fetch("http://api.test/greeting");
      assert.equal(greeting.headers.get("content-type"), "text/plain");
      assert.equal(await greeting.text(), "hello");

      server.use(handlers.getGreetingHandler({ status: 404, data: "nope" }));
      const missing = await fetch("http://api.test/greeting");
      assert.equal(missing.status, 404);
      assert.equal(missing.headers.get("content-type"), "text/plain");
      assert.equal(await missing.text(), "nope");

      server.use(handlers.getCountHandler(faker ? undefined : "5"));
      const count = await fetch("http://api.test/count");
      assert.equal(count.headers.get("content-type"), "text/plain");
      assert.match(await count.text(), faker ? /^\d+$/ : /^5$/);

      server.use(handlers.listPetsHandler());
      const list = await fetch("http://api.test/pets");
      assert.equal(list.headers.get("content-type"), "application/json");
      const pets = await list.text();
      if (faker) {
        const parsed = JSON.parse(pets);
        assert.ok(Array.isArray(parsed) && parsed.length > 0, pets);
      } else {
        assert.equal(pets, "");
      }

      server.use(handlers.getNoteHandler());
      const note = await fetch("http://api.test/note");
      assert.equal(note.headers.get("content-type"), "text/plain");
      assert.equal(await note.text(), "noted");

      server.use(handlers.getOwnerHandler());
      const owner = await fetch("http://api.test/owner");
      const ownerBody = await owner.text();
      if (faker) {
        assert.equal(typeof JSON.parse(ownerBody).name, "string");
      } else {
        assert.equal(ownerBody, "");
      }
    } finally {
      server.close();
    }
  });
}

const edgeSpec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /headers:
    get:
      operationId: getHeaders
      responses:
        "200":
          description: ok
          headers:
            X-Dash: { schema: { type: string }, example: "é — x" }
            X-Lines: { schema: { type: string }, example: "a\\nb" }
            X-Latin: { schema: { type: string }, example: "café" }
            X-Second: { schema: { type: string }, examples: { bad: { value: "€" }, good: { value: ok } } }
          content: { application/json: { schema: { type: string } } }
  /xml:
    get:
      operationId: getXml
      responses:
        "200": { description: ok, content: { application/xml: { schema: { $ref: "#/components/schemas/Owner" }, example: "<owner><name>Ann</name></owner>" } } }
  /blob:
    get:
      operationId: getBlob
      responses:
        "200": { description: ok, content: { application/octet-stream: { schema: { type: string, format: binary }, example: raw-bytes } } }
  /several:
    get:
      operationId: getSeveral
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Owner" }
              examples:
                broken: { value: { name: 1, age: 2 } }
                fine: { value: { name: Fine, age: 2 } }
  /schema-example:
    get:
      operationId: getSchemaExample
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Tagged" } } } }
  /both:
    get:
      operationId: getBoth
      responses:
        "200":
          description: ok
          content:
            application/json: { schema: { $ref: "#/components/schemas/Tagged" }, example: { tag: from-media } }
            application/xml: { schema: { $ref: "#/components/schemas/Tagged" }, example: "<tag/>" }
        4XX: { description: bad, content: { application/json: { schema: { type: string }, example: nope } } }
  /strict:
    get:
      operationId: getStrict
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { $ref: "#/components/schemas/Strict" }
              examples:
                date: { value: { d: not-a-date } }
                moment: { value: { at: "2020-01-01 10:00" } }
                mail: { value: { mail: nobody } }
                id: { value: { id: "1234" } }
                code: { value: { code: zzz } }
                big: { value: { n: 9999 } }
                small: { value: { n: 0 } }
                short: { value: { name: a } }
                long: { value: { name: abcdefgh } }
                state: { value: { state: gone } }
                many: { value: { tags: [a, b, c] } }
  /odd:
    get:
      operationId: getOdd
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Odd" } } } }
components:
  schemas:
    Owner:
      type: object
      required: [name, age]
      properties: { name: { type: string }, age: { type: integer } }
    Tagged:
      type: object
      required: [tag]
      properties: { tag: { type: string } }
      example: { tag: from-schema }
    Strict:
      type: object
      properties:
        d: { type: string, format: date }
        at: { type: string, format: date-time }
        mail: { type: string, format: email }
        id: { type: string, format: uuid }
        code: { type: string, pattern: "^[A-Z]{3}$" }
        n: { type: integer, minimum: 1, maximum: 100 }
        name: { type: string, minLength: 2, maxLength: 5 }
        state: { type: string, enum: [on, off] }
        tags: { type: array, maxItems: 2, items: { type: string } }
    Odd:
      type: object
      required: [umlaut, upper, born, day, at, token, sortable]
      properties:
        umlaut: { type: string, pattern: "^[äöü]{3}é$" }
        upper: { type: string, pattern: "^\\\\p{Lu}{2}\\\\-x$" }
        born: { type: string, format: date-time }
        day: { type: string, format: date }
        at: { type: string, format: time }
        token: { type: string, format: jwt }
        sortable: { type: string, format: ulid }
`;

const edgeVariants = [
  { name: "edge-faker", faker: {}, msw: { parser: "faker" } },
  { name: "edge-dayjs", faker: { dateParser: "dayjs", regexGenerator: "randexp" }, msw: { parser: "data" } },
  { name: "edge-moment", faker: { dateParser: "moment", regexGenerator: "randexp" }, msw: { parser: "data" } },
];
const edgeProjects = new Map(edgeVariants.map((variant) => [variant.name, generate(variant, edgeSpec)]));

for (const { name } of edgeVariants) {
  test(`${name}: generated files type-check`, () => {
    const { project } = edgeProjects.get(name)!;
    typecheck(project, tsFiles(path.join(project, "gen")));
  });

  test(`${name}: the same seed gives the same values, dates included, in any timezone`, () => {
    const { project } = edgeProjects.get(name)!;
    const script = `const f = await import(${JSON.stringify(pathToFileURL(path.join(project, "gen", "factories.ts")).href)}); const o = f.createOdd(); console.log(JSON.stringify([o.born, o.day, o.at, o.token, o.sortable]));`;
    const runs = ["UTC", "Asia/Kolkata"].map((TZ) => {
      const run = spawnSync(process.execPath, ["--input-type=module", "-e", script], { cwd: project, encoding: "utf8", env: { ...process.env, TZ } });
      assert.equal(run.status, 0, run.stderr);
      return run.stdout;
    });
    assert.equal(runs[0], runs[1]);
  });
}

test("randexp generates non-ASCII characters the pattern names", async () => {
  const { project } = edgeProjects.get("edge-dayjs")!;
  const factories = await import(pathToFileURL(path.join(project, "gen", "factories.ts")).href);
  for (let index = 0; index < 30; index++) assert.match(factories.createOdd().umlaut, /^[äöü]{3}é$/);
});

test("faker generates non-ASCII classes it cannot read, without a warning", async () => {
  const { project, stderr } = edgeProjects.get("edge-faker")!;
  assert.doesNotMatch(stderr, /Odd\.properties\.umlaut/);
  const factories = await import(pathToFileURL(path.join(project, "gen", "factories.ts")).href);
  for (let index = 0; index < 30; index++) assert.match(factories.createOdd().umlaut, /^[äöü]{3}é$/);
});

test("edge handlers never crash, send literal bodies, and pick the first usable example", async () => {
  const { project, stderr } = edgeProjects.get("edge-faker")!;
  const handlers = await import(pathToFileURL(path.join(project, "gen", "handlers.ts")).href);
  const { setupServer } = await import("msw/node");
  const server = setupServer();
  server.listen();
  try {
    const get = async (handler: string, route: string) => {
      server.use(handlers[handler]());
      return fetch(`http://api.test/${route}`);
    };
    const headers = await get("getHeadersHandler", "headers");
    assert.equal(headers.status, 200);
    assert.equal(headers.headers.get("x-dash"), null);
    assert.equal(headers.headers.get("x-lines"), null);
    assert.equal(headers.headers.get("x-latin"), "café");
    assert.equal(headers.headers.get("x-second"), "ok");

    const xml = await get("getXmlHandler", "xml");
    assert.equal(xml.headers.get("content-type"), "application/xml");
    assert.equal(await xml.text(), "<owner><name>Ann</name></owner>");
    const blob = await get("getBlobHandler", "blob");
    assert.equal(await blob.text(), "raw-bytes");

    assert.deepEqual(await (await get("getSeveralHandler", "several")).json(), { name: "Fine", age: 2 });
    assert.deepEqual(await (await get("getSchemaExampleHandler", "schema-example")).json(), { tag: "from-schema" });
    assert.deepEqual(await (await get("getBothHandler", "both")).json(), { tag: "from-media" });

    const xmlVariant = handlers.getBothHandler.response[200]("<tag>x</tag>");
    assert.equal(xmlVariant.headers.get("content-type"), "application/xml");
    assert.equal(await xmlVariant.text(), "<tag>x</tag>");
    const jsonVariant = handlers.getBothHandler.response[200]({ tag: "x" });
    assert.equal(jsonVariant.headers.get("content-type"), "application/json");
    assert.deepEqual(await jsonVariant.json(), { tag: "x" });

    server.use(handlers.getBothHandler({ data: "<tag>y</tag>" }));
    const given = await fetch("http://api.test/both");
    assert.equal(given.headers.get("content-type"), "application/xml");
    assert.equal(await given.text(), "<tag>y</tag>");
  } finally {
    server.close();
  }
  for (const warning of [
    /the X-Dash header of the 200 response of getHeaders has an example that/,
    /the X-Lines header of the 200 response of getHeaders has an example that/,
    /the X-Second header of the 200 response of getHeaders has an example that/,
    /the example `broken` of the 200 response of getSeveral \(application\/json\) doesn't match its schema .*its handler uses the example `fine`/,
    /the schema example of the 200 response of getBoth \(application\/json\) is not used.*the example of the 200 response of getBoth/,
    /the 200 response of getBoth has an example for application\/xml, which is not used/,
    /the 4XX response of getBoth has an example, which is not used/,
    /`date` of the 200 response of getStrict.*`\$\.d` should be a date/,
    /`moment` of .*`\$\.at` should be a date-time/,
    /`mail` of .*`\$\.mail` should be an email/,
    /`id` of .*`\$\.id` should be a uuid/,
    /`code` of .*`\$\.code` should match/,
    /`big` of .*`\$\.n` should be at most 100/,
    /`small` of .*`\$\.n` should be at least 1/,
    /`short` of .*`\$\.name` should have at least 2 characters/,
    /`long` of .*`\$\.name` should have at most 5 characters/,
    /`state` of .*`\$\.state` should be one of/,
    /`many` of .*`\$\.tags` should have at most 2 items/,
  ]) {
    assert.match(stderr, warning);
  }
});

const scalarSpec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /int:
    get: { operationId: getInt, responses: { "200": { description: ok, content: { text/plain: { schema: { type: integer, minimum: 10, maximum: 20 } } } } } }
  /num:
    get: { operationId: getNum, responses: { "200": { description: ok, content: { text/plain: { schema: { type: number, minimum: 1, maximum: 2 } } } } } }
  /bool:
    get: { operationId: getBool, responses: { "200": { description: ok, content: { text/plain: { schema: { type: boolean } } } } } }
  /ref:
    get: { operationId: getRef, responses: { "200": { description: ok, content: { text/plain: { schema: { $ref: "#/components/schemas/Level" } } } } } }
  /exampled:
    get: { operationId: getExampled, responses: { "200": { description: ok, content: { text/plain: { schema: { type: integer }, example: 42 } } } } }
  /extra:
    get:
      operationId: getExtra
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Item" }, example: { id: 1, undeclared: x, state: on } } } }
        default: { description: other, content: { application/json: { schema: { $ref: "#/components/schemas/Item" }, example: { id: 2 } } } }
components:
  schemas:
    Level: { type: integer, minimum: 3, maximum: 4 }
    Item:
      type: object
      required: [id]
      properties:
        id: { type: integer }
        note: { type: string }
        state: { type: string, enum: [on, off] }
`;

const scalarVariants = [
  { name: "scalar", faker: {}, msw: { parser: "faker" } },
  { name: "scalar-strict", faker: {}, msw: { parser: "faker" }, ts: { optionalType: "undefined", enum: { type: "enum" } } },
];
const scalarProjects = new Map(scalarVariants.map((variant) => [variant.name, generate(variant, scalarSpec)]));

for (const { name } of scalarVariants) {
  test(`${name}: examples type-check without a double cast`, () => {
    const { project } = scalarProjects.get(name)!;
    assert.doesNotMatch(readFileSync(path.join(project, "gen", "handlers.ts"), "utf8"), /as unknown as/);
    typecheck(project, tsFiles(path.join(project, "gen")));
  });
}

test("text bodies of integer, number and boolean schemas are stringified values within bounds", async () => {
  const { project, stderr } = scalarProjects.get("scalar")!;
  assert.doesNotMatch(stderr, /getExampled/);
  const factories = await import(pathToFileURL(path.join(project, "gen", "factories.ts")).href);
  for (let index = 0; index < 30; index++) {
    const int = factories.createGetIntResponse();
    assert.match(int, /^\d+$/);
    assert.ok(Number(int) >= 10 && Number(int) <= 20, int);
    const num = factories.createGetNumResponse();
    assert.ok(Number(num) >= 1 && Number(num) <= 2, num);
    assert.match(factories.createGetBoolResponse(), /^(true|false)$/);
    assert.match(factories.createGetRefResponse(), /^[34]$/);
  }
  const handlers = await import(pathToFileURL(path.join(project, "gen", "handlers.ts")).href);
  const { setupServer } = await import("msw/node");
  const server = setupServer(handlers.getExampledHandler(), handlers.getExtraHandler());
  server.listen();
  try {
    assert.equal(await (await fetch("http://api.test/exampled")).text(), "42");
    assert.deepEqual(await (await fetch("http://api.test/extra")).json(), { id: 1, undeclared: "x", state: "on" });
  } finally {
    server.close();
  }
});

const patterns: [name: string, pattern: string, check: RegExp][] = [
  ["printable", "^[ -~]{4}$", /^[ -~]{4}$/],
  ["cyrillic", "^[а-я]{3}$", /^[а-я]{3}$/],
  ["latin", "^[é-ü]{3}$", /^[é-ü]{3}$/],
  ["greek", "^[α-ω]+$", /^[α-ω]+$/],
  ["visible", "^[!-~]{6}$", /^[!-~]{6}$/],
  ["lone", "^[-]{2}x$", /^[-]{2}x$/],
  ["negated", "^[^._]{8}$", /^[^._]{8}$/],
  ["repeated", "^é{3}_{2}$", /^é{3}_{2}$/],
  ["escaped", "^\\\\u{41}{2}$", /^A{2}$/],
  ["named", "^(?<y>\\\\d{4})-\\\\k<y>$", /^(\d{4})-\1$/],
  ["lazy", "^a{2,3}?b$", /^a{2,3}b$/],
  ["insensitive", "(?i)^abc$", /^abc$/i],
];

const patternSpec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Patterns:
      type: object
      required: [${patterns.map(([name]) => name).join(", ")}, broken]
      properties:
${patterns.map(([name, pattern]) => `        ${name}: { type: string, pattern: "${pattern}" }`).join("\n")}
        broken: { type: string, pattern: "a(?i)b" }
`;

for (const regexGenerator of ["faker", "randexp"]) {
  const variant = { name: `patterns-${regexGenerator}`, faker: { regexGenerator }, msw: { parser: "data" } };
  const generated = generate(variant, patternSpec);
  test(`${variant.name}: every value matches its pattern, or the run warns`, async () => {
    const { project, stderr } = generated;
    typecheck(project, tsFiles(path.join(project, "gen")));
    const factories = await import(pathToFileURL(path.join(project, "gen", "factories.ts")).href);
    const warned = (name: string) => stderr.includes(`Patterns.properties.${name} has the pattern`);
    assert.ok(warned("broken"), stderr);
    for (let index = 0; index < 50; index++) {
      const value = factories.createPatterns();
      for (const [name, , check] of patterns) {
        if (regexGenerator === "faker" && name === "named") {
          assert.ok(warned(name), stderr);
          continue;
        }
        assert.match(value[name], check, name);
        assert.ok(!warned(name), `${name}: ${stderr}`);
      }
    }
  });
}

const handlerSpec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /nested:
    get:
      operationId: getNested
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { type: array, items: { oneOf: [{ $ref: "#/components/schemas/Cat" }, { $ref: "#/components/schemas/Dog" }] } }
              example: [{ bark: x, extra: 1 }]
  /look:
    get:
      operationId: getLook
      responses:
        "200":
          description: ok
          content:
            application/json:
              schema: { type: string, pattern: "^(?=.*\\\\d)[a-z0-9]+$" }
              examples:
                letters: { value: abc }
                mixed: { value: abc1 }
                remote: { externalValue: "https://example.com/x.json" }
                number: { value: 5 }
  /empty:
    delete:
      operationId: removeIt
      responses:
        "204": { description: gone, headers: { X-Cost: { schema: { type: string }, example: "€" } } }
  /moved:
    get:
      operationId: getMoved
      responses:
        "302":
          description: moved
          headers:
            Location: { schema: { type: string }, example: /there }
            X-From-Schema: { schema: { type: string, example: schema } }
            X-From-Content: { content: { text/plain: { schema: { type: string }, example: content } } }
  /ranged:
    get:
      operationId: getRanged
      responses:
        2XX: { description: ok, headers: { X-Range: { schema: { type: string }, example: two } }, content: { application/json: { schema: { type: string } } } }
  /picture:
    get:
      operationId: getPicture
      responses:
        "200":
          description: ok
          content:
            application/json: { schema: { $ref: "#/components/schemas/Cat" } }
            image/png: { schema: { type: string, format: binary } }
components:
  schemas:
    Cat: { type: object, required: [meow], properties: { meow: { type: string } } }
    Dog: { type: object, required: [bark], properties: { bark: { type: string } } }
`;

const handlerVariants = ["questionToken", "undefined"].flatMap((optionalType) =>
  ["asConst", "enum"].map((type) => ({
    name: `handlers-${optionalType}-${type}`,
    faker: {},
    msw: { parser: "data" },
    ts: { optionalType, enum: { type } },
  })),
);
const handlerProjects = new Map(handlerVariants.map((variant) => [variant.name, generate(variant, handlerSpec)]));

for (const { name } of handlerVariants) {
  test(`${name}: nested undeclared properties type-check`, () => {
    const { project } = handlerProjects.get(name)!;
    typecheck(project, tsFiles(path.join(project, "gen")));
  });
}

test("headers are set on every path, untyped blobs get a type, and every unusable example warns", async () => {
  const { project, stderr } = handlerProjects.get("handlers-questionToken-asConst")!;
  const handlers = await import(pathToFileURL(path.join(project, "gen", "handlers.ts")).href);
  const { setupServer } = await import("msw/node");
  const server = setupServer();
  server.listen();
  try {
    const get = (url: string) => fetch(`http://api.test/${url}`, { redirect: "manual" });
    for (const input of [undefined, { status: 302 }]) {
      server.use(handlers.getMovedHandler(input));
      const moved = await get("moved");
      assert.equal(moved.headers.get("location"), input ? "/there" : null);
    }
    const moved = await get("moved");
    assert.equal(moved.headers.get("x-from-schema"), "schema");
    assert.equal(moved.headers.get("x-from-content"), "content");

    server.use(handlers.getRangedHandler());
    assert.equal((await get("ranged")).headers.get("x-range"), "two");
    server.use(handlers.getLookHandler());
    assert.equal(await (await get("look")).json(), "abc1");

    server.use(handlers.getPictureHandler({ data: new Blob(["x"]) }));
    assert.equal((await get("picture")).headers.get("content-type"), "image/png");
    assert.equal(handlers.getPictureHandler.response[200](new Blob(["x"], { type: "image/gif" })).headers.get("content-type"), "image/gif");
  } finally {
    server.close();
  }
  for (const warning of [
    /the X-Cost header of the 204 response of removeIt has an example that/,
    /the example `letters` of the 200 response of getLook .*should match/,
    /the example `remote` of the 200 response of getLook .*only an externalValue/,
    /the example `number` of the 200 response of getLook .*should be a string/,
  ]) {
    assert.match(stderr, warning);
  }
});

const followupSpec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pet:
    get:
      operationId: getPet
      responses:
        "200":
          description: ok
          headers:
            X-Beside:
              schema: { type: string }
              examples:
                inline: { value: here }
                remote: { externalValue: "https://example.com/a" }
            X-Enum:
              schema: { type: string, enum: [fallback] }
              examples: { remote: { externalValue: "https://example.com/b" } }
            X-Only:
              schema: { type: string }
              examples: { remote: { externalValue: "https://example.com/c" } }
          content:
            application/json:
              schema: { oneOf: [{ $ref: "#/components/schemas/Cat" }, { $ref: "#/components/schemas/Dog" }] }
              example: { bark: x, extra: 1 }
components:
  schemas:
    Cat: { type: object, properties: { meow: { type: string } } }
    Dog: { type: object, properties: { bark: { type: string } } }
    Text:
      type: object
      required: [outside, control, tab, mixed, anchored]
      properties:
        outside: { type: string, pattern: "^[^ -~]{2}$" }
        control: { type: string, pattern: "^[\\\\x01-\\\\x08]{3}$" }
        tab: { type: string, pattern: "^a[\\\\t]{2}b$" }
        mixed: { type: string, pattern: "^id-[^ -~]+$" }
        anchored: { type: string, pattern: "a$b" }
`;

const followup = generate({ name: "followup", faker: { regexGenerator: "randexp" }, msw: { parser: "data" } }, followupSpec);

test("randexp matches classes outside printable ASCII and warns about what it cannot match", async () => {
  const { project, stderr } = followup;
  assert.match(stderr, /Text\.properties\.anchored has the pattern `a\$b`, which randexp can't generate/);
  assert.doesNotMatch(stderr, /properties\.(outside|control|tab|mixed) has the pattern/);
  const factories = await import(pathToFileURL(path.join(project, "gen", "factories.ts")).href);
  for (let index = 0; index < 50; index++) {
    const text = factories.createText();
    assert.match(text.outside, /^[^ -~]{2}$/);
    assert.match(text.control, /^[\x01-\x08]{3}$/);
    assert.match(text.tab, /^a\t{2}b$/);
    assert.match(text.mixed, /^id-[^ -~]+$/);
  }
});

test("a header externalValue warns beside a usable value, an enum fallback or nothing", () => {
  const { stderr } = followup;
  for (const [header, url, outcome] of [
    ["X-Beside", "a", "handlers send another value"],
    ["X-Enum", "b", "handlers send another value"],
    ["X-Only", "c", "handlers don't set it"],
  ]) {
    assert.ok(
      stderr.includes(`the ${header} header of the 200 response of getPet has an example that is only an externalValue (https://example.com/${url}), which handlers can't inline, so ${outcome}`),
      stderr,
    );
  }
  assert.doesNotMatch(stderr, /X-Only header of the 200 response of getPet has no example/);
});

test("a union example keeps the keys a member declares typed and spreads only the rest", () => {
  const { project } = followup;
  typecheck(project, tsFiles(path.join(project, "gen")));
  const handlers = readFileSync(path.join(project, "gen", "handlers.ts"), "utf8");
  assert.ok(handlers.includes('{"bark":"x",...{"extra":1}}'), handlers);
});

const anchorSpec = `
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Anchors:
      type: object
      required: [before, grouped, after, never, leading, trailing]
      properties:
        before: { type: string, pattern: "a(^|-)b" }
        grouped: { type: string, pattern: "^a(?:^|-)b$" }
        after: { type: string, pattern: "(a$|x)b" }
        never: { type: string, pattern: "^a:^b$" }
        leading: { type: string, pattern: "^(^|-)x$" }
        trailing: { type: string, pattern: "^x(-|$)$" }
`;

test("randexp warns about anchors input can precede or follow, and keeps the ones it can honour", async () => {
  const { project, stderr } = generate({ name: "anchors", faker: { regexGenerator: "randexp" }, msw: { parser: "data" } }, anchorSpec);
  for (const name of ["before", "grouped", "after", "never"]) {
    assert.match(stderr, new RegExp(`Anchors\\.properties\\.${name} has the pattern .*an anchor inside the pattern`));
  }
  assert.doesNotMatch(stderr, /properties\.(leading|trailing) has the pattern/);
  const factories = await import(pathToFileURL(path.join(project, "gen", "factories.ts")).href);
  for (let index = 0; index < 200; index++) {
    const value = factories.createAnchors();
    assert.match(value.leading, /^(^|-)x$/);
    assert.match(value.trailing, /^x(-|$)$/);
  }
});
