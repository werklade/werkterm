import { expect, it } from "vitest";
import { defaultSettings } from "../settings";
import { defaultTuxTuning, tuxTuning } from "./tuning";

it("maps Tux settings to simulation factors", () => {
  expect(tuxTuning(defaultSettings)).toEqual(defaultTuxTuning);
  expect(tuxTuning({ tuxSpeed: "slow", tuxFall: "slow", tuxDig: "off" })).toEqual({ speed: .5, fall: .6, dig: 0 });
  expect(tuxTuning({ tuxSpeed: "fast", tuxFall: "fast", tuxDig: "low" })).toEqual({ speed: 1.5, fall: 1.6, dig: .4 });
  expect(tuxTuning({ tuxSpeed: "faster", tuxFall: "normal", tuxDig: "high" })).toEqual({ speed: 2, fall: 1, dig: 2 });
});
