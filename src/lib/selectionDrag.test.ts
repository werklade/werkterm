import { describe, expect, it, vi } from "vitest";
import { guardSelectionDrag } from "./selectionDrag";

class TestMouseEvent extends Event {
  readonly button: number;
  readonly buttons: number;
  readonly clientX: number;
  readonly clientY: number;
  readonly view: Window | null;
  readonly detail: number;
  readonly altKey: boolean;
  readonly ctrlKey: boolean;
  readonly metaKey: boolean;
  readonly shiftKey: boolean;

  constructor(type: string, init: MouseEventInit = {}) {
    super(type, init);
    this.button = init.button ?? 0;
    this.buttons = init.buttons ?? 0;
    this.clientX = init.clientX ?? 0;
    this.clientY = init.clientY ?? 0;
    this.view = init.view ?? null;
    this.detail = init.detail ?? 0;
    this.altKey = init.altKey ?? false;
    this.ctrlKey = init.ctrlKey ?? false;
    this.metaKey = init.metaKey ?? false;
    this.shiftKey = init.shiftKey ?? false;
  }
}

function setup() {
  const view = Object.assign(new EventTarget(), { Node: EventTarget, MouseEvent: TestMouseEvent });

  // Vitest runs in Node. Model window capture before delivery to the target.
  function dispatch(target: EventTarget, event: Event) {
    Object.defineProperty(event, "target", { value: target });
    view.dispatchEvent(event);
    if (target !== view) target.dispatchEvent(event);
  }

  const document = Object.assign(new EventTarget(), {
    defaultView: view,
    dispatchEvent: vi.fn((event: Event) => {
      Object.defineProperty(event, "target", { value: document });
      view.dispatchEvent(event);
      return EventTarget.prototype.dispatchEvent.call(document, event) as boolean;
    }),
  });
  const createTerminal = () => {
    const child = new EventTarget();
    const element = Object.assign(new EventTarget(), {
      ownerDocument: document,
      contains: (node: EventTarget) => node === element || node === child,
    });
    const cleanup = guardSelectionDrag(element as unknown as HTMLElement);
    return { element, child, cleanup };
  };
  const terminal = createTerminal();
  const mouse = (type: string, init: MouseEventInit = {}, target: EventTarget = terminal.child) =>
    dispatch(target, new TestMouseEvent(type, { cancelable: true, bubbles: true, ...init }));
  const synthetic = vi.fn<(event: Event) => void>();
  document.addEventListener("mouseup", synthetic);
  return { ...terminal, view, document, dispatch, mouse, synthetic, createTerminal };
}

