import { element, token } from "./dom.js";

/** A splitter's two panes stacked (`vertical`: one above the other, the handle a bar between) or side by side
 * (`horizontal`).  `share` names the token of the first pane's default share of the room (a number, 0 to 1), `least`
 * the tokens of each pane's least size (lengths), `step` the token a key press moves the handle by. */
export type SplitOptions = { orientation?: "vertical" | "horizontal"; share: string; least: [string, string]; step?: string; title?: string };

/** FluentSplitter (QSplitter): two panes and the handle between them.  The panes share the room by a fraction --
 * the token's default until the operator moves the handle, then the operator's, kept while the splitter lives (a
 * page shown again keeps it) --, each pane never less than its least size.  The handle is dragged, or moved with the
 * arrow keys (a step), Page Up / Page Down (four), Home / End (as far as the panes allow); a double click puts the
 * default back.  Every size is a token's; the handle is a separator a gap wide, its grip the divider ink (the
 * accent while it is pointed at, held or focused). */
export class Splitter {
  readonly root: HTMLDivElement;
  readonly first = element("div", "split-pane");
  readonly second = element("div", "split-pane");
  readonly handle = element("div", "split-handle");
  /** The operator's share of the first pane, or null for the token's default. */
  private chosen: number | null = null;
  private readonly vertical: boolean;
  changed: (share: number) => void = () => {};

  constructor(first: readonly HTMLElement[], second: readonly HTMLElement[], private options: SplitOptions) {
    this.vertical = (options.orientation ?? "vertical") === "vertical";
    this.root = element("div", `splitter ${this.vertical ? "vertical" : "horizontal"}`);
    this.first.append(...first);
    this.second.append(...second);
    this.first.style.setProperty("--split-least", `var(${options.least[0]})`);
    this.second.style.setProperty("--split-least", `var(${options.least[1]})`);
    this.handle.tabIndex = 0;
    this.handle.setAttribute("role", "separator");
    this.handle.setAttribute("aria-orientation", this.vertical ? "horizontal" : "vertical");
    this.handle.setAttribute("aria-valuemin", "0");
    this.handle.setAttribute("aria-valuemax", "100");
    this.handle.title = options.title ?? "Drag to share the room between the two parts; double-click for the usual share";
    this.root.append(this.first, this.handle, this.second);
    this.handle.addEventListener("pointerdown", event => this.drag(event));
    this.handle.addEventListener("dblclick", () => this.set(null));
    this.handle.addEventListener("keydown", event => this.key(event));
    this.apply();
  }

  /** The first pane's share now (the operator's or the default). */
  get share(): number { return this.chosen ?? this.fallback(); }

  /** A share for the first pane (0 to 1, held inside the panes' least sizes), or null for the default. */
  set(share: number | null): void {
    this.chosen = share === null ? null : this.held(share);
    this.apply();
    this.changed(this.share);
  }

  private fallback(): number {
    const value = parseFloat(getComputedStyle(this.root.isConnected ? this.root : document.documentElement).getPropertyValue(this.options.share));
    return Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0.5;
  }

  /** The room the panes share (the root less the handle), in px. */
  private room(): number {
    const box = this.root.getBoundingClientRect(), handle = this.handle.getBoundingClientRect();
    return Math.max(0, this.vertical ? box.height - handle.height : box.width - handle.width);
  }

  /** A share held where both panes keep their least sizes (where the room allows it). */
  private held(share: number): number {
    const room = this.room();
    if (!room) return Math.min(1, Math.max(0, share));
    const [low, high] = [token(this.options.least[0]) / room, 1 - token(this.options.least[1]) / room];
    return low > high ? low / (low + 1 - high) : Math.min(high, Math.max(low, share));
  }

  private apply(): void {
    const share = this.share;
    this.first.style.flex = `${share} 1 0px`;
    this.second.style.flex = `${1 - share} 1 0px`;
    this.handle.setAttribute("aria-valuenow", String(Math.round(share * 100)));
  }

  private drag(event: PointerEvent): void {
    if (event.button !== 0) return;
    event.preventDefault();
    // The handle keeps the pointer while it is dragged (a pointer the browser does not know, as a test's, it cannot).
    try { this.handle.setPointerCapture(event.pointerId); } catch { /* moves still reach the handle */ }
    this.handle.classList.add("dragging");
    const start = this.root.getBoundingClientRect(), grip = this.vertical ? event.clientY - this.handle.getBoundingClientRect().top : event.clientX - this.handle.getBoundingClientRect().left;
    const move = (moved: PointerEvent): void => {
      const room = this.room();
      if (!room) return;
      const at = (this.vertical ? moved.clientY - start.top : moved.clientX - start.left) - grip;
      this.set(at / room);
    };
    const end = (): void => {
      this.handle.classList.remove("dragging");
      this.handle.removeEventListener("pointermove", move);
      this.handle.removeEventListener("pointerup", end);
      this.handle.removeEventListener("pointercancel", end);
    };
    this.handle.addEventListener("pointermove", move);
    this.handle.addEventListener("pointerup", end);
    this.handle.addEventListener("pointercancel", end);
  }

  private key(event: KeyboardEvent): void {
    const room = this.room();
    if (!room) return;
    const step = token(this.options.step ?? "--control") / room;
    const back = this.vertical ? "ArrowUp" : "ArrowLeft", forth = this.vertical ? "ArrowDown" : "ArrowRight";
    const moves: Record<string, number> = { [back]: -step, [forth]: step, PageUp: -4 * step, PageDown: 4 * step, Home: -1, End: 1 };
    const by = moves[event.key];
    if (by === undefined) return;
    event.preventDefault();
    this.set(this.share + by);
  }
}
