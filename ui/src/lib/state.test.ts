import { beforeEach, describe, expect, it, vi } from 'vitest';
import sample from './sample-open-mr.json';
import type { OpenMr } from './types';

vi.mock('./api', async (orig) => {
  const real = await orig<typeof import('./api')>();
  return {
    errorText: real.errorText,
    api: {
      openMr: vi.fn(),
      setReviewed: vi.fn(),
      listComments: vi.fn(),
      addLineComment: vi.fn(),
      setGeneralComment: vi.fn(),
      editComment: vi.fn(),
      deleteComment: vi.fn(),
      submit: vi.fn(),
    },
  };
});

import { api } from './api';
import { ReviewState } from './state.svelte';

const base = sample as unknown as OpenMr;

/** The sample with two more changes (hunks in an Other flow). */
function twoChanges(): OpenMr {
  const mr = structuredClone(base);
  const extra = (id: string) => ({
    ...mr.view.analysis.changes[0],
    id,
    kind: { type: 'hunk' as const, binary: false },
    path: `${id}.yml`,
  });
  mr.view.analysis.changes.push(extra('h1'), extra('h2'));
  mr.view.analysis.flows.push({
    id: 'other',
    kind: { type: 'other' },
    title: 'Other changes',
    entry: null,
    paths: [],
    changes: ['h1', 'h2'],
  });
  mr.order = [mr.order[0], 'h1', 'h2'];
  mr.progress = { total: 3, reviewed: 0 };
  return mr;
}

let s: ReviewState;

beforeEach(() => {
  vi.resetAllMocks();
  s = new ReviewState();
});

async function opened(mr: OpenMr) {
  vi.mocked(api.openMr).mockResolvedValue(mr);
  await s.open('https://x');
}

describe('open', () => {
  it('selects the first unreviewed change and its flow', async () => {
    const mr = twoChanges();
    mr.reviewed = [mr.order[0]];
    await opened(mr);
    expect(s.currentChange).toBe('h1');
    expect(s.flow?.id).toBe('other');
  });

  it('starts on the first flow with nothing uncovered', async () => {
    await opened(twoChanges());
    expect(s.flow?.title).toBe('GET /a');
    expect(s.revealOf(s.mr!.order[0])).toEqual({ up: 0, down: [], callers: false });
  });

  it('keeps the error text when opening fails', async () => {
    vi.mocked(api.openMr).mockRejectedValue({ kind: 'auth' });
    expect(await s.open('x')).toBe(false);
    expect(s.error).toContain('401');
    expect(s.mr).toBeNull();
  });
});

describe('review loop', () => {
  it('marks reviewed and moves to the next unreviewed change', async () => {
    await opened(twoChanges());
    vi.mocked(api.setReviewed).mockResolvedValue({ total: 3, reviewed: 1 });
    await s.reviewedAndNext();
    expect(api.setReviewed).toHaveBeenCalledWith(
      { project: 'team/shop', iid: 482 },
      s.mr!.order[0],
      true,
    );
    expect(s.currentChange).toBe('h1');
    expect(s.progress).toEqual({ total: 3, reviewed: 1 });
    expect(s.reviewed.has(s.mr!.order[0])).toBe(true);
  });

  it('skip moves on without marking anything', async () => {
    await opened(twoChanges());
    s.skip();
    expect(s.currentChange).toBe('h1');
    expect(api.setReviewed).not.toHaveBeenCalled();
    expect(s.reviewed.size).toBe(0);
  });

  it('flags completion when the last change is reviewed and stays put', async () => {
    const mr = twoChanges();
    mr.reviewed = [mr.order[0], 'h1'];
    await opened(mr);
    expect(s.currentChange).toBe('h2');
    vi.mocked(api.setReviewed).mockResolvedValue({ total: 3, reviewed: 3 });
    await s.reviewedAndNext();
    expect(s.allDone).toBe(true);
    expect(s.currentChange).toBe('h2');
  });

  it('does not move or mark locally when the backend call fails', async () => {
    await opened(twoChanges());
    vi.mocked(api.setReviewed).mockRejectedValue({ kind: 'store', message: 'store: disk full' });
    await s.reviewedAndNext();
    expect(s.reviewed.size).toBe(0);
    expect(s.currentChange).toBe(s.mr!.order[0]);
    expect(s.error).toBe('store: disk full');
  });

  it('only hunk changes: the loop still ends', async () => {
    const mr = twoChanges();
    mr.view.analysis.flows = mr.view.analysis.flows.filter((f) => f.id === 'other');
    mr.view.analysis.changes = mr.view.analysis.changes.filter((c) => c.id.startsWith('h'));
    mr.order = ['h1', 'h2'];
    mr.progress = { total: 2, reviewed: 0 };
    await opened(mr);
    vi.mocked(api.setReviewed).mockResolvedValueOnce({ total: 2, reviewed: 1 });
    await s.reviewedAndNext();
    expect(s.currentChange).toBe('h2');
    vi.mocked(api.setReviewed).mockResolvedValueOnce({ total: 2, reviewed: 2 });
    await s.reviewedAndNext();
    expect(s.allDone).toBe(true);
  });
});

