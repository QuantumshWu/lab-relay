// Math in a control's words: `$…$` in a label, a header or a cell is a formula, written as the plots write theirs --
// zlc_plot's mathtext, Matplotlib's subset of TeX (crates/zlc-mathtext) -- and read by KaTeX.  Opt-in per program,
// as zlc_plot's read_labels_as_mathtext: a program that never calls readTextAsMath shows every dollar as it is (the
// lab program: its words are device and task names), and the library holds no copy of KaTeX -- the program hands it
// its own.  KaTeX only reads a formula (its MathML); the formula is set in the words' own font, as the controls'
// symbols were always written: letters as they are typed, upright (ν, θ′, I); digits and signs in the font's own
// sub- and superscripts (ν₁₂, w₀, σ⁺); any other script smaller, below or above (`sub`, `sup`: ν with "ref" under
// it); an accent combined with its letter (p̄₂); a fraction a/b; a binary operator spaced (ν₁₂ − ν_ref).  Where only
// plain text goes (a tip, a name read aloud, an option) it says the same words, a script Unicode has no characters
// for after `_` or `^`: ν − ν_ref, ν₁₂, σ⁺.

/** What the library asks of KaTeX: its renderToString. */
export type MathTypesetter = { renderToString(tex: string, options?: Record<string, unknown>): string };

let typesetter: MathTypesetter | null = null;
/** A formula written out: its plain words, and its markup in the words' font. */
type Written = { words: string; html: string };
const written = new Map<string, Written>();
/** A program's formulas are its labels: a few dozen; the oldest go past this. */
const KEPT = 512;
const OPTIONS = { displayMode: false, throwOnError: false, strict: "error", trust: false, output: "mathml" } as const;

/** From now on `$…$` in control words is math, read by `katex` (the program's own copy). */
export function readTextAsMath(katex: MathTypesetter): void {
  typesetter = katex;
  written.clear();
}

/** A piece of words: plain words, or a formula's TeX. */
export type MathPiece = { math: boolean; text: string };

/** Words split into plain pieces and formulas as Matplotlib reads a text (cbook.is_math_text, mathtext's non_math
 * and math_string): math when the dollars not written `\$` are even and some; `\$` outside a formula is a dollar.
 * Null while math is off, or for words without math. */
export function mathPieces(text: string): MathPiece[] | null {
  if (!typesetter || !text.includes("$")) return null;
  const dollars = text.split("$").length - text.split("\\$").length;
  if (dollars <= 0 || dollars % 2) return null;
  const pieces: MathPiece[] = [];
  let math = false, piece = "";
  for (let at = 0; at < text.length; at++) {
    const char = text[at]!;
    if (char === "\\" && text[at + 1] === "$") { piece += math ? "\\$" : "$"; at++; continue; }
    if (char !== "$") { piece += char; continue; }
    if (piece) pieces.push({ math, text: piece });
    piece = "";
    math = !math;
  }
  if (piece) pieces.push({ math, text: piece });
  return pieces;
}

/** Whether words hold a formula (never while math is off). */
export function hasMath(text: string): boolean {
  return mathPieces(text) !== null;
}

