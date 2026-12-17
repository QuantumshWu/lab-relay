import { element, keepPlace, setText, setTitle, token } from "./dom.js";
import { fontOf, measurer, typesetWidth } from "./elide.js";
import { hasMath, mathMarkup } from "./math.js";

/** A column: its words, its text (a typed one: what its editor starts from, and what it does with the text typed;
 * words and text may hold a formula, `$…$`, where the program reads words as math -- math.ts),
 * its marked-up words (`markup`: words with sub- and superscripts or a formula, laid out as a text cell's words --
 * the same padding, its capitals on the row's middle --, set again only when they change), or a control the owner
 * keeps in the cell (`control`, told the cell is new the first time; a cell an edge of air above and below it).  Its width is declared,
 * never taken from what it holds now: as wide as its header and `fit` (the widest text it shows, e.g. "-32768") or
 * `width` (a CSS length, for a control), and `grow` its share of the table's room beyond that.  So a value with more
 * digits, a cell being typed into or a control's words never move a column; a text wider than its column ends in
 * an ellipsis, whole in its tooltip. */
export type TableColumn<R> = {
  key: string; title: string; left?: boolean; text?(row: R): string; markup?(row: R): string; draft?(row: R): string; commit?(row: R, text: string): void; editable?(row: R): boolean;
  control?(row: R, cell: HTMLElement, fresh: boolean): void; tip?(row: R): string;
  fit?: string; width?: string; grow?: number;
};
type TableRow<R> = { node: HTMLDivElement; cells: Map<string, HTMLElement>; row: R };
/** Rows in groups (a tree, as QTreeView draws one in a table): in `column` (a text column) each row indented by its
 * `depth` (0 at the top, `deepest` at most) and led by a disclosure where it has rows under it (`open`: whether they
 * show, null for a row with none); a click on it says `toggle` with the row's key (the owner folds or unfolds it and
 * gives the rows again). */
export type TableTree<R> = { column: string; depth(row: R): number; deepest: number; open(row: R): boolean | null; toggle(key: string): void };

/** FluentTableView over rows the owner holds whole (a few hundred at most): a header row that stays at the top,
 * a hairline under each row, numbers set right in tabular digits, the columns as wide as they declare and the rows
 * one height (a control's, when a column holds controls), whatever they hold or is typed into them.  A column is
 * text, typed text (`commit`), or a control the owner keeps in its cell (`control`: a combo, a check combo, a
 * switch).  A click picks a row (`chosen`); a click on the picked row's typed cell, a double click, Enter or
 * typing types into it -- Enter or leaving commits, Escape cancels, Tab moves to the next typed cell; up and down
 * pick the next row.  `classes` marks a row (muted, a block's, a child's).  `tree` groups the rows: indented under
 * the row they belong to, a disclosure folding them (TableTree).
 * The data editor's DataTable (a host-held slice, virtual) and the Pulse Editor's value table (pulse/pages.ts
 * ConfigPage) are the same control drawn twice more; they are to move onto this one. */
export class TableView<R> {
  readonly root = element("div", "table-view card bordered");
  private head = element("div", "table-row head");
  private rows = new Map<string, TableRow<R>>();
  private order: string[] = [];
  private picked: string | null = null;
  private multiple = false;
  private endGesture: (() => void) | null = null;
  private selected = new Set<string>();
  private anchor: string | null = null;
  get selection(): ReadonlySet<string> { return this.selected; }
  /** The cell typed into, and how it ends (called, not left to a blur: an editor that never had the focus -- a
   * window in the background -- fires none, and was left standing in its cell). */
  private editing: { key: string; column: string; input: HTMLInputElement; finish: (keep: boolean, next: string | null) => void } | null = null;
  private live = true;
  chosen: (key: string) => void = () => {};
  /** A row's data attributes (`data-*`), for what finds the row by them (a page's delegated clicks, its focus). */
  data: (row: R) => Record<string, string> = () => ({});

  /** The words the column widths were measured for (laid out again only when a header's words change). */
  private measured = "";

