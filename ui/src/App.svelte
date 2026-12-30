<script lang="ts">
  import { review } from './lib/state.svelte';
  import Start from './screens/Start.svelte';
  import Review from './screens/Review.svelte';
</script>

{#if review.mr}
  <Review />
{:else}
  <Start />
{/if}
