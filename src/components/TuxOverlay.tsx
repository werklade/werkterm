import { defaultTuxTuning, type TuxTuning } from "../lib/tux/tuning";
import { useEffect, useRef } from "react";
import type { Terminal } from "@xterm/xterm";
import { createTux, TUX_COLORS, MARGIN, DIG_TIME, digSpan, IdleClock, LEAVE, platformsFromLines, stepTux, type Hole } from "../lib/tux/simulation";
import { helmet, palette, sprites } from "../lib/tux/sprites";
import { retroIdForDesign } from "../lib/tux/retroSprites";
import { createRetroSim, type RetroSim } from "../lib/tux/retroSim";
import { drawRetroCover, drawRetroScene, retroCoverKey } from "../lib/tux/retroDraw";
import { clearDamage, DamageTracker, trackedContext, type Rect } from "../lib/tux/damage";
import type { RetroStage } from "../lib/tux/retroGrid";
import { uiScaleEvent } from "../lib/uiScale";

/** Only whole cells extend the simulation. The canvas also covers the fractional remainder. */
export function sceneColumns(gridWidth: number, cols: number, availableWidth: number) {
  if (gridWidth <= 0 || cols <= 0) return { cols: 0, width: 0 };
  const width = Math.max(gridWidth, availableWidth);
  return { cols: cols + Math.floor((width - gridWidth) / (gridWidth / cols)), width };
}

export const tuxTestEvent = "werkterm:tux-test";
/**
 * Retro designs leave in their own way on activity (pop, leap, beam out); the overlay never stays longer than
 * EXIT_MAX after the first activity. Activity within EXIT_GRACE belongs to the same keystroke (keydown, input, echo);
 * later activity, resizing (element or columns/rows), a hidden tab or unmounting end the exit at once.
 */
