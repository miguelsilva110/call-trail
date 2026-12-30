import { describe, expect, it } from 'vitest';
import sample from './sample-open-mr.json';
import {
  NOTHING_REVEALED,
  flowOfChange,
  fullReveal,
  isCollapsed,
  nextAfter,
  segmentsOf,
  splitLabel,
  viewOf,
} from './flow';
import type { OpenMr } from './types';

const mr = sample as unknown as OpenMr;
const flow = mr.view.analysis.flows[0];
const changeId = mr.order[0];

describe('segmentsOf and viewOf', () => {
  const segs = segmentsOf(mr, flow);

  it('has one segment per change with its path', () => {
    expect(segs).toHaveLength(1);
    expect(segs[0].change.id).toBe(changeId);
    expect(segs[0].path?.chain.map((s) => s.method)).toEqual(['p.C#a()', 'p.S#go()']);
  });

  it('shows only the changed method until something is revealed', () => {
    const v = viewOf(mr, flow, segs[0], NOTHING_REVEALED);
    expect(v.above).toEqual([]);
    expect(v.below).toEqual([]);
    expect(v.nextUp?.label).toBe('C.a');
    expect(v.closedDown.map((c) => c.label)).toEqual(['S.x']);
    expect(v.closedDown[0].line).toBe(3);
    expect(v.closedCallers).toBe(0);
  });

  it('uncovers one step toward the entry point at a time and marks its calling line', () => {
    const v = viewOf(mr, flow, segs[0], { up: 1, down: [], callers: false });
    expect(v.above.map((n) => [n.label, n.isEntry, n.highlightLine])).toEqual([['C.a', true, 6]]);
    expect(v.nextUp).toBeNull();
  });

  it('does not run past the entry point', () => {
    const v = viewOf(mr, flow, segs[0], { up: 9, down: [], callers: false });
    expect(v.above).toHaveLength(1);
  });

  it('opens a callee below the change and remembers the line that calls it', () => {
    const v = viewOf(mr, flow, segs[0], { up: 0, down: ['p.S#x()'], callers: false });
    expect(v.below.map((n) => [n.label, n.callLine])).toEqual([['S.x', 3]]);
    expect(v.closedDown).toEqual([]);
  });

  it('marks a probable callee and lists other callers on request', () => {
    const m = structuredClone(mr);
    const f = m.view.analysis.flows[0];
    f.paths[0].callees[0].via = { type: 'probable' };
    f.paths[0].other_callers = ['p.C#a()'];
    const s = segmentsOf(m, f)[0];
    expect(viewOf(m, f, s, NOTHING_REVEALED).closedDown[0].probable).toBe(true);
    expect(viewOf(m, f, s, NOTHING_REVEALED).closedCallers).toBe(1);
    const open = viewOf(m, f, s, { up: 0, down: [], callers: true });
    expect(open.callers.map((n) => n.label)).toEqual(['C.a']);
    expect(open.closedCallers).toBe(0);
  });

  it('flags a node that has a change of its own', () => {
    const m = structuredClone(mr);
    m.view.analysis.changes.push({
      ...m.view.analysis.changes[0],
      id: 'other',
      kind: { type: 'method', method: 'p.S#x()', display: 'S.x', status: { type: 'modified' }, is_test: false },
    });
    const s = segmentsOf(m, m.view.analysis.flows[0])[0];
    const v = viewOf(m, m.view.analysis.flows[0], s, { up: 0, down: ['p.S#x()'], callers: false });
    expect(v.below[0].change?.id).toBe('other');
  });

  it('a hunk change has no path and nothing to uncover', () => {
    const hunk = { ...mr.view.analysis.changes[0], id: 'h', kind: { type: 'hunk' as const, binary: false } };
    const m = structuredClone(mr);
    m.view.analysis.changes.push(hunk);
    const f = { ...flow, id: 'other', changes: ['h'], paths: [] };
    const s = segmentsOf(m, f);
    expect(s[0].path).toBeNull();
    const v = viewOf(m, f, s[0], NOTHING_REVEALED);
    expect([v.above, v.below, v.callers]).toEqual([[], [], []]);
    expect(fullReveal(s[0])).toEqual(NOTHING_REVEALED);
  });

  it('fullReveal uncovers the whole path, every callee and the other callers', () => {
    expect(fullReveal(segs[0])).toEqual({ up: 1, down: ['p.S#x()'], callers: true });
  });
});

describe('splitLabel', () => {
  it('separates the class from the method', () => {
    expect(splitLabel('OrderService.create')).toEqual({ owner: 'OrderService', name: 'create' });
    expect(splitLabel('main')).toEqual({ owner: '', name: 'main' });
  });
});

describe('flowOfChange', () => {
  it('prefers the given flow and falls back to the first holding the change', () => {
    expect(flowOfChange(mr, changeId, flow.id)?.id).toBe(flow.id);
    expect(flowOfChange(mr, changeId, 'nope')?.id).toBe(flow.id);
    expect(flowOfChange(mr, 'unknown', null)).toBeNull();
  });
});

describe('nextAfter', () => {
  const order = ['a', 'b', 'c'];
  it('skips reviewed and wraps', () => {
    expect(nextAfter(order, new Set(['b']), 'a')).toBe('c');
    expect(nextAfter(order, new Set(['c']), 'b')).toBe('a');
    expect(nextAfter(order, new Set(), 'c')).toBe('a');
  });
  it('is null when all are reviewed or there is nothing', () => {
    expect(nextAfter(order, new Set(order), 'a')).toBeNull();
    expect(nextAfter([], new Set(), null)).toBeNull();
  });
  it('starts at the first for an unknown or missing current', () => {
    expect(nextAfter(order, new Set(), 'zzz')).toBe('a');
    expect(nextAfter(order, new Set(['a']), null)).toBe('b');
  });
  it('returns the current change only when it is the last unreviewed (Skip)', () => {
    expect(nextAfter(['a', 'b'], new Set(['b']), 'a')).toBe('a');
  });
});

describe('isCollapsed', () => {
  it('collapses reviewed changes except the one being viewed', () => {
    expect(isCollapsed('a', new Set(['a']), 'b')).toBe(true);
    expect(isCollapsed('a', new Set(['a']), 'a')).toBe(false);
    expect(isCollapsed('a', new Set(), 'b')).toBe(false);
  });
});
