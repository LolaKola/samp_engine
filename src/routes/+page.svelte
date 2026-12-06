<script lang="ts">
  import { goto } from '$app/navigation';
  import StartScreen from '$lib/components/StartScreen.svelte';
  const openWorkspace = () => goto('/workspace');
</script>
<StartScreen onNew={openWorkspace} onOpen={openWorkspace} onImport={() => {}} onRecent={openWorkspace} />
