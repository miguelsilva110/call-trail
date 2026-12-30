<script lang="ts">
  import { review } from '../lib/state.svelte';
  import Icon from './Icon.svelte';

  let { onComments, onSubmit }: { onComments: () => void; onSubmit: () => void } = $props();

  const pct = $derived(
    review.progress.total ? (100 * review.progress.reviewed) / review.progress.total : 0,
  );
</script>

<header class="topbar">
  <button class="icon-btn" onclick={() => review.close()} title="Back to the start screen" aria-label="Back">
    <Icon name="back" size={16} />
  </button>
  <div class="mr-title" title={review.mr?.view.meta.title}>
    <span class="mr-id">!{review.mr?.view.mr.iid}</span>
    <span class="mr-name">{review.mr?.view.meta.title}</span>
  </div>
  <div class="progress" title="Changes marked Reviewed">
    <span class="count">{review.progress.reviewed}<span class="of">&nbsp;/&nbsp;{review.progress.total}</span></span>
    <div class="bar" role="progressbar" aria-valuenow={review.progress.reviewed} aria-valuemin="0" aria-valuemax={review.progress.total}>
      <div style:width="{pct}%"></div>
    </div>
  </div>
  <button onclick={() => review.skip()} title="Skip (s)">Skip</button>
  <button class="primary" onclick={() => review.reviewedAndNext()} disabled={review.busy || !review.currentChange} title="Reviewed and next (r)">
    <Icon name="check" size={14} /> Reviewed and next
  </button>
  <button onclick={onComments} aria-label="Comments ({review.comments.length})" title="Pending comments"><Icon name="message" size={14} /> {review.comments.length}</button>
  <button onclick={onSubmit}>Submit…</button>
</header>
