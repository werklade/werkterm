import { defaultTuxTuning } from "./tuning";
import { describe, expect, it } from "vitest";
import { isRaster, editRows, sprites } from "./sprites";
import { retroDesignNames, retroIdForDesign, retroLooks, type RetroId } from "./retroSprites";
import { Grid, retroStage, stageNeeds, lastTextRow, type RetroInput } from "./retroGrid";
import { createRetroSim } from "./retroSim";
import { girderRight } from "./retroDraw";
import { LemmingeSim } from "./lemminge";
import { GeruestSim } from "./geruest";
import { HuepferSim } from "./huepfer";

function seeded(seed: number) { let s = seed; return () => { s = (s * 1664525 + 1013904223) % 4294967296; return s / 4294967296; }; }
const input = (lines: string[], extra: Partial<RetroInput> = {}): RetroInput => ({ lines, rows: 16, cols: 80, cellWidth: 9, cellHeight: 20, pixel: 2, ...extra });

describe("sprite format", () => {
  it("keeps the existing Tux sprites on 16 x 16", () => {
    for (const rows of Object.values(sprites)) expect(isRaster(rows, 16, 16)).toBe(true);
  });
  it("edits rows and rejects edits outside the raster", () => {
    expect(editRows(["abcd", "efgh"], [[1, 1, "X Z"]])).toEqual(["abcd", "eXgZ"]);
    expect(() => editRows(["ab"], [[0, 1, "xy"]])).toThrow(RangeError);
  });
  it("gives every retro design 16 x 16 Tux frames and rectangular props with their own palette", () => {
    for (const look of Object.values(retroLooks)) {
      for (const [name, rows] of Object.entries(look.tux)) expect(isRaster(rows, 16, 16), name).toBe(true);
      for (const [name, frames] of Object.entries(look.props)) for (const prop of frames) {
        expect(isRaster(prop.rows), name).toBe(true);
        for (const ch of prop.rows.join("")) if (ch !== ".") expect(prop.palette[ch], `${name}: colour ${ch}`).toBeDefined();
      }
      for (const rows of Object.values(look.tux)) for (const ch of rows.join("")) if (ch !== ".") expect(look.palette[ch], `Tux colour ${ch}`).toBeDefined();
    }
  });
  it("uses a fixed body colour per design and maps design names to ids", () => {
    expect(new Set(Object.values(retroLooks).map(look => look.palette.k)).size).toBe(3);
    for (const id of Object.keys(retroLooks) as RetroId[]) { expect(retroIdForDesign(retroDesignNames[id])).toBe(id); expect(retroLooks[id].palette["-"]).toBe(retroLooks[id].palette.k); }
    expect(retroIdForDesign("Werklade Dunkel")).toBeNull();
  });
  it("brings every frame and prop the three behaviours draw", () => {
    const need: Record<RetroId, { tux: string[]; props: string[] }> = {
      lemminge: { tux: ["stand", "sideA", "sideB", "stopA", "stopB", "hang", "buildA", "buildB", "digA", "digB", "squash", "plopp", "tunA", "tunB", "shrug", "climbA", "climbB"], props: ["badge", "badgeClimb", "earth", "steel", "hatchClosed", "hatchOpen", "canopy", "step", "door"] },
      geruest: { tux: ["stand", "sideA", "sideB", "climbA", "climbB", "jumpG", "cheer", "hit"], props: ["robot", "barrel", "flag"] },
      huepfer: { tux: ["stand", "sideA", "sideB", "jump", "eatA", "eatB", "crouch", "slam", "fallA", "fallB", "soar"], props: ["block", "brick", "brickTile", "coin", "fish", "star", "feather"] },
    };
    for (const id of Object.keys(need) as RetroId[]) {
      for (const name of need[id].tux) expect(retroLooks[id].tux[name], `${id}.${name}`).toBeDefined();
      for (const name of need[id].props) expect(retroLooks[id].props[name]?.length, `${id}.${name}`).toBeGreaterThan(0);
    }
    expect(retroLooks.lemminge.props.door).toHaveLength(3);
    expect(retroLooks.geruest.props.robot).toHaveLength(4);
    for (const robot of retroLooks.geruest.props.robot) expect(isRaster(robot.rows, 24, 24)).toBe(true);
    expect(retroLooks.huepfer.props.coin).toHaveLength(3);
  });
  it("has cell tiles: soil and steel 8 x 8, a dedicated brick tile 9 x 16 without transparent pixels, badges 7 x 5", () => {
    for (const name of ["earth", "steel"]) expect(isRaster(retroLooks.lemminge.props[name][0].rows, 8, 8), name).toBe(true);
    for (const name of ["badge", "badgeClimb"]) expect(isRaster(retroLooks.lemminge.props[name][0].rows, 7, 5), name).toBe(true);
    const brick = retroLooks.huepfer.props.brickTile[0].rows;
    expect(isRaster(brick, 9, 16)).toBe(true);
    expect(brick.join("")).not.toContain(".");
  });
});

