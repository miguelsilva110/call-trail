<script lang="ts">
  import { splitLabel } from '../lib/flow';
  import { review } from '../lib/state.svelte';
  import Icon from './Icon.svelte';

  let tab = $state<'flows' | 'files'>('flows');
  const mr = $derived(review.mr!);
  const changes = $derived(new Map(mr.view.analysis.changes.map((c) => [c.id, c])));

  function parts(id: string) {
    const c = changes.get(id);
    if (!c) return { owner: '', name: id };
    if (c.kind.type === 'method') return splitLabel(c.kind.display);
    return { owner: '', name: c.path.split('/').pop() ?? c.path };
  }

  function done(ids: string[]) {
    return ids.filter((id) => review.reviewed.has(id)).length;
  }
</script>

<nav class="sidebar" aria-label="Flows and files">
  <div class="tabs" role="tablist">
    <button role="tab" aria-selected={tab === 'flows'} class:on={tab === 'flows'} onclick={() => (tab = 'flows')}>Flows</button>
    <button role="tab" aria-selected={tab === 'files'} class:on={tab === 'files'} onclick={() => (tab = 'files')}>Files</button>
  </div>

  <div class="side-scroll">
    {#if tab === 'flows'}
      {#each mr.view.analysis.flows as flow (flow.id)}
        {@const d = done(flow.changes)}
        <button
          class="flow-item"
          class:on={review.currentFlow === flow.id}
          class:complete={d === flow.changes.length}
          onclick={() => review.select(flow.changes.find((id) => !review.reviewed.has(id)) ?? flow.changes[0], flow.id)}
          title={flow.title}
        >
          <span class="flow-name">{flow.title}</span>
          <span class="flow-count">
            {#if d === flow.changes.length}<Icon name="check" size={12} />{:else}{d}/{flow.changes.length}{/if}
          </span>
        </button>
        {#if review.currentFlow === flow.id}
          <ul class="change-list">
            {#each flow.changes as id (id)}
              {@const p = parts(id)}
              <li>
                <button class="change-item" class:on={review.currentChange === id} onclick={() => review.select(id, flow.id)} title={p.owner ? `${p.owner}.${p.name}` : p.name}>
                  <span class="dot" class:done={review.reviewed.has(id)}></span>
                  <span class="lbl"><span class="nm">{p.name}</span>{#if p.owner}<span class="ow">{p.owner}</span>{/if}</span>
                </button>
              </li>
            {/each}
          </ul>
        {/if}
      {/each}
    {:else}
      {#each mr.view.files as f (f.path)}
        <div class="file-head" title={f.path}>
          <span class="nm">{f.path.split('/').pop()}</span>
          <span class="ow">{f.path.split('/').slice(0, -1).join('/')}</span>
        </div>
        <ul class="change-list">
          {#each mr.view.analysis.changes.filter((c) => c.path === f.path) as c (c.id)}
            {@const p = parts(c.id)}
            <li>
              <button class="change-item" class:on={review.currentChange === c.id} onclick={() => review.select(c.id)}>
                <span class="dot" class:done={review.reviewed.has(c.id)}></span>
                <span class="lbl"><span class="nm">{p.name}</span>{#if p.owner}<span class="ow">{p.owner}</span>{/if}</span>
              </button>
            </li>
          {/each}
        </ul>
      {/each}
    {/if}
  </div>
</nav>
