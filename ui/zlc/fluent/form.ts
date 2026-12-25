import { assign, element, labelColumnWidth, setText, setTitle, token, type Value } from "./dom.js";
import { fontOf, measurer, setTypeset, wholeText, wholeWidth } from "./elide.js";
import { hasMath, mathPlain } from "./math.js";
import { comboList, hintWidest } from "./combo.js";
import { SpinBox, approximateText, decimals, numberText } from "./spin.js";
import { drawBadges } from "./badge.js";
import { TreeCombo, type TreeGroup } from "./tree_combo.js";
import { Segmented, setChecked, switchButton } from "./toggles.js";
import { PathEdit } from "./info_pane.js";

const encode = (value: Value): string => JSON.stringify(value);

/** One field as its owner projects it (zlc_ui FormFieldProps + its value).
 * The owner is the sole source of semantics: the UI shows it, keeps the
 * operator's draft, and hands every edit back as a command. */
export type FieldSpec = {
  name: string;
  label: string;
  /** `path`: a file, or with `mode` "dir" a folder (FluentPathEdit); `pair`: "y, x"
   * as one text; `rows`: a table of `columns` (shown read-only for now). */
  kind: "boolean" | "integer" | "number" | "text" | "choice" | "path" | "pair" | "rows";
  mode?: "dir";
  /** A path's file dialog filter (v2's Qt filter, "Calibration pulse template (*.json)"). */
  filter?: string;
  /** The folder a relative path names a path in, where Browse… opens when the path is gone. */
  directory?: string;
  /** A path whose file's content is read: Refresh re-reads it. */
  refreshable?: boolean;
  value: Value;
  allow_none?: boolean;
  /** Marked ` *`; defaults to !allow_none. */
  required?: boolean;
  /** Its enabled_when is off: kept, shown disabled, not validated. */
  enabled?: boolean;
  /** This field's own admission note, one sentence under the row. */
  problem?: string;
  columns?: FieldSpec[];
  choices?: [Value, string][];
  /** A keyed choice (v2 keyed_choice): its choices as a tree under their headings
   * (FluentTreeComboBox); a blank-allowed one offers its placeholder as the none row. */
  tree?: TreeGroup[];
  minimum?: number | null;
  maximum?: number | null;
  step?: number | null;
  /** Why this row alone cannot be edited: one sentence under it. */
  unavailable_reason?: string;
  /** A sentence under an editable row about how it may be edited (in the place a reason takes). */
  note?: string;
  /** Why the whole page cannot be edited now (a running task, a frozen panel): the row is
   * disabled and says it only in its tip; the page says it once (`heldNote`). */
  held?: string;
  cycle?: { count: number; index: number | null; label: string; value: Value };
  /** A choice box never narrower than this many "M"s (setMinimumContentsLength). */
  minimum_contents?: number;
  /** An int-or-float (v2 _NumberHandler): a plain box, never a spin box, showing `text`. */
  lossless?: boolean;
  /** The value as its owner spells it (55.0 stays 55.0). */
  text?: string;
  /** The owner's own ParameterSpec.segmented: a closed set shown side by side. */
  segmented?: boolean;
  /** An allow_none parameter that Auto resolves (an Auto/Manual row). */
  automatic?: boolean;
  /** What Auto resolves to right now, when the owner can answer. */
  automatic_value?: Value;
  /** The row's tooltip: what the field is (and its internal ID). */
  description?: string;
  /** What a blank optional box means, shown as its placeholder. */
  placeholder?: string;
  /** The spelling the number is read in, and the others it can be read in
   * (FluentUnitPicker), each under its family with its decade against `unit`
   * where a decimal shift reaches it.  Picking one asks the owner to re-project the row. */
  unit?: string;
  units?: { value: string; label: string; group?: string; decade?: number | null }[];
  /** The unit family the owner shows this number in by default (`defaultUnit` picks the prefix in it). */
  display_unit?: string;
  /** An integer quantity displayed in decimal-prefix units. Its authored value is whole in this unit. */
  integer_unit?: { symbol: string; decade: number };
  /** A device's number (Device Manager, Device Control): a spin box even when it
   * may stand blank, its first step from `firstStep`. */
  spin?: boolean;
  /** A number that may be an inexact conversion's result (a reading in another
   * unit): its spin box shows it by the ≈ rule while it is not edited (`approximateText`). */
  inexact?: boolean;
  /** A number a scan can sweep: its box carries the scan slot's badge (badge.ts), on while a scan axis sweeps it. */
  scan?: boolean;
  /** A value written here and not yet applied to what it stands for (a device's Desired before its Apply): the
   * control wears the warning ink until it is. */
  pending?: boolean;
};

/** Units set in fixed notches, by spelling: the notch. */
const NATURAL_STEPS: Record<string, number> = { dB: 0.1, dBm: 0.1, count: 1 };

/** A device number's first step: its field's own step, else its unit's natural
 * notch in the spelling shown, else the last significant digit of its value as
 * shown (812.5 MHz: 0.1 MHz; "≈ 632.5" mVpp: 0.1), else 1. The operator changes
 * it on the step chip. */