describe("text grid", () => {
  it("bridges gaps of up to two spaces and treats wider gaps as holes", () => {
    const grid = new Grid(["ab  cd", "ab   cd", "  ab  "], 3, 8, 9, 20, 2);
    expect(grid.solid(0, 2)).toBe(true); expect(grid.solid(0, 3)).toBe(true); expect(grid.bridged(0, 2)).toBe(true);
    expect(grid.solid(1, 2)).toBe(false); expect(grid.solid(1, 3)).toBe(false); expect(grid.solid(1, 4)).toBe(false);
    expect(grid.solid(2, 0)).toBe(false); expect(grid.solid(2, 5)).toBe(false);
  });
  it("destroys cells as an overlay and restores them", () => {
    const grid = new Grid(["abc"], 2, 4, 9, 20, 0);
    expect(grid.destroy(0, 1)).toBe(true); expect(grid.destroy(0, 1)).toBe(false); expect(grid.destroy(1, 1)).toBe(false);
    expect(grid.hasChar(0, 1)).toBe(false); expect(grid.hasText(0, 1)).toBe(true); expect(grid.solid(0, 1)).toBe(false);
    grid.restore();
    expect(grid.hasChar(0, 1)).toBe(true); expect(grid.solid(0, 1)).toBe(true);
  });
  it("knows floor rows by parity from the bottom and keeps the rows in between as text without floor", () => {
    const lines = Array.from({ length: 10 }, () => "ab cd");
    const grid = new Grid(lines, 10, 8, 9, 20, 2, { bottom: 9 });
    for (let r = 0; r < 10; r++) {
      const floor = r >= 1 && (9 - r) % 2 === 0;
      expect(grid.floorRow(r), `row ${r}`).toBe(floor);
      expect(grid.solid(r, 0), `row ${r}`).toBe(floor); expect(grid.solid(r, 2), `row ${r}`).toBe(floor);
      expect(grid.hasText(r, 0)).toBe(true);
    }
    expect(new Grid(lines, 10, 8, 9, 20, 2).floorRow(4)).toBe(true);
  });
  it("marks digit words and paths as steel on floor rows only", () => {
    const line = "abc 4096 1.2M 09:12 x/y 12ab";
    const grid = new Grid([line, line, line], 3, 40, 9, 20, 2, { bottom: 2, steel: true });
    const steelCols = (r: number) => Array.from({ length: 40 }, (_, c) => c).filter(c => grid.isSteel(r, c));
    expect(steelCols(2)).toEqual([4, 5, 6, 7, 9, 10, 11, 12, 14, 15, 16, 17, 18, 20, 21, 22]);
    expect(steelCols(1)).toEqual([]); expect(steelCols(0)).toEqual([]);
    expect(new Grid([line], 1, 40, 9, 20, 2, { bottom: 0 }).steelCount).toBe(0);
  });
  it("reads text ranges and rows", () => {
    const grid = new Grid(["", "  ab ", "", "x"], 4, 6, 9, 20, 0);
    expect(grid.range(1)).toEqual([2, 3]); expect(grid.range(0)).toBeNull(); expect(grid.textRows()).toEqual([1, 3]);
    expect(lastTextRow(["a", "", "b  ", "   "])).toBe(2);
  });
});

