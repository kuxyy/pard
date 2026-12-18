import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri expects a fixed port and handles the window itself.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  // The editor loads a language when a fenced block first names it. Left to Vite's discovery, the
  // first one re-bundles the dependencies and reloads the page under the user's hands.
  optimizeDeps: {
    include: [
      "@codemirror/lang-javascript",
      "@codemirror/lang-json",
      "@codemirror/lang-rust",
      "@codemirror/lang-css",
      "@codemirror/lang-html",
      "@codemirror/lang-python",
      "@codemirror/lang-yaml",
    ],
  },
  build: { target: "es2022" },
});
