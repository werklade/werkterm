import { describe, expect, it, vi } from "vitest";
import { browserDropTarget, canDropOn } from "./browserDrag";

describe("browserDropTarget", () => {
  it("reads the closest drop attribute, including the root folder", () => {
    const getAttribute = vi.fn(() => "/");
    const closest = vi.fn(() => ({ getAttribute }));
    expect(browserDropTarget({ closest })).toBe("/");
    expect(closest).toHaveBeenCalledWith("[data-browser-drop]");
    expect(getAttribute).toHaveBeenCalledWith("data-browser-drop");
  });

  it("returns null outside a drop target", () => {
    expect(browserDropTarget(null)).toBeNull();
    expect(browserDropTarget({ closest: () => null })).toBeNull();
  });
});

describe("canDropOn", () => {
  it("rejects the current folder and any dragged folder or descendant", () => {
    for (const target of ["/srv/", "/srv/log", "/srv/log/", "/srv//log/archive", "/srv/tmp"]) {
      expect(canDropOn(target, "/srv//", ["log", "tmp"])).toBe(false);
    }
    expect(canDropOn("///", "/", ["log"])).toBe(false);
  });

  it("allows the parent, another folder and folders sharing a name prefix", () => {
    for (const target of ["/", "/srv/other", "/srv/logs/archive"]) {
      expect(canDropOn(target, "/srv", ["log"])).toBe(true);
    }
  });
});
