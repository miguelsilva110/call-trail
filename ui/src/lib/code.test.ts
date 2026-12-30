import { describe, expect, it } from 'vitest';
import { commentTarget, diffRows, extOf, isCommentable, sliceLines } from './code';
import type { Change } from './types';

const change = (hunks: Change['hunks']): Change => ({
  id: 'c',
  kind: { type: 'hunk', binary: false },
  path: 'A.java',
  old_path: null,
  base: null,
  head: null,
  hunks,
});

describe('diffRows', () => {
  const rows = diffRows(
    change([
      {
        old_start: 10,
        old_lines: 3,
        new_start: 20,
        new_lines: 3,
        lines: [
          { type: 'context', text: 'c1' },
          { type: 'removed', text: 'gone' },
          { type: 'added', text: 'new1' },
          { type: 'added', text: 'new2' },
          { type: 'context', text: 'c2' },
        ],
      },
      {
        old_start: 40,
        old_lines: 1,
        new_start: 52,
        new_lines: 1,
        lines: [{ type: 'added', text: 'later' }],
      },
    ]),
  );

  it('numbers old and new lines per hunk', () => {
    expect(rows.map((r) => [r.kind, r.old, r.new])).toEqual([
      ['context', 10, 20],
      ['removed', 11, null],
      ['added', null, 21],
      ['added', null, 22],
      ['context', 12, 23],
      ['gap', null, null],
      ['added', null, 52],
    ]);
  });

  it('allows comments only on added and removed lines', () => {
    expect(rows.map(isCommentable)).toEqual([false, true, true, true, false, false, true]);
    expect(commentTarget(rows[1])).toEqual({ side: 'old', line: 11 });
    expect(commentTarget(rows[2])).toEqual({ side: 'new', line: 21 });
    expect(commentTarget(rows[0])).toBeNull();
  });
});

describe('sliceLines', () => {
  it('cuts a 1-based inclusive range and reports the first line number', () => {
    expect(sliceLines('a\nb\nc\nd', { start: 2, end: 3 })).toEqual({ text: 'b\nc', start: 2 });
  });
  it('clamps a range that runs past the file', () => {
    expect(sliceLines('a\nb', { start: 2, end: 99 })).toEqual({ text: 'b', start: 2 });
  });
});

describe('extOf', () => {
  it('lowercases the extension', () => {
    expect(extOf('a/b/C.JAVA')).toBe('java');
    expect(extOf('Makefile')).toBe('');
  });
});
