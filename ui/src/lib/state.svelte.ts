import { api, errorText } from './api';
import { changeMap, chipsFor, defaultChip, flowOfChange, nextAfter, type Chip } from './flow';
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
  chipIndex = $state(0);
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

  get chips(): Chip[] {
    if (!this.mr || !this.flow || !this.currentChange) return [];
    return chipsFor(this.mr, this.flow, this.currentChange);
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
    this.chipIndex = flow ? defaultChip(this.mr, chipsFor(this.mr, flow, changeId), changeId) : 0;
  }

  setChip(i: number) {
    if (i >= 0 && i < this.chips.length) this.chipIndex = i;
  }

  stepChip(delta: number) {
    this.setChip(this.chipIndex + delta);
  }

  /** Marks the current change Reviewed and moves to the next unreviewed one. */
  async reviewedAndNext() {
    const k = this.key;
    const id = this.currentChange;
    if (!k || !id || !this.mr) return;
    const progress = await this.run(() => api.setReviewed(k, id, true));
    if (!progress) return;
    this.reviewed = new Set([...this.reviewed, id]);
    this.progress = progress;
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
