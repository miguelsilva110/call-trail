<script lang="ts">
  import { onMount } from 'svelte';
  import { api, errorText } from '../lib/api';
  import type { TokenSource } from '../lib/types';

  let { onDone }: { onDone: () => void } = $props();

  let serverUrl = $state('');
  let token = $state('');
  let hasToken = $state(false);
  let source = $state<TokenSource | null>(null);
  let error = $state<string | null>(null);

  onMount(async () => {
    try {
      const s = await api.getSettings();
      serverUrl = s.server_url ?? '';
      hasToken = s.has_token;
      source = s.token_source;
    } catch (e) {
      error = errorText(e);
    }
  });

  async function save(e: Event) {
    e.preventDefault();
    error = null;
    try {
      await api.saveSettings(serverUrl, token || null);
      token = '';
      onDone();
    } catch (err) {
      error = errorText(err);
    }
  }
</script>

<form class="settings" onsubmit={save}>
  <h2>Settings</h2>
  <label for="server">GitLab server URL</label>
  <input id="server" bind:value={serverUrl} placeholder="https://gitlab.example.com" />
  {#if source === 'glab'}
    <p class="ok">Using your <code>glab</code> login for this server. No token needed.</p>
  {:else if source === 'env'}
    <p class="ok">Using the <code>GITLAB_TOKEN</code> environment variable. No token needed.</p>
  {/if}
  <label for="token">
    {source === 'saved' || !source ? 'Personal access token (scope: api)' : 'Or save a personal access token (optional)'}
  </label>
  <input
    id="token"
    type="password"
    bind:value={token}
    placeholder={source === 'saved' ? 'saved in the Keychain, leave empty to keep it' : 'glpat-…'}
    autocomplete="off"
  />
  <p class="dim">
    The app also reads the login of the <code>glab</code> command if you have one. A token you paste is stored in
    the system keychain, never in a file.
  </p>
  {#if error}<p class="error">{error}</p>{/if}
  <p><button class="primary" type="submit">Save</button></p>
</form>
