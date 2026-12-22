import { test } from "node:test";
import assert from "node:assert/strict";
import { parseOwCheckOutput, hasUnplacedError } from "../out/errors.js";
import { BUILTINS, KEYWORDS, builtinByName, signatureParams } from "../out/builtins.js";

test("parses a check error with column and snippet", () => {
  const output = [
    "ow: /home/user/app.ow: line 3, column 5: unknown name `x`",
    "    3 | print x",
    "      |     ^",
    "",
  ].join("\n");
  assert.deepEqual(parseOwCheckOutput(output), [
    { file: "/home/user/app.ow", line: 3, column: 5, message: "unknown name `x`" },
  ]);
});

test("parses a module error without column", () => {
  const output = "lib/util.ow: line 12: import cycle: a.ow -> lib/util.ow -> a.ow\n";
  assert.deepEqual(parseOwCheckOutput(output), [
    {
      file: "lib/util.ow",
      line: 12,
      column: 0,
      message: "import cycle: a.ow -> lib/util.ow -> a.ow",
    },
  ]);
});

test("success output has no problems", () => {
  assert.deepEqual(parseOwCheckOutput("OK app.ow\nOK lib/util.ow\n"), []);
  assert.equal(hasUnplacedError("OK app.ow\n", 0), false);
});

test("windows paths keep their drive colon", () => {
  const output = "C:\\Users\\ada\\app.ow: line 1, column 1: bad token\r\n";
  assert.deepEqual(parseOwCheckOutput(output), [
    { file: "C:\\Users\\ada\\app.ow", line: 1, column: 1, message: "bad token" },
  ]);
});

test("unplaced errors are detected", () => {
  assert.equal(hasUnplacedError("could not read app.ow: missing\n", 1), true);
  assert.equal(hasUnplacedError("app.ow: line 2: boom\n", 1), false);
});

test("built-in table is complete and unique", () => {
  const names = BUILTINS.map((entry) => entry.name);
  assert.equal(new Set(names).size, names.length);
  assert.equal(names.length, 73);
  for (const entry of BUILTINS) {
    assert.ok(entry.signature.startsWith(`${entry.name}(`), entry.name);
    assert.ok(entry.detail.length > 10, entry.name);
    assert.ok(entry.category.length > 0, entry.name);
  }
  assert.equal(builtinByName("json_parse")?.category, "JSON");
  assert.equal(builtinByName("assert_snapshot")?.category, "Testing");
  assert.equal(builtinByName("nope"), undefined);
});

test("signature params feed completion snippets", () => {
  assert.deepEqual(signatureParams("put(map, key, value)"), ["map", "key", "value"]);
  assert.deepEqual(signatureParams("input(prompt?)"), ["prompt"]);
  assert.deepEqual(signatureParams("now()"), []);
});

test("keywords match the language reference", () => {
  const names = KEYWORDS.map((entry) => entry.name);
  for (const expected of ["let", "set", "fn", "import", "as", "try", "catch", "print", "null"]) {
    assert.ok(names.includes(expected), expected);
  }
  assert.ok(!names.includes("throw"));
});
