import { execFileSync, spawnSync } from "node:child_process";
import { setTimeout as sleep } from "node:timers/promises";
import { resolve } from "node:path";

const ATTEMPTS = 3;
const delay = Number(process.env.NPM_RETRY_DELAY_MS ?? 5000);

async function retry<T>(what: string, attempt: () => T | Promise<T>): Promise<T> {
  for (let tries = 1; ; tries++) {
    try {
      return await attempt();
    } catch (err) {
      if (tries === ATTEMPTS) throw new Error(`${what} failed ${ATTEMPTS} times: ${(err as Error).message}`);
      await sleep(delay);
    }
  }
}

function view(spec: string, field: string): Promise<string> {
  return retry(`npm view ${spec}`, () => {
    const result = spawnSync("npm", ["view", spec, field], { encoding: "utf8" });
    if (result.status === 0) return result.stdout.trim();
    if (result.stderr?.includes("E404")) return "";
    throw new Error(result.stderr || String(result.error));
  });
}

const isPublished = async (spec: string) => (await view(spec, "version")) !== "";

interface Attestations {
  attestations: { predicateType: string; bundle: { dsseEnvelope: { payload: string } } }[];
}

async function provenanceCommit(spec: string): Promise<string> {
  const url = await view(spec, "dist.attestations.url");
  if (!url) throw new Error(`${spec} has no provenance on npm`);
  return retry(`reading the provenance of ${spec}`, async () => {
    const response = await fetch(url);
    if (!response.ok) throw new Error(`${url} responded with ${response.status}`);
    const { attestations } = (await response.json()) as Attestations;
    const provenance = attestations.find((entry) => entry.predicateType === "https://slsa.dev/provenance/v1");
    if (!provenance) throw new Error(`${spec} has no provenance on npm`);
    const payload = JSON.parse(Buffer.from(provenance.bundle.dsseEnvelope.payload, "base64").toString("utf8")) as {
      predicate: { buildDefinition: { resolvedDependencies: { digest: { gitCommit: string } }[] } };
    };
    return payload.predicate.buildDefinition.resolvedDependencies[0].digest.gitCommit;
  });
}

function specOf(tarball: string): string {
  const manifest = execFileSync("tar", ["-xOzf", tarball, "package/package.json"], { encoding: "utf8" });
  const { name, version } = JSON.parse(manifest) as { name: string; version: string };
  return `${name}@${version}`;
}

async function publish(tarballs: string[], commit: string | undefined): Promise<void> {
  if (!commit) throw new Error("GITHUB_SHA is not set");
  const missing: string[] = [];
  for (const tarball of tarballs) {
    const spec = specOf(tarball);
    if (!(await isPublished(spec))) {
      missing.push(tarball);
      continue;
    }
    const published = await provenanceCommit(spec);
    if (published !== commit) {
      throw new Error(
        `${spec} is already on npm, built from commit ${published}, but this run is at ${commit}. ` +
          "Nothing was published. Re-run the original release run, or add a changeset to release a new version.",
      );
    }
    console.log(`${spec} is already on npm.`);
  }
  for (const tarball of missing) {
    execFileSync("npm", ["publish", resolve(tarball), "--provenance", "--access", "public"], { stdio: "inherit" });
  }
}

const [command, ...args] = process.argv.slice(2);
try {
  if (command === "published") console.log(await isPublished(args[0]));
  else if (command === "commit") console.log(await provenanceCommit(args[0]));
  else if (command === "publish") await publish(args, process.env.GITHUB_SHA);
  else throw new Error(`unknown command ${command}`);
} catch (err) {
  console.error(`::error::${(err as Error).message}`);
  process.exit(1);
}
