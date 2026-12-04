import type { Change, LineRange, LineSide } from './types';

export interface DiffRow {
  kind: 'context' | 'added' | 'removed' | 'gap';
  old: number | null;
  new: number | null;
  text: string;
}

/** One row per diff line with its old and new line numbers; a gap row between hunks. */
export function diffRows(change: Change): DiffRow[] {
  const rows: DiffRow[] = [];
  change.hunks.forEach((h, i) => {
    if (i > 0) rows.push({ kind: 'gap', old: null, new: null, text: '' });
    let o = h.old_start;
    let n = h.new_start;
    for (const l of h.lines) {
      if (l.type === 'context') rows.push({ kind: 'context', old: o++, new: n++, text: l.text });
      else if (l.type === 'added') rows.push({ kind: 'added', old: null, new: n++, text: l.text });
      else rows.push({ kind: 'removed', old: o++, new: null, text: l.text });
    }
  });
  return rows;
}

/** Comments go only on changed lines: the new side of added lines, the old side of removed. */
export function commentTarget(row: DiffRow): { side: LineSide; line: number } | null {
  if (row.kind === 'added' && row.new !== null) return { side: 'new', line: row.new };
  if (row.kind === 'removed' && row.old !== null) return { side: 'old', line: row.old };
  return null;
}

export function isCommentable(row: DiffRow): boolean {
  return commentTarget(row) !== null;
}

/** Lines `range.start..=range.end` (1-based) of `text`, with the number of the first one. */
export function sliceLines(text: string, range: LineRange): { text: string; start: number } {
  const lines = text.split('\n');
  const start = Math.max(1, range.start);
  const end = Math.min(lines.length, range.end);
  return { text: lines.slice(start - 1, end).join('\n'), start };
}

export function extOf(path: string): string {
  const i = path.lastIndexOf('.');
  return i < 0 ? '' : path.slice(i + 1).toLowerCase();
}
