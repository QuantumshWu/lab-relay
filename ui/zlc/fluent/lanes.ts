import { element, token } from "./dom.js";
import { fontOf } from "./elide.js";

/** One thing on a lane: from `start` to `end` (s), its outline `samples` (0..1, spread evenly over the span, each
 * held for its share) drawn `height` (0..1) of the lane high; `key` names it to its owner (a pick), `tip` is what
 * the tooltip says of it. */
export type LaneItem = { key: string; start: number; end: number; samples: ArrayLike<number>; height: number; tip: string };
/** One lane: its name in the label column and what stands on it; a `muted` lane's name reads quiet. */
export type Lane = { key: string; label: string; items: readonly LaneItem[]; muted?: boolean };
type Palette = { trace: string; area: string; picked: string; pickedArea: string; grid: string; ink: string; muted: string; hover: string; surface: string };

const TIME_UNITS = ["s", "ms", "µs", "ns"] as const;
/** The time axis's title, over the label column. */
const axisTitle = (unit: string): string => `Time (${unit})`;

/** The time unit a span is read in: s, ms, µs or ns, the one whose numbers stay from 1 to 1000. */
export function timeUnit(span: number): [unit: string, scale: number] {
  for (const [unit, scale] of [["s", 1], ["ms", 1e-3], ["µs", 1e-6]] as const) if (Math.abs(span) >= scale) return [unit, scale];
  return ["ns", 1e-9];
}

/** A time in seconds, in the unit that reads it best, to `digits` significant digits. */
export function timeText(seconds: number, digits = 6): string {
  const [unit, scale] = timeUnit(seconds);
  return `${Number((seconds / scale).toPrecision(digits))} ${unit}`;
}

/** 1-2-5 ticks over [low, high], about `count` of them. */
export function niceTicks(low: number, high: number, count: number): number[] {
  if (!(high > low) || !Number.isFinite(high - low)) return [low];
  const raw = (high - low) / Math.max(1, count);
  const power = 10 ** Math.floor(Math.log10(raw));
  const step = ([1, 2, 5, 10].find(factor => factor * power >= raw * (1 - 1e-9)) ?? 10) * power;
  const out: number[] = [];
  for (let at = Math.ceil(low / step - 1e-9); at * step <= high + step * 1e-9; at++) out.push(Number((at * step).toPrecision(12)));
  return out;
}

/** A swim-lane view on one time axis (a timing editor's lanes): each lane a row of its own, its name in the label
 * column, its items drawn as their outlines -- the least and the most of an item's samples under each pixel
 * column, filled from the lane's foot -- so a lane of thousands of samples is one pass over the pixel columns, never
 * an element each.  Only the lanes on screen are drawn, on one canvas the size of the view, the axis held at its
 * top while the lanes scroll under it.  Every colour and the font are the page's tokens, read at each paint, so
 * a theme holds.  The item under the pointer says its tip; a click picks it (`picked`), the picked item drawn in
 * the strong accent on an ACCENT_TINT lane.  `fill`: the lanes share the view's height (a detail), else each is
 * `--lane-h` tall. */
export class LaneView {
  readonly root = element("div", "lanes");
  private canvas = element("canvas", "lanes-canvas");
  private sizer = element("div", "lanes-sizer");
  private lanes: Lane[] = [];
  private span = 1;
  private selected: string | null = null;
  private hover: { lane: number; item: string | null } = { lane: -1, item: null };
  private frame = 0;
  private revealing: string | null = null;
  /** The words the last paint drew and where (canvas px): what a check of the page's texts reads (canvas.textBoxes). */
  private drawn: { text: string; left: number; right: number; top: number; bottom: number }[] = [];
  picked: (key: string) => void = () => {};

