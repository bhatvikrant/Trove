import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { scheduleLaunchCheck } from "./updater";
import "./styles.css";
// After styles.css, which it builds on and overrides.
import "./components/organize/organize.css";

// Inside Tauri the window is translucent and the sidebar shows real vibrancy;
// in a plain browser (QA) the sidebar paints a flat fallback instead.
if ("__TAURI_INTERNALS__" in window) document.documentElement.classList.add("tauri");

const mount = () =>
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>
  );

// Browser QA only: `VITE_MOCK=1` (or `=demo`, for README screenshots) swaps the Rust core for
// synthetic data. The branch is compiled out of every normal build.
if (import.meta.env.VITE_MOCK) import("./devMock").then(mount);
else {
  mount();
  scheduleLaunchCheck();
}