export function firstStep(spec: FieldSpec): number {
  if (spec.step) return spec.step;
  if (spec.kind === "integer") return 1;
  const natural = NATURAL_STEPS[spec.unit ?? ""];
  if (natural) return natural;
  // Twelve significant digits: a reading converted between units carries no float dust into its step;
  // an inexact conversion's carries the digits its ≈ rounding shows, not the ones it hides.
  const shown = typeof spec.value !== "number" ? NaN : spec.inexact ? Number(approximateText(String(spec.value), spec.unit ?? "", null).replace(/^≈ /, ""))
    : Number(Number(numberText(spec.value)).toPrecision(12));
  return Number.isFinite(shown) && shown !== 0 ? 10 ** -decimals(shown) : 1;
}

export type FieldHandlers = {
  /** Send the edit; returns the request id its accepted state will carry. */
  commit(value: Value, spec: FieldSpec): number;
  /** A local edit, without normalization or submission. Undefined is incomplete/invalid. */
  edited?(value: Value | undefined, spec: FieldSpec): void;
  /** Escape discarded the local edit. */
  cancel?(): void;
  /** FluentCycleComboBox wheel steps (the Scope coordinate). */
  scope?(steps: number, spec: FieldSpec): number;
  /** The operator picked another spelling of the unit: the request id the
   * re-projected row will carry, or nothing when the owner re-projects it itself. */
  unit?(unit: string, spec: FieldSpec): number | void;
  /** A path's Browse…, where the owner starts or answers it otherwise (a node's workspace folders); without it,
   * the page's own dialog ([`choosePathsWith`]). */
  browse?(ask: PathAsk): Promise<string | null>;
  /** A path's Refresh: read its file again. */
  refresh?(spec: FieldSpec): void;
  /** The scan slot's badge was clicked: put the field on a scan axis, or take it off. */
  scan?(on: boolean, spec: FieldSpec): void;
};

/** What a Browse… asks: the dialog's caption and v2 filter, where it starts (the path's text), the
 * kind's folder (a relative start names a path in it; a path picked inside comes back relative to
 * it) and whether it picks a folder. */
/** `save`: a file to write (the Save dialog, which asks before it overwrites one). */
export type PathAsk = { title: string; filter?: string; start: string; folder?: string; dir?: boolean; save?: boolean };

/** The page's own file dialog: its host's (Transport.choosePath, one per page), set once the page has one. A path
 * field always offers Browse…; its owner gives its own (FieldHandlers.browse) only to start or answer it otherwise.
 * Until a host is set, Browse… answers nothing, as a cancelled dialog does. */
let pageDialog: (ask: PathAsk) => Promise<string | null> = () => Promise.resolve(null);
export function choosePathsWith(choose: (ask: PathAsk) => Promise<string | null>): void { pageDialog = choose; }

/** One shape for both owners: a workbench field says `required` and
 * `blank_label` (v2 FormFieldProps), a panel control `allow_none` and
 * `placeholder`; each is read as the other. */
export function normalField(spec: FieldSpec & { blank_label?: string }): FieldSpec {
  // A switch has no blank: only a field that says allow_none itself is three-state.
  const allow = spec.allow_none ?? (spec.required === undefined || spec.kind === "boolean" ? undefined : !spec.required);
  // A blank says its blank_label; with none, the box's own words (showValue).
  const placeholder = spec.placeholder ?? spec.blank_label ?? (spec.required === undefined ? undefined : "");
  return allow === spec.allow_none && placeholder === spec.placeholder ? spec : { ...spec, allow_none: allow, placeholder };
}

/** Which editor a spec needs; a field whose kind changes is rebuilt. */
export function fieldKind(raw: FieldSpec): string {
  const spec = normalField(raw);
  return `${spec.kind}/${Boolean(spec.allow_none)}/${Boolean(spec.segmented)}/${Boolean(spec.automatic)}/${Boolean(spec.units?.length)}/${Boolean(spec.tree)}/${spec.scan !== undefined}`;
}

type Editor = HTMLInputElement | HTMLSelectElement | HTMLButtonElement | Segmented;

/** One mounted form row (FluentParameterForm row): label, then the control
 * cell (Auto switch, editor, unit picker).  Accepted projections never
 * overwrite a newer local draft; a request completes it. */
export class Field {
  readonly root = element("div", "field");
  readonly label = element("label", "field-label");
  readonly cell = element("div", "field-control");
  readonly problem = element("p", "field-error");
  readonly input: Editor;
  private cycleActive = false;
  private cycleWheel = 0;
  private automatic: HTMLButtonElement | null = null;
  private tree: TreeCombo | null = null;
  private unitPicker: TreeCombo | null = null;
  private spin: SpinBox | null = null;
  private path: PathEdit | null = null;
  private slot: HTMLButtonElement | null = null;
  /** Its step where the field declares none (1, or `firstStep` for a device's number). */
  private firstStep = 1;
  private spec: FieldSpec;
  private options = "";
  private listed = false;
  private version = 0;
  private dirty = false;
  private authoredValue: Value;
  private pending: { id: number; version: number } | null = null;
  /** The text the box was last given for the value it shows (showValue): what typing is compared with. */
  private shownText = "";

