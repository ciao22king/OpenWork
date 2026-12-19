import { defineConfig } from "vite";

// Tauri expects a fixed port and does not watch the Rust side.
const base = process.env.VITE_BASE ?? "/";

export default defineConfig({
  base,
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: "127.0.0.1",
    allowedHosts: [],
  },
  preview: {
    port: 1420,
    strictPort: true,
    host: "127.0.0.1",
  },
  build: {
    target: "es2021",
    outDir: "dist",
    emptyOutDir: true,
  },
});
