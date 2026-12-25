import { TitleBar, type CaptionState, type MacCaption } from "./zlc/title_bar.js";

declare global {
  interface Window {
    receiveCaption?: (state: CaptionState | MacCaption) => void;
  }
}

/** On a Mac the page has an address of its own, and the title bar carries the three buttons of macOS. */
export const mac = location.protocol === "labrelay:";

// Native hit areas route movement, sizing and caption clicks through Windows.
// This single bar only paints their state. Close still goes through tryClose().
export function mountChrome(): void {
  if (mac) document.documentElement.classList.add("mac");
  if (window.receiveCaption) return;
  const bar = new TitleBar(!mac);
  document.body.prepend(bar.root);
  window.receiveCaption = state => bar.accept(state);
}