  /** `marked`: a required row says so with ` *` (zlc_ui required_label). */
  constructor(id: string, spec: FieldSpec, private handlers: FieldHandlers, private marked = true) {
    spec = normalField(spec);
    this.spec = spec;
    this.authoredValue = spec.value;
    this.root.dataset.field = spec.name;
    const automatic = Boolean(spec.allow_none && spec.automatic && spec.kind !== "boolean");
    if (automatic) {
      // An Auto row: the switch that says whether Auto holds the value is the
      // first cell of the control column, the editor it governs after it.
      this.automatic = switchButton(on => this.toggleAutomatic(on), ["Auto", "Manual"]);
      this.automatic.setAttribute("aria-label", `${mathPlain(spec.label)}: automatic`);
      this.cell.append(this.automatic);
    }
    if (spec.kind === "boolean" && !spec.allow_none) {
      const toggle = switchButton(on => this.submit(on));
      this.input = toggle;
      this.cell.append(toggle);
    } else if (spec.tree) {
      this.tree = new TreeCombo(key => this.submit(key === "" ? null : key), spec.allow_none ? "" : spec.placeholder ?? "");
      this.input = this.tree.root;
      this.cell.append(this.input);
    } else if (spec.kind === "choice" && spec.segmented && !spec.cycle && !automatic) {
      const segments = new Segmented(value => this.submit(value));
      this.input = segments;
      this.cell.append(segments.root);
    } else if (spec.kind === "choice" || spec.kind === "boolean") {
      this.input = this.buildSelect();
      this.cell.append(this.input);
    } else if (spec.kind === "path") {
      // FluentPathEdit: a typed path, Browse… (the owner's dialog, else the page's) and, for a file whose content is read, Refresh.
      const path = this.path = new PathEdit(text => this.submit(text === "" && this.spec.allow_none ? null : text), () => this.browse(),
        () => this.handlers.refresh?.(this.spec), Boolean(spec.refreshable));
      this.input = path.input;
      this.cell.append(path.root);
    } else {
      const edit = element("input");
      edit.type = "text";
      edit.spellcheck = false;
      if (spec.kind === "integer" || spec.kind === "number") edit.inputMode = spec.kind === "integer" ? "numeric" : "decimal";
      // A number (or a pair of them) is a number's width, never the row's (qt_form _CAPPED_KINDS).
      if (spec.kind === "integer" || spec.kind === "number" || spec.kind === "pair") { edit.classList.add("number"); this.cell.classList.add("capped"); }
      edit.addEventListener("input", event => {
        this.version++; this.dirty = true; edit.classList.remove("invalid"); edit.setCustomValidity("");
        this.handlers.edited?.((event instanceof InputEvent && event.isComposing) ? undefined : this.editedValue(edit), this.spec);
      });
      edit.addEventListener("compositionend", () => this.handlers.edited?.(this.editedValue(edit), this.spec));
      edit.addEventListener("change", () => this.commitText(edit));
      edit.addEventListener("keydown", event => {
        if (event.key === "Enter") { this.commitText(edit); edit.blur(); }
        if (event.key === "Escape") { this.dirty = false; this.pending = null; edit.classList.remove("invalid"); edit.setCustomValidity(""); this.showValue(); this.handlers.cancel?.(); edit.blur(); event.stopPropagation(); }
      });
      this.input = edit;
      if ((spec.kind === "integer" || spec.kind === "number") && (!spec.allow_none || spec.spin) && !spec.lossless) {
        // A required number is a spin box; an optional one is a blank-or-number edit, a device's a spin box that may stand blank.
        const holder = element("div");
        holder.append(edit);
        if (spec.spin) this.firstStep = firstStep(spec);
        this.spin = new SpinBox(holder, edit, {
          step: () => this.spec.step ?? this.firstStep,
          bounds: () => [this.spec.minimum ?? null, this.spec.maximum ?? null],
          commit: value => { this.version++; this.submit(value); },
          decimal: spec.kind === "number",
          approximate: () => this.spec.inexact ? { unit: this.spec.unit ?? "", step: this.spec.step ?? null } : null,
        });
        if (spec.scan !== undefined && handlers.scan) {
          const slot = this.slot = element("button", "pulse-badge");
          slot.type = "button";
          slot.tabIndex = -1;
          slot.title = "Scan";
          slot.addEventListener("click", () => this.handlers.scan!(!this.spec.scan, this.spec));
          holder.classList.add("badged");
          holder.append(slot);
        }
        this.cell.append(holder);
      } else this.cell.append(edit);
    }
    if (spec.units?.length) {
      // FluentUnitPicker: which spelling the number is read in, a tree of
      // the unit's families, as wide as its widest spelling, after the box.
      this.unitPicker = new TreeCombo(unit => {
        const id = this.handlers.unit?.(unit, this.spec);
        if (typeof id === "number") this.pending = { id, version: this.version };
      });
      this.unitPicker.root.classList.add("unit-picker");
      this.unitPicker.title = "Read this field in another unit";
      this.cell.append(this.unitPicker.root);
    }
    const control = this.input instanceof Segmented ? this.input.root : this.input;
    control.id = `${id}-${spec.name}`;
    this.label.htmlFor = control.id;
    this.problem.hidden = true;
    this.root.append(this.label, this.cell, this.problem);
    this.update(spec);
  }

  get kind(): string { return fieldKind(this.spec); }
  get value(): Value { return this.authoredValue; }
  get name(): string { return this.spec.name; }