const ENTITIES: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
const escaped = (text: string): string => text.replace(/[&<>"]/g, char => ENTITIES[char]!);

/** A formula as markup: set in the words' font in a `.math` box, named by its words (a script in an element of its
 * own reads apart: ν, then "ref"). */
export function formulaMarkup(tex: string): string {
  if (!typesetter) return escaped(tex);
  const { words, html } = writtenOf(tex);
  return `<span class="math" role="img" aria-label="${escaped(words)}">${html}</span>`;
}

/** Words as markup: each formula set as formulaMarkup sets it, the plain pieces escaped. */
export function mathMarkup(text: string): string {
  const pieces = mathPieces(text);
  return pieces ? pieces.map(piece => piece.math ? formulaMarkup(piece.text) : escaped(piece.text)).join("") : escaped(text);
}

/** Words in plain text: each formula by its words; words without math as they are. */
export function mathPlain(text: string): string {
  const pieces = mathPieces(text);
  return pieces ? pieces.map(piece => piece.math ? formulaWords(piece.text) : piece.text).join("") : text;
}

/** A formula's words in plain text (ν₁₂, ν_ref, p̄₂, ν − ν_ref). */
export function formulaWords(tex: string): string {
  return typesetter ? writtenOf(tex).words : tex;
}

function writtenOf(tex: string): Written {
  let made = written.get(tex);
  if (!made) {
    made = write(tex);
    if (written.size >= KEPT) written.delete(written.keys().next().value!);
    written.set(tex, made);
  }
  return made;
}

/** A formula read from KaTeX's MathML; TeX KaTeX cannot read (an error it shows as its source) stays its source. */
function write(tex: string): Written {
  const holder = document.createElement("template");
  holder.innerHTML = typesetter!.renderToString(tex, OPTIONS);
  const math = holder.content.querySelector("math");
  if (!math) return plain(holder.content.textContent || tex);
  const { words, html } = walk(math);
  const tidy = (text: string): string => text.replace(/\s+/g, " ").trim();
  return { words: tidy(words), html: tidy(html) };
}

const LOWERED: Record<string, string> = {
  "0": "₀", "1": "₁", "2": "₂", "3": "₃", "4": "₄", "5": "₅", "6": "₆", "7": "₇", "8": "₈", "9": "₉",
  "+": "₊", "−": "₋", "-": "₋", "=": "₌", "(": "₍", ")": "₎",
  a: "ₐ", e: "ₑ", h: "ₕ", i: "ᵢ", j: "ⱼ", k: "ₖ", l: "ₗ", m: "ₘ", n: "ₙ", o: "ₒ", p: "ₚ", r: "ᵣ", s: "ₛ", t: "ₜ",
  u: "ᵤ", v: "ᵥ", x: "ₓ",
};
const RAISED: Record<string, string> = {
  "0": "⁰", "1": "¹", "2": "²", "3": "³", "4": "⁴", "5": "⁵", "6": "⁶", "7": "⁷", "8": "⁸", "9": "⁹",
  "+": "⁺", "−": "⁻", "-": "⁻", "=": "⁼", "(": "⁽", ")": "⁾", "∗": "*",
  a: "ᵃ", b: "ᵇ", c: "ᶜ", d: "ᵈ", e: "ᵉ", f: "ᶠ", g: "ᵍ", h: "ʰ", i: "ⁱ", j: "ʲ", k: "ᵏ", l: "ˡ", m: "ᵐ", n: "ⁿ",
  o: "ᵒ", p: "ᵖ", r: "ʳ", s: "ˢ", t: "ᵗ", u: "ᵘ", v: "ᵛ", w: "ʷ", x: "ˣ", y: "ʸ", z: "ᶻ",
};
/** The scripts a text font draws as its own (Unicode's sub- and superscript digits and signs: ₀ ₁₂ ⁺ ⁻); a letter's
 * comes from whatever font has one, so a drawn script of letters is set smaller instead. */
const FONT_SCRIPTS = new Set([..."0123456789+−-=()"]);
/** KaTeX's accents (an `mo` over its letter) as combining marks. */
const COMBINING: Record<string, string> = {
  "ˉ": "̄", "¯": "̄", "‾": "̅", "^": "̂", "ˆ": "̂", "~": "̃", "˜": "̃", "˙": "̇",
  "¨": "̈", "⃗": "⃗", "→": "⃗", "ˇ": "̌", "˘": "̆", "ˊ": "́", "´": "́", "ˋ": "̀",
  "`": "̀", "˚": "̊",
};
/** Operators that stand between two terms with a space each side (an `mo` with a term before and after it). */
const SPACED = new Set(["+", "−", "-", "=", "±", "∓", "×", "·", "⋅", "÷", "<", ">", "≤", "≥", "≈", "≠", "≡", "∼", "∝", "→", "←", "↔", "⇒"]);
const graphemes = (text: string): number => [...new Intl.Segmenter().segment(text)].length;

const plain = (words: string): Written => ({ words, html: escaped(words) });
const NOTHING: Written = { words: "", html: "" };
const joined = (parts: readonly Written[]): Written => ({ words: parts.map(part => part.words).join(""), html: parts.map(part => part.html).join("") });
const grouped = (part: Written): Written => graphemes(part.words) > 1 ? { words: `(${part.words})`, html: `(${part.html})` } : part;
const symbols = (text: string): string => text.replace(/∣/g, "|").replace(/∥/g, "‖");

/** A script (`sub` below, `sup` above); primes as they are.  In words: in Unicode where every character has one
 * (ν₁₂, σ⁺), else after `_` or `^` (ν_ref).  Drawn: in the font's own sub- or superscripts where it is digits and
 * signs (w₀, ν₁₂, σ⁺), else set smaller below or above (ν with "ref" under it). */
function script(part: Written, kind: "sub" | "sup"): Written {
  if (/^[′″‴]+$/.test(part.words)) return part;
  const glyphs = kind === "sub" ? LOWERED : RAISED, chars = [...part.words];
  const every = (test: (char: string) => boolean): boolean => chars.length > 0 && chars.every(test);
  const unicode = (): string => chars.map(char => glyphs[char]).join("");
  const words = every(char => glyphs[char] !== undefined) ? unicode()
    : `${kind === "sub" ? "_" : "^"}${graphemes(part.words) > 1 && /[\s+−=,]/.test(part.words) ? `(${part.words})` : part.words}`;
  const html = every(char => FONT_SCRIPTS.has(char)) ? escaped(unicode()) : `<${kind}>${part.html}</${kind}>`;
  return { words, html };
}

function walk(node: Element): Written {
  const parts = [...node.children];
  const at = (index: number): Written => parts[index] ? walk(parts[index]!) : NOTHING;
  const each = (): Written => joined(parts.map(walk));
  switch (node.localName) {
    case "annotation": case "annotation-xml": case "mphantom": return NOTHING;
    case "mi": case "mn": case "mtext": case "ms": return plain(symbols(node.textContent ?? ""));
    case "mo": {
      const op = symbols(node.textContent ?? "");
      if (op === "," || node.getAttribute("separator") === "true") return plain(`${op} `);
      return plain(SPACED.has(op) && node.previousElementSibling && node.nextElementSibling ? ` ${op} ` : op);
    }
    case "mspace": return plain(parseFloat(node.getAttribute("width") ?? "0") > 0 ? " " : "");
    case "msub": return joined([at(0), script(at(1), "sub")]);
    case "msup": return joined([at(0), script(at(1), "sup")]);
    case "msubsup": case "munderover": return joined([at(0), script(at(1), "sub"), script(at(2), "sup")]);
    case "mover": case "munder": {
      const base = at(0), mark = at(1), combining = COMBINING[mark.words];
      if (combining && graphemes(base.words) === 1) return { words: base.words + combining, html: base.html + combining };
      return joined([base, script(mark, node.localName === "mover" ? "sup" : "sub")]);
    }
    case "mfrac": return joined([grouped(at(0)), plain("/"), grouped(at(1))]);
    case "msqrt": return joined([plain("√"), grouped(each())]);
    case "mroot": return joined([script(at(1), "sup"), plain("√"), grouped(at(0))]);
    default: return each();
  }
}
