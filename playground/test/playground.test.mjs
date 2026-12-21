// Node test for the playground glue against the real ow.wasm.
// Build it first: scripts/build-playground.sh
// Run: node --test playground/test/
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import test from "node:test";

const require = createRequire(import.meta.url);
const { createPlayground, EXAMPLES } = require("../playground.js");

const bytes = await readFile(new URL("../ow.wasm", import.meta.url));
const playground = await createPlayground(bytes);

test("runs a hello program", () => {
  const result = playground.run(EXAMPLES.hello);
  assert.equal(result.ok, true);
  assert.equal(result.output, "Hello, world!\n1\n4\n9\n");
});

test("runs the stdlib example (maps, JSON, dates)", () => {
  const result = playground.run(EXAMPLES.stdlib);
  assert.equal(result.ok, true);
  assert.match(result.output, /Ada/);
  assert.match(result.output, /true/);
  assert.match(result.output, /2024-02-29/);
});

test("functions, recursion and try/catch", () => {
  const result = playground.run(EXAMPLES.functions);
  assert.equal(result.ok, true);
  assert.match(result.output, /^610\ncaught: /);
});

test("input() reads the provided lines", () => {
  const result = playground.run(EXAMPLES.input, "Grace\n");
  assert.equal(result.ok, true);
  assert.match(result.output, /Hello, Grace/);
});

test("errors carry the line number and keep earlier output", () => {
  const result = playground.run('print "before"\nprint 1 / 0\n');
  assert.equal(result.ok, false);
  assert.match(result.output, /before\nerror at line 2: /);
});

test("syntax errors are reported, not thrown", () => {
  const result = playground.run("let = 3\n");
  assert.equal(result.ok, false);
  assert.match(result.output, /error at line 1: /);
});

test("reduced runtime: http and files are clear errors", () => {
  const http = playground.run('print http_get("https://example.com/")\n');
  assert.equal(http.ok, false);
  assert.match(http.output, /not available in the web playground/);
  const file = playground.run('print read("secret.txt")\n');
  assert.equal(file.ok, false);
});

test("os() reports web in the playground", () => {
  const result = playground.run("print os()\n");
  assert.equal(result.output, "web\n");
});
