import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./i18n";
import "./styles/index.css";

// A reload would leave the running player without its controls' state.
window.addEventListener(
  "keydown",
  (e) => {
    if (e.key === "F5" || (e.ctrlKey && e.key.toLowerCase() === "r")) e.preventDefault();
  },
  true,
);

// No browser menu (Back, Reload, Print) on a right-click; text fields keep cut/copy/paste. Cards open their own.
document.addEventListener("contextmenu", (e) => {
  if (!(e.target instanceof Element && e.target.closest("input, textarea, [contenteditable]"))) e.preventDefault();
});

// While anything scrolls, hover effects pause (html.scrolling in index.css) and come back 150 ms after it stops.
let scrollEnd = 0;
document.addEventListener(
  "scroll",
  () => {
    document.documentElement.classList.add("scrolling");
    clearTimeout(scrollEnd);
    scrollEnd = window.setTimeout(() => {
      document.documentElement.classList.remove("scrolling");
    }, 150);
  },
  { capture: true, passive: true },
);

const root = document.getElementById("root");
if (!root) throw new Error("#root missing");
createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