  constructor(private columns: TableColumn<R>[], private keyOf: (row: R) => string, private classes: (row: R) => Record<string, boolean> = () => ({}),
              private tree: TableTree<R> | null = null) {
    this.root.tabIndex = 0;
    // A table that holds controls, is typed into or folds (a disclosure is a control): every row a control high and an
    // edge above and below it, so a cell's editor -- fluent's own LineEdit -- stands in the row as it stands anywhere else.
    this.root.classList.toggle("controls", Boolean(tree) || columns.some(column => column.control || column.commit));
    this.root.append(this.head);
    this.root.addEventListener("keydown", event => this.key(event));
    // Measured in the table's own font, once it is laid out (and again if the window's scale changes it).
    new ResizeObserver(() => this.layout()).observe(this.root);
    this.titles();
  }

  /** Column words again (a unit changed): the columns are measured again for them. */
  titles(words: Record<string, string> = {}): void {
    let changed = false;
    for (const column of this.columns) if (words[column.key] && words[column.key] !== column.title) { column.title = words[column.key]!; changed = true; }
    if (changed || !this.head.children.length) {
      this.head.replaceChildren(...this.columns.map(column => {
        const cell = element("span", `table-cell${column.left || column.key === this.tree?.column ? " left" : ""}`);
        // A header with a formula ($\nu - \nu_\mathrm{ref}$ / MHz) typesets it, its words one piece of the cell (a flex
        // box spaces its children apart).
        if (hasMath(column.title)) {
          const words = element("span");
          words.innerHTML = mathMarkup(column.title);
          cell.append(words);
        } else setText(cell, column.title);
        return cell;
      }));
      for (const entry of this.rows.values()) this.fill(entry, false);
    }
    this.layout();
  }

  /** The grid's columns from their declarations: header and `fit` measured (the header in its semibold), or the
   * declared `width`, plus the cell's padding; `grow` shares the room beyond. */
  private layout(): void {
    if (!this.root.isConnected) return;
    const style = getComputedStyle(this.root), font = fontOf(style);
    const key = `${font}|${token("--table-cell-pad")}|${this.columns.map(column => column.title).join("\u0001")}`;
    if (key === this.measured) return;
    this.measured = key;
    const semibold = (font: string): string => font.replace(/^(\S+) (\S+)/, `$1 ${style.getPropertyValue("--heading-weight").trim() || "600"}`);
    const headingFont = semibold(font), body = measurer(font), heading = measurer(headingFont);
    const chrome = `2 * var(--table-cell-pad)`;
    // The tree's column also holds the deepest indent and a disclosure before its words.
    const tree = this.tree ? `${this.tree.deepest} * var(--tree-indent) + var(--control) + var(--row-gap)` : "0px";
    const tracks = this.columns.map(column => {
      const words = Math.ceil(Math.max(typesetWidth(column.title, heading, headingFont), column.fit ? body(column.fit) : 0));
      const room = column.key === this.tree?.column ? `${chrome} + ${tree}` : chrome;
      const least = column.width ? `max(${column.width}, calc(${words}px + ${room}))` : `calc(${words}px + ${room})`;
      return column.grow ? `minmax(${least}, ${column.grow}fr)` : least;
    });
    // A table with fixed data columns leaves the rest of each row blank and selectable.
    if (!this.columns.some(column => column.grow)) tracks.push("minmax(0, 1fr)");
    this.root.style.gridTemplateColumns = tracks.join(" ");
  }

  set disabled(disabled: boolean) {
    this.live = !disabled;
    this.root.classList.toggle("disabled", disabled);
    if (disabled) this.editing?.finish(true, null);
  }

  get current(): string | null { return this.picked; }

  setRows(rows: readonly R[], picked: string | null): void {
    this.layout();
    const order = rows.map(this.keyOf);
    for (const key of [...this.rows.keys()]) if (!order.includes(key)) { this.rows.get(key)!.node.remove(); this.rows.delete(key); }
    for (const item of rows) {
      const key = this.keyOf(item);
      let entry = this.rows.get(key);
      const fresh = !entry;
      if (!entry) { entry = this.make(key, item); this.rows.set(key, entry); }
      entry.row = item;
      this.fill(entry, fresh);
    }
    if (order.join("\u0001") !== this.order.join("\u0001")) {
      this.order = order;
      this.root.replaceChildren(this.head, ...order.map(key => this.rows.get(key)!.node));
    }
    const current = picked !== null && this.rows.has(picked) ? picked : null;
    if (this.multiple && current === this.picked) {
      for (const key of this.selected) if (!this.rows.has(key)) this.selected.delete(key);
      if (this.anchor !== null && !this.rows.has(this.anchor)) this.anchor = null;
      this.paintSelection();
    } else this.pick(current, false);
  }

