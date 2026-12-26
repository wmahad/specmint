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

function generate(variant: Variant): { project: string; stderr: string } {
  const project = path.join(dir, variant.name);
  mkdirSync(project, { recursive: true });
  writeFileSync(path.join(project, "spec.yaml"), spec);
  writeFileSync(
    path.join(project, "specmint.config.json"),
    JSON.stringify({
      input: "spec.yaml",
      output: { path: "gen", defaultBanner: false, extension: { ".ts": ".ts" } },
      plugins: { ts: true, faker: variant.faker, msw: variant.msw },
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

      server.use(handlers.getCountHandler(faker ? undefined : 5));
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