  private buildSelect(): HTMLSelectElement {
    const select = element("select");
    select.addEventListener("change", () => {
      const value = select.value === "@scope" ? this.spec.cycle!.value : JSON.parse(select.value) as Value;
      this.submit(value);
      // Scope picked from the list comes back armed (v2 _restore_collapsed_focus); the pick is
      // heard while the focus is still on its row.
      this.setCycleActive(select.contains(document.activeElement) && this.cycleSelected());
    });
    // FluentCycleComboBox: with Scope chosen the box says "Scope: <value>";
    // a click on its words (not the arrow) arms the wheel, which then steps
    // the coordinate while the box has the focus and the pointer; the arrow
    // opens the list and disarms it, as do Esc and leaving the box.
    select.addEventListener("mousedown", event => {
      // A press while its list is open closes the list (comboList).
      if (event.button !== 0 || !this.cycleSelected() || select.classList.contains("open")) return;
      const rect = select.getBoundingClientRect();
      if (event.clientX >= rect.right - parseFloat(getComputedStyle(select).paddingRight)) { this.setCycleActive(false); return; }
      event.preventDefault();
      select.focus();
      this.setCycleActive(!this.cycleActive);
    });
    // v2 wheelEvent: a notch down is the next coordinate, up the one before; the ends stop it (the owner clamps).
    select.addEventListener("wheel", event => {
      if (!this.cycleActive || document.activeElement !== select || select.classList.contains("open") || event.deltaY === 0) return;
      event.preventDefault();
      const unit = event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 100 / 3 : event.deltaMode === WheelEvent.DOM_DELTA_PAGE ? 300 : 1;
      this.cycleWheel += event.deltaY * unit;
      const notches = Math.trunc(this.cycleWheel / 100);
      if (notches) { this.cycleWheel -= notches * 100; this.stepScope(notches); }
    }, { passive: false });
    select.addEventListener("keydown", event => {
      if (!this.cycleActive || select.classList.contains("open")) return;
      if (event.key === "Escape") { this.setCycleActive(false); event.preventDefault(); event.stopPropagation(); return; }
      if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
      event.preventDefault();
      this.stepScope(event.key === "ArrowDown" ? 1 : -1);
    });
    select.addEventListener("blur", () => this.setCycleActive(false));
    return select;
  }

  complete(response?: number, failed = false): void {
    if (this.pending && this.pending.id === response) {
      if (!failed && this.pending.version === this.version) this.dirty = false;
      this.pending = null;
      if (this.input instanceof HTMLInputElement) this.input.classList.toggle("invalid", failed);
    }
    this.root.classList.toggle("pending", this.pending !== null);
  }

  /** The row brought to `spec`, writing only what changed: a row the edit of another did not
   * touch is not drawn again (its value, choices, focus and words stay as they are). */
  update(spec: FieldSpec, response?: number, failed = false): void {
    spec = normalField(spec);
    // Read in another spelling, a device's number starts again from its first step in it.
    const respelled = Boolean(spec.spin && this.spin) && spec.unit !== this.spec.unit;
    this.spec = spec;
    if (respelled) { this.firstStep = firstStep(spec); this.spin!.resetStep(); }
    // A row with no unit picker says its unit in its label; a picker says it itself (_shown_label).
    const label = spec.unit && spec.unit !== "1" && !spec.units?.length ? `${spec.label} (${spec.unit})` : spec.label;
    // A row out of use asks for nothing.
    const words = this.marked && spec.enabled !== false && (spec.required ?? !spec.allow_none) ? `${label} *` : label;
    // _fit_label: a label wider than the column the form gives it keeps its start and its end; one with a formula
    // ($\nu_\mathrm{ref}$, math.ts) keeps it whole and gives up the middle of the words around it.
    setTypeset(this.label, words, "none");
    // Its name read aloud and its tip in plain words: a formula by its words (ν_ref).
    const spoken = hasMath(words) ? mathPlain(words) : null;
    if (this.label.getAttribute("aria-label") !== spoken) { if (spoken) this.label.setAttribute("aria-label", spoken); else this.label.removeAttribute("aria-label"); }
    setTitle(this.label, spec.description || mathPlain(spec.label));
    this.cell.classList.toggle("pending", Boolean(spec.pending));
    if (this.slot) {
      drawBadges(this.slot, [spec.scan ? ["S", "scan"] : ["", "default"]]);
      const holder = this.slot.parentElement!;
      if (spec.scan) holder.dataset.tone = "scan"; else delete holder.dataset.tone;
    }
    const reason = this.reason();
    // What the row must say: what is wrong with it, or why it alone cannot be edited (a
    // whole page held says so once, above its rows).
    const message = spec.problem || spec.unavailable_reason || spec.note || "";
    setText(this.problem, message);
    assign(this.problem, "hidden", !message);
    this.problem.classList.toggle("field-note", !spec.problem && Boolean(message));
    if (this.input instanceof Segmented) {
      setTitle(this.input.root, reason);
      this.input.disabled = Boolean(reason);
    } else {
      // A path's own tip (the file it names) is its value's (showValue).
      if (reason || !this.path) setTitle(this.input, reason || spec.description || "");
      assign(this.input, "disabled", Boolean(reason));
    }
    if (this.path) { assign(this.path.browse, "disabled", Boolean(reason)); assign(this.path.refresh, "disabled", Boolean(reason)); }
    if (this.automatic) assign(this.automatic, "disabled", Boolean(reason));
    if (this.unitPicker) { this.unitPicker.disabled = Boolean(reason); this.updateUnits(); }
    this.complete(response, failed);
    if (this.tree) this.tree.setTree(spec.tree ?? [], this.tree.value, spec.allow_none ? spec.placeholder || "(none)" : null);
    else if (this.input instanceof HTMLSelectElement) this.updateChoices();
    if (this.input instanceof Segmented) this.input.setChoices([...(spec.choices || [])]);
    if (!this.dirty && !this.pending) this.showValue();
    const cycle = spec.cycle;
    if (this.input instanceof HTMLSelectElement && cycle) {
      // The coordinate Scope holds, after the row's "Scope" (the closed box says both).
      const at = [...this.input.options].find(option => option.value === "@scope")?.querySelector(".cycle-at");
      if (at) setText(at, cycle.index === null ? "" : `: ${cycle.label}`);
      setTitle(this.input, reason || (cycle.index === null ? "" : `Scope: ${cycle.label} · click the words, then scroll or use ↑ / ↓ to change the coordinate (${cycle.count} values)`));
    }
    if (!this.cycleSelected()) this.setCycleActive(false);
    this.spin?.refresh();
  }

