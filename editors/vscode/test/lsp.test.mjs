import { test } from "node:test";
import assert from "node:assert/strict";
import { MessageDecoder, encodeMessage } from "../out/lspClient.js";

test("framing round trip, split across chunks", () => {
  const decoder = new MessageDecoder();
  const wire = Buffer.concat([
    encodeMessage({ jsonrpc: "2.0", id: 1, method: "initialize", params: {} }),
    encodeMessage({
      jsonrpc: "2.0",
      method: "textDocument/publishDiagnostics",
      params: { uri: "file:///tmp/café.ow", diagnostics: [] },
    }),
  ]);
  const messages = [];
  for (let at = 0; at < wire.length; at += 7) {
    messages.push(...decoder.push(wire.subarray(at, at + 7)));
  }
  assert.equal(messages.length, 2);
  assert.equal(messages[0].method, "initialize");
  assert.equal(messages[1].params.uri, "file:///tmp/café.ow");
});

test("malformed header and body do not wedge the decoder", () => {
  const decoder = new MessageDecoder();
  const bad = Buffer.from("X-Bogus: 1\r\n\r\n", "ascii");
  const badBody = Buffer.from("Content-Length: 4\r\n\r\nnope", "ascii");
  const good = encodeMessage({ jsonrpc: "2.0", id: 2, result: null });
  const messages = decoder.push(Buffer.concat([bad, badBody, good]));
  assert.deepEqual(messages, [{ jsonrpc: "2.0", id: 2, result: null }]);
});

test("encode counts bytes, not characters", () => {
  const wire = encodeMessage({ jsonrpc: "2.0", method: "x", params: { t: "😀" } });
  const header = wire.subarray(0, wire.indexOf("\r\n\r\n")).toString("ascii");
  const length = Number(/content-length:\s*(\d+)/i.exec(header)[1]);
  assert.equal(length, wire.length - (wire.indexOf("\r\n\r\n") + 4));
});