  pick(key: string | null, reveal = true): void {
    this.picked = key;
    this.anchor = key;
    this.selected = new Set(key === null ? [] : [key]);
    this.paintSelection();
    if (reveal && key !== null) this.rows.get(key)?.node.scrollIntoView({ block: "nearest" });
  }

  private paintSelection(): void {
    for (const [key, entry] of this.rows) entry.node.classList.toggle("selected", this.selected.has(key));
  }

  private selectRange(start: string, end: string, keep: ReadonlySet<string>): void {
    const a = this.order.indexOf(start), b = this.order.indexOf(end);
    this.selected = new Set([...keep, ...this.order.slice(Math.min(a, b), Math.max(a, b) + 1)]);
    this.picked = end;
    this.paintSelection();
    this.chosen(end);
  }

  enableRangeSelection(): void {
    this.multiple = true;
    this.root.classList.add("range-selection");
    this.root.addEventListener("pointerdown", event => {
      if (event.target === this.root && event.pointerType !== "touch" && event.button === 0 && event.offsetX < this.root.clientWidth && event.offsetY < this.root.clientHeight) {
        this.root.focus({ preventScroll: true });
        this.selectRows(event, null);
      }
    });
  }

  /** Press selects a row. Release without movement can edit it. A drag anywhere in the body selects the rows it crosses. */
  private selectRows(event: PointerEvent, key: string | null, column?: string): void {
    this.endGesture?.();
    const last = this.order.at(-1);
    if (last === undefined || !this.live) return;
    const extend = event.ctrlKey || event.metaKey;
    const editOnRelease = key !== null && key === this.picked && this.selected.size === 1 && this.selected.has(key) && !extend && !event.shiftKey;
    const start = (event.shiftKey && this.anchor !== null ? this.anchor : key) ?? last;
    const keep = extend ? new Set(this.selected) : new Set<string>();
    this.anchor = start;
    if (key !== null && extend && !event.shiftKey && keep.has(key)) {
      this.selected.delete(key);
      this.picked = key;
      this.paintSelection();
      this.chosen(key);
    } else if (key !== null) this.selectRange(start, key, keep);
    event.preventDefault();
    const band = element("div", "table-selection-band");
    const originY = event.clientY + this.root.scrollTop;
    let x = event.clientX, y = event.clientY, dragging = false, animation = 0;
    const refresh = (): void => {
      animation = 0;
      const bounds = this.root.getBoundingClientRect();
      const top = this.head.getBoundingClientRect().bottom, bottom = bounds.top + this.root.clientTop + this.root.clientHeight;
      const first = this.rows.get(this.order[0]!)?.node;
      if (!first || !this.root.isConnected || !this.rows.has(start)) { finish(); return; }
      const height = first.getBoundingClientRect().height;
      if (!height) { finish(); return; }
      const edge = Math.min(height, (bottom - top) / 4);
      const scroll = y < top + edge ? -1 : y > bottom - edge ? 1 : 0;
      const before = this.root.scrollTop;
      if (scroll) this.root.scrollTop += scroll * Math.ceil(height / 3);
      const clampY = (point: number): number => Math.max(top, Math.min(bottom - 1, point));
      const x2 = Math.max(bounds.left, Math.min(bounds.right, x)), y1 = clampY(originY - this.root.scrollTop), y2 = clampY(y);
      Object.assign(band.style, { left: `${Math.min(event.clientX, x2)}px`, top: `${Math.min(y1, y2)}px`,
        width: `${Math.abs(x2 - event.clientX)}px`, height: `${Math.abs(y2 - y1)}px` });
      const row = Math.floor((y2 - first.getBoundingClientRect().top) / height);
      if (key !== null || row < this.order.length) {
        const end = this.order[Math.max(0, Math.min(this.order.length - 1, row))]!;
        this.selectRange(start, end, keep);
      }
      if (before !== this.root.scrollTop) animation = requestAnimationFrame(refresh);
    };
    const move = (moved: PointerEvent): void => {
      if (moved.pointerId !== event.pointerId || !(moved.buttons & 1)) return;
      x = moved.clientX; y = moved.clientY;
      if (!dragging && Math.hypot(x - event.clientX, y - event.clientY) < 4) return;
      dragging = true;
      if (!band.isConnected) document.body.append(band);
      cancelAnimationFrame(animation);
      refresh();
    };
    const listeners = new AbortController();
    const finish = (ended?: PointerEvent): void => {
      if (ended && ended.pointerId !== event.pointerId) return;
      listeners.abort();
      cancelAnimationFrame(animation);
      band.remove();
      this.endGesture = null;
      if (ended?.type === "pointerup" && !dragging && editOnRelease && key !== null && column) setTimeout(() => this.edit(key, column, null));
    };
    this.endGesture = finish;
    if (event.isTrusted) (event.target as Element).setPointerCapture(event.pointerId);
    const options = { signal: listeners.signal };
    this.root.addEventListener("pointermove", move, options);
    this.root.addEventListener("pointerup", finish, options);
    this.root.addEventListener("pointercancel", finish, options);
    this.root.addEventListener("lostpointercapture", finish, options);
  }