  /** Why the row cannot be edited now (its tip then), or empty. */
  private reason(): string {
    return this.spec.unavailable_reason || this.spec.held || (this.spec.enabled === false ? "Not used with the current settings" : "");
  }

  /** The box shows Scope (the owner's, or a pick on its way to it) over more than one coordinate. */
  private cycleSelected(): boolean {
    return this.input instanceof HTMLSelectElement && !this.input.disabled && this.input.value === "@scope" && (this.spec.cycle?.count ?? 0) > 1;
  }

  private setCycleActive(active: boolean): void {
    this.cycleActive = active;
    this.cycleWheel = 0;
    if (!(this.input instanceof HTMLSelectElement)) return;
    this.input.classList.toggle("cycle-active", active);
    // v2 eventFilter: while armed, a press anywhere else disarms it, whether or not it takes the focus.
    if (active) document.addEventListener("pointerdown", this.pressElsewhere, true);
    else document.removeEventListener("pointerdown", this.pressElsewhere, true);
  }

  private pressElsewhere = (event: PointerEvent): void => {
    if (!(event.target instanceof Node && (this.input as HTMLSelectElement).contains(event.target))) this.setCycleActive(false);
  };

  private updateChoices(): void {
    const choices: [Value, string][] = this.spec.kind === "boolean" ? [[false, "Off"], [true, "On"]] : [...(this.spec.choices || [])];
    if (this.spec.allow_none && !this.automatic && !choices.some(([value]) => value === null)) choices.unshift([null, this.spec.placeholder || "(none)"]);
    // A coordinate Scope holds is the Scope row's, never a choice nobody offers.
    const held = this.spec.cycle && this.spec.cycle.index !== null ? null : this.spec.value;
    if (held !== null && held !== "" && !choices.some(([value]) => encode(value) === encode(held))) {
      choices.push([held, `${String(held)} (unavailable)`]);
    }
    const signature = JSON.stringify([choices, Boolean(this.spec.cycle)]);
    if (signature === this.options) return;
    this.options = signature;
    const select = this.input as HTMLSelectElement;
    const current = select.value;
    const options = choices.map(([value, label]) => new Option(label, encode(value)));
    if (this.spec.cycle) {
      // v2 FluentCycleComboBox: one "Scope" row in the list; its coordinate is said on the closed box only (fluent.css .cycle-at).
      const scope = new Option("Scope", "@scope");
      scope.append(element("span", "cycle-at"));
      options.push(scope);
    }
    if (!this.listed) comboList(select);
    this.listed = true;
    select.replaceChildren(...options);
    select.value = current;
    hintWidest(select, options.map(option => option.text), this.spec.minimum_contents ?? 0);
  }

  private updateUnits(): void {
    this.unitPicker!.setTree(unitTree(this.spec.units || [], this.spec.unit ?? ""), this.spec.unit ?? "");
  }

  /** The owner reads the row in another spelling (FluentUnitPicker): the box shows what it
   * holds now, re-read; an edit still on its way stays on its way. */
  respell(value: Value): void {
    this.authoredValue = value;
    if (this.input instanceof HTMLInputElement) this.input.value = value === null ? "" : typeof value === "number" ? numberText(value) : String(value);
    this.spin?.refresh();
  }