const EXIT_GRACE = 250, EXIT_MAX = 1000;
/** Frames per second and the most Tuxes per performance mode; without a graphics card the load grows with every frame (#90). */
export const TUX_PERFORMANCE = { normal: { fps: 30, maxTuxes: 8 }, low: { fps: 5, maxTuxes: 2 } } as const;
export function TuxOverlay({ terminal, enabled, minutes, count, visible, active, design, tuning = defaultTuxTuning, performanceMode = "normal" }: { terminal: Terminal | null; enabled: boolean; minutes: number; count: number; tuning?: TuxTuning; performanceMode?: keyof typeof TUX_PERFORMANCE; visible: boolean; active: boolean; design: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  // Retro designs: the text cover sits on its own layer below and is only repainted when it changes (#90).
  const backdrop = useRef<HTMLCanvasElement>(null);
  // Only the retro id restarts the overlay; switching between other designs keeps running tuxes.
  const { speed, fall, dig } = tuning;
  const retro = retroIdForDesign(design);
  useEffect(() => {
    const target = terminal?.element;
    const surface = canvas.current, under = backdrop.current;
    if (!terminal || !target || !surface || !under) return;
    const context = surface.getContext("2d"), coverContext = under.getContext("2d");
    if (!context || !coverContext) return;
    // Retro scenes redraw only what moved: the areas of the previous frame are cleared, the rest stays (#90).
    const tracker = new DamageTracker(), tracked = trackedContext(context, tracker);
    let damage: Rect[] | null = null, coverKey = "";
    const tuning = { speed, fall, dig };
    const mode = TUX_PERFORMANCE[performanceMode] ?? TUX_PERFORMANCE.normal;
    const clock = new IdleClock(performance.now());
    const motion = matchMedia("(prefers-reduced-motion: reduce)");
    let timer: ReturnType<typeof setTimeout> | undefined;
    let startTimer: ReturnType<typeof setTimeout> | undefined;
    let exitSince = 0;
    // Hard stop for the exit phase that does not depend on requestAnimationFrame (throttled or dead draw loop).
    let exitTimer: ReturnType<typeof setTimeout> | undefined;
    let frame = 0;
    let running = false;
    let last = 0, due = 0;
    let tuxes = [createTux(0)];
    // Retro designs bring their own behaviour (lemminge.ts, geruest.ts, huepfer.ts); the normal simulation below is not used for them.
    const randomColor = () => TUX_COLORS[Math.floor(Math.random() * TUX_COLORS.length)];
    let retroSim: RetroSim | null = null, stage: RetroStage | null = null;
    const pixelSize = () => Math.max(1, Math.floor(cellHeight * 2 / 16));
    let platforms = platformsFromLines([]);
    let holes: Hole[] = [];
    let lines: string[] = [];
    let sceneCols = 0, width = 0, height = 0, cellWidth = 0, cellHeight = 0;
    const available = () => visible && document.visibilityState === "visible" && target.getClientRects().length > 0 && target.clientWidth > 0 && target.clientHeight > 0;
    const clear = () => { running = false; retroSim = null; stage = null; exitSince = 0; cancelAnimationFrame(frame); clearTimeout(timer); clearTimeout(exitTimer); clearDamage(context, null, surface.width, surface.height); clearDamage(coverContext, null, under.width, under.height); damage = null; coverKey = ""; };
    const draw = (now: number) => {
      if (!running || !available()) { clear(); return; }
      // Frames are due on a fixed grid of 1/fps; 3 ms slack, so at 60 Hz two display frames (33.3 ms) count as one
      // 30-fps frame and not three. The grid advances by whole intervals, so the slack does not add up.
      const interval = 1000 / mode.fps;
      if (now < due - 3) { frame = requestAnimationFrame(draw); return; }
      due = Math.max(due + interval, now - interval / 2);
      // Long pauses are cut to two frames. Slow frame rates move the scene in several short steps, so the Tuxes keep
      // their speed; a single step stays within the 0.1 s the simulations accept.
      const elapsed = Math.min((now - last) / 1000, Math.max(.1, 2 * interval / 1000)); last = now;
      const steps = Math.max(1, Math.ceil(elapsed / .1)), dt = elapsed / steps;
      const ground = terminal.options.theme?.background ?? "#000000";
      if (retroSim && stage) {
        // Retro design: its own simulation draws everything; it ends by itself after the idle limit or the exit on activity.
        for (let step = 0; step < steps && !retroSim.done; step++) retroSim.update(dt);
        const key = retroCoverKey(retroSim, ground);
        if (key !== coverKey) {
          coverKey = key;
          clearDamage(coverContext, null, under.width, under.height);
          coverContext.save(); coverContext.scale(stage.scale, stage.scale); drawRetroCover(coverContext, retroSim, ground); coverContext.restore();
        }
        clearDamage(context, damage, surface.width, surface.height);
        tracked.save(); tracked.scale(stage.scale, stage.scale); drawRetroScene(tracked, retroSim, width / stage.scale, terminal.cols); tracked.restore();
        damage = tracker.take();
        if (retroSim.done || (exitSince > 0 && now - exitSince > EXIT_MAX)) clear(); else frame = requestAnimationFrame(draw);
        return;
      }
      context.clearRect(0, 0, width, height);
      // Dug holes hide the text beneath them with ragged, dirt-lined edges.
      const hole = (h: Hole, depth: number) => {
        const left = Math.max(0, h.start) * cellWidth, right = h.end >= sceneCols ? width : h.end * cellWidth, top = h.row * cellHeight;
        if (right <= left) return;
        context.fillStyle = ground; context.fillRect(left, top, right - left, cellHeight * depth);
        context.fillStyle = "#7a5a36";
        for (let px = left; px < right; px += 3) {
          const bite = ((Math.floor(px) * 7 + h.row * 13) % 5) / 5;
          context.fillRect(px, top + cellHeight * depth - 2 - bite * 2, 2, 2);
          if (bite > .5) context.fillRect(px, top, 2, 2);
        }
        context.fillRect(left, top, 2, cellHeight * depth); context.fillRect(right - 2, top, 2, cellHeight * depth);
      };
      holes.forEach(h => hole(h, 1));
      for (let i = 0; i < tuxes.length; i++) {
        const tux = tuxes[i];
        if (motion.matches) { tux.x = sceneCols / 2; tux.y = terminal.rows; tux.state = "walk"; }
        else for (let step = 0; step < steps; step++) stepTux(tux, dt, platforms, terminal.rows, Math.random, holes, sceneCols, tuning);
        if (tux.wait > 0) continue;
        const pixel = pixelSize();
        const size = pixel * 16;
        const digProgress = tux.state === "dig" ? Math.min(1, tux.age / DIG_TIME) : 0;
        // Sink in steps, one per scoop, with a small wobble while digging.
        const scoop = Math.floor(tux.age * 6) % 4;
        const sink = Math.min(1, Math.floor(digProgress * 5) / 5 + (scoop === 1 ? .06 : 0));
        const hammering = tux.state === "dig" && tux.tool === "jackhammer";
        // The jackhammer shakes Tux quickly; the shovel only rocks him with each scoop.
        const wobble = tux.state !== "dig" ? 0 : hammering ? (Math.floor(now / 45) % 2 ? 1 : -1) * Math.max(1, cellWidth / 10) : (scoop === 1 ? 1 : scoop === 3 ? -1 : 0) * Math.max(1, cellWidth / 8);
        const x = tux.x * cellWidth + wobble, y = (tux.y + (tux.state === "dig" ? sink : 0)) * cellHeight + (hammering && Math.floor(now / 60) % 2 ? Math.max(1, cellHeight / 16) : 0);
        const sprite = motion.matches ? (Math.floor(now / 180) % 24 === 0 ? sprites.blink : sprites.stand) : tux.sliding ? sprites.slide : tux.state === "fall" ? (tux.vy > 2 ? (Math.floor(now / 90) % 2 ? sprites.flapUp : sprites.flapDown) : sprites.fall) : tux.state === "dig" ? (hammering ? sprites.stand : (tux.age % .75) / .75 < .35 ? sprites.digDown : sprites.digUp) : tux.state === "exit" && tux.leave >= 0 && tux.leave <= LEAVE.wave ? (Math.floor(tux.leave * 5) % 2 ? sprites.wave : sprites.stand) : tux.state === "walk" || tux.state === "exit" ? (Math.floor(tux.age * (tux.state === "exit" ? 12 : 7)) % 2 ? sprites.sideA : sprites.sideB) : sprites.wave;
        const hidden = tux.state === "gone" || (tux.state === "exit" && tux.leave > LEAVE.wave + LEAVE.slip);
        if (tux.state === "dig") hole(digSpan(tux), sink);
        const corner = () => {
          if (tux.state !== "exit" || tux.leave < 0) return;
          const edge = tux.direction > 0 ? width : 0;
          const full = size * 1.3, t = tux.leave;
          // The corner opens slowly while Tux waves, stays open while he slips behind it, then closes.
          const flap = t < LEAVE.wave ? full * (t / LEAVE.wave) : t < LEAVE.wave + LEAVE.slip ? full : full * Math.max(0, 1 - (t - LEAVE.wave - LEAVE.slip) / LEAVE.close);
          if (flap <= 0) return;
          context.fillStyle = "#243746"; context.beginPath(); context.moveTo(edge, height); context.lineTo(edge - tux.direction * flap, height); context.lineTo(edge, height - flap); context.closePath(); context.fill();
          context.strokeStyle = "#8baab6"; context.stroke();
        };
        const waving = tux.state === "exit" && tux.leave >= 0 && tux.leave <= LEAVE.wave;
        if (waving) corner();
        if (!hidden) {
        context.save(); context.translate(x, y - size);
        context.scale(tux.direction, 1);
        const paint = (rows: string[]) => rows.forEach((row, sy) => [...row].forEach((color, sx) => { if (palette[color]) { context.fillStyle = color === "k" || color === "-" ? tux.color : palette[color]; context.fillRect((sx - 8) * pixel, sy * pixel, pixel, pixel); } }));
        paint(sprite);
        if (tux.state === "dig") {
          paint(helmet);
          // Tools in sprite space (facing right, mirrored by the transform): origin = sprite centre, y down from the top.
          if (hammering) {
            // Front view: the jackhammer stands in front of the belly.
            const jx = -1.5 * pixel, chisel = Math.floor(now / 45) % 2 ? 0 : pixel;
            context.fillStyle = "#59636b"; context.fillRect(jx - pixel, 6 * pixel, 5 * pixel, pixel);
            context.fillStyle = "#9aa5ad"; context.fillRect(jx, 7 * pixel, 3 * pixel, 7 * pixel);
            context.fillStyle = "#d94f2a"; context.fillRect(jx, 9 * pixel, 3 * pixel, pixel);
            context.fillStyle = "#cfd6db"; context.fillRect(jx + pixel, 14 * pixel, pixel, 2 * pixel + chisel);
          } else {
            // Front view, sideways shovelling: stab into the ground in front, then swing the
            // loaded blade out to one side; the side alternates with every stroke.
            const stroke = .75, t = (tux.age % stroke) / stroke, side = Math.floor(tux.age / stroke) % 2 ? 1 : -1;
            const ease = (v: number) => 1 - (1 - v) * (1 - v);
            const angle = t < .35 ? side * -1.9 * (1 - ease(t / .35)) : side * 1.9 * ease((t - .35) / .65);
            const push = t < .35 ? Math.round(ease(t / .35)) * pixel : 0;
            const gx = 0, gy = 9 * pixel + push, dx = Math.sin(angle), dy = Math.cos(angle);
            context.fillStyle = "#8a5a2b";
            for (let i = 0; i <= 7; i++) context.fillRect(gx + dx * i * pixel - pixel / 2, gy + dy * i * pixel - pixel / 2, pixel, pixel);
            const bx = gx + dx * 8.5 * pixel, by = gy + dy * 8.5 * pixel;
            context.save(); context.translate(bx, by); context.rotate(-angle);
            context.fillStyle = "#9aa5ad"; context.fillRect(-1.5 * pixel, -pixel, 3 * pixel, 3 * pixel);
            if (t >= .35 && t < .9) { context.fillStyle = "#7a5a36"; context.fillRect(-pixel, -2 * pixel, 2 * pixel, pixel); }
            context.restore();
          }
        }
        context.restore();
        }
        if (tux.state === "dig") {
          // Dirt and letters from the dug line fly off in arcs to both sides.
          const span = digSpan(tux), text = lines[tux.floor] ?? "", unit = cellHeight / 16, groundY = tux.floor * cellHeight;
          const letters = text.slice(Math.max(0, span.start), Math.max(0, span.end)).replace(/\s/g, "");
          context.font = `bold ${Math.round(cellHeight * .8)}px monospace`; context.textAlign = "center"; context.textBaseline = "middle";
          for (let p = 0; p < 14; p++) {
            const phase = (tux.age * 1.6 + p / 14) % 1;
            if (tux.age < p / 14 / 1.6) continue;
            const side = p % 2 ? 1 : -1, speed = 22 + (p * 37) % 26, lift = 46 + (p * 53) % 34;
            const px = x + side * speed * phase * unit * 3, py = groundY - lift * phase * unit * 2 + 120 * phase * phase * unit * 2;
            if (p % 3 === 0 && letters) {
              context.save(); context.translate(px, py); context.rotate(side * phase * 6);
              context.globalAlpha = 1 - phase * .6; context.fillStyle = "#d8dee9";
              context.fillText(letters[(p + Math.floor(tux.age * 3)) % letters.length], 0, 0); context.restore();
            } else {
              context.fillStyle = ["#c4a67d", "#8a6b45", "#6b4f2e"][p % 3]; context.globalAlpha = 1 - phase * .5;
              const bit = Math.max(2, Math.round(unit * (2 + (p % 2))));
              context.fillRect(px, py, bit, bit); context.globalAlpha = 1;
            }
          }
          context.globalAlpha = 1;
          if (digProgress > .75) {
            // Dust puffs at the rim as the hole breaks through.
            const puff = (digProgress - .75) / .25;
            context.fillStyle = `rgba(196,166,125,${.45 * (1 - puff)})`;
            for (const edge of [span.start, span.end]) { context.beginPath(); context.arc(edge * cellWidth, groundY + cellHeight * .5, cellHeight * (.3 + puff * .9), 0, Math.PI * 2); context.fill(); }
          }
        }
        if (!waving) corner();
        if (tux.state === "gone") {
          tuxes[i] = createTux(MARGIN + Math.random() * Math.max(0, sceneCols - 2 * MARGIN), Math.random() < .5 ? -1 : 1, 1 + Math.random() * 4, randomColor());
        }
      }
      // Reduced motion needs only occasional blink updates, no continuous RAF loop.
      if (motion.matches) timer = setTimeout(() => { frame = requestAnimationFrame(draw); }, 180);
      else frame = requestAnimationFrame(draw);
    };
    const start = () => {
      // A manual test run must not be restarted by the pending idle timer.
      clearTimeout(startTimer); clear(); if (!available()) return;
      const screen = target.querySelector<HTMLElement>(".xterm-screen") ?? target;
      const gridWidth = screen.clientWidth;
      height = screen.clientHeight;
      if (!gridWidth || !height || terminal.cols <= 0 || terminal.rows <= 0) return;
      // Position relative to the layers' own container: offsetLeft would be relative to .xterm and miss the
      // line-timestamp column left of the terminal (#90).
      const host = surface.parentElement, box = screen.getBoundingClientRect?.(), hostBox = host?.getBoundingClientRect?.();
      const availableWidth = box ? target.getBoundingClientRect().right - box.left : gridWidth;
      ({ cols: sceneCols, width } = sceneColumns(gridWidth, terminal.cols, availableWidth));
      const left = box && hostBox ? box.left - hostBox.left - (host?.clientLeft ?? 0) : screen.offsetLeft;
      const top = box && hostBox ? box.top - hostBox.top - (host?.clientTop ?? 0) : screen.offsetTop;
      for (const layer of [under, surface]) {
        layer.style.left = `${left}px`; layer.style.top = `${top}px`;
        layer.style.width = `${width}px`; layer.style.height = `${height}px`;
      }
      const ratio = window.devicePixelRatio || 1;
      surface.width = under.width = Math.round(width * ratio); surface.height = under.height = Math.round(height * ratio);
      context.setTransform(ratio, 0, 0, ratio, 0, 0); context.imageSmoothingEnabled = false;
      coverContext.setTransform(ratio, 0, 0, ratio, 0, 0); coverContext.imageSmoothingEnabled = false;
      damage = null; coverKey = "";
      cellWidth = gridWidth / terminal.cols; cellHeight = height / terminal.rows;
      lines = Array.from({ length: terminal.rows }, (_, row) => terminal.buffer.active.getLine(terminal.buffer.active.viewportY + row)?.translateToString(false) ?? "");
      platforms = platformsFromLines(lines);
      holes = [];
      if (retro) {
        // Reduced motion: nothing runs. A terminal that is too small (or Retro Gerüst with fewer than two text rows) shows nothing either.
        if (motion.matches) return;
        const made = createRetroSim(retro, { lines: lines.map(line => line.padEnd(sceneCols)), rows: terminal.rows, cols: sceneCols, cellWidth, cellHeight, pixel: pixelSize() }, Math.random, undefined, tuning);
        if (!made) return;
        retroSim = made.sim; stage = made.stage;
        retroSim.maxTuxes = Math.min(retroSim.maxTuxes, mode.maxTuxes);
      } else tuxes = Array.from({ length: motion.matches ? 1 : Math.min(count, mode.maxTuxes) }, (_, index) => createTux(MARGIN + Math.random() * Math.max(0, sceneCols - 2 * MARGIN), Math.random() < .5 ? -1 : 1, index * (.6 + Math.random() * 1.2), index === 0 ? TUX_COLORS[0] : randomColor()));
      running = true; last = due = performance.now(); frame = requestAnimationFrame(draw);
    };
    const schedule = () => { clearTimeout(startTimer); if (enabled && available()) startTimer = setTimeout(start, clock.remaining(performance.now(), minutes * 60000)); };
    // Activity: a running retro scene starts its short exit (input keeps flowing to the terminal); anything else clears at once.
    const activity = () => {
      const now = performance.now();
      clock.activity(now);
      if (running && retroSim && !exitSince) { retroSim.exit(); due = 0 /* Show the exit at once, also at 5 frames per second. */; exitSince = now; exitTimer = setTimeout(clear, EXIT_MAX); }
      else if (!exitSince || now - exitSince > EXIT_GRACE) clear();
      schedule();
    };
    // Size, visibility or motion setting changed: the scene no longer matches the screen, so it ends at once.
    const reset = () => { clear(); clock.activity(performance.now()); schedule(); };
    const test = () => { if (active) start(); };
    const events = ["tux-activity", "keydown", "pointerdown", "paste", "input", "wheel"];
    events.forEach(event => target.addEventListener(event, activity, true));
    const input = terminal.onData(activity);
    const output = terminal.onWriteParsed(activity);
    const scroll = terminal.onScroll(activity);
    const resize = new ResizeObserver(reset); resize.observe(target);
    // The scene is measured on .xterm-screen, which can change size on its own (font metrics after a font load).
    const screenElement = target.querySelector<HTMLElement>(".xterm-screen"); if (screenElement) resize.observe(screenElement);
    // Columns or rows can change without the element changing size (font size, a late fit): the scene was measured
    // for the old grid (e.g. the door of Retro Lemminge), so it ends and the next start measures again (#91).
    const grid = terminal.onResize(reset);
    document.addEventListener("visibilitychange", reset);
    window.addEventListener(tuxTestEvent, test);
    // Interface size (and with it the device pixel ratio) changed: measure again on the next start.
    window.addEventListener(uiScaleEvent, reset);
    motion.addEventListener("change", reset);
    schedule();
    return () => { clear(); clearTimeout(startTimer); input.dispose(); output.dispose(); scroll.dispose(); grid.dispose(); resize.disconnect(); events.forEach(event => target.removeEventListener(event, activity, true)); document.removeEventListener("visibilitychange", reset); window.removeEventListener(tuxTestEvent, test); window.removeEventListener(uiScaleEvent, reset); motion.removeEventListener("change", reset); };
  }, [terminal, enabled, minutes, count, visible, active, retro, performanceMode, speed, fall, dig]);
  return <>
    <canvas ref={backdrop} aria-hidden="true" style={{ position: "absolute", pointerEvents: "none", zIndex: 3 }} />
    <canvas ref={canvas} aria-hidden="true" style={{ position: "absolute", pointerEvents: "none", zIndex: 3 }} />
  </>;
}
