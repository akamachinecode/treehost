import "./fonts.css";
import "./styles.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { start } from "./api/store";

const platform = navigator.userAgent.includes("Mac") ? "macos" : navigator.userAgent.includes("Windows") ? "windows" : "linux";
// The Tauri window draws its own title bar on macOS; the sidebar leaves room for its buttons.
if ("__TAURI_INTERNALS__" in window) document.documentElement.dataset.platform = platform;

start();
createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
