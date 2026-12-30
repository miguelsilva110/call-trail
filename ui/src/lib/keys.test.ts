import { describe, expect, it, vi } from 'vitest';
import { handleKey, type KeyActions } from './keys';

function actions() {
  return {
    reviewedAndNext: vi.fn(),
    skip: vi.fn(),
    comment: vi.fn(),
    prevChange: vi.fn(),
    nextChange: vi.fn(),
  } satisfies KeyActions;
}

function press(key: string, target?: HTMLElement, mods: KeyboardEventInit = {}) {
  const e = new KeyboardEvent('keydown', { key, bubbles: true, ...mods });
  if (target) Object.defineProperty(e, 'target', { value: target });
  return e;
}

describe('handleKey', () => {
  it('dispatches the review keys', () => {
    const a = actions();
    expect(handleKey(press('r'), a)).toBe(true);
    expect(handleKey(press('s'), a)).toBe(true);
    expect(handleKey(press('c'), a)).toBe(true);
    expect(handleKey(press('ArrowLeft'), a)).toBe(true);
    expect(handleKey(press('ArrowRight'), a)).toBe(true);
    expect(a.reviewedAndNext).toHaveBeenCalledOnce();
    expect(a.skip).toHaveBeenCalledOnce();
    expect(a.comment).toHaveBeenCalledOnce();
    expect(a.prevChange).toHaveBeenCalledOnce();
    expect(a.nextChange).toHaveBeenCalledOnce();
  });

  it('ignores keys while typing', () => {
    const a = actions();
    for (const tag of ['textarea', 'input']) {
      expect(handleKey(press('r', document.createElement(tag)), a)).toBe(false);
    }
    const editable = document.createElement('div');
    editable.setAttribute('contenteditable', 'true');
    Object.defineProperty(editable, 'isContentEditable', { value: true });
    expect(handleKey(press('r', editable), a)).toBe(false);
    expect(a.reviewedAndNext).not.toHaveBeenCalled();
  });

  it('ignores shortcuts with modifiers and unknown keys', () => {
    const a = actions();
    expect(handleKey(press('r', undefined, { metaKey: true }), a)).toBe(false);
    expect(handleKey(press('x'), a)).toBe(false);
  });
});