  private showValue(): void {
    const value = this.spec.value;
    this.authoredValue = value;
    const automatic = this.automatic !== null && value === null;
    if (this.automatic) {
      setChecked(this.automatic, automatic);
      // While Auto holds the value its editor shows what Auto resolves to.
      if (!(this.input instanceof Segmented)) assign(this.input, "disabled", automatic || Boolean(this.reason()));
    }
    const shown = automatic ? (this.spec.automatic_value ?? null) : value;
    if (this.tree) {
      this.tree.value = shown === null ? "" : String(shown);
    } else if (this.input instanceof HTMLSelectElement) {
      const select = this.input;
      // A select told the value it already shows still draws its face again.
      assign(select, "value", this.spec.cycle?.index !== null && this.spec.cycle?.index !== undefined ? "@scope" : encode(shown));
      if (select.selectedIndex < 0 && automatic && select.options.length) select.selectedIndex = 0;
      select.classList.toggle("blank", value === null && !this.automatic);
    } else if (this.path) {
      const text = shown === null ? "" : String(shown);
      this.path.value = text;
      // v2 _show_tooltip: the path it names (a relative one in its folder), then what the field is.
      const named = text && this.spec.directory && !/^([a-z]:)?[\\/]/i.test(text) ? `${this.spec.directory}\\${text}` : text;
      if (!this.reason()) setTitle(this.path.input, [named, this.spec.description].filter(Boolean).join("\n"));
    } else if (this.input instanceof HTMLInputElement) {
      const rows = this.spec.kind === "rows" ? (shown as unknown as unknown[] | null) : null;
      // A pair is one fact written "y, x"; the owner reads the text back.
      const text = rows ? `${rows.length} row${rows.length === 1 ? "" : "s"}` : shown === null ? "" : this.spec.text !== undefined && shown === this.spec.value ? this.spec.text
        : Array.isArray(shown) ? (shown as unknown[]).join(", ") : typeof shown === "number" ? numberText(shown) : String(shown);
      assign(this.input, "readOnly", this.spec.kind === "rows");
      this.shownText = text;
      if ((this.spin ? this.spin.text : this.input.value) !== text) this.input.value = text;
      // v2 qt_form: a blank-or-number box says its blank label, else "(required)" / "(optional)";
      // a text box its description (cut at 48).
      const numeric = this.spec.kind === "integer" || this.spec.kind === "number";
      const placeholder = numeric ? (this.spec.allow_none ? this.spec.placeholder || (this.spec.required ? "(required)" : "(optional)") : "")
        : this.spec.placeholder || (this.spec.description ?? "").slice(0, 48);
      if (this.input.placeholder !== placeholder) this.input.placeholder = placeholder;
    } else if (this.input instanceof Segmented) {
      this.input.setCurrent(value);
    } else {
      setChecked(this.input, Boolean(value));
      const spoken = mathPlain(this.spec.label);
      if (this.input.getAttribute("aria-label") !== spoken) this.input.setAttribute("aria-label", spoken);
    }
  }

  private toggleAutomatic(automatic: boolean): void {
    if (automatic) { this.submit(null); return; }
    // Manual starts from what the editor shows; an empty editor takes the
    // first choice, or the lowest number the field allows (v2 _automatic_toggled).
    let value: Value = this.spec.automatic_value ?? null;
    if (value === null) {
      if (this.input instanceof HTMLSelectElement) value = this.spec.choices?.[0]?.[0] ?? null;
      else if (this.input instanceof HTMLInputElement) {
        const raw = this.input.value.trim();
        value = this.spec.kind === "text" || this.spec.kind === "path" ? raw
          : raw && Number.isFinite(Number(raw)) ? Number(raw)
          : this.spec.minimum ?? (this.spec.maximum != null && this.spec.maximum < 0 ? this.spec.maximum : 0);
      }
    }
    this.submit(value);
  }

  /** Browse…: the owner's native dialog, else the page's, starting at the path's text; a pick is the new value. */
  private browse(): void {
    const spec = this.spec;
    void (this.handlers.browse ?? pageDialog)({ title: `Choose ${mathPlain(spec.label)}`, filter: spec.filter, start: this.path!.value, folder: spec.directory, dir: spec.mode === "dir" })
      .then(chosen => { if (chosen !== null) { this.path!.value = chosen; this.submit(chosen); } });
  }

  /** Text typed into the box and not yet sent (its box not left, Enter not pressed), and other than what the box
   * showed: a draft the owner's value does not have yet. Typed back to what it showed, it is none. */
  get typed(): boolean {
    if (!(this.input instanceof HTMLInputElement) || this.path || !this.dirty || this.pending) return false;
    return (this.spin ? this.spin.text : this.input.value).trim() !== this.shownText.trim();
  }

  /** Send the typed draft as leaving the box does (a refused one shows why, as there). */
  commitTyped(): void { if (this.typed) this.commitText(this.input as HTMLInputElement); }

  /** The owner has accepted this exact draft, or replaced its unit. */
  acceptEdit(): void { this.dirty = false; this.pending = null; this.root.classList.remove("pending"); }

  private editedValue(input: HTMLInputElement): Value | undefined {
    if (input.disabled || input.readOnly) return undefined;
    const raw = input.value.trim();
    if (this.spec.kind !== "integer" && this.spec.kind !== "number") return raw;
    // A trailing dot/exponent/sign is still being typed. Never clamp it into
    // a hardware command; the existing commit path owns leave-time clamping.
    const syntax = this.spec.kind === "integer" ? /^[+-]?\d+$/ : /^[+-]?(?:\d+(?:\.\d+)?|\.\d+)(?:[eE][+-]?\d+)?$/;
    if (!syntax.test(raw)) return undefined;
    const value = Number(raw);
    if (!Number.isFinite(value) || (this.spec.kind === "integer" && !Number.isInteger(value))
        || (this.spec.minimum != null && value < this.spec.minimum) || (this.spec.maximum != null && value > this.spec.maximum)) return undefined;
    return value;
  }

