// A minimal hand-written LSP client for `ow lsp`: JSON-RPC over stdio
// with Content-Length framing. No vscode import and no dependencies, so
// tests can load the framing directly. The extension falls back to its
// built-in providers when the server cannot start (old or missing ow).

import { ChildProcess, spawn } from "child_process";

export interface JsonRpcMessage {
  jsonrpc: string;
  id?: number | string | null;
  method?: string;
  params?: unknown;
  result?: unknown;
  error?: { code: number; message: string };
}

export function encodeMessage(message: JsonRpcMessage): Buffer {
  const body = Buffer.from(JSON.stringify(message), "utf8");
  return Buffer.concat([
    Buffer.from(`Content-Length: ${body.length}\r\n\r\n`, "ascii"),
    body,
  ]);
}

/** Incremental decoder for Content-Length framed messages. */
export class MessageDecoder {
  private buffer: Buffer = Buffer.alloc(0);

  push(chunk: Buffer): JsonRpcMessage[] {
    this.buffer = Buffer.concat([this.buffer, chunk]);
    const messages: JsonRpcMessage[] = [];
    for (;;) {
      const headerEnd = this.buffer.indexOf("\r\n\r\n");
      if (headerEnd < 0) {
        return messages;
      }
      const header = this.buffer.subarray(0, headerEnd).toString("ascii");
      const match = /content-length:\s*(\d+)/i.exec(header);
      if (!match) {
        // Skip a malformed header block instead of wedging forever.
        this.buffer = this.buffer.subarray(headerEnd + 4);
        continue;
      }
      const length = Number(match[1]);
      const bodyStart = headerEnd + 4;
      if (this.buffer.length < bodyStart + length) {
        return messages;
      }
      const body = this.buffer
        .subarray(bodyStart, bodyStart + length)
        .toString("utf8");
      this.buffer = this.buffer.subarray(bodyStart + length);
      try {
        messages.push(JSON.parse(body) as JsonRpcMessage);
      } catch {
        // A malformed body is dropped; the stream stays in sync because
        // the length prefix told us exactly where it ended.
      }
    }
  }
}

export type NotificationHandler = (method: string, params: unknown) => void;

export class LspClient {
  private process: ChildProcess | undefined;
  private decoder = new MessageDecoder();
  private nextId = 1;
  private pending = new Map<
    number,
    { resolve: (value: unknown) => void; reject: (error: Error) => void }
  >();
  private handlers: NotificationHandler[] = [];
  private exitHandlers: (() => void)[] = [];
  ready = false;

  constructor(
    private readonly command: string,
    private readonly cwd: string | undefined,
    private readonly log: (line: string) => void,
  ) {}

  onNotification(handler: NotificationHandler): void {
    this.handlers.push(handler);
  }

  onExit(handler: () => void): void {
    this.exitHandlers.push(handler);
  }

  /** Spawn `ow lsp` and run initialize. Rejects when ow is missing, too
   * old to know the command, or does not answer in time. */
  async start(rootUri: string | undefined): Promise<void> {
    const child = spawn(this.command, ["lsp"], {
      cwd: this.cwd,
      stdio: ["pipe", "pipe", "pipe"],
    });
    this.process = child;
    child.stdout?.on("data", (chunk: Buffer) => {
      for (const message of this.decoder.push(chunk)) {
        this.dispatch(message);
      }
    });
    child.stderr?.on("data", (chunk: Buffer) => {
      this.log(chunk.toString("utf8").trimEnd());
    });
    child.on("error", (error) => {
      this.failAll(error);
      this.notifyExit();
    });
    child.on("exit", () => {
      this.ready = false;
      this.failAll(new Error("ow lsp exited"));
      this.notifyExit();
    });
    await this.request(
      "initialize",
      {
        processId: process.pid,
        rootUri: rootUri ?? null,
        capabilities: {
          textDocument: {
            publishDiagnostics: { relatedInformation: false },
            hover: { contentFormat: ["markdown", "plaintext"] },
            completion: { completionItem: { snippetSupport: true } },
            definition: {},
            documentSymbol: { hierarchicalDocumentSymbolSupport: true },
            formatting: {},
            synchronization: { didSave: true },
          },
        },
        workspaceFolders: rootUri ? [{ uri: rootUri, name: "workspace" }] : null,
      },
      10000,
    );
    this.notify("initialized", {});
    this.ready = true;
  }

  request(method: string, params: unknown, timeoutMs = 5000): Promise<unknown> {
    const child = this.process;
    if (!child?.stdin?.writable) {
      return Promise.reject(new Error("ow lsp is not running"));
    }
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`ow lsp did not answer ${method} in time`));
      }, timeoutMs);
      this.pending.set(id, {
        resolve: (value) => {
          clearTimeout(timer);
          resolve(value);
        },
        reject: (error) => {
          clearTimeout(timer);
          reject(error);
        },
      });
      child.stdin?.write(
        encodeMessage({ jsonrpc: "2.0", id, method, params }),
      );
    });
  }

  notify(method: string, params: unknown): void {
    this.process?.stdin?.write(
      encodeMessage({ jsonrpc: "2.0", method, params }),
    );
  }

  async dispose(): Promise<void> {
    const child = this.process;
    this.process = undefined;
    this.ready = false;
    if (!child) {
      return;
    }
    try {
      // Best-effort clean shutdown; kill whatever is left.
      const id = this.nextId++;
      child.stdin?.write(
        encodeMessage({ jsonrpc: "2.0", id, method: "shutdown" }),
      );
      child.stdin?.write(encodeMessage({ jsonrpc: "2.0", method: "exit" }));
    } catch {
      // The process is already gone.
    }
    child.stdin?.end();
    setTimeout(() => child.kill(), 500).unref();
  }

  private dispatch(message: JsonRpcMessage): void {
    if (typeof message.id === "number" && this.pending.has(message.id)) {
      const entry = this.pending.get(message.id);
      this.pending.delete(message.id);
      if (message.error) {
        entry?.reject(new Error(message.error.message));
      } else {
        entry?.resolve(message.result ?? null);
      }
      return;
    }
    if (message.method) {
      for (const handler of this.handlers) {
        handler(message.method, message.params);
      }
    }
  }

  private failAll(error: Error): void {
    for (const entry of this.pending.values()) {
      entry.reject(error);
    }
    this.pending.clear();
  }

  private notifyExit(): void {
    for (const handler of this.exitHandlers) {
      handler();
    }
  }
}
