export interface KeyActions {
  reviewedAndNext(): void;
  skip(): void;
  comment(): void;
  prevChange(): void;
  nextChange(): void;
}

function typing(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el || !el.tagName) return false;
  if (['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName)) return true;
  return el.isContentEditable || !!el.closest?.('[contenteditable="true"]');
}

/** Returns true when the key was handled, so the caller can stop the browser's own handling. */
export function handleKey(e: KeyboardEvent, a: KeyActions): boolean {
  if (e.metaKey || e.ctrlKey || e.altKey || typing(e.target)) return false;
  switch (e.key) {
    case 'r':
      a.reviewedAndNext();
      return true;
    case 's':
      a.skip();
      return true;
    case 'c':
      a.comment();
      return true;
    case 'ArrowLeft':
      a.prevChange();
      return true;
    case 'ArrowRight':
      a.nextChange();
      return true;
    default:
      return false;
  }
}
