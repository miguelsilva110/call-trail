import { mount, tick, unmount } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import sample from '../lib/sample-open-mr.json';
import type { OpenMr } from '../lib/types';

vi.mock('../lib/api', async (orig) => {
  const real = await orig<typeof import('../lib/api')>();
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
      readFile: vi.fn(),
    },
  };
});

import { api } from '../lib/api';
import { review } from '../lib/state.svelte';
import Review from './Review.svelte';

const mr = sample as unknown as OpenMr;
let app: ReturnType<typeof mount> | null = null;

beforeEach(async () => {
  vi.resetAllMocks();
  window.matchMedia = ((q: string) => ({
    matches: false,
    media: q,
    addEventListener() {},
    removeEventListener() {},
  })) as unknown as typeof window.matchMedia;
  vi.mocked(api.openMr).mockResolvedValue(structuredClone(mr));
  vi.mocked(api.listComments).mockResolvedValue([]);
  vi.mocked(api.readFile).mockResolvedValue(
    'package p;\n@RestController\nclass C {\n  S s;\n  @GetMapping("/a")\n  void a() { s.go(); }\n}\n',
  );
  await review.open('https://x');
  app = mount(Review, { target: document.body });
  await tick();
});

afterEach(() => {
  if (app) unmount(app);
  app = null;
  review.close();
  document.body.innerHTML = '';
});

const buttons = () => [...document.querySelectorAll('button')];
const byText = (t: string) => buttons().find((b) => b.textContent?.trim().startsWith(t));
const byLabel = (l: string) => buttons().find((b) => b.getAttribute('aria-label') === l);
const text = () => document.body.textContent ?? '';

