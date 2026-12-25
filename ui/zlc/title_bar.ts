// Adapted from Zou_lab_control_v3/apps/desktop/ui/src/title_bar.ts.
// v2's window title bar: zlc_ui's FluentWindow on qframelesswindow's
// StandardTitleBar (32 Qt px): the product mark on the body's left column, the
// window title in the UI font, and TitleBarButton's minimize, maximize and
// close (46 x 32 Qt px, glyphs at v2's own coordinates). The host's caption
// window answers the band's hit tests (frame.rs) and tells the page which
// button the pointer is over or pressing, and whether the window is maximized.
import { element } from "./fluent/index.js";

export type CaptionState = { hover: string | null; pressed: string | null; maximized: boolean; width?: number };
/** How high a Mac makes a title bar, and where its own three buttons end. Both are 0 in full screen, where it puts them away. */
export type MacCaption = { height: number; buttons: number };

export class TitleBar {
  readonly root = element("div", "title-bar");
  private title = element("span", "title-bar-title");
  private buttons = new Map<string, HTMLElement>();

  constructor(own: boolean) {
    const mark = element("img", "title-bar-mark");
    const icon = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><path fill="#1856b1" d="M2 8 12 2l10 6v6l-10-6-5 3v10l5 3 5-3v6l-5 3-10-6Z"/><path fill="#059691" d="M30 24 20 30l-10-6v-6l10 6 5-3V11l-5-3-5 3V5l5-3 10 6Z"/></svg>';
    mark.src = "data:image/svg+xml," + encodeURIComponent(icon);
    mark.alt = "";
    mark.draggable = false;
    this.root.append(mark, this.title);
    if (own) for (const name of ["minimize", "maximize", "close"]) {
      const button = element("div", `title-bar-button ${name}`);
      const glyph = element("span", "glyph");
      // The restore glyph's window behind ends in a short stroke left of its corner.
      if (name === "maximize") glyph.append(element("span", "stub"));
      button.append(glyph);
      this.buttons.set(name, button);
      this.root.append(button);
    }
    this.title.textContent = "LabTwin v" + __VERSION__;
  }

  accept(caption: CaptionState | MacCaption): void {
    if ("buttons" in caption) {
      const style = document.documentElement.style;
      if (caption.height) style.setProperty("--title-bar-h", `${caption.height}px`);
      if (caption.buttons) style.setProperty("--title-inset", `calc(${caption.buttons}px + 2 * var(--title-mark-gap))`);
      else style.removeProperty("--title-inset");
      return;
    }
    for (const [name, button] of this.buttons) {
      button.classList.toggle("hover", caption.hover === name && caption.pressed !== name);
      button.classList.toggle("pressed", caption.pressed === name);
    }
    this.root.classList.toggle("maximized", caption.maximized);
    // The window's own width: the page can be a device pixel or two wider, past its right edge.
    if (caption.width) this.root.style.setProperty("--frame-w", `${caption.width / devicePixelRatio}px`);
  }
}
