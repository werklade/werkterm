import { expect, it } from "vitest";
import { cleanTabTitle, displayTitle } from "./tabTitle";

it("removes C0, DEL and C1 controls and collapses whitespace", () => {
  expect(cleanTabTitle("  A\x00\x1bB\t\n\r  C\x7f\x80\x9f D  ")).toBe("AB C D");
});

it("limits names to 100 code points without splitting an emoji", () => {
  expect(cleanTabTitle("a".repeat(99) + "🔧b")).toBe("a".repeat(99) + "🔧");
  expect(cleanTabTitle("🔧".repeat(101))).toBe("🔧".repeat(100));
  expect(cleanTabTitle("a".repeat(99) + " b")).toBe("a".repeat(99));
});

it.each(["", " \t\n ", "\x00\x7f\x9f"])("resets a name with no visible text (%j)", value => {
  expect(cleanTabTitle(value)).toBeUndefined();
});

it("uses the automatic title again after reset", () => {
  const title = "Automatic";
  expect(displayTitle({ title, customTitle: cleanTabTitle(" Custom ") })).toBe("Custom");
  expect(displayTitle({ title, customTitle: cleanTabTitle(" ") })).toBe(title);
});

it("removes bidirectional controls but keeps joined emoji", () => {
  expect(cleanTabTitle("a\u202eb\u2066c\u200fd")).toBe("abcd");
  expect(cleanTabTitle("\u{1F468}\u200d\u{1F4BB} dev")).toBe("\u{1F468}\u200d\u{1F4BB} dev");
});
