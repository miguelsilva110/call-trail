<script lang="ts">
  import { onMount } from 'svelte';
  import { api, errorText } from '../lib/api';
  import { review } from '../lib/state.svelte';
  import type { RecentMr } from '../lib/types';
  import Settings from './Settings.svelte';

  let url = $state('');
  let recent = $state<RecentMr[]>([]);
  let configured = $state(true);
  let showSettings = $state(false);
  let loadError = $state<string | null>(null);

  async function load() {
    try {
      const s = await api.getSettings();
      configured = !!s.server_url && s.has_token;
      showSettings = !configured;
      recent = await api.recent();
    } catch (e) {
      loadError = errorText(e);
    }
  }

  onMount(load);

  async function open(e: Event) {
    e.preventDefault();
    if (url.trim()) await review.open(url.trim());
  }

  async function settingsDone() {
    showSettings = false;
    await load();
  }
</script>

<div class="start">
  <h1>call-trail</h1>
  {#if showSettings}
    <Settings onDone={settingsDone} />
  {:else}
    <form class="open-form" onsubmit={open}>
      <input bind:value={url} placeholder="Paste a merge request link" aria-label="Merge request link" />
      <button class="primary" type="submit" disabled={review.busy || !url.trim()}>
        {review.busy ? 'Loading…' : 'Open'}
      </button>
    </form>
    {#if review.error}<p class="error">{review.error}</p>{/if}
    {#if loadError}<p class="error">{loadError}</p>{/if}
    {#if recent.length}
      <h3>Recent</h3>
      <ul class="recent">
        {#each recent as r (r.project + r.iid)}
          <li>
            <button onclick={() => review.open(r.web_url)} disabled={review.busy}>
              <strong>!{r.iid}</strong> {r.title}
              <span class="dim"> · {r.project}</span>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
    <p><button onclick={() => (showSettings = true)}>Settings</button></p>
  {/if}
</div>
