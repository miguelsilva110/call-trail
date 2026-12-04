<script lang="ts">
  import { splitLabel } from '../lib/flow';
  import { review } from '../lib/state.svelte';
  import type { Change } from '../lib/types';
  import DiffView from './DiffView.svelte';
  import Icon from './Icon.svelte';

  let {
    change,
    collapsed = false,
    onToggle,
  }: { change: Change; collapsed?: boolean; onToggle?: () => void } = $props();

  const done = $derived(review.reviewed.has(change.id));
  const label = $derived(
    change.kind.type === 'method'
      ? splitLabel(change.kind.display)
      : { owner: '', name: change.path.split('/').pop() ?? change.path },
  );
  const badge = $derived(
    change.kind.type === 'method'
      ? change.kind.status.type === 'modified'
        ? 'changed'
        : change.kind.status.type
      : change.kind.binary
        ? 'binary file'
        : 'changed lines',
  );
</script>

<div class="box change" class:done>
  <div class="box-head">
    <button class="head-main" onclick={onToggle} aria-expanded={!collapsed}>
      <span class="chev"><Icon name={collapsed ? 'expand' : 'collapse'} size={12} /></span>
      <span class="title">
        {#if label.owner}<span class="owner">{label.owner}</span>{/if}<span class="name">{label.name}</span>
      </span>
      <span class="badge changed">{badge}</span>
      <span class="where mono">{change.path}</span>
    </button>
    <button
      class="mark"
      class:on={done}
      aria-pressed={done}
      onclick={() => review.setReviewed(change.id, !done)}
      disabled={review.busy}
    >
      <Icon name="check" size={13} />
      {done ? 'Reviewed' : 'Mark reviewed'}
    </button>
  </div>
  {#if !collapsed}
    <div class="box-body">
      {#if change.hunks.length}
        <DiffView
          {change}
          comments={review.comments}
          onComment={(side, line, body) => review.addLineComment(change.id, side, line, body)}
          onEdit={(id, body) => review.editComment(id, body)}
          onDelete={(id) => review.deleteComment(id)}
        />
      {:else}
        <p class="dim pad">
          {change.kind.type === 'hunk' && change.kind.binary ? 'Binary file changed.' : 'No line changes to show.'}
        </p>
      {/if}
    </div>
  {/if}
</div>
