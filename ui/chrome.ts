import { TitleBar, type CaptionState } from "./zlc/title_bar.js";

declare global {
  interface Window {
    receiveCaption?: (state: CaptionState) => void;
  }
}

// Native hit areas route movement, sizing and caption clicks through the system.
// This single bar only paints their state. Close still goes through tryClose().
export function mountChrome(): void {
  if (window.receiveCaption) return;
  const bar = new TitleBar();
  document.body.prepend(bar.root);
  window.receiveCaption = state => bar.accept(state);
}
