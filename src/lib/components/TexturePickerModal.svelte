<script lang="ts">
  // Совместимый экспорт для старых импортов TexturePickerModal.
  import TexturePickerModal from '$lib/components/map-editor/asset-browser/TexturePickerModal.svelte';
  let props = $props();
</script>

<TexturePickerModal {...props} />
