import { describe, expect, it } from 'vitest';
import sample from './sample-open-mr.json';
import { chipsFor, defaultChip, flowOfChange, isCollapsed, nextAfter } from './flow';
import type { OpenMr } from './types';

const mr = sample as unknown as OpenMr;
const flow = mr.view.analysis.flows[0];
const changeId = mr.order[0];

describe('chipsFor', () => {
  it('orders chain, callees, other callers', () => {
    const chips = chipsFor(mr, flow, changeId);
    expect(chips.map((c) => [c.label, c.role])).toEqual([
      ['C.a', 'chain'],
      ['S.go', 'chain'],
      ['S.x', 'callee'],
    ]);
  });

  it('marks the changed method and probable links', () => {
    const chips = chipsFor(mr, flow, changeId);
    expect(chips.map((c) => c.changed)).toEqual([false, true, false]);
    const probable = structuredClone(mr);
    probable.view.analysis.flows[0].paths[0].callees[0].via = { type: 'probable' };
    expect(chipsFor(probable, probable.view.analysis.flows[0], changeId)[2].probable).toBe(true);
  });

  it('puts other callers last and does not repeat a method', () => {
    const m = structuredClone(mr);
    const p = m.view.analysis.flows[0].paths[0];
    p.other_callers = ['p.B#run()', 'p.C#a()'];
    const chips = chipsFor(m, m.view.analysis.flows[0], changeId);
    expect(chips.map((c) => c.method)).toEqual(['p.C#a()', 'p.S#go()', 'p.S#x()', 'p.B#run()']);
    expect(chips[3].role).toBe('caller');
  });

  it('returns no chips for a change without a path (hunk changes)', () => {
    expect(chipsFor(mr, flow, 'unknown')).toEqual([]);
  });

  it('starts on the changed method', () => {
    expect(defaultChip(mr, chipsFor(mr, flow, changeId), changeId)).toBe(1);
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
