<script lang="ts">
  import { commentTarget, diffRows, type DiffRow } from '../lib/code';
  import { registerOpener } from '../lib/registry';
  import type { Change, LineSide, PendingComment } from '../lib/types';

  let {
    change,
    comments,
    onComment,
    onEdit,
    onDelete,
  }: {
    change: Change;
    comments: PendingComment[];
    onComment: (side: LineSide, line: number, body: string) => Promise<boolean>;
    onEdit: (id: number, body: string) => Promise<boolean>;
    onDelete: (id: number) => Promise<boolean>;
  } = $props();

  const rows = $derived(diffRows(change));

  $effect(() => registerOpener(change.id, openComment));
  let selected = $state<number | null>(null);
  let open = $state<number | null>(null);
  let draft = $state('');
  let editing = $state<number | null>(null);
  let editDraft = $state('');

  const mine = $derived(comments.filter((c) => c.kind === 'line' && c.change_id === change.id));

  function commentsAt(row: DiffRow): PendingComment[] {
    const t = commentTarget(row);
    return t ? mine.filter((c) => c.side === t.side && c.line === t.line) : [];
  }

  /** Opens the comment box on the selected line, or on the first changed line. */
  export function openComment() {
    const i =
      selected !== null && commentTarget(rows[selected])
        ? selected
        : rows.findIndex((r) => commentTarget(r));
    if (i >= 0) startComment(i);
  }

  function startComment(i: number) {
    selected = i;
    open = i;
    draft = '';
  }

  async function save(i: number) {
    const t = commentTarget(rows[i]);
    if (!t || !draft.trim()) return;
    if (await onComment(t.side, t.line, draft)) {
      open = null;
      draft = '';
    }
  }

  async function saveEdit(id: number) {
    if (editDraft.trim() && (await onEdit(id, editDraft))) editing = null;
  }
</script>

<table class="diff">
  <tbody>
    {#each rows as row, i (i)}
      {#if row.kind === 'gap'}
        <tr class="gap"><td colspan="5">⋯</td></tr>
      {:else}
        <tr class={row.kind} class:selected={selected === i} onclick={() => (selected = i)}>
          <td class="gutter">
            {#if commentTarget(row)}
              <button class="add-btn" title="Comment on this line (c)" onclick={(e) => { e.stopPropagation(); startComment(i); }}>+</button>
            {/if}
          </td>
          <td class="num">{row.old ?? ''}</td>
          <td class="num">{row.new ?? ''}</td>
          <td class="mark">{row.kind === 'added' ? '+' : row.kind === 'removed' ? '-' : ' '}</td>
          <td class="text">{row.text}</td>
        </tr>
        {#each commentsAt(row) as c (c.id)}
          <tr><td colspan="5">
            <div class="comment-box">
              {#if editing === c.id}
                <textarea bind:value={editDraft}></textarea>
                <div class="actions">
                  <button class="primary" onclick={() => saveEdit(c.id)}>Save</button>
                  <button onclick={() => (editing = null)}>Cancel</button>
                </div>
              {:else}
                <div style:white-space="pre-wrap">{c.body}</div>
                <div class="actions">
                  <button onclick={() => { editing = c.id; editDraft = c.body; }}>Edit</button>
                  <button class="danger" onclick={() => onDelete(c.id)}>Delete</button>
                </div>
              {/if}
            </div>
          </td></tr>
        {/each}
        {#if open === i}
          <tr><td colspan="5">
            <div class="comment-box">
              <!-- svelte-ignore a11y_autofocus -->
              <textarea bind:value={draft} placeholder="Write a comment" autofocus></textarea>
              <div class="actions">
                <button class="primary" disabled={!draft.trim()} onclick={() => save(i)}>Add to review</button>
                <button onclick={() => (open = null)}>Cancel</button>
              </div>
            </div>
          </td></tr>
        {/if}
      {/if}
    {/each}
  </tbody>
</table>