describe("stage", () => {
  it("puts the ground below the last text but not above the minimum height", () => {
    const stage = retroStage("lemminge", input(["$ ls", "x", ...Array(14).fill("")]))!;
    expect(stage.groundRow).toBe(Math.ceil(stageNeeds.lemminge.gy / 20));
    expect(retroStage("huepfer", input(Array(16).fill("text")))!.groundRow).toBe(15);
  });
  it("refuses terminals that are too small", () => {
    expect(retroStage("huepfer", input([], { rows: 5 }))).toBeNull();
    expect(retroStage("huepfer", input([], { cols: 30 }))).toBeNull();
    expect(retroStage("lemminge", input([], { cellHeight: 0 }))).toBeNull();
  });
  it("builds the simulation of the design, or nothing for Retro Gerüst with fewer than two text rows", () => {
    const lines = Array.from({ length: 16 }, (_, i) => (i > 2 && i < 9 ? "text ".repeat(12) : ""));
    expect(createRetroSim("lemminge", input(lines), seeded(1))!.sim).toBeInstanceOf(LemmingeSim);
    expect(createRetroSim("geruest", input(lines), seeded(1))!.sim).toBeInstanceOf(GeruestSim);
    expect(createRetroSim("huepfer", input(lines), seeded(1))!.sim).toBeInstanceOf(HuepferSim);
    expect(createRetroSim("geruest", input(["", "one row only"]), seeded(1))).toBeNull();
  });
  it("never shows more Tuxes than the simulation's limit, which the low performance mode lowers (#90)", () => {
    const lines = Array.from({ length: 16 }, (_, i) => (i > 2 && i < 9 ? "text ".repeat(12) : ""));
    for (const id of ["lemminge", "huepfer", "geruest"] as RetroId[]) {
      const sim = createRetroSim(id, input(lines), seeded(3))!.sim;
      sim.maxTuxes = 2;
      let most = 0;
      for (let i = 0; i < 30 * 120; i++) { sim.update(1 / 30); most = Math.max(most, sim.tuxes.length); }
      expect(most, id).toBeLessThanOrEqual(2);
      expect(most, id).toBeGreaterThan(0);
    }
  });
  it("gives Retro Lemminge and Retro Hüpfer floors on every 2nd row from the ground, Retro Gerüst on every row", () => {
    const lines = Array.from({ length: 16 }, (_, i) => (i > 2 && i < 13 ? "text ".repeat(14) : ""));
    for (const id of ["lemminge", "huepfer"] as RetroId[]) {
      const made = createRetroSim(id, input(lines), seeded(1))!;
      expect(made.stage.groundRow).toBe(13);
      for (let r = 3; r < 13; r++) expect(made.sim.grid.solid(r, 0), `${id} row ${r}`).toBe((13 - r) % 2 === 0);
    }
    expect(createRetroSim("lemminge", input(["", "", "", "abc 4096", ""]), seeded(1))!.sim.grid.steelCount).toBe(0);
    const geruest = createRetroSim("geruest", input(lines), seeded(1))!.sim;
    for (let r = 3; r < 13; r++) expect(geruest.grid.solid(r, 0)).toBe(true);
  });
  it("runs a Retro Gerüst girder of a full text line on to the right edge, also with virtual columns (#105)", () => {
    // 64 text columns plus 2 virtual ones; the full-width line ends in the last real column.
    const lines = Array.from({ length: 16 }, (_, i) => (i === 5 || i === 9 ? "x".repeat(64) : i === 7 ? "x".repeat(20) : "").padEnd(66));
    const sim = createRetroSim("geruest", input(lines, { cols: 66 }), seeded(1))!.sim as GeruestSim;
    const edge = 66 * sim.grid.cw + 5;
    const full = sim.girders.find(g => g.r === 9)!, short = sim.girders.find(g => g.r === 7);
    expect(girderRight(full, 64, edge)).toBe(edge);
    if (short) expect(girderRight(short, 64, edge)).toBe(short.x2);
  });
  it.each([1, .5])("ends every design within a second after activity (exit phase), with no Tux left, at speed %s", speed => {
    const lines = Array.from({ length: 16 }, (_, i) => (i > 2 && i < 13 ? "text ".repeat(14) : ""));
    for (const id of ["lemminge", "geruest", "huepfer"] as RetroId[]) {
      const { sim } = createRetroSim(id, input(lines), seeded(3), undefined, { ...defaultTuxTuning, speed })!;
      for (let i = 0; i < 30 * 3; i++) sim.update(1 / 30);
      expect(sim.tuxes.length, id).toBeGreaterThan(0);
      sim.exit(); sim.exit();
      expect(sim.exiting).toBe(true); expect(sim.closing).toBe(true);
      let time = 0;
      while (!sim.done && time < 2) { sim.update(1 / 60); time += 1 / 60; }
      expect(sim.done, id).toBe(true); expect(time, id).toBeLessThan(1); expect(sim.tuxes, id).toHaveLength(0);
    }
  });
  it("makes every design's Tuxes leave on their own after the idle limit", () => {
    const lines = Array.from({ length: 16 }, (_, i) => (i > 2 && i < 13 ? "text ".repeat(14) : ""));
    for (const id of ["lemminge", "geruest", "huepfer"] as RetroId[]) {
      const { sim } = createRetroSim(id, input(lines), seeded(5), 5)!;
      expect(sim.closing).toBe(false);
      for (let i = 0; i < 30 * 90 && !sim.done; i++) sim.update(1 / 30);
      expect(sim.closing, id).toBe(true); expect(sim.done, id).toBe(true);
    }
  });
});

it.each(["lemminge", "huepfer", "geruest"] as const)("%s advances at double speed like two normal updates", id => {
  const stageInput = input(["", "", "x".repeat(80), "", "x".repeat(80), "", "x".repeat(80), "", "x".repeat(80)]);
  const normal = createRetroSim(id, stageInput, seeded(1))!.sim;
  const fast = createRetroSim(id, stageInput, seeded(1), undefined, { ...defaultTuxTuning, speed: 2 })!.sim;
  for (let i = 0; i < 80; i++) {
    fast.update(.08);
    normal.update(.08);
    normal.update(.08);
  }
  expect(fast.time).toBeCloseTo(12.8);
  expect(fast.tuxes.length).toBeGreaterThan(0);
  expect(fast.tuxes).toEqual(normal.tuxes);
});
