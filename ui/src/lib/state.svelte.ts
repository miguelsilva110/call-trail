import { api, errorText } from './api';
import {
  NOTHING_REVEALED,
  changeMap,
  flowOfChange,
  fullReveal,
  nextAfter,
  segmentsOf,
  type Reveal,
} from './flow';
import type {
  Change,
  Decision,
  Flow,
  LineSide,
  MrKey,
  OpenMr,
  PendingComment,
  Progress,
} from './types';

export class ReviewState {
  mr = $state<OpenMr | null>(null);
  reviewed = $state<Set<string>>(new Set());
  comments = $state<PendingComment[]>([]);
  progress = $state<Progress>({ total: 0, reviewed: 0 });
  currentChange = $state<string | null>(null);
  currentFlow = $state<string | null>(null);
  /** What the reader has uncovered around each change, by change id. */
  reveal = $state<Record<string, Reveal>>({});
  /** Bumped each time the page should scroll to the current change. */
  scrollTick = $state(0);
  error = $state<string | null>(null);
  busy = $state(false);

  get key(): MrKey | null {
    return this.mr ? { project: this.mr.view.mr.project_path, iid: this.mr.view.mr.iid } : null;
  }

  get change(): Change | null {
    if (!this.mr || !this.currentChange) return null;
    return changeMap(this.mr).get(this.currentChange) ?? null;
  }

  get flow(): Flow | null {
    if (!this.mr || !this.currentFlow) return null;
    return this.mr.view.analysis.flows.find((f) => f.id === this.currentFlow) ?? null;
  }

  get allDone(): boolean {
    return this.progress.total > 0 && this.progress.reviewed >= this.progress.total;
  }

  private async run<T>(f: () => Promise<T>): Promise<T | undefined> {
    this.error = null;
    this.busy = true;
    try {
      return await f();
    } catch (e) {
      this.error = errorText(e);
      return undefined;
    } finally {
      this.busy = false;
    }
  }

  async open(url: string): Promise<boolean> {
    const mr = await this.run(() => api.openMr(url));
    if (!mr) return false;
    this.mr = mr;
    this.reviewed = new Set(mr.reviewed);
    this.comments = mr.comments;
    this.progress = mr.progress;
    const first = nextAfter(mr.order, this.reviewed, null) ?? mr.order[0] ?? null;
    this.currentChange = null;
    this.currentFlow = null;
    this.reveal = {};
    if (first) this.select(first);
    return true;
  }

  close() {
    this.mr = null;
    this.currentChange = null;
    this.currentFlow = null;
    this.error = null;
  }

  select(changeId: string, flowId?: string | null) {
    if (!this.mr) return;
    const flow = flowOfChange(this.mr, changeId, flowId ?? this.currentFlow);
    this.currentChange = changeId;
    this.currentFlow = flow?.id ?? null;
    this.scrollTick++;
  }

  /** Makes a change current because the reader touched it, without scrolling. */
  focus(changeId: string) {
    if (this.currentChange !== changeId) this.currentChange = changeId;
  }

  revealOf(changeId: string): Reveal {
    return this.reveal[changeId] ?? NOTHING_REVEALED;
  }

  private patchReveal(changeId: string, f: (r: Reveal) => Reveal) {
    this.reveal = { ...this.reveal, [changeId]: f(this.revealOf(changeId)) };
  }

  /** One more step toward the entry point. */
  showUp(changeId: string) {
    this.patchReveal(changeId, (r) => ({ ...r, up: r.up + 1 }));
  }

  /** Hides the box that is `k` steps above the change, and everything above it. */
  hideUp(changeId: string, k: number) {
    this.patchReveal(changeId, (r) => ({ ...r, up: Math.max(0, k - 1) }));
  }

  showDown(changeId: string, method: string) {
    this.patchReveal(changeId, (r) =>
      r.down.includes(method) ? r : { ...r, down: [...r.down, method] },
    );
  }

  hideDown(changeId: string, method: string) {
    this.patchReveal(changeId, (r) => ({ ...r, down: r.down.filter((m) => m !== method) }));
  }

  setCallers(changeId: string, shown: boolean) {
    this.patchReveal(changeId, (r) => ({ ...r, callers: shown }));
  }

  /** Uncovers (or hides) the whole path around every change of the current flow. */
  revealFlow(all: boolean) {
    if (!this.mr || !this.flow) return;
    const next = { ...this.reveal };
    for (const seg of segmentsOf(this.mr, this.flow)) {
      next[seg.change.id] = all ? fullReveal(seg) : NOTHING_REVEALED;
    }
    this.reveal = next;
  }

  /** The previous (-1) or next (+1) change in review order, reviewed or not. */
  step(delta: number) {
    if (!this.mr || !this.currentChange) return;
    const i = this.mr.order.indexOf(this.currentChange) + delta;
    if (i >= 0 && i < this.mr.order.length) this.select(this.mr.order[i]);
  }

  /** Marks or unmarks one change without moving. */
  async setReviewed(id: string, value: boolean): Promise<boolean> {
    const k = this.key;
    if (!k) return false;
    const progress = await this.run(() => api.setReviewed(k, id, value));
    if (!progress) return false;
    const next = new Set(this.reviewed);
    if (value) next.add(id);
    else next.delete(id);
    this.reviewed = next;
    this.progress = progress;
    return true;
  }

  /** Marks the current change Reviewed and moves to the next unreviewed one. */
  async reviewedAndNext() {
    const id = this.currentChange;
    if (!this.mr || !id) return;
    if (!(await this.setReviewed(id, true))) return;
    const next = nextAfter(this.mr.order, this.reviewed, id);
    if (next) this.select(next);
  }

  /** Moves on without marking the change. */
  skip() {
    if (!this.mr) return;
    const next = nextAfter(this.mr.order, this.reviewed, this.currentChange);
    if (next && next !== this.currentChange) this.select(next);
  }

  private async refreshComments() {
    const k = this.key;
    if (k) this.comments = await api.listComments(k);
  }

  /** The comment goes on the change whose diff is on screen, which may not be the selected one. */
  async addLineComment(
    changeId: string,
    side: LineSide,
    line: number,
    body: string,
  ): Promise<boolean> {
    const k = this.key;
    if (!k) return false;
    const ok = await this.run(async () => {
      await api.addLineComment(k, changeId, side, line, body);
      await this.refreshComments();
      return true;
    });
    return ok === true;
  }

  async setGeneralComment(body: string): Promise<boolean> {
    const k = this.key;
    if (!k) return false;
    const ok = await this.run(async () => {
      await api.setGeneralComment(k, body);
      await this.refreshComments();
      return true;
    });
    return ok === true;
  }

  async editComment(id: number, body: string): Promise<boolean> {
    const ok = await this.run(async () => {
      await api.editComment(id, body);
      await this.refreshComments();
      return true;
    });
    return ok === true;
  }

  async deleteComment(id: number): Promise<boolean> {
    const ok = await this.run(async () => {
      await api.deleteComment(id);
      await this.refreshComments();
      return true;
    });
    return ok === true;
  }

  /** On failure the comments stay, locally and in the list. */
  async submit(decision: Decision): Promise<boolean> {
    const k = this.key;
    if (!k) return false;
    const ok = await this.run(async () => {
      await api.submit(k, decision);
      return true;
    });
    if (ok) this.comments = [];
    return ok === true;
  }
}

export const review = new ReviewState();