describe('Review screen', () => {
  it('shows the flow with only the changed method first', () => {
    expect(text()).toContain('!482 Publish OrderCreated');
    expect(text()).toMatch(/0\s*\/\s*1/);
    expect(document.querySelector('h1')?.textContent).toBe('GET /a');
    const boxes = [...document.querySelectorAll('.segment .box')];
    expect(boxes).toHaveLength(1);
    expect(boxes[0].textContent).toContain('go');
    const rows = [...document.querySelectorAll('table.diff tr')].map((r) => r.className.trim());
    expect(rows.filter((c) => c.startsWith('added'))).toHaveLength(1);
    expect(rows.filter((c) => c.startsWith('removed'))).toHaveLength(1);
    expect(byText('called by C.a')).toBeDefined();
    expect(byText('calls S.x')).toBeDefined();
    expect(text()).toContain('why y()?');
  });

  it('uncovers the caller above the change, loads its code, and hides it again', async () => {
    byText('called by C.a')!.click();
    await tick();
    await vi.waitFor(() => expect(document.querySelector('.cm-editor')).not.toBeNull());
    expect(api.readFile).toHaveBeenCalledWith({ project: 'team/shop', iid: 482 }, 'C.java');
    expect(document.querySelector('.cm-content')?.textContent).toContain('void a()');
    const boxes = [...document.querySelectorAll('.segment .box')];
    expect(boxes).toHaveLength(2);
    expect(boxes[0].textContent).toContain('entry point');
    expect(boxes[1].classList.contains('change')).toBe(true);
    expect(byText('called by')).toBeUndefined();
    byText('Hide')!.click();
    await tick();
    expect(document.querySelectorAll('.segment .box')).toHaveLength(1);
    expect(byText('called by C.a')).toBeDefined();
  });

  it('opens a callee below the change', async () => {
    vi.mocked(api.readFile).mockResolvedValue('package p;\nclass S {\n  void go() { x(); y(); }\n  void x() {}\n}\n');
    byText('calls S.x')!.click();
    await tick();
    await vi.waitFor(() => expect(api.readFile).toHaveBeenCalledWith({ project: 'team/shop', iid: 482 }, 'S.java'));
    const boxes = [...document.querySelectorAll('.segment .box')];
    expect(boxes).toHaveLength(2);
    expect(boxes[1].textContent).toContain('x');
    expect(byText('calls S.x')).toBeUndefined();
  });

  it('Show whole flow uncovers everything and Changes only goes back', async () => {
    byText('Show whole flow')!.click();
    await tick();
    expect(document.querySelectorAll('.segment .box')).toHaveLength(3);
    byText('Changes only')!.click();
    await tick();
    expect(document.querySelectorAll('.segment .box')).toHaveLength(1);
  });

  it('Reviewed and next marks the change and shows the completion banner', async () => {
    vi.mocked(api.setReviewed).mockResolvedValue({ total: 1, reviewed: 1 });
    byText('Reviewed and next')!.click();
    await vi.waitFor(() => expect(document.querySelector('.banner')).not.toBeNull());
    expect(api.setReviewed).toHaveBeenCalledWith({ project: 'team/shop', iid: 482 }, mr.order[0], true);
    expect(text()).toMatch(/1\s*\/\s*1/);
    expect(byText('Reviewed')).toBeDefined();
  });

  it('the box button marks and unmarks that change', async () => {
    const mark = () => document.querySelector('button.mark') as HTMLButtonElement;
    vi.mocked(api.setReviewed).mockResolvedValueOnce({ total: 1, reviewed: 1 });
    expect(mark().textContent).toContain('Mark reviewed');
    mark().click();
    await vi.waitFor(() => expect(mark().getAttribute('aria-pressed')).toBe('true'));
    expect(mark().textContent).toContain('Reviewed');
    vi.mocked(api.setReviewed).mockResolvedValueOnce({ total: 1, reviewed: 0 });
    mark().click();
    await vi.waitFor(() => expect(mark().getAttribute('aria-pressed')).toBe('false'));
    expect(api.setReviewed).toHaveBeenLastCalledWith({ project: 'team/shop', iid: 482 }, mr.order[0], false);
  });

  it('the r key does the same and is ignored inside a text box', async () => {
    vi.mocked(api.setReviewed).mockResolvedValue({ total: 1, reviewed: 1 });
    const ta = document.createElement('textarea');
    document.body.appendChild(ta);
    ta.dispatchEvent(new KeyboardEvent('keydown', { key: 'r', bubbles: true }));
    await tick();
    expect(api.setReviewed).not.toHaveBeenCalled();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'r', bubbles: true }));
    await vi.waitFor(() => expect(api.setReviewed).toHaveBeenCalledOnce());
  });

  it('adds a line comment only through the + button on a changed line', async () => {
    vi.mocked(api.addLineComment).mockResolvedValue(2);
    const added = document.querySelector('table.diff tr.added .add-btn') as HTMLButtonElement;
    expect(added).not.toBeNull();
    expect(document.querySelectorAll('table.diff tr.context .add-btn')).toHaveLength(0);
    added.click();
    await tick();
    const box = document.querySelector('.comment-box textarea') as HTMLTextAreaElement;
    box.value = 'looks risky';
    box.dispatchEvent(new Event('input', { bubbles: true }));
    await tick();
    byText('Add to review')!.click();
    await vi.waitFor(() => expect(api.addLineComment).toHaveBeenCalledOnce());
    expect(api.addLineComment).toHaveBeenCalledWith(
      { project: 'team/shop', iid: 482 },
      mr.order[0],
      'new',
      3,
      'looks risky',
    );
  });

  it('the c key opens the comment box on the current change', async () => {
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'c', bubbles: true }));
    await tick();
    expect(document.querySelector('.comment-box textarea')).not.toBeNull();
  });

  it('the comments panel lists pending comments and Submit opens the dialog', async () => {
    byLabel('Comments (1)')!.click();
    await tick();
    expect(document.querySelector('.panel')?.textContent).toContain('why y()?');
    byText('Close')!.click();
    await tick();
    byText('Submit…')!.click();
    await tick();
    expect(document.querySelector('.dialog')?.textContent).toContain('1 line comment will be sent');
    expect(byText('Approve')).toBeDefined();
    expect(byText('Request changes')).toBeDefined();
  });
});
