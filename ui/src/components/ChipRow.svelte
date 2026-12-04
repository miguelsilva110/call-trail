<script lang="ts">
  import { review } from '../lib/state.svelte';

  const chips = $derived(review.chips);
</script>

{#if chips.length}
  <div class="chips">
    {#each chips as chip, i (chip.method)}
      {#if i > 0 && chip.role === 'chain'}<span class="sep">→</span>{/if}
      {#if chip.role === 'callee' && chips[i - 1]?.role === 'chain'}<span class="sep">calls</span>{/if}
      {#if chip.role === 'caller' && chips[i - 1]?.role !== 'caller'}<span class="sep">also called by</span>{/if}
      <button
        class="chip {chip.role}"
        class:on={i === review.chipIndex}
        class:probable={chip.probable}
        onclick={() => review.setChip(i)}
        title={chip.probable ? 'Probable link: the analysis is not sure of this call' : chip.method}
      >
        {chip.label}{chip.changed ? ' ●' : ''}{chip.probable ? ' ?' : ''}
      </button>
    {/each}
  </div>
{/if}
