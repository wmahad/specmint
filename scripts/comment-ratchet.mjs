import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";

import { hashCommentLines, slashCommentLines } from "./comment-ratchet/lexer.mjs";

const BASELINE = "comment-baseline.json";
const RUST = /\.rs$/;
const JS = /\.(?:[cm]?jsx?|[cm]?ts|tsx)$/;
const HASH = /\.(?:toml|ya?ml)$/;

function sourceFiles(paths) {
  const args = ["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", ...paths];
  const files = execFileSync("git", args, { encoding: "utf8" })
    .split("\0")
    .filter((file) => (RUST.test(file) || JS.test(file) || HASH.test(file)) && existsSync(file));
  return [...new Set(files)].sort();
}

function commentsIn(file) {
  const source = readFileSync(file, "utf8");
  if (HASH.test(file)) return hashCommentLines(source);
  return slashCommentLines(source, { rust: RUST.test(file) });
}

function countAll() {
  const counts = {};
  for (const file of sourceFiles([])) {
    const n = commentsIn(file).size;
    if (n > 0) counts[file] = n;
  }
  return counts;
}

function readBaseline() {
  return existsSync(BASELINE) ? JSON.parse(readFileSync(BASELINE, "utf8")) : {};
}

function writeBaseline(counts) {
  const sorted = Object.fromEntries(Object.entries(counts).sort(([a], [b]) => a.localeCompare(b)));
  writeFileSync(BASELINE, `${JSON.stringify(sorted, null, 2)}\n`);
}

function reportRaised(baseline, counts) {
  const raised = Object.entries(counts).filter(([file, n]) => n > (baseline[file] ?? 0));
  for (const [file, n] of raised) {
    console.error(`${file}: ${n} comment lines, baseline allows ${baseline[file] ?? 0}`);
  }
  return raised.length > 0;
}

const [mode, ...paths] = process.argv.slice(2);

if (mode === "--list") {
  for (const file of sourceFiles(paths)) {
    for (const [line, text] of commentsIn(file)) console.log(`${file}:${line}: ${text}`);
  }
} else if (mode === "--init") {
  if (existsSync(BASELINE)) {
    console.error(`${BASELINE} exists. Use --update, which only lowers it.`);
    process.exit(1);
  }
  writeBaseline(countAll());
} else if (mode === "--update") {
  const counts = countAll();
  if (reportRaised(readBaseline(), counts)) {
    console.error("--update only lowers the baseline. Delete the new comments instead.");
    process.exit(1);
  }
  writeBaseline(counts);
} else if (mode === undefined) {
  const baseline = readBaseline();
  const counts = countAll();
  let failed = reportRaised(baseline, counts);
  for (const [file, n] of Object.entries(baseline)) {
    if ((counts[file] ?? 0) < n) {
      console.error(`${file}: baseline allows ${n} comment lines, file has ${counts[file] ?? 0}`);
      console.error("Run `node scripts/comment-ratchet.mjs --update` to lower the baseline.");
      failed = true;
    }
  }
  if (failed) process.exit(1);
  const total = Object.values(counts).reduce((sum, n) => sum + n, 0);
  console.log(`comment ratchet: ${total} comment lines, none above the baseline`);
} else {
  console.error("usage: node scripts/comment-ratchet.mjs [--list [path...] | --update | --init]");
  process.exit(2);
}
