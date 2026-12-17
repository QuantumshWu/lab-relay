import { element } from "./dom.js";
import { fontOf, measurer, setMiddle } from "./elide.js";

/** FluentReadoutEdit: a read-only but selectable value -- plain TEXT ink on
 * the surface, no box, its text starting where a field's text starts.  As a
 * read-only QLineEdit, its width is its place's, never its text's: a value
 * too long for it is elided in the MIDDLE (again whenever its width changes);
 * the tooltip has it all.  Where its place is its own width (a toolbar, a
 * row sized by what it holds) it keeps room for the widest value it can say
 * (`reserve`).  `flush` starts it at its own edge (a value that continues a line). */
export class Readout {
  readonly root = element("span", "readout-edit");
  private full = "";
  /** `plain`: a label, not a value -- eliding in the middle but neither
   * selectable nor inset (a node name in its column). */
  constructor(text = "", flush = false, plain = false) {
    this.root.classList.toggle("flush", flush || plain);
    this.root.classList.toggle("plain", plain);
    this.text = text;
  }
  get text(): string { return this.full; }
  set text(text: string) {
    if (text === this.full) return;
    this.full = text;
    // The whole text in the tooltip, unless the owner gives it another.
    this.root.title = text;
    setMiddle(this.root, text, "none");
  }

  /** As wide as the widest of `samples` ([`reserveReadout`]). */
  reserve(samples: readonly string[]): this { reserveReadout(this.root, samples); return this; }
}

const reserved = new WeakMap<HTMLElement, readonly string[]>();
const sizing = new ResizeObserver(entries => { for (const entry of entries) fitReserved(entry.target as HTMLElement); });
/** A readout (`.readout-edit`, a Readout's root or one a page wrote) as wide as the widest of `samples` (the widest
 * values it can show: "4096 / 4096"), so a value with fewer digits, or another unit, never moves what stands after
 * it; measured in its own font once it is laid out, and again when its box changes. */
export function reserveReadout(node: HTMLElement, samples: readonly string[]): void {
  if (!reserved.has(node)) sizing.observe(node);
  reserved.set(node, samples);
}
function fitReserved(node: HTMLElement): void {
  const samples = reserved.get(node);
  if (!samples?.length || !node.isConnected) return;
  const style = getComputedStyle(node), measure = measurer(fontOf(style));
  const inset = (parseFloat(style.paddingLeft) || 0) + (parseFloat(style.paddingRight) || 0);
  const width = `${Math.ceil(Math.max(...samples.map(measure)) + inset)}px`;
  if (node.style.minWidth !== width) node.style.minWidth = width;
}

/** A multi-line readout: wraps anywhere (a path, a traceback), selectable. */
export function readoutText(text = ""): HTMLDivElement { return element("div", "readout-text", text); }

/** PublishedItemsLegend: `(name, shape, description)` rows as small neutral
 * chips that wrap -- the name in TEXT, its shape in MUTED_INK, the
 * descriptions in the tooltip.  With none it says so where a chip's name
 * would start, one chip high. */
export class Legend {
  readonly root = element("div", "legend");
  private signature = "";
  setRows(rows: readonly (readonly [name: string, shape: string, description: string])[]): void {
    const signature = JSON.stringify(rows);
    if (signature === this.signature) return;
    this.signature = signature;
    this.root.title = rows.filter(([, , description]) => description).map(([name, shape, description]) => `${name} ${shape} — ${description}`).join("\n");
    if (!rows.length) { this.root.replaceChildren(element("span", "legend-empty", "no outputs")); return; }
    this.root.replaceChildren(...rows.map(([name, shape]) => {
      const chip = element("span", "chip");
      chip.append(element("span", "chip-name", name));
      if (shape) chip.append(element("span", "chip-shape", shape));
      return chip;
    }));
  }
  get text(): string {
    const chips = [...this.root.querySelectorAll(".chip")].map(chip => chip.textContent?.trim()).filter(Boolean);
    return chips.length ? `outputs: ${chips.join(", ")}` : "no outputs";
  }
}
