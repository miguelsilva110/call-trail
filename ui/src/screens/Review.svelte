<script lang="ts">
  import { tick } from 'svelte';
  import { handleKey } from '../lib/keys';
  import { openComment } from '../lib/registry';
  import { review } from '../lib/state.svelte';
  import { segmentsOf } from '../lib/flow';
  import CommentsPanel from '../components/CommentsPanel.svelte';
  import Icon from '../components/Icon.svelte';
  import SegmentView from '../components/SegmentView.svelte';
  import Sidebar from '../components/Sidebar.svelte';
  import SubmitDialog from '../components/SubmitDialog.svelte';
  import TopBar from '../components/TopBar.svelte';

  let showComments = $state(false);
  let showSubmit = $state(false);

  const mr = $derived(review.mr!);
  const flow = $derived(review.flow);
  const segments = $derived(flow ? segmentsOf(mr, flow) : []);
  const reviewedHere = $derived(segments.filter((s) => review.reviewed.has(s.change.id)).length);

  $effect(() => {
    const tickValue = review.scrollTick;
    const id = review.currentChange;
    if (!tickValue || !id) return;
    tick().then(() => {
      const reduce = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
      document
        .getElementById('change-' + id)
        ?.scrollIntoView?.({ block: 'start', behavior: reduce ? 'auto' : 'smooth' });
    });
  });

  function onKey(e: KeyboardEvent) {
    if (showComments || showSubmit) return;
    const handled = handleKey(e, {
      reviewedAndNext: () => review.reviewedAndNext(),
      skip: () => review.skip(),
      comment: () => openComment(review.currentChange),
      prevChange: () => review.step(-1),
      nextChange: () => review.step(1),
    });
    if (handled) e.preventDefault();
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="review">
  <TopBar onComments={() => (showComments = true)} onSubmit={() => (showSubmit = true)} />
  <Sidebar />
  <main class="stage">
    {#if review.allDone}
      <div class="banner">
        <Icon name="check" size={16} /> Every change is Reviewed.
        <button class="primary" onclick={() => (showSubmit = true)}>Submit review…</button>
      </div>
    {/if}
    {#if review.error}<div class="error pad">{review.error}</div>{/if}

    {#if flow}
      <header class="flow-head">
        <div>
          <p class="eyebrow">{flow.kind.type === 'entry' ? 'Flow' : flow.kind.type === 'tests' ? 'Tests' : flow.kind.type === 'other' ? 'Other changes' : 'Changed code'}</p>
          <h1>{flow.title}</h1>
          <p class="dim">
            {segments.length} change{segments.length === 1 ? '' : 's'} · {reviewedHere} reviewed
          </p>
        </div>
        {#if flow.paths.length}
          <div class="flow-actions">
            <button onclick={() => review.revealFlow(true)}><Icon name="expand" size={13} /> Show whole flow</button>
            <button onclick={() => review.revealFlow(false)}><Icon name="collapse" size={13} /> Changes only</button>
          </div>
        {/if}
      </header>
      <div class="segments">
        {#each segments as seg (seg.change.id)}
          <SegmentView {seg} />
        {/each}
      </div>
    {:else}
      <p class="dim pad">Pick a flow on the left.</p>
    {/if}
  </main>
</div>

{#if showComments}<CommentsPanel onClose={() => (showComments = false)} />{/if}
{#if showSubmit}<SubmitDialog onClose={() => (showSubmit = false)} />{/if}