describe('uncovering the flow', () => {
  it('shows one more step at a time and can hide it again', async () => {
    await opened(twoChanges());
    const id = s.mr!.order[0];
    s.showUp(id);
    expect(s.revealOf(id).up).toBe(1);
    s.showUp(id);
    s.hideUp(id, 1);
    expect(s.revealOf(id).up).toBe(0);
  });

  it('opens and closes callees and callers per change', async () => {
    await opened(twoChanges());
    const id = s.mr!.order[0];
    s.showDown(id, 'p.S#x()');
    s.showDown(id, 'p.S#x()');
    expect(s.revealOf(id).down).toEqual(['p.S#x()']);
    s.hideDown(id, 'p.S#x()');
    s.setCallers(id, true);
    expect(s.revealOf(id)).toEqual({ up: 0, down: [], callers: true });
    expect(s.revealOf('h1')).toEqual({ up: 0, down: [], callers: false });
  });

  it('shows the whole flow and goes back to changes only', async () => {
    await opened(twoChanges());
    const id = s.mr!.order[0];
    s.revealFlow(true);
    expect(s.revealOf(id)).toEqual({ up: 1, down: ['p.S#x()'], callers: true });
    s.revealFlow(false);
    expect(s.revealOf(id)).toEqual({ up: 0, down: [], callers: false });
  });

  it('keeps what was uncovered when moving to another change and back', async () => {
    await opened(twoChanges());
    const id = s.mr!.order[0];
    s.showUp(id);
    s.select('h1');
    s.select(id);
    expect(s.revealOf(id).up).toBe(1);
  });

  it('steps through the changes in order without marking anything', async () => {
    await opened(twoChanges());
    s.step(1);
    expect(s.currentChange).toBe('h1');
    s.step(1);
    s.step(1);
    expect(s.currentChange).toBe('h2');
    s.step(-1);
    expect(s.currentChange).toBe('h1');
    expect(api.setReviewed).not.toHaveBeenCalled();
  });

  it('focus changes the current change but does not ask the page to scroll', async () => {
    await opened(twoChanges());
    const before = s.scrollTick;
    s.focus('h2');
    expect(s.currentChange).toBe('h2');
    expect(s.scrollTick).toBe(before);
    s.select('h1');
    expect(s.scrollTick).toBe(before + 1);
  });

  it('marks and unmarks one change without moving', async () => {
    await opened(twoChanges());
    vi.mocked(api.setReviewed).mockResolvedValueOnce({ total: 3, reviewed: 1 });
    expect(await s.setReviewed('h2', true)).toBe(true);
    expect(s.reviewed.has('h2')).toBe(true);
    expect(s.currentChange).toBe(s.mr!.order[0]);
    vi.mocked(api.setReviewed).mockResolvedValueOnce({ total: 3, reviewed: 0 });
    await s.setReviewed('h2', false);
    expect(s.reviewed.has('h2')).toBe(false);
  });
});

describe('comments and submit', () => {
  it('adds a line comment on the current change and refreshes the list', async () => {
    await opened(twoChanges());
    const listed = [{ ...base.comments[0], id: 9 }];
    vi.mocked(api.addLineComment).mockResolvedValue(9);
    vi.mocked(api.listComments).mockResolvedValue(listed);
    expect(await s.addLineComment(s.mr!.order[0], 'new', 3, 'why?')).toBe(true);
    expect(api.addLineComment).toHaveBeenCalledWith(
      { project: 'team/shop', iid: 482 },
      s.mr!.order[0],
      'new',
      3,
      'why?',
    );
    expect(s.comments).toEqual(listed);
  });

  it('a rejected comment shows the backend message and keeps the list', async () => {
    await opened(twoChanges());
    vi.mocked(api.addLineComment).mockRejectedValue({
      kind: 'invalid',
      message: 'Line comments can only go on added or removed lines.',
    });
    expect(await s.addLineComment(s.mr!.order[0], 'new', 1, 'x')).toBe(false);
    expect(s.error).toContain('added or removed');
    expect(s.comments).toHaveLength(1);
  });

  it('submit failure keeps comments and reports the error', async () => {
    await opened(twoChanges());
    vi.mocked(api.submit).mockRejectedValue({ kind: 'http', message: 'GitLab returned 500' });
    expect(await s.submit('approve')).toBe(false);
    expect(s.comments).toHaveLength(1);
    expect(s.error).toBe('GitLab returned 500');
  });

  it('submit success clears the pending comments', async () => {
    await opened(twoChanges());
    vi.mocked(api.submit).mockResolvedValue(undefined);
    expect(await s.submit('request_changes')).toBe(true);
    expect(s.comments).toEqual([]);
    expect(api.submit).toHaveBeenCalledWith({ project: 'team/shop', iid: 482 }, 'request_changes');
  });
});
