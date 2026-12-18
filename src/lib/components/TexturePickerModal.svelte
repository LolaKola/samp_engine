<script lang="ts">
  // Совместимый экспорт для старых импортов TexturePickerModal.
  import TexturePickerModal from '$lib/components/map-editor/asset-browser/TexturePickerModal.svelte';

  let {
    gtaRoot,
    txdName,
    onApply,
    onClose
  }: {
    gtaRoot: string;
    txdName: string;
    onApply: (rasterName: string) => void;
    onClose: () => void;
  } = $props();
</script>

<TexturePickerModal
  {gtaRoot}
  {txdName}
  {onApply}
  {onClose}
/>
