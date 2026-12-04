import type { Change, Flow, FlowPath, LineRange, MethodInfo, OpenMr } from './types';

export function changeMap(mr: OpenMr): Map<string, Change> {
  return new Map(mr.view.analysis.changes.map((c) => [c.id, c]));
}

/** Method changes by method id. A method has at most one change. */
export function methodChanges(mr: OpenMr): Map<string, Change> {
  const m = new Map<string, Change>();
  for (const c of mr.view.analysis.changes) {
    if (c.kind.type === 'method') m.set(c.kind.method, c);
  }
  return m;
}

export function methodLabel(methods: Record<string, MethodInfo>, id: string): string {
  return methods[id]?.display ?? id;
}

export function changeLabel(mr: OpenMr, c: Change): string {
  if (c.kind.type === 'method') return c.kind.display;
  return c.path.split('/').pop() ?? c.path;
}

/** The flow to show a change in: the preferred one when it holds the change, else the first. */
export function flowOfChange(mr: OpenMr, changeId: string, preferred?: string | null): Flow | null {
  const flows = mr.view.analysis.flows.filter((f) => f.changes.includes(changeId));
  return flows.find((f) => f.id === preferred) ?? flows[0] ?? null;
}

/** Same rule as `next_unreviewed` in the backend: after `current`, wrapping once. */
export function nextAfter(
  order: string[],
  reviewed: ReadonlySet<string>,
  current: string | null,
): string | null {
  const at = current === null ? -1 : order.indexOf(current);
  const start = at + 1;
  const ring = [...order.slice(start), ...order.slice(0, start)];
  return ring.find((id) => !reviewed.has(id)) ?? null;
}

/** Number of changes that are in a flow other than this one and already reviewed, for collapsing. */
export function isCollapsed(
  changeId: string,
  reviewed: ReadonlySet<string>,
  currentChange: string | null,
): boolean {
  return reviewed.has(changeId) && changeId !== currentChange;
}

/** What the reader has uncovered around one change: steps toward the entry point (`up`), the
 *  callees opened below it (`down`, by method id) and whether other callers are shown. */
export interface Reveal {
  up: number;
  down: string[];
  callers: boolean;
}

export const NOTHING_REVEALED: Reveal = { up: 0, down: [], callers: false };

/** One change of a flow with the path that leads to it. Hunk changes have no path. */
export interface Segment {
  change: Change;
  path: FlowPath | null;
}

export function segmentsOf(mr: OpenMr, flow: Flow): Segment[] {
  const byId = changeMap(mr);
  const out: Segment[] = [];
  for (const id of flow.changes) {
    const change = byId.get(id);
    if (change) out.push({ change, path: flow.paths.find((p) => p.change === id) ?? null });
  }
  return out;
}

export interface FlowNode {
  method: string;
  label: string;
  path: string;
  range: LineRange;
  role: 'up' | 'down' | 'caller';
  isEntry: boolean;
  /** Set when this method has a change of its own. */
  change: Change | null;
  probable: boolean;
  /** The line of this method that calls the next step, to mark in its code. */
  highlightLine: number | null;
  /** The line of the changed method that calls this one (callees only). */
  callLine: number | null;
}

export interface SegmentView {
  above: FlowNode[];
  below: FlowNode[];
  callers: FlowNode[];
  /** The next step toward the entry point that is still hidden. */
  nextUp: { method: string; label: string } | null;
  /** Callees not opened yet. */
  closedDown: { method: string; label: string; line: number | null; probable: boolean }[];
  closedCallers: number;
}

/** The index of the changed method in the chain: the last step. */
function changedIndex(path: FlowPath): number {
  return path.chain.length - 1;
}

export function viewOf(mr: OpenMr, flow: Flow, seg: Segment, reveal: Reveal): SegmentView {
  const { methods } = mr.view.analysis;
  const changed = methodChanges(mr);
  const entry = flow.entry?.method ?? null;
  const node = (
    method: string,
    role: FlowNode['role'],
    probable: boolean,
    highlightLine: number | null,
    callLine: number | null,
  ): FlowNode | null => {
    const info = methods[method];
    if (!info) return null;
    return {
      method,
      label: info.display,
      path: info.path,
      range: info.range,
      role,
      isEntry: method === entry,
      change: changed.get(method) ?? null,
      probable,
      highlightLine,
      callLine,
    };
  };
  const empty: SegmentView = {
    above: [],
    below: [],
    callers: [],
    nextUp: null,
    closedDown: [],
    closedCallers: 0,
  };
  const p = seg.path;
  if (!p || p.chain.length === 0) return empty;
  const idx = changedIndex(p);
  const up = Math.min(reveal.up, idx);
  const above: FlowNode[] = [];
  for (let k = up; k >= 1; k--) {
    const step = p.chain[idx - k];
    const n = node(
      step.method,
      'up',
      p.chain[idx - k + 1].via?.type === 'probable',
      p.chain[idx - k + 1].call_line,
      null,
    );
    if (n) above.push(n);
  }
  const hidden = idx - up - 1;
  const nextUp =
    hidden >= 0
      ? { method: p.chain[hidden].method, label: methodLabel(methods, p.chain[hidden].method) }
      : null;
  const below: FlowNode[] = [];
  const closedDown: SegmentView['closedDown'] = [];
  for (const c of p.callees) {
    if (reveal.down.includes(c.method)) {
      const n = node(c.method, 'down', c.via?.type === 'probable', null, c.call_line);
      if (n) below.push(n);
    } else {
      closedDown.push({
        method: c.method,
        label: methodLabel(methods, c.method),
        line: c.call_line,
        probable: c.via?.type === 'probable',
      });
    }
  }
  const callers = reveal.callers
    ? p.other_callers.flatMap((m) => node(m, 'caller', false, null, null) ?? [])
    : [];
  return {
    above,
    below,
    callers,
    nextUp,
    closedDown,
    closedCallers: reveal.callers ? 0 : p.other_callers.length,
  };
}

/** Everything of a segment uncovered: the whole path up, all callees and all other callers. */
export function fullReveal(seg: Segment): Reveal {
  const p = seg.path;
  if (!p) return NOTHING_REVEALED;
  return { up: Math.max(0, p.chain.length - 1), down: p.callees.map((c) => c.method), callers: true };
}

/** Class and method parts of a display name such as `OrderService.create`. */
export function splitLabel(label: string): { owner: string; name: string } {
  const i = label.lastIndexOf('.');
  return i < 0 ? { owner: '', name: label } : { owner: label.slice(0, i), name: label.slice(i + 1) };
}
