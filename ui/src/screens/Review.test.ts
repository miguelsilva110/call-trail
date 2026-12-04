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

describe('Review screen', () => {
  it('shows the title, progress, chips and the changed method as a diff', () => {
    expect(document.body.textContent).toContain('!482 Publish OrderCreated');
    expect(document.body.textContent).toContain('0 / 1');
    const chips = [...document.querySelectorAll('.chip')].map((c) => c.textContent?.trim());
    expect(chips).toEqual(['C.a', 'S.go ●', 'S.x']);
    expect(document.querySelector('.chip.on')?.textContent).toContain('S.go');
    const rows = [...document.querySelectorAll('table.diff tr')].map((r) => r.className.trim());
    expect(rows.filter((c) => c.startsWith('added'))).toHaveLength(1);
    expect(rows.filter((c) => c.startsWith('removed'))).toHaveLength(1);
    expect(document.body.textContent).toContain('why y()?');
  });

  it('opens an unchanged method as read-only code after loading the file', async () => {
    byText('C.a')!.click();
    await tick();
    await vi.waitFor(() => expect(document.querySelector('.cm-editor')).not.toBeNull());
    expect(api.readFile).toHaveBeenCalledWith({ project: 'team/shop', iid: 482 }, 'C.java');
    expect(document.querySelector('.cm-content')?.textContent).toContain('void a()');
    expect(document.querySelector('table.diff')).toBeNull();
  });

  it('Reviewed and next marks the change and shows the completion banner', async () => {
    vi.mocked(api.setReviewed).mockResolvedValue({ total: 1, reviewed: 1 });
    byText('Reviewed and next')!.click();
    await vi.waitFor(() => expect(document.querySelector('.banner')).not.toBeNull());
    expect(api.setReviewed).toHaveBeenCalledWith(
      { project: 'team/shop', iid: 482 },
      mr.order[0],
      true,
    );
    expect(document.body.textContent).toContain('1 / 1');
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

  it('the comments panel lists pending comments and Submit opens the dialog', async () => {
    byText('Comments (1)')!.click();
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