describe("guardSelectionDrag", () => {
  it("releases a lost drag once before the next left mousedown reaches the element", () => {
    const { element, document, mouse, synthetic } = setup();
    mouse("mousedown", { buttons: 1, clientX: 12, clientY: 34 });
    const order: string[] = [];
    document.addEventListener("mouseup", () => order.push("mouseup"));
    element.addEventListener("mousedown", (event) => {
      expect(event.defaultPrevented).toBe(false);
      order.push("mousedown");
    });

    mouse("mousedown", { buttons: 1 }, element);
    expect(order).toEqual(["mouseup", "mousedown"]);
    expect(synthetic).toHaveBeenLastCalledWith(expect.objectContaining({ buttons: 0 }));
    expect(synthetic).toHaveBeenCalledTimes(1);
    mouse("mouseup");
    expect(synthetic).toHaveBeenCalledTimes(1);
  });

  it("dispatches nothing for a normal drag or double click", () => {
    const { mouse, cleanup, synthetic } = setup();
    mouse("mousedown", { buttons: 1 });
    mouse("mousemove", { buttons: 1 });
    mouse("mouseup");
    mouse("mousedown", { buttons: 1, detail: 2 });
    mouse("mouseup", { detail: 2 });
    mouse("dblclick", { detail: 2 });
    cleanup();
    expect(synthetic).not.toHaveBeenCalled();
  });

  it("releases before a move without the left button using the last pressed coordinates", () => {
    const { element, view, mouse, synthetic } = setup();
    mouse("mousedown");
    mouse("mousemove", { buttons: 1, clientX: 10, clientY: 20 });
    mouse("mousemove", { buttons: 3, clientX: 30, clientY: 40, shiftKey: true });
    const onMove = vi.fn(() => expect(synthetic).toHaveBeenCalledTimes(1));
    element.addEventListener("mousemove", onMove);

    mouse("mousemove", { buttons: 2, clientX: 90, clientY: 100 }, element);
    mouse("mousemove", {}, element);
    expect(onMove).toHaveBeenCalledTimes(2);
    expect(synthetic).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
      type: "mouseup", bubbles: true, cancelable: true, button: 0, buttons: 2,
      clientX: 30, clientY: 40, view, detail: 0,
      altKey: false, ctrlKey: false, metaKey: false, shiftKey: false,
    }));
  });

  it("uses the left-button state and coordinates from mousedown before any pressed move", () => {
    const { mouse, synthetic } = setup();
    mouse("mousedown", { buttons: 1, clientX: 12, clientY: 34 });
    mouse("mousemove");
    expect(synthetic).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ clientX: 12, clientY: 34 }));
  });

  it("keeps a drag open on moves when that drag never reports a pressed button", () => {
    const { mouse, synthetic } = setup();
    mouse("mousedown", { buttons: 1 });
    mouse("mouseup");
    mouse("mousedown");
    mouse("mousemove");
    mouse("mousemove");
    mouse("mouseup");
    expect(synthetic).not.toHaveBeenCalled();
  });

  it("finishes only on window blur", () => {
    const { child, view, dispatch, mouse, synthetic } = setup();
    mouse("mousedown");
    dispatch(child, new Event("blur"));
    expect(synthetic).not.toHaveBeenCalled();
    dispatch(view, new Event("blur"));
    dispatch(view, new Event("blur"));
    expect(synthetic).toHaveBeenCalledTimes(1);
  });

  it("never opens on an outside press and finishes an existing drag on an outside left press", () => {
    const { mouse, synthetic, cleanup } = setup();
    const outside = new EventTarget();
    mouse("mousedown", { buttons: 1 }, outside);
    mouse("mousemove");
    expect(synthetic).not.toHaveBeenCalled();
    mouse("mousedown", { buttons: 1 });
    mouse("mousedown", { buttons: 1 }, outside);
    cleanup();
    expect(synthetic).toHaveBeenCalledTimes(1);
  });

  it.each([1, 2])("ignores button %i presses and releases during a drag", (button) => {
    const { mouse, synthetic } = setup();
    mouse("mousedown", { button });
    mouse("mousemove");
    expect(synthetic).not.toHaveBeenCalled();
    mouse("mousedown", { buttons: 1 });
    mouse("mousedown", { button });
    mouse("mouseup", { button });
    expect(synthetic).not.toHaveBeenCalled();
    mouse("mousemove");
    expect(synthetic).toHaveBeenCalledTimes(1);
  });

  it("keeps a second guard's new drag open when the first guard releases", () => {
    const { mouse, synthetic, cleanup, createTerminal } = setup();
    const second = createTerminal();
    mouse("mousedown", { buttons: 1, clientX: 20 }, second.child);
    mouse("mousedown", { buttons: 1, clientX: 10 });
    expect(synthetic).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ clientX: 20 }));
    cleanup();
    second.cleanup();
    expect(synthetic).toHaveBeenCalledTimes(2);
    expect(synthetic).toHaveBeenLastCalledWith(expect.objectContaining({ clientX: 10 }));
  });

  it.each([true, false])("cleans up with a drag open = %s", (open) => {
    const { mouse, view, dispatch, cleanup, synthetic } = setup();
    if (open) mouse("mousedown", { buttons: 1 });
    cleanup();
    expect(synthetic).toHaveBeenCalledTimes(open ? 1 : 0);
    mouse("mousedown", { buttons: 1 });
    mouse("mousemove");
    dispatch(view, new Event("blur"));
    cleanup();
    expect(synthetic).toHaveBeenCalledTimes(open ? 1 : 0);
  });

  it("closes before dispatch so a reentrant blur does not loop", () => {
    const { mouse, view, dispatch, document, synthetic } = setup();
    document.addEventListener("mouseup", () => dispatch(view, new Event("blur")), { once: true });
    mouse("mousedown", { buttons: 1 });
    mouse("mousemove");
    expect(synthetic).toHaveBeenCalledTimes(1);
  });
});
