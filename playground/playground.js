// OpenWork playground glue: loads ow.wasm (the framework compiled to
// WebAssembly, see playground/wasm) and runs .ow source through its
// hand-written C ABI. No build step, no dependencies. The same file
// is loaded by index.html in the browser and by test/playground.test.mjs
// in Node, so the tested code is the shipped code.

const EXAMPLES = {
  hello: `# A first OpenWork program
let name = "world"
print "Hello, " + name + "!"
for i in [1, 2, 3] {
  print i * i
}
`,
  stdlib: `# Maps, JSON, sorting, and dates from the standard library
let person = {"name": "Ada", "age": 41, "scores": [30, 10, 20]}
print person["name"]
print sort(person["scores"])
print keys(person)
let text = json_stringify(person)
print text
print json_parse(text) == person
print format_date(1709164800)
`,
  functions: `# Functions, recursion, and try/catch
fn fib(n) {
  if n < 2 {
    return n
  }
  return fib(n - 1) + fib(n - 2)
}
print fib(15)
try {
  print 1 / 0
} catch error {
  print "caught: " + error
}
`,
  input: `# input() reads the lines from the input box below
let name = input("Your name? ")
print "Hello, " + name
print "random number: " + str(random_int(1, 100))
`,
};

/**
 * Instantiate the playground module from wasm bytes (Node tests) or a
 * URL (browser). Returns { run(source, input) } where run resolves to
 * { ok, output } — output includes the error text when ok is false.
 */
async function createPlayground(source) {
  const bytes =
    source instanceof ArrayBuffer || ArrayBuffer.isView(source)
      ? source
      : await (await fetch(source)).arrayBuffer();
  const { instance } = await WebAssembly.instantiate(bytes, {});
  const { memory, ow_alloc, ow_free, ow_run } = instance.exports;
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();

  function writeText(text) {
    const data = encoder.encode(text);
    const pointer = ow_alloc(data.length);
    // memory.buffer may be replaced when the module grows memory, so
    // take a fresh view for every access.
    new Uint8Array(memory.buffer, pointer, data.length).set(data);
    return [pointer, data.length];
  }

  function run(sourceText, inputText = "") {
    const [sourcePointer, sourceLength] = writeText(sourceText);
    const [inputPointer, inputLength] = writeText(inputText);
    const seed = BigInt(Math.floor(Math.random() * 2 ** 53));
    const packed = ow_run(
      sourcePointer,
      sourceLength,
      inputPointer,
      inputLength,
      Number(seed & 0xffffffffn),
      Number(seed >> 32n),
    );
    ow_free(sourcePointer, sourceLength);
    ow_free(inputPointer, inputLength);
    const resultPointer = Number(packed >> 32n);
    const resultLength = Number(packed & 0xffffffffn);
    const view = new DataView(memory.buffer, resultPointer, resultLength);
    const payloadLength = view.getUint32(0, true);
    const payload = decoder.decode(
      new Uint8Array(memory.buffer, resultPointer + 4, payloadLength),
    );
    ow_free(resultPointer, resultLength);
    const newline = payload.indexOf("\n");
    return {
      ok: payload.slice(0, newline) === "OK",
      output: payload.slice(newline + 1),
    };
  }

  return { run };
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { createPlayground, EXAMPLES };
}
