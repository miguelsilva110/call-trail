<script lang="ts">
  import { review } from '../lib/state.svelte';
  import type { Decision } from '../lib/types';

  let { onClose }: { onClose: () => void } = $props();

  let general = $state(review.comments.find((c) => c.kind === 'general')?.body ?? '');
  const lineCount = $derived(review.comments.filter((c) => c.kind === 'line').length);
  const left = $derived(review.progress.total - review.progress.reviewed);

  async function send(decision: Decision) {
    if (!(await review.setGeneralComment(general))) return;
    if (await review.submit(decision)) onClose();
  }
</script>

<div class="overlay center" role="presentation" onclick={onClose} onkeydown={(e) => e.key === 'Escape' && onClose()}>
  <div class="dialog" role="dialog" aria-label="Submit review" tabindex="-1" onclick={(e) => e.stopPropagation()} onkeydown={(e) => e.stopPropagation()}>
    <h3>Submit review</h3>
    {#if left > 0}
      <p class="dim">{left} change{left === 1 ? '' : 's'} not marked Reviewed yet.</p>
    {/if}
    <p>{lineCount} line comment{lineCount === 1 ? '' : 's'} will be sent together.</p>
    <label for="general">General comment (optional)</label>
    <textarea id="general" bind:value={general}></textarea>
    {#if review.error}<p class="error">{review.error}</p>{/if}
    <div class="buttons">
      <button onclick={onClose}>Cancel</button>
      <button class="danger" disabled={review.busy} onclick={() => send('request_changes')}>Request changes</button>
      <button class="primary" disabled={review.busy} onclick={() => send('approve')}>Approve</button>
    </div>
  </div>
</div>
