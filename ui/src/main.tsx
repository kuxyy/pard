import { installWheel } from "./wheel.ts";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App.tsx";
import { DEFAULT_THEME, applyTheme } from "./themes/tokens.ts";
import "./base.css";

// The theme preference comes from the engine later; until then, the default theme.
applyTheme(DEFAULT_THEME);

const root = document.getElementById("root");
if (root) {
  installWheel(root);
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
