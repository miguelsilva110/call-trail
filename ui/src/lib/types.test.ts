import { describe, expect, it } from 'vitest';
import sample from './sample-open-mr.json';
import type { OpenMr } from './types';

describe('backend sample', () => {
  const mr = sample as unknown as OpenMr;

  it('has the shape the UI reads', () => {
    expect(mr.view.mr.iid).toBe(482);
    expect(mr.view.meta.diff_refs.head_sha).toBe('head');
    expect(mr.progress).toEqual({ total: 1, reviewed: 0 });
    const flow = mr.view.analysis.flows[0];
    expect(flow.kind.type).toBe('entry');
    expect(flow.entry?.kind.type).toBe('http');
    expect(flow.paths[0].chain[1].via?.type).toBe('certain');
    const change = mr.view.analysis.changes[0];
    expect(change.kind.type).toBe('method');
    expect(change.hunks[0].lines[0].type).toBe('removed');
    expect(Object.keys(mr.view.analysis.methods)).toContain('p.S#go()');
    expect(mr.comments[0]).toMatchObject({ kind: 'line', side: 'new', line: 3 });
    expect(mr.view.files[0].status).toBe('modified');
  });
});
