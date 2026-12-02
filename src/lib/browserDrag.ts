import type { DropElement } from "./sessionDrag";

export { passedThreshold } from "./sessionDrag";

export function browserDropTarget(element: DropElement | null): string | null {
  return element?.closest("[data-browser-drop]")?.getAttribute("data-browser-drop") ?? null;
}

export function canDropOn(target: string, parent: string, dragged: string[]): boolean {
  const normalize = (path: string) => path.replace(/\/{2,}/g, "/").replace(/\/$/, "");
  const folder = normalize(parent);
  const destination = normalize(target);
  return destination !== folder && !dragged.some(name => {
    const source = `${folder}/${name}`;
    return destination === source || destination.startsWith(`${source}/`);
  });
}
