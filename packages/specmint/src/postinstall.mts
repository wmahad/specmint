import { existsSync } from "node:fs";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { SUPPORTED_TARGETS, nodeFileName, platformArchString } from "./platform.mts";

const GITHUB_REPO = "wmahad/specmint";
const rootDir = path.dirname(path.dirname(fileURLToPath(import.meta.url)));

type DownloadResult = Pick<Response, "ok" | "status" | "statusText"> &
  Partial<Pick<Response, "arrayBuffer">>;

function githubToken(): string {
  return (
    process.env.GITHUB_TOKEN ||
    process.env.GH_TOKEN ||
    process.env.GH_PACKAGES_TOKEN ||
    process.env.NODE_AUTH_TOKEN ||
    ""
  );
}

function authHeaders(): Record<string, string> {
  const token = githubToken();
  if (!token) return {};
  return { Authorization: `Bearer ${token}` };
}

async function download(url: string, headers: Record<string, string>): Promise<DownloadResult> {
  const res = await fetch(url, {
    headers: {
      Accept: "application/octet-stream",
      "User-Agent": "specmint-postinstall",
      ...headers,
    },
    redirect: "follow",
  });
  return res;
}

async function downloadViaApi(
  version: string,
  nodeFile: string,
  headers: Record<string, string>,
): Promise<DownloadResult> {
  const releaseUrl = `https://api.github.com/repos/${GITHUB_REPO}/releases/tags/specmint-v${version}`;
  const releaseRes = await fetch(releaseUrl, {
    headers: {
      Accept: "application/vnd.github+json",
      "User-Agent": "specmint-postinstall",
      ...headers,
    },
  });
  if (!releaseRes.ok) {
    return releaseRes;
  }
  const release = (await releaseRes.json()) as { assets?: { name: string; url: string }[] };
  const asset = (release.assets ?? []).find((a) => a.name === nodeFile);
  if (!asset) {
    return {
      ok: false,
      status: 404,
      statusText: "Asset not listed on release",
    };
  }
  return download(asset.url, headers);
}

async function main() {
  if (existsSync(path.join(rootDir, "../../crates/specmint-napi/Cargo.toml"))) {
    return;
  }

  const target = platformArchString();
  if (!target) {
    console.error(
      `specmint: unsupported platform ${process.platform}-${process.arch}. ` +
        `Supported: ${SUPPORTED_TARGETS.join(", ")}.`
    );
    process.exit(1);
  }

  const nodeFile = nodeFileName("specmint", target);
  const nodePath = path.join(rootDir, nodeFile);
  if (existsSync(nodePath)) {
    return;
  }

  const { version } = JSON.parse(await readFile(path.join(rootDir, "package.json"), "utf8")) as {
    version: string;
  };
  const browserUrl = `https://github.com/${GITHUB_REPO}/releases/download/specmint-v${version}/${nodeFile}`;
  const headers = authHeaders();
  const tokenPresent = Boolean(githubToken());

  console.log(`specmint: downloading native addon from ${browserUrl}`);

  let res = tokenPresent
    ? await downloadViaApi(version, nodeFile, headers)
    : await download(browserUrl, headers);

  if (!res.ok && tokenPresent) {
    res = await download(browserUrl, headers);
  }

  if (!res.ok && target.endsWith("-musl")) {
    console.error(
      `specmint: no musl build of specmint is published yet (${nodeFile} returned HTTP ${res.status}). See https://github.com/${GITHUB_REPO}/issues/8.`
    );
    process.exit(1);
  }

  if (!res.ok) {
    const hint = tokenPresent
      ? "Is there a GitHub Release published for this version, and does your token have `repo` (or Contents: Read) access?"
      : "Is there a GitHub Release published for this version? Setting GITHUB_TOKEN can help if you hit the API rate limit.";
    console.error(`specmint: failed to download ${browserUrl} (HTTP ${res.status}). ${hint}`);
    process.exit(1);
  }
  if (!res.arrayBuffer) {
    console.error(`specmint: failed to download ${browserUrl}.`);
    process.exit(1);
  }
  await writeFile(nodePath, Buffer.from(await res.arrayBuffer()));
}

main();
