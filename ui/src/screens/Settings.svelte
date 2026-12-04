<script lang="ts">
  import { onMount } from 'svelte';
  import { api, errorText } from '../lib/api';

  let { onDone }: { onDone: () => void } = $props();

  let serverUrl = $state('');
  let token = $state('');
  let hasToken = $state(false);
  let error = $state<string | null>(null);

  onMount(async () => {
    try {
      const s = await api.getSettings();
      serverUrl = s.server_url ?? '';
      hasToken = s.has_token;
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
  <label for="token">Personal access token (scope: api)</label>
  <input
    id="token"
    type="password"
    bind:value={token}
    placeholder={hasToken ? 'saved in the Keychain, leave empty to keep it' : 'glpat-…'}
    autocomplete="off"
  />
  <p class="dim">The token is stored in the macOS Keychain, never in a file.</p>
  {#if error}<p class="error">{error}</p>{/if}
  <p><button class="primary" type="submit">Save</button></p>
</form>
