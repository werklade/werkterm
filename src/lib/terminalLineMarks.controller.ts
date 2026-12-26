import type { IDecoration, IDisposable, IMarker, Terminal } from "@xterm/xterm";
import { matchPrompt } from "./promptHighlight";
import type { Language } from "../i18n/core";
import { lineTimeWidth, LineTimes } from "./lineTimes";
import { buildCellMap, toCellRanges, gutterLabels, promptColors, promptDecorationRanges, readableColor, toHex6, type PromptColors, type PromptRange } from "./terminalLineMarks";
import type { TerminalTheme } from "./terminalThemes";

export interface LineMarkOptions { highlight: boolean; timestamps: boolean; timeFormat: string; language: Language; theme: TerminalTheme }

interface Entry {
  marker: IMarker;
  wrapped: boolean;
  /** undefined = not scanned yet (scanning happens lazily for visible rows only). */
  ranges?: PromptRange[];
  text?: string;
  /** Still waiting for its first content (then the time is recorded, even while the column is hidden). */
  awaitingTime: boolean;
  decos: IDecoration[] | null;
}

/** Lines scanned for new markers per frame; the rest follows in the next frame. */
const maxNewLinesPerFrame = 200;

/**
 * Per-terminal line marks: prompt colouring through xterm decorations (the buffer text stays untouched)
 * and a timestamp gutter outside the terminal canvas. One marker per written line; decorations are created
 * lazily for visible rows only.
 */
