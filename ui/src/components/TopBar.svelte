<script lang="ts">
  import { review } from '../lib/state.svelte';

  let { onComments, onSubmit }: { onComments: () => void; onSubmit: () => void } = $props();

  const pct = $derived(
    review.progress.total ? (100 * review.progress.reviewed) / review.progress.total : 0,
  );
</script>

<header class="topbar">
  <button onclick={() => review.close()} title="Back to the start screen">←</button>
  <div class="title" title={review.mr?.view.meta.title}>
    !{review.mr?.view.mr.iid} {review.mr?.view.meta.title}
  </div>
  <span>{review.progress.reviewed} / {review.progress.total}</span>
  <div class="bar" role="progressbar" aria-valuenow={review.progress.reviewed} aria-valuemax={review.progress.total}>
    <div style:width="{pct}%"></div>
  </div>
  <button onclick={() => review.skip()} title="s">Skip</button>
  <button class="primary" onclick={() => review.reviewedAndNext()} disabled={review.busy || !review.currentChange} title="r">
    Reviewed and next
  </button>
  <button onclick={onComments}>Comments ({review.comments.length})</button>
  <button onclick={onSubmit}>Submit…</button>
</header>
