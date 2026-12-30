<script lang="ts">
  import { review } from '../lib/state.svelte';
  import type { PendingComment } from '../lib/types';

  let { onClose }: { onClose: () => void } = $props();

  const general = $derived(review.comments.find((c) => c.kind === 'general'));
  const lines = $derived(review.comments.filter((c) => c.kind === 'line'));
  let generalDraft = $state('');
  let editing = $state<number | null>(null);
  let editDraft = $state('');

  $effect(() => {
    generalDraft = general?.body ?? '';
  });

  function jump(c: PendingComment) {
    if (c.change_id) review.select(c.change_id);
    onClose();
  }

  async function saveEdit(id: number) {
    if (editDraft.trim() && (await review.editComment(id, editDraft))) editing = null;
  }
</script>

<div class="overlay" role="presentation" onclick={onClose} onkeydown={(e) => e.key === 'Escape' && onClose()}>
  <div class="panel" role="dialog" aria-label="Comments" tabindex="-1" onclick={(e) => e.stopPropagation()} onkeydown={(e) => e.stopPropagation()}>
    <h3>General comment</h3>
    <textarea bind:value={generalDraft} placeholder="A comment on the whole merge request"></textarea>
    <p><button onclick={() => review.setGeneralComment(generalDraft)}>Save</button></p>

    <h3>Line comments ({lines.length})</h3>
    {#if !lines.length}<p class="dim">Click + next to a changed line to add one.</p>{/if}
    {#each lines as c (c.id)}
      <div class="comment-item">
        <button class="where-btn" onclick={() => jump(c)}>{c.new_path}:{c.line} ({c.side})</button>
        {#if editing === c.id}
          <textarea bind:value={editDraft}></textarea>
          <p>
            <button class="primary" onclick={() => saveEdit(c.id)}>Save</button>
            <button onclick={() => (editing = null)}>Cancel</button>
          </p>
        {:else}
          <div style:white-space="pre-wrap">{c.body}</div>
          <p>
            <button onclick={() => { editing = c.id; editDraft = c.body; }}>Edit</button>
            <button class="danger" onclick={() => review.deleteComment(c.id)}>Delete</button>
          </p>
        {/if}
      </div>
    {/each}
    {#if review.error}<p class="error">{review.error}</p>{/if}
    <p><button onclick={onClose}>Close</button></p>
  </div>
</div>
