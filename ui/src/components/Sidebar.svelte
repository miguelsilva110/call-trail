<script lang="ts">
  import { changeLabel, isCollapsed } from '../lib/flow';
  import { review } from '../lib/state.svelte';

  let tab = $state<'flows' | 'files'>('flows');
  const mr = $derived(review.mr!);
  const changes = $derived(new Map(mr.view.analysis.changes.map((c) => [c.id, c])));
</script>

<nav class="sidebar">
  <div class="tabs">
    <button class:on={tab === 'flows'} onclick={() => (tab = 'flows')}>Flows</button>
    <button class:on={tab === 'files'} onclick={() => (tab = 'files')}>Files</button>
  </div>

  {#if tab === 'flows'}
    {#each mr.view.analysis.flows as flow (flow.id)}
      <div class="flow-title">{flow.title} <span class="dim">({flow.changes.length})</span></div>
      {#each flow.changes as id (id)}
        {@const c = changes.get(id)}
        {#if c}
          <button
            class="item"
            class:on={review.currentChange === id && review.currentFlow === flow.id}
            class:done={isCollapsed(id, review.reviewed, review.currentChange)}
            onclick={() => review.select(id, flow.id)}
          >
            <span class="tick">{review.reviewed.has(id) ? '✓' : ''}</span>
            <span>{changeLabel(mr, c)}</span>
          </button>
        {/if}
      {/each}
    {/each}
  {:else}
    {#each mr.view.files as f (f.path)}
      <div class="flow-title" title={f.path}>
        {f.path.split('/').pop()} <span class="dim">{f.status}</span>
      </div>
      {#each mr.view.analysis.changes.filter((c) => c.path === f.path) as c (c.id)}
        <button
          class="item"
          class:on={review.currentChange === c.id}
          class:done={isCollapsed(c.id, review.reviewed, review.currentChange)}
          onclick={() => review.select(c.id)}
        >
          <span class="tick">{review.reviewed.has(c.id) ? '✓' : ''}</span>
          <span>{changeLabel(mr, c)}</span>
        </button>
      {/each}
    {/each}
  {/if}
</nav>