  private commitText(input: HTMLInputElement): void {
    if (!this.dirty || this.pending?.version === this.version) return;
    const raw = input.value.trim();
    let value: Value = raw;
    if (raw === "" && this.spec.allow_none && !this.automatic) value = null;
    else if (this.spec.kind === "integer" || this.spec.kind === "number") {
      value = Number(raw);
      if (!raw || !Number.isFinite(value) || (this.spec.kind === "integer" && !Number.isInteger(value))) {
        input.classList.add("invalid");
        input.setCustomValidity(this.spec.kind === "integer" ? "Enter a whole number." : "Enter a finite number.");
        input.reportValidity();
        return;
      }
      // v2's leave-time clamp (FluentLineEdit's numeric validator): a number past a bound becomes the bound.
      if (this.spec.minimum != null && value < this.spec.minimum) value = this.spec.minimum;
      if (this.spec.maximum != null && value > this.spec.maximum) value = this.spec.maximum;
      input.value = String(value);
    }
    input.setCustomValidity("");
    this.submit(value);
  }

  private submit(value: Value): void {
    const whole = this.spec.integer_unit;
    if (whole && typeof value === "number" && !Number.isSafeInteger(shifted(value, whole.decade)) && this.input instanceof HTMLInputElement) {
      this.input.classList.add("invalid");
      this.input.setCustomValidity(`Enter a whole number of ${whole.symbol}.`);
      this.input.reportValidity();
      return;
    }
    if (Object.is(value, this.spec.value) && !this.pending) { this.dirty = false; this.showValue(); this.handlers.edited?.(value, this.spec); return; }
    this.dirty = true;
    this.authoredValue = value;
    if (this.input instanceof HTMLButtonElement) setChecked(this.input, Boolean(value));
    if (this.input instanceof Segmented) this.input.setCurrent(value);
    if (this.automatic) setChecked(this.automatic, value === null);
    const id = this.handlers.commit(value, this.spec);
    this.pending = { id, version: this.version };
    this.root.classList.add("pending");
  }

  private stepScope(steps: number): void {
    // v2: the ends stop the wheel; at one, nothing is asked past it.
    const cycle = this.spec.cycle;
    if (!this.pending && cycle?.index != null && (steps < 0 ? cycle.index === 0 : cycle.index === cycle.count - 1)) return;
    const id = this.handlers.scope?.(steps, this.spec);
    if (id === undefined) return;
    this.pending = { id, version: this.version };
    this.root.classList.add("pending");
  }
}

/** v2 unit_choice_tree: a unit's spellings under the family each belongs to, its own family first. */
export function unitTree(units: readonly { value: string; label: string; group?: string }[], unit: string): TreeGroup[] {
  const groups = new Map<string, TreeGroup>();
  for (const spelling of units) {
    const heading = spelling.group || unit;
    let group = groups.get(heading);
    if (!group) groups.set(heading, group = { heading, leaves: [] });
    group.leaves.push({ key: spelling.value, label: spelling.label, text: spelling.label });
  }
  return [...groups.values()];
}

/** `value` with its decimal digits shifted by `places` (Decimal.scaleb on its
 * shortest spelling): a prefix change never takes a binary round trip. */
export function shifted(value: number, places: number): number {
  const [digits, exponent = "0"] = String(value).split("e");
  return Number(`${digits}e${Number(exponent) + places}`);
}

/** One spelling `defaultUnit` may choose: the number shown in it now (null when
 * nothing stands) and the allowed range in it. */
export type UnitCandidate = { symbol: string; value: number | null; low?: number | null; high?: number | null };

/** The unit a number is shown in until the operator picks one, by one rule
 * wherever a unit picker stands: among one family's decimal-prefix spellings
 * (`candidates`), the one that shows the number's size -- as its box shows it,
 * by the ≈ rule -- in [1, 1000): 6.834 GHz, 500 mVpp, 10 ms.  A number at 0,
 * or none, is judged by the wider end of its allowed range; with neither, and
 * for a whole number (a code, a count), it stays in `own`.  Past the ladder's
 * ends it takes the nearest end. */
export function defaultUnit(own: string, candidates: readonly UnitCandidate[], integer = false): string {
  if (integer || !candidates.length) return own;
  const size = (value: number, symbol: string): number => Math.abs(Number(approximateText(String(value), symbol, null).replace(/^≈ /, "")));
  const standing = candidates.every(item => item.value != null && Number.isFinite(item.value) && item.value !== 0);
  const sized = candidates.map(item => {
    const ends = [item.low, item.high].filter((end): end is number => end != null && Number.isFinite(end)).map(end => size(end, item.symbol));
    return { symbol: item.symbol, size: standing ? size(item.value!, item.symbol) : Math.max(0, ...ends) };
  });
  if (sized.every(item => item.size === 0)) return own;
  const shown = sized.filter(item => item.size >= 1).sort((a, b) => a.size - b.size)[0];
  return (shown ?? sized.reduce((a, b) => b.size > a.size ? b : a)).symbol;
}

// ------------------------------------------------------------- form layout
/** A form: one label column (setting_label_width) and one control column;
 * rows a row gap apart, section titles a control high, sections a section gap. */
export function form(className = ""): HTMLDivElement { return element("div", `form ${className}`.trim()); }

