import { test } from "node:test";
import assert from "node:assert/strict";
import {
  buildActionItems,
  buildExampleItems,
  buildProjectItems,
  parseVersion,
} from "../out/sidebar.js";

test("parseVersion takes the first line", () => {
  assert.equal(parseVersion("ow 0.0.4 (build 1)\nmore\n"), "0.0.4 (build 1)");
  assert.equal(parseVersion("  \n"), undefined);
});

test("action items show ow status first", () => {
  const found = buildActionItems(
    { found: true, version: "0.0.4", path: "ow" },
    "app.ow",
  );
  assert.equal(found[0].label, "ow 0.0.4");
  assert.equal(found[0].command, "openwork.refreshSidebar");
  assert.ok(found.some((item) => item.command === "openwork.runFile"));
  assert.ok(found.some((item) => item.command === "openwork.repl"));
  assert.equal(found.find((item) => item.id === "run")?.description, "app.ow");

  const missing = buildActionItems({ found: false, path: "/nope/ow" }, undefined);
  assert.equal(missing[0].label, "ow not found");
  assert.equal(missing[0].command, "openwork.openOwPathSetting");
  assert.equal(
    missing.find((item) => item.id === "check")?.description,
    "no .ow file open",
  );
});

test("project items cover compile, verify, info, languages", () => {
  const items = buildProjectItems("my-app", "app.ow");
  assert.deepEqual(
    items.map((item) => item.command),
    [
      "openwork.compileProject",
      "openwork.verifyFile",
      "openwork.infoFile",
      "openwork.languages",
    ],
  );
  assert.equal(items[0].description, "my-app");
});

test("examples group by folder and sort", () => {
  const flat = buildExampleItems([
    { path: "/w/examples/hello.ow", relative: "examples/hello.ow" },
    { path: "/w/examples/stdlib_test.ow", relative: "examples/stdlib_test.ow" },
  ]);
  assert.deepEqual(
    flat.map((item) => item.label),
    ["hello.ow", "stdlib_test.ow"],
  );
  assert.equal(flat[1].icon, "beaker");
  assert.equal(flat[0].contextValue, "exampleFile");

  const grouped = buildExampleItems([
    { path: "/w/examples/modules/main.ow", relative: "examples/modules/main.ow" },
    { path: "/w/examples/hello.ow", relative: "examples/hello.ow" },
  ]);
  assert.equal(grouped.length, 2);
  const modules = grouped.find((item) => item.label === "modules");
  assert.equal(modules?.children?.[0].label, "main.ow");

  assert.deepEqual(buildExampleItems([]), []);
});