export function createLineMarks(terminal: Terminal, gutter: HTMLElement, initial: LineMarkOptions) {
  let options = initial;
  let colors: PromptColors = promptColors(options.theme);
  const entries: Entry[] = [];
  const times = new LineTimes<IMarker>();
  let disposed = false;
  let warned = false;
  let inAlternate = false;
  let firstRun = true;
  let scanFrame: number | undefined;
  /** The time column was just switched on: the cursor line gets the current time if it has none, so the column is never empty. */
  let markCursorLine = false;
  let lastGutterKey = "";
  const rowEls: HTMLDivElement[] = [];
  const tracking = () => options.highlight || options.timestamps;
  const isAlternate = () => terminal.buffer.active.type === "alternate";

  const disposeDecos = (entry: Entry) => { entry.decos?.forEach(deco => deco.dispose()); entry.decos = null; };
  const disposeAllDecos = () => entries.forEach(disposeDecos);
  const removeEntry = (entry: Entry) => {
    const index = entries[0] === entry ? 0 : entries.indexOf(entry);
    if (index >= 0) entries.splice(index, 1);
    times.forget(entry.marker);
    entry.decos = null;
    if (entry.awaitingTime) { const w = waiting.indexOf(entry); if (w >= 0) waiting.splice(w, 1); entry.awaitingTime = false; }
  };
  const clearAll = () => {
    const all = entries.splice(0);
    waiting.length = 0;
    for (const entry of all) { disposeDecos(entry); times.forget(entry.marker); entry.marker.dispose(); }
    firstRun = true;
  };
  /** Index of the first entry whose line is >= line (entries ascend by line). */
  const lowerBound = (line: number) => {
    let low = 0, high = entries.length;
    while (low < high) { const mid = (low + high) >> 1; if (entries[mid].marker.line < line) low = mid + 1; else high = mid; }
    return low;
  };

  const decorate = (entry: Entry) => {
    if (!options.highlight || entry.decos || !entry.ranges?.length || entry.marker.isDisposed) return;
    const created: IDecoration[] = [];
    for (const range of entry.ranges) {
      const color = toHex6(colors[range.part]);
      if (!color) continue;
      try {
        const deco = terminal.registerDecoration({ marker: entry.marker, x: range.x, width: range.width, foregroundColor: color });
        if (deco) created.push(deco);
      } catch (error) {
        // Most likely the Terminal was created without allowProposedApi: say so once instead of failing silently.
        if (!warned && import.meta.env.DEV) { warned = true; console.error("Prompt highlighting: registerDecoration failed", error); }
      }
    }
    entry.decos = created;
  };
  const rangesKey = (ranges: PromptRange[]) => ranges.map(r => `${r.part}${r.x}:${r.width}`).join(",");
  /** Reads the row text and re-evaluates only when it differs from the last scan (so overwritten prompts lose their colours). */
  const scan = (entry: Entry, y: number) => {
    const line = terminal.buffer.active.getLine(y);
    if (!line) return;
    // The wrap state can change when a continuation row is overwritten (e.g. CR + erase line + new prompt).
    entry.wrapped = line.isWrapped;
    if (entry.wrapped) { if (entry.ranges?.length) disposeDecos(entry); entry.ranges = []; entry.text = undefined; return; }
    const text = line.translateToString(true);
    if (entry.ranges !== undefined && text === entry.text) { decorate(entry); return; }
    entry.text = text;
    const match = matchPrompt(text);
    // matchPrompt works on string offsets; decorations need cell columns (wide characters take two cells).
    const ranges = match ? toCellRanges(promptDecorationRanges(match), buildCellMap(line)) : [];
    if (entry.ranges === undefined || rangesKey(ranges) !== rangesKey(entry.ranges)) { disposeDecos(entry); entry.ranges = ranges; }
    decorate(entry);
  };

  /** Highlight pass over the visible rows (a row read is one translateToString; evaluation only when the text changed). */
  const highlightVisible = () => {
    if (!options.highlight || isAlternate()) return;
    const top = terminal.buffer.active.viewportY;
    for (let i = lowerBound(top); i < entries.length; i++) {
      const y = entries[i].marker.line;
      if (y >= top + terminal.rows) break;
      scan(entries[i], y);
    }
  };

  /** Entries whose first content has not been seen yet (usually only the cursor line). */
  const waiting: Entry[] = [];
  const recordWaitingTimes = (cursorAbs: number) => {
    const buffer = terminal.buffer.active;
    for (let i = waiting.length - 1; i >= 0; i--) {
      const entry = waiting[i];
      const y = entry.marker.line;
      let done = entry.marker.isDisposed;
      if (!done) {
        const content = buffer.getLine(y)?.translateToString(true) ?? "";
        if (content !== "") { times.record(entry.marker, Date.now()); done = true; }
        else if (y < cursorAbs) done = true; // The cursor moved on: a blank line gets no time.
      }
      if (done) { entry.awaitingTime = false; waiting.splice(i, 1); }
    }
  };

  /** Creates markers for lines written since the last pass (recording arrival times). Returns true when lines remain for the next frame. */
  const trackNewLines = (): boolean => {
    if (!tracking() || isAlternate()) return false;
    const buffer = terminal.buffer.active;
    // A terminal reset replaces the buffers without disposing markers: their lines then lie beyond the new buffer.
    const last = entries[entries.length - 1];
    if (last && last.marker.line >= buffer.length) clearAll();
    const cursorAbs = buffer.baseY + buffer.cursorY;
    const tail = entries[entries.length - 1];
    let y = tail ? tail.marker.line + 1 : firstRun ? Math.max(0, cursorAbs - terminal.rows + 1) : cursorAbs;
    const backfill = firstRun;
    let budget = maxNewLinesPerFrame;
    for (; y <= cursorAbs && budget > 0; y++, budget--) {
      const line = buffer.getLine(y);
      if (!line) break;
      const empty = line.translateToString(true) === "";
      if (y === cursorAbs && empty && !backfill) break;
      const marker = terminal.registerMarker(y - cursorAbs);
      if (!marker) break;
      const entry: Entry = { marker, wrapped: line.isWrapped, awaitingTime: false, decos: null };
      entries.push(entry);
      // Recorded for every tracked line, so the times are there when the column is switched on later.
      if (!line.isWrapped) {
        // Lines of the first pass were written before tracking started and get no time; only an empty cursor line waits for its content.
        if (!backfill && !empty) times.record(marker, Date.now());
        else if (y === cursorAbs && empty) { entry.awaitingTime = true; waiting.push(entry); }
      }
      marker.onDispose(() => removeEntry(entry));
    }
    firstRun = false;
    if (waiting.length) recordWaitingTimes(cursorAbs);
    // More work only when the per-frame cap stopped the loop before the cursor line.
    return y <= cursorAbs && budget === 0;
  };

  /** Only records a time: nothing is sent to the shell and the line is not redrawn. */
  const recordCursorLine = () => {
    if (isAlternate()) return; // Kept until the normal screen is back.
    markCursorLine = false;
    const buffer = terminal.buffer.active;
    let y = buffer.baseY + buffer.cursorY;
    while (y > 0 && buffer.getLine(y)?.isWrapped) y--;
    const entry = entries[lowerBound(y)];
    // An empty line gets its time with its first content.
    if (entry?.marker.line === y && buffer.getLine(y)?.translateToString(true)) times.record(entry.marker, Date.now());
  };

  const sync = () => {
    scanFrame = undefined;
    if (disposed) return;
    const more = trackNewLines();
    if (markCursorLine && !more) recordCursorLine();
    highlightVisible();
    renderGutter();
    if (more) schedule();
  };
  const schedule = () => { if (scanFrame === undefined && !disposed) scanFrame = requestAnimationFrame(sync); };

  const gutterColor = () => readableColor(options.theme.background, [options.theme.brightBlack, options.theme.white, options.theme.foreground], options.theme.foreground);
  const renderGutter = () => {
    const show = options.timestamps && !isAlternate();
    const display = show ? "block" : "none";
    if (gutter.style.display !== display) { gutter.style.display = display; lastGutterKey = ""; }
    if (!show) return;
    const screen = terminal.element?.querySelector<HTMLElement>(".xterm-screen");
    const rows = terminal.rows;
    const height = screen && rows > 0 ? screen.clientHeight / rows : 0;
    if (!(height > 0)) return;
    const buffer = terminal.buffer.active;
    const top = buffer.viewportY;
    const infos: { time?: number; wrapped?: boolean }[] = new Array(rows);
    for (let r = 0; r < rows; r++) infos[r] = {};
    for (let i = lowerBound(top); i < entries.length; i++) {
      const entry = entries[i];
      const r = entry.marker.line - top;
      if (r >= rows) break;
      infos[r] = { time: times.get(entry.marker), wrapped: entry.wrapped };
    }
    const labels = gutterLabels(infos, options.timeFormat, options.language);
    const fontSize = Math.max(8, Math.round(Number(terminal.options.fontSize ?? 14) * 0.85 * 10) / 10);
    const family = String(terminal.options.fontFamily ?? "monospace");
    const offset = screen ? screen.getBoundingClientRect().top - gutter.getBoundingClientRect().top : 0;
    const color = gutterColor();
    const key = `${JSON.stringify(labels)}#${height}#${fontSize}#${family}#${offset}#${color}#${options.theme.background}`;
    if (key === lastGutterKey) return;
    lastGutterKey = key;
    gutter.style.fontFamily = family; gutter.style.fontSize = `${fontSize}px`;
    gutter.style.background = options.theme.background; gutter.style.color = color;
    gutter.style.paddingTop = `${Math.max(0, offset)}px`;
    while (rowEls.length < rows) { const el = document.createElement("div"); el.className = "line-time-row"; gutter.appendChild(el); rowEls.push(el); }
    while (rowEls.length > rows) rowEls.pop()?.remove();
    rowEls.forEach((el, r) => {
      el.style.height = `${height}px`; el.style.lineHeight = `${height}px`;
      if (el.textContent !== labels[r]) el.textContent = labels[r];
    });
  };

  const subscriptions: IDisposable[] = [
    // Full reset (RIS, ESC c) replaces the buffers but keeps our markers, also inside the alternate screen.
    // Returning false lets xterm run its own reset afterwards.
    terminal.parser.registerEscHandler({ final: "c" }, () => { clearAll(); lastGutterKey = ""; schedule(); return false; }),
    terminal.onWriteParsed(schedule),
    terminal.onScroll(() => { highlightVisible(); renderGutter(); }),
    terminal.onRender(() => { renderGutter(); schedule(); }),
    terminal.onResize(schedule),
    // Decorations of the normal buffer would be drawn over the alternate screen: remove them while it is active.
    terminal.buffer.onBufferChange(buffer => {
      if (buffer.type === "alternate") { inAlternate = true; disposeAllDecos(); }
      else {
        // The normal buffer was activated without us having been in the alternate screen: terminal reset (new buffers, old markers stay).
        const wasAlternate = inAlternate;
        inAlternate = false;
        const last = entries[entries.length - 1];
        if (last && (!wasAlternate || last.marker.line > buffer.baseY + buffer.cursorY || last.marker.line >= buffer.length)) clearAll();
      }
      lastGutterKey = "";
      schedule();
    }),
  ];

  const updateGutterWidth = () => { gutter.style.width = `${lineTimeWidth(options.timeFormat, options.language)}ch`; };
  const apply = (next: LineMarkOptions) => {
    const previous = options;
    options = next;
    if (previous.timeFormat !== next.timeFormat || previous.language !== next.language) updateGutterWidth();
    colors = promptColors(next.theme);
    if (previous.timestamps !== next.timestamps) markCursorLine = next.timestamps;
    if (!tracking()) { clearAll(); renderGutter(); return; }
    if (previous.theme !== next.theme || previous.highlight !== next.highlight) disposeAllDecos();
    if (!next.highlight) entries.forEach(entry => { entry.ranges = undefined; entry.text = undefined; });
    lastGutterKey = "";
    schedule();
  };
  updateGutterWidth();
  schedule();

  return {
    update: apply,
    dispose() {
      disposed = true;
      if (scanFrame !== undefined) cancelAnimationFrame(scanFrame);
      subscriptions.forEach(s => s.dispose());
      clearAll();
      gutter.replaceChildren(); rowEls.length = 0;
    },
  };
}