/** Why a whole page cannot be edited now, said once above its rows; its rows carry the
 * same words as `held` (disabled, said in their tips only). Hidden while nothing holds it. */
export function heldNote(): HTMLParagraphElement {
  const note = element("p", "form-note held-note");
  note.hidden = true;
  return note;
}

export function showHeld(note: HTMLElement, text: string): void {
  setText(note, text);
  assign(note, "hidden", !text);
}

/** FluentSectionLabel row: the semibold title, its commands at the row's end. */
export function sectionTitle(text: string, ...trailing: HTMLElement[]): HTMLDivElement {
  const heading = element("div", "section-title");
  heading.append(element("span", "", text), ...trailing);
  return heading;
}

/** A row's label: its words, a formula in them typeset (math.ts) and read aloud in plain words. */
function labelWords(text: string): HTMLSpanElement {
  if (!hasMath(text)) return element("span", "field-label", text);
  const words = element("span", "field-label");
  setTypeset(words, text, "none");
  words.setAttribute("aria-label", mathPlain(text));
  return words;
}

/** FluentSettingRow: `[label | controls flush-left]`, laid on its form's columns. */
export function row(label: string | HTMLElement, ...controls: HTMLElement[]): HTMLDivElement {
  const node = element("div", "field");
  const cell = element("div", "field-control");
  cell.append(...controls);
  const words = typeof label === "string" ? labelWords(label) : label;
  words.classList.add("field-label");
  node.append(words, cell);
  return node;
}

let measure: CanvasRenderingContext2D | null = null;

/** Every unit picker under `host` as wide as the widest spelling any of them
 * offers (FluentUnitPicker is as wide as its widest spelling; DeviceControlView
 * gives its pickers one width so the number boxes share one right edge).
 * `numberColumn` (opt-in, `.number-column`): the number boxes under `host` stand in one column as well -- a row
 * without a picker keeps the pickers' room empty after its box, so its box is as wide as one beside a picker and
 * every box of a form has the same left and right edge. Without it each row sizes its box by its own cells. */
export function alignUnitPickers(host: HTMLElement, options: { numberColumn?: boolean } = {}): void {
  const pickers = [...host.querySelectorAll<HTMLSelectElement>("select.unit-picker")].filter(picker => picker.offsetParent && !picker.hidden);
  if (options.numberColumn) {
    // The pickers' column, measured below; none: the boxes are one column already (every row the same cells).
    host.classList.toggle("number-column", pickers.length > 0);
    if (!pickers.length) host.style.removeProperty("--unit-column");
  }
  if (!pickers.length) return;
  measure ??= document.createElement("canvas").getContext("2d");
  if (!measure) return;
  let widest = 0;
  for (const picker of pickers) {
    picker.style.minWidth = "";
    measure.font = getComputedStyle(picker).font;
    const text = (words: string): number => measure!.measureText(words).width;
    // The picker's own chrome (padding, chevron column, edges) around the words it shows now.
    const chrome = picker.getBoundingClientRect().width - text(picker.selectedOptions[0]?.text ?? "");
    widest = Math.max(widest, chrome + Math.max(...[...picker.options].map(option => text(option.text))));
  }
  const width = `${Math.ceil(widest * devicePixelRatio) / devicePixelRatio}px`;
  for (const picker of pickers) picker.style.minWidth = width;
  if (options.numberColumn && host.style.getPropertyValue("--unit-column") !== width) host.style.setProperty("--unit-column", width);
}

/** A number column for each part of `host` matching `parts` (opt-in, as `alignUnitPickers(part, { numberColumn: true })`):
 * each part's pickers one width and its boxes one width; a part with no unit picker keeps the widest part's unit room
 * empty, so its boxes end where the boxes beside the widest pickers do (an inspector's sections in one column). */
export function alignNumberColumns(host: HTMLElement, parts: string): void {
  const all = [...host.querySelectorAll<HTMLElement>(parts)];
  for (const part of all) alignUnitPickers(part, { numberColumn: true });
  const widest = Math.max(0, ...all.map(part => parseFloat(part.style.getPropertyValue("--unit-column")) || 0));
  if (!widest) return;
  for (const part of all) if (!part.classList.contains("number-column")) { part.classList.add("number-column"); part.style.setProperty("--unit-column", `${widest}px`); }
}

/** One label column for several forms (share_label_column): as wide as the
 * widest label any of them has, never below the setting label minimum (or the
 * room an editor keeps, `floor`), never past half the page: the controls keep
 * the other half, and only a label longer than that keeps its start and its end. */
export function shareLabelColumn(host: HTMLElement, floor = 0): void {
  // A `.label-column` word stands in the column outside a form ("By hand").
  const advances = [...host.querySelectorAll<HTMLElement>(".form .field-label, .label-column")]
    .filter(label => wholeText(label) && label.offsetParent)
    .map(label => wholeWidth(label, measurer(fontOf(getComputedStyle(label)))));
  const least = Math.max(floor, token("--label-min")), half = host.clientWidth / 2;
  const width = advances.length ? `${Math.min(labelColumnWidth(advances, least), Math.max(least, half || Infinity))}px` : "";
  if (host.style.getPropertyValue("--label-width") !== width) {
    if (width) host.style.setProperty("--label-width", width); else host.style.removeProperty("--label-width");
  }
}
