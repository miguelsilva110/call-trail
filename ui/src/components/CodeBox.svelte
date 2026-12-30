<script lang="ts">
  import { api, errorText } from '../lib/api';
  import { sliceLines } from '../lib/code';
  import type { FlowNode } from '../lib/flow';
  import { review } from '../lib/state.svelte';
  import CodeView from './CodeView.svelte';

  let { node }: { node: FlowNode } = $props();

  const cache = new Map<string, Promise<string>>();

  function load(path: string): Promise<string> {
    const k = review.key!;
    const sha = review.mr!.view.meta.diff_refs.head_sha;
    const id = `${k.project}!${k.iid}@${sha}:${path}`;
    let p = cache.get(id);
    if (!p) {
      p = api.readFile(k, path);
      cache.set(id, p);
      p.catch(() => cache.delete(id));
    }
    return p;
  }

  let text = $state<string | null>(null);
  let error = $state<string | null>(null);

  $effect(() => {
    const path = node.path;
    text = null;
    error = null;
    let live = true;
    load(path)
      .then((t) => live && (text = t))
      .catch((e) => live && (error = errorText(e)));
    return () => {
      live = false;
    };
  });

  const code = $derived(text ? sliceLines(text, node.range) : null);
</script>

{#if error}
  <p class="error pad">{error}</p>
{:else if code}
  <CodeView text={code.text} start={code.start} path={node.path} highlightLine={node.highlightLine} />
{:else}
  <p class="dim pad">Loading…</p>
{/if}
