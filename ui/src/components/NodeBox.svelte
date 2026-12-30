<script lang="ts">
  import { splitLabel, type FlowNode } from '../lib/flow';
  import CodeBox from './CodeBox.svelte';
  import { review } from '../lib/state.svelte';
  import Icon from './Icon.svelte';

  let { node, onHide }: { node: FlowNode; onHide: () => void } = $props();

  const label = $derived(splitLabel(node.label));
  const role = $derived(
    node.isEntry ? 'entry point' : node.role === 'up' ? 'calls down' : node.role === 'down' ? 'called' : 'also calls it',
  );
</script>

{#if node.change}
  <div class="box node linked">
    <div class="box-head">
      <div class="head-main static">
        <span class="title">
          {#if label.owner}<span class="owner">{label.owner}</span>{/if}<span class="name">{label.name}</span>
        </span>
        <span class="badge changed">also changed</span>
        <span class="where mono">{node.path}</span>
      </div>
      <button class="ghost" onclick={() => review.select(node.change!.id)}>Go to its change</button>
    </div>
  </div>
{:else}
  <div class="box node" class:probable={node.probable}>
    <div class="box-head">
      <div class="head-main static">
        <span class="title">
          {#if label.owner}<span class="owner">{label.owner}</span>{/if}<span class="name">{label.name}</span>
        </span>
        <span class="badge" class:entry={node.isEntry}>{role}</span>
        {#if node.probable}<span class="badge probable" title="The analysis is not sure of this call">probable link</span>{/if}
        <span class="where mono">{node.path}:{node.range.start}–{node.range.end}</span>
      </div>
      <button class="ghost" onclick={onHide} title="Hide this step"><Icon name="close" size={13} /> Hide</button>
    </div>
    <div class="box-body"><CodeBox {node} /></div>
  </div>
{/if}
