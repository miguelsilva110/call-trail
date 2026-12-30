<script lang="ts">
  import { viewOf, type Segment } from '../lib/flow';
  import { review } from '../lib/state.svelte';
  import ChangeBox from './ChangeBox.svelte';
  import Icon from './Icon.svelte';
  import NodeBox from './NodeBox.svelte';

  let { seg }: { seg: Segment } = $props();

  const id = $derived(seg.change.id);
  const current = $derived(review.currentChange === id);
  const v = $derived(viewOf(review.mr!, review.flow!, seg, review.revealOf(id)));
  let opened = $state(false);
  const collapsed = $derived(review.reviewed.has(id) && !current && !opened);
</script>

<section
  class="segment"
  class:current
  id={'change-' + id}
  aria-label="Change"
  onfocusin={() => review.focus(id)}
  onpointerdown={() => review.focus(id)}
>
  {#if !collapsed}
    {#if v.nextUp}
      <button class="reveal" onclick={() => review.showUp(id)}>
        <Icon name="up" size={13} /> called by <strong>{v.nextUp.label}</strong>
      </button>
      <div class="wire dashed"></div>
    {/if}
    {#each v.above as n, i (n.method)}
      <NodeBox node={n} onHide={() => review.hideUp(id, v.above.length - i)} />
      <div class="wire">
        {#if n.highlightLine}<span class="wire-note">calls at line {n.highlightLine}</span>{/if}
      </div>
    {/each}
  {/if}

  <ChangeBox change={seg.change} {collapsed} onToggle={() => (opened = !opened)} />

  {#if !collapsed}
    {#each v.below as n (n.method)}
      <div class="wire">
        {#if n.callLine}<span class="wire-note">calls at line {n.callLine}</span>{/if}
      </div>
      <NodeBox node={n} onHide={() => review.hideDown(id, n.method)} />
    {/each}
    {#each v.callers as n (n.method)}
      <div class="wire dashed"></div>
      <NodeBox node={n} onHide={() => review.setCallers(id, false)} />
    {/each}
    {#if v.closedDown.length || v.closedCallers}
      <div class="reveal-row">
        {#each v.closedDown as c (c.method)}
          <button class="reveal" class:probable={c.probable} onclick={() => review.showDown(id, c.method)}>
            <Icon name="down" size={13} /> calls <strong>{c.label}</strong>{c.probable ? ' ?' : ''}
          </button>
        {/each}
        {#if v.closedCallers}
          <button class="reveal subtle" onclick={() => review.setCallers(id, true)}>
            <Icon name="plus" size={13} /> also called by {v.closedCallers} other{v.closedCallers === 1 ? '' : 's'}
          </button>
        {/if}
      </div>
    {/if}
  {/if}
</section>
