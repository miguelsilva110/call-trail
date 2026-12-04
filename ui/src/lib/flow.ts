import type { Change, Flow, MethodInfo, OpenMr } from './types';

export interface Chip {
  method: string;
  label: string;
  role: 'chain' | 'callee' | 'caller';
  changed: boolean;
  probable: boolean;
  callLine: number | null;
}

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

/** The chips for one change inside one flow: path to the change, what it calls, other callers. */
export function chipsFor(mr: OpenMr, flow: Flow, changeId: string): Chip[] {
  const path = flow.paths.find((p) => p.change === changeId);
  if (!path) return [];
  const { methods } = mr.view.analysis;
  const changed = methodChanges(mr);
  const seen = new Set<string>();
  const chips: Chip[] = [];
  const add = (
    method: string,
    role: Chip['role'],
    probable: boolean,
    callLine: number | null,
  ) => {
    if (seen.has(method)) return;
    seen.add(method);
    chips.push({
      method,
      label: methodLabel(methods, method),
      role,
      changed: changed.has(method),
      probable,
      callLine,
    });
  };
  for (const s of path.chain) add(s.method, 'chain', s.via?.type === 'probable', s.call_line);
  for (const s of path.callees) add(s.method, 'callee', s.via?.type === 'probable', s.call_line);
  for (const m of path.other_callers) add(m, 'caller', false, null);
  return chips;
}

/** The chip to show first: the changed method itself. */
export function defaultChip(mr: OpenMr, chips: Chip[], changeId: string): number {
  const c = changeMap(mr).get(changeId);
  if (c?.kind.type === 'method') {
    const i = chips.findIndex((x) => x.method === (c.kind as { method: string }).method);
    if (i >= 0) return i;
  }
  return Math.max(0, chips.findIndex((x) => x.role === 'chain' && x.changed));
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
