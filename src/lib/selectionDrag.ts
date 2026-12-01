const syntheticMouseUps = new WeakSet<MouseEvent>();

export function guardSelectionDrag(element: HTMLElement): () => void {
  const document = element.ownerDocument;
  const view = document.defaultView;
  if (!view) return () => {};

  let drag: { clientX: number; clientY: number; sawPressed: boolean } | undefined;

  // `buttons` keeps other pressed buttons, so xterm does not drop their mouse reports.
  const finish = (buttons = 0) => {
    if (!drag) return;
    const { clientX, clientY } = drag;
    drag = undefined;
    const event = new view.MouseEvent("mouseup", {
      bubbles: true,
      cancelable: true,
      button: 0,
      buttons,
      clientX,
      clientY,
      view,
      detail: 0,
    });
    syntheticMouseUps.add(event);
    document.dispatchEvent(event);
  };

  const onMouseDown = (event: MouseEvent) => {
    if (event.button !== 0) return;
    finish(event.buttons & ~1);
    if (event.target instanceof view.Node && element.contains(event.target)) {
      drag = {
        clientX: event.clientX,
        clientY: event.clientY,
        sawPressed: (event.buttons & 1) !== 0,
      };
    }
  };

  const onMouseMove = (event: MouseEvent) => {
    if (!drag) return;
    if (event.buttons & 1) {
      drag.sawPressed = true;
      drag.clientX = event.clientX;
      drag.clientY = event.clientY;
    } else if (drag.sawPressed) {
      finish(event.buttons & ~1);
    }
  };

  const onMouseUp = (event: MouseEvent) => {
    if (event.button === 0 && !syntheticMouseUps.has(event)) drag = undefined;
  };

  const onBlur = (event: FocusEvent) => {
    if (event.target === view) finish();
  };

  view.addEventListener("mousedown", onMouseDown, { capture: true });
  view.addEventListener("mousemove", onMouseMove, { capture: true });
  view.addEventListener("mouseup", onMouseUp, { capture: true });
  view.addEventListener("blur", onBlur, { capture: true });

  return () => {
    view.removeEventListener("mousedown", onMouseDown, { capture: true });
    view.removeEventListener("mousemove", onMouseMove, { capture: true });
    view.removeEventListener("mouseup", onMouseUp, { capture: true });
    view.removeEventListener("blur", onBlur, { capture: true });
    finish();
  };
}