  private make(key: string, item: R): TableRow<R> {
    const node = element("div", "table-row");
    node.dataset.rowKey = key;
    const cells = new Map<string, HTMLElement>();
    for (const column of this.columns) {
      const grouped = column.key === this.tree?.column;
      const cell = element("span", `table-cell${column.left || grouped ? " left" : ""}${column.control ? " control" : ""}${grouped ? " tree" : ""}`);
      cell.dataset.column = column.key;
      if (grouped) {
        // Its indent, its disclosure (its place kept where the row has nothing under it), its words.
        const fold = element("button", "quiet glyph square disclosure");
        fold.type = "button";
        fold.tabIndex = -1;
        fold.addEventListener("click", () => this.tree!.toggle(key));
        cell.append(element("span", "tree-indent"), fold, element("span", "tree-text"));
      }
      cells.set(column.key, cell);
      node.append(cell);
    }
    node.addEventListener("pointerdown", event => {
      if (event.button !== 0 || (event.target as Element).closest("input, button, select")) return;
      const column = (event.target as HTMLElement).closest<HTMLElement>("[data-column]")?.dataset.column;
      const again = this.picked === key;
      this.root.focus({ preventScroll: true });
      if (this.multiple && event.pointerType !== "touch") { this.selectRows(event, key, column); return; }
      if (!again) { this.pick(key, false); this.chosen(key); return; }
      if (column) setTimeout(() => this.edit(key, column, null));
    });
    node.addEventListener("dblclick", event => {
      const column = (event.target as HTMLElement).closest<HTMLElement>("[data-column]")?.dataset.column;
      if (column) this.edit(key, column, null);
    });
    return { node, cells, row: item };
  }

  private fill(entry: TableRow<R>, fresh: boolean): void {
    for (const [name, on] of Object.entries(this.classes(entry.row))) entry.node.classList.toggle(name, on);
    for (const [name, value] of Object.entries(this.data(entry.row))) if (entry.node.dataset[name] !== value) entry.node.dataset[name] = value;
    for (const column of this.columns) {
      const cell = entry.cells.get(column.key)!;
      if (column.tip) setTitle(cell, column.tip(entry.row));
      if (column.key === this.tree?.column) { this.treeCell(entry, cell, column); continue; }
      if (column.control) { column.control(entry.row, cell, fresh); continue; }
      if (column.markup) { markUp(cell, column.markup(entry.row)); continue; }
      if (this.editing?.key === this.keyOf(entry.row) && this.editing.column === column.key) continue;
      const text = column.text?.(entry.row) ?? "";
      if (hasMath(text)) markUp(cell, mathMarkup(text));
      else {
        delete cell.dataset.markup;
        setText(cell, text);
      }
    }
  }