  constructor(private options: { fill?: boolean } = {}) {
    this.root.classList.toggle("fill", Boolean(options.fill));
    this.root.append(this.canvas, this.sizer);
    Object.assign(this.canvas, { textBoxes: () => this.drawn });
    this.root.addEventListener("scroll", () => this.schedule());
    new ResizeObserver(() => this.schedule()).observe(this.root);
    // A theme change repaints with its colours.
    matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => this.schedule());
    this.canvas.addEventListener("pointermove", event => this.point(event));
    this.canvas.addEventListener("pointerleave", () => { this.hover = { lane: -1, item: null }; this.root.title = ""; this.schedule(); });
    this.canvas.addEventListener("click", event => { const hit = this.hit(event); if (hit.item) this.picked(hit.item.key); });
  }

  /** The lanes, the time the axis spans (s) and the picked item. */
  set(lanes: readonly Lane[], span: number, selected: string | null): void {
    this.lanes = [...lanes];
    this.span = span > 0 ? span : 1;
    this.selected = selected;
    this.schedule();
  }

  /** The lane holding `item` in view, on the next paint (once the view is laid out: a page just shown). */
  reveal(item: string): void { this.revealing = item; this.schedule(); }

  /** The label column: the lanes' names under the axis's title, `Time (unit)`, which heads it -- as wide as the
   * widest of them and of the title in any unit, so the title never reaches the first tick's time beside it
   * (nor does the column change width when the span changes unit). */
  private metrics(): { axis: number; lane: number; label: number; pad: number } {
    const axis = token("--table-header-h"), pad = token("--table-cell-pad");
    const lane = this.options.fill ? Math.max(token("--lane-h"), (this.root.clientHeight - axis) / Math.max(1, this.lanes.length)) : token("--lane-h");
    let label = token("--label-min");
    const context = this.canvas.getContext("2d");
    if (context) {
      context.font = fontOf(getComputedStyle(this.root));
      for (const words of [...this.lanes.map(item => item.label), ...TIME_UNITS.map(unit => axisTitle(unit))]) label = Math.max(label, context.measureText(words).width + 2 * pad);
    }
    return { axis, lane, label: Math.ceil(label), pad };
  }

  /** The lane and the item under a pointer. */
  private hit(event: MouseEvent): { lane: number; item: LaneItem | null } {
    const { axis, lane, label, pad } = this.metrics();
    const box = this.root.getBoundingClientRect();
    const y = event.clientY - box.top + (this.options.fill ? 0 : this.root.scrollTop) - axis;
    const index = y < 0 ? -1 : Math.floor(y / lane);
    const row = this.lanes[index];
    if (!row) return { lane: -1, item: null };
    const plot = Math.max(1, this.root.clientWidth - label - pad);
    const time = ((event.clientX - box.left - label) / plot) * this.span;
    // The item at that time, or the nearest within a few pixels (a short gate is still one to point at).
    const slack = (4 / plot) * this.span;
    const item = row.items.find(item => time >= item.start && time <= item.end)
      ?? row.items.find(item => time >= item.start - slack && time <= item.end + slack) ?? null;
    return { lane: index, item };
  }

  private point(event: PointerEvent): void {
    const hit = this.hit(event);
    const key = hit.item?.key ?? null;
    if (hit.lane !== this.hover.lane || key !== this.hover.item) { this.hover = { lane: hit.lane, item: key }; this.schedule(); }
    const lane = this.lanes[hit.lane];
    const tip = hit.item ? `${lane?.label ?? ""} · ${hit.item.tip}` : lane?.label ?? "";
    if (this.root.title !== tip) this.root.title = tip;
    this.canvas.style.cursor = hit.item ? "pointer" : "";
  }

  private schedule(): void { if (!this.frame) this.frame = requestAnimationFrame(() => { this.frame = 0; this.paint(); }); }

  private palette(): Palette {
    const style = getComputedStyle(this.root);
    const read = (name: string): string => style.getPropertyValue(name).trim();
    return { trace: read("--ink-accent"), area: read("--button-tint"), picked: read("--accent-strong"), pickedArea: read("--selected"), grid: read("--divider"),
      ink: read("--text"), muted: read("--muted-ink"), hover: read("--accent-tint"), surface: read("--surface") };
  }

  /** Draw now (a test reads the canvas without waiting for a frame). */
  paint(): void {
    const { axis, lane, label, pad } = this.metrics();
    const total = axis + this.lanes.length * lane;
    const view = this.root.clientHeight, width = this.root.clientWidth;
    const height = this.options.fill ? view : Math.min(view, total);
    // The sizer stands under the canvas: the scroll height is the lanes' whole height.
    this.sizer.style.height = this.options.fill ? "0px" : `${Math.max(0, total - height)}px`;
    if (this.revealing !== null && view > 0) {
      const index = this.lanes.findIndex(row => row.items.some(item => item.key === this.revealing));
      this.revealing = null;
      if (index >= 0 && !this.options.fill) {
        const top = axis + index * lane;
        if (top < this.root.scrollTop + axis) this.root.scrollTop = top - axis;
        else if (top + lane > this.root.scrollTop + view) this.root.scrollTop = top + lane - view;
      }
    }
    const ratio = devicePixelRatio || 1;
    this.canvas.style.width = `${width}px`;
    this.canvas.style.height = `${height}px`;
    this.canvas.width = Math.max(1, Math.round(width * ratio));
    this.canvas.height = Math.max(1, Math.round(height * ratio));
    const context = this.canvas.getContext("2d");
    if (!context || width < 1 || height < 1) return;
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    const colours = this.palette(), dpx = 1 / ratio, style = getComputedStyle(this.root);
    context.font = fontOf(style);
    context.textBaseline = "middle";
    // Each word drawn, its em box about its middle line (textBaseline "middle"), for canvas.textBoxes.
    const size = parseFloat(style.fontSize) || 13;
    this.drawn = [];
    const say = (words: string, at: number, middle: number, align: CanvasTextAlign, clipTop = -Infinity): void => {
      context.textAlign = align;
      context.fillText(words, at, middle);
      const wide = context.measureText(words).width, from = align === "center" ? at - wide / 2 : align === "right" ? at - wide : at;
      const top = Math.max(clipTop, middle - size / 2), bottom = middle + size / 2;
      if (bottom > top) this.drawn.push({ text: words, left: from, right: from + wide, top, bottom });
    };
    const left = label, right = width - pad, plot = Math.max(1, right - left);
    const x = (time: number): number => left + (time / this.span) * plot;
    const scroll = this.options.fill ? 0 : this.root.scrollTop;
    const [unit, unitScale] = timeUnit(this.span);
    const marks = niceTicks(0, this.span / unitScale, Math.max(2, Math.floor(plot / (6 * (parseFloat(style.fontSize) || 13)))));
    const first = Math.max(0, Math.floor(scroll / lane)), last = Math.min(this.lanes.length, Math.ceil((scroll + height - axis) / lane) + 1);
    context.save();
    context.beginPath();
    context.rect(0, axis, width, height - axis);
    context.clip();
    for (let index = first; index < last; index++) {
      const row = this.lanes[index]!;
      const top = axis + index * lane - scroll;
      if (index === this.hover.lane || row.items.some(item => item.key === this.selected)) { context.fillStyle = colours.hover; context.fillRect(0, top, width, lane); }
      context.fillStyle = colours.grid;
      context.fillRect(0, top + lane - dpx, width, dpx);
      for (const mark of marks) context.fillRect(Math.round(x(mark * unitScale) * ratio) / ratio, top, dpx, lane - dpx);
      context.fillStyle = row.muted ? colours.muted : colours.ink;
      say(row.label, pad, top + lane / 2, "left", axis);
      for (const item of row.items) this.outline(context, item, top + pad / 2, lane - pad, x, colours, ratio, item.key === this.selected || item.key === this.hover.item);
    }
    context.restore();
    // The time axis over the lanes: its ticks, their times, the unit.
    context.fillStyle = colours.surface;
    context.fillRect(0, 0, width, axis);
    context.fillStyle = colours.grid;
    context.fillRect(0, axis - dpx, width, dpx);
    context.fillStyle = colours.muted;
    for (const mark of marks) {
      const at = x(mark * unitScale), words = String(mark), half = context.measureText(words).width / 2;
      context.fillRect(Math.round(at * ratio) / ratio, axis - pad / 2, dpx, pad / 2);
      say(words, Math.min(Math.max(at, left + half), right - half), axis / 2, "center");
    }
    say(axisTitle(unit), pad, axis / 2, "left");
  }

  /** An item's outline: under each pixel column the most and the least of its samples there, filled from the
   * lane's foot, the edge in the trace colour (the strong accent while it is picked or pointed at). */
  private outline(context: CanvasRenderingContext2D, item: LaneItem, top: number, height: number, x: (time: number) => number, colours: Palette, ratio: number, strong: boolean): void {
    const from = x(item.start), to = Math.max(x(item.end), from + 1 / ratio);
    const count = item.samples.length, foot = top + height;
    const y = (value: number): number => foot - Math.min(1, Math.max(0, value * item.height)) * height;
    const columns = Math.max(1, Math.round((to - from) * ratio)), width = 1 / ratio;
    const edge = strong ? colours.picked : colours.trace;
    let previous = foot;
    for (let column = 0; column < columns; column++) {
      let low = 0, high = 0, last = 0;
      if (count) {
        const a = Math.floor((column / columns) * count), b = Math.min(count, Math.max(a + 1, Math.ceil(((column + 1) / columns) * count)));
        low = Infinity; high = -Infinity;
        for (let at = a; at < b; at++) { const value = Number(item.samples[at]); if (value < low) low = value; if (value > high) high = value; }
        last = Number(item.samples[b - 1]);
      }
      const left = from + column * width, top_ = y(high), bottom = y(low);
      context.fillStyle = strong ? colours.pickedArea : colours.area;
      context.fillRect(left, top_, width, foot - top_);
      // The edge from the least to the most here, joined to the column before (its rise from the foot first), so a step is one edge.
      const a = Math.min(top_, previous), b = Math.max(bottom, previous);
      context.fillStyle = edge;
      context.fillRect(left, a - width / 2, width, Math.max(width, b - a + width));
      previous = y(last);
    }
    // Its fall back to the foot.
    context.fillStyle = edge;
    context.fillRect(to - width, previous - width / 2, width, foot - previous + width);
  }
}
