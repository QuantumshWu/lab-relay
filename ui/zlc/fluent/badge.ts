// A value box's badge column (v2 _BindingButton): where the next run's value comes from -- a scan (S), an API
// caller (A), the Config file (C) -- or a lone placeholder dot for the default. The Pulse Editor's value boxes
// (pulse/widgets.ts) and a form row's scan slot (form.ts) draw it.
import { glyphFont, inkText, metrics, pointPx } from "./ink.js";

const SVG = "http://www.w3.org/2000/svg";

/** v2 _BindingButton.paintEvent, drawn in this window's device pixels (the
 * SVG's user unit is one device px): the column is the frame's inner height
 * and a badge's width; each badge its full diameter where one fits, two
 * sharing the height with a clear logical px above, between and below, the
 * stack in the inner height's parity (a size or the space between one px
 * smaller or larger) so it is centred on whole pixels; every letter Segoe UI
 * Bold max(6, font pt - 5), its INK centred on its badge by a translation
 * snapped to device px (paint_centred_ink). `button` sits on the frame's
 * inner rect (.pulse-badge). */
export function drawBadges(button: HTMLElement, column: readonly (readonly [letter: string, source: string])[]): void {
  const dpr = devicePixelRatio;
  const signature = JSON.stringify([column, dpr]);
  if (button.dataset.column === signature) return;
  button.dataset.column = signature;
  const { qtDpr, fontPt, scaled, even } = metrics();
  const diameter = even(16, 12);
  // The frame's inner rect (control_height less its edge each side) and the badge's width, in device px.
  const room = (scaled(30, 22) - 2) * qtDpr, across = diameter * qtDpr;
  const count = column.length;
  let between = Math.max(1, Math.round(scaled(1) * qtDpr));
  let size = Math.min(diameter * qtDpr, Math.floor((room - (count + 1) * between) / count));
  if ((room - count * size - (count - 1) * between) & 1) { if (count & 1) size -= 1; else between += 1; }
  size = Math.max(2, size);
  const stack = count * size + (count - 1) * between;
  const left = Math.floor((across - size) / 2);
  const font = glyphFont(pointPx(Math.max(6, fontPt - 5)), 700);
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", `0 0 ${across} ${room}`);
  svg.setAttribute("width", `${across / dpr}`);
  svg.setAttribute("height", `${room / dpr}`);
  column.forEach(([letter, source], index) => {
    const top = Math.floor((room - stack) / 2) + index * (size + between);
    const circle = document.createElementNS(SVG, "circle");
    circle.setAttribute("cx", `${left + size / 2}`);
    circle.setAttribute("cy", `${top + size / 2}`);
    circle.setAttribute("r", `${size / 2}`);
    circle.dataset.source = source;
    svg.append(circle);
    if (!letter) return;
    const text = inkText(letter, font, left + size / 2, top + size / 2);
    svg.append(text);
  });
  button.replaceChildren(svg);
}
