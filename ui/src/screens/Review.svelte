<script lang="ts">
  import { api, errorText } from '../lib/api';
  import { sliceLines } from '../lib/code';
  import { methodChanges } from '../lib/flow';
  import { handleKey } from '../lib/keys';
  import { review } from '../lib/state.svelte';
  import ChipRow from '../components/ChipRow.svelte';
  import CodeView from '../components/CodeView.svelte';
  import CommentsPanel from '../components/CommentsPanel.svelte';
  import DiffView from '../components/DiffView.svelte';
  import Sidebar from '../components/Sidebar.svelte';
  import SubmitDialog from '../components/SubmitDialog.svelte';
  import TopBar from '../components/TopBar.svelte';

  let showComments = $state(false);
  let showSubmit = $state(false);
  let diffView = $state<{ openComment: () => void } | undefined>();
  let fileText = $state<string | null>(null);
  let fileError = $state<string | null>(null);

  const mr = $derived(review.mr!);
  const chip = $derived(review.chips[review.chipIndex] ?? null);
  const changedBy = $derived(methodChanges(mr));
  /** The change whose diff is shown: the chip's own change, or the selected change. */
  const shownChange = $derived(chip ? (changedBy.get(chip.method) ?? null) : review.change);
  const info = $derived(chip ? mr.view.analysis.methods[chip.method] : undefined);
  const needsFile = $derived(!!chip && !shownChange && !!info);
  /** In a chain, the line of this method that calls the next chip. */
  const callLine = $derived.by(() => {
    const next = review.chips[review.chipIndex + 1];
    return next && next.role === 'chain' ? next.callLine : null;
  });

  $effect(() => {
    const k = review.key;
    const path = needsFile ? info!.path : null;
    fileText = null;
    fileError = null;
    if (!k || !path) return;
    let live = true;
    api
      .readFile(k, path)
      .then((t) => live && (fileText = t))
      .catch((e) => live && (fileError = errorText(e)));
    return () => {
      live = false;
    };
  });

  const code = $derived(fileText && info ? sliceLines(fileText, info.range) : null);

  function addLine(side: 'old' | 'new', line: number, body: string) {
    return shownChange ? review.addLineComment(shownChange.id, side, line, body) : Promise.resolve(false);
  }

  function onKey(e: KeyboardEvent) {
    if (showComments || showSubmit) return;
    const handled = handleKey(e, {
      reviewedAndNext: () => review.reviewedAndNext(),
      skip: () => review.skip(),
      comment: () => diffView?.openComment(),
      chipLeft: () => review.stepChip(-1),
      chipRight: () => review.stepChip(1),
    });
    if (handled) e.preventDefault();
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="review">
  <TopBar onComments={() => (showComments = true)} onSubmit={() => (showSubmit = true)} />
  <Sidebar />
  <main class="main">
    {#if review.allDone}
      <div class="banner">
        Every change is Reviewed.
        <button class="primary" onclick={() => (showSubmit = true)}>Submit review…</button>
      </div>
    {/if}
    {#if review.error}<div class="error" style="padding: 0 12px">{review.error}</div>{/if}
    <ChipRow />
    {#if shownChange}
      <div class="code-head">
        <span>
          {shownChange.kind.type === 'method' ? shownChange.kind.display + ' · changed' : 'Changed lines'}
        </span>
        <span class="mono">{shownChange.path}</span>
      </div>
      <div class="code-area">
        {#key shownChange.id}
          <DiffView
            bind:this={diffView}
            change={shownChange}
            comments={review.comments}
            onComment={addLine}
            onEdit={(id, body) => review.editComment(id, body)}
            onDelete={(id) => review.deleteComment(id)}
          />
        {/key}
      </div>
    {:else if info}
      <div class="code-head">
        <span>{info.display}</span>
        <span class="mono">{info.path}:{info.range.start}–{info.range.end}</span>
      </div>
      <div class="code-area">
        {#if fileError}
          <p class="error" style="padding: 12px">{fileError}</p>
        {:else if code}
          <CodeView
            text={code.text}
            start={code.start}
            path={info.path}
            highlightLine={callLine}
            onLineClick={(line) => line === callLine && review.setChip(review.chipIndex + 1)}
          />
        {:else}
          <p class="dim" style="padding: 12px">Loading…</p>
        {/if}
      </div>
    {:else}
      <p class="dim" style="padding: 12px">Select a change in the list.</p>
    {/if}
  </main>
</div>

{#if showComments}<CommentsPanel onClose={() => (showComments = false)} />{/if}
{#if showSubmit}<SubmitDialog onClose={() => (showSubmit = false)} />{/if}