  /** The tree's cell: indented by the row's depth, its disclosure open or folded (hidden, its place kept, for a row
   * with nothing under it), its words. */
  private treeCell(entry: TableRow<R>, cell: HTMLElement, column: TableColumn<R>): void {
    const [indent, fold, words] = [...cell.children] as HTMLElement[];
    const depth = String(this.tree!.depth(entry.row));
    if (indent!.style.getPropertyValue("--tree-depth") !== depth) indent!.style.setProperty("--tree-depth", depth);
    const open = this.tree!.open(entry.row);
    keepPlace(fold!, open !== null);
    fold!.classList.toggle("open", open === true);
    setTitle(fold!, open === null ? "" : open ? "Fold the rows under this one" : "Show the rows under this one");
    setText(words!, column.text?.(entry.row) ?? "");
  }

  private typed(column: TableColumn<R>, row: R): boolean {
    return Boolean(column.commit && column.text && !column.control && column.key !== this.tree?.column && (column.editable?.(row) ?? true));
  }

  /** One cell typed into: fluent's LineEdit (the plain `input`, its height, padding and cap-lift untouched) in the
   * cell, the cell's padding (`.editing`) giving way so the typed text stands where the shown text stood. */
  private edit(key: string, name: string, typed: string | null): void {
    if (this.editing?.key === key && this.editing.column === name) return;
    const entry = this.rows.get(key), column = this.columns.find(item => item.key === name), cell = entry?.cells.get(name);
    if (!entry || !column || !cell || !this.live || !this.typed(column, entry.row)) return;
    this.editing?.finish(true, null);
    if (this.picked !== key) { this.pick(key); this.chosen(key); }
    const draft = (row: R): string => column.draft?.(row) ?? column.text!(row);
    const input = element("input");
    input.type = "text";
    input.spellcheck = false;
    input.value = typed ?? draft(entry.row);
    cell.replaceChildren(input);
    delete cell.dataset.markup;
    cell.classList.add("editing");
    let done = false;
    const finish = (keep: boolean, next: string | null): void => {
      if (done) return;
      done = true;
      this.editing = null;
      // The table keeps the keyboard when its editor had it (Enter, Escape, Tab, a click away inside the window).
      const focused = document.activeElement === input;
      const text = input.value.trim(), row = this.rows.get(key)?.row ?? entry.row;
      cell.classList.remove("editing");
      cell.textContent = column.text!(row);
      if (keep && text !== draft(row)) column.commit!(row, text);
      if (focused) this.root.focus({ preventScroll: true });
      if (next) setTimeout(() => this.edit(key, next, null));
    };
    this.editing = { key, column: name, input, finish };
    input.addEventListener("keydown", event => {
      event.stopPropagation();
      if (event.key === "Enter") { event.preventDefault(); finish(true, null); }
      else if (event.key === "Escape") { event.preventDefault(); finish(false, null); }
      else if (event.key === "Tab") {
        event.preventDefault();
        const typed = this.columns.filter(item => this.typed(item, entry.row)).map(item => item.key);
        finish(true, typed[(typed.indexOf(name) + (event.shiftKey ? -1 : 1) + typed.length) % typed.length] ?? null);
      }
    });
    input.addEventListener("blur", () => finish(true, null));
    input.focus();
    if (typed === null) input.select();
  }

  private key(event: KeyboardEvent): void {
    if (this.editing || this.picked === null || (event.target as Element).closest("input, button, select")) return;
    const at = this.order.indexOf(this.picked);
    const first = this.columns.find(column => this.typed(column, this.rows.get(this.picked!)!.row))?.key;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const next = this.order[Math.min(this.order.length - 1, Math.max(0, at + (event.key === "ArrowDown" ? 1 : -1)))];
      if (next !== undefined && next !== this.picked) { this.pick(next); this.chosen(next); }
    } else if ((event.key === "Enter" || event.key === "F2") && first) { event.preventDefault(); this.edit(this.picked, first, null); }
    else if (/^[0-9.\-]$/.test(event.key) && !event.ctrlKey && !event.altKey && first) { event.preventDefault(); this.edit(this.picked, first, event.key); }
  }
}

/** A cell's marked-up words, written only when they change. */
function markUp(cell: HTMLElement, markup: string): void {
  if (cell.dataset.markup === markup) return;
  cell.dataset.markup = markup;
  cell.innerHTML = markup;
}
