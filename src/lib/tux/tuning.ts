import type { Settings } from "../settings";

export interface TuxTuning { speed: number; fall: number; dig: number }

export const defaultTuxTuning: Readonly<TuxTuning> = { speed: 1, fall: 1, dig: 1 };
const speed = { slow: .5, normal: 1, fast: 1.5, faster: 2 };
const fall = { slow: .6, normal: 1, fast: 1.6 };
const dig = { off: 0, low: .4, normal: 1, high: 2 };

export function tuxTuning(settings: Pick<Settings, "tuxSpeed" | "tuxFall" | "tuxDig">): TuxTuning {
  return { speed: speed[settings.tuxSpeed], fall: fall[settings.tuxFall], dig: dig[settings.tuxDig] };
}
