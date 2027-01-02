<script lang="ts">
    import { exportFolderOpen, exportFolderSmartCollection } from '$lib/stores';
    import ModalDialog from '$lib/components/ModalDialog.svelte';
    import FileExport from './FileExport.svelte';
    function close(){exportFolderOpen.set(false);exportFolderSmartCollection.set(null)}
</script>
{#if $exportFolderOpen}
    <ModalDialog titleId="export-folder-title" onclose={close} overlayClass="export-backdrop" panelClass="export-panel">
        <span id="export-folder-title" class="sr-only">Export files</span>
        <FileExport modal onclose={close}/>
    </ModalDialog>
{/if}
<style>
    :global(.export-backdrop){--modal-align-items: flex-start;display:flex;align-items:flex-start;justify-content:center;padding-top:6vh}
    :global(.export-panel){background:var(--surface);border:1px solid var(--border);border-radius:var(--radius);max-width:96vw;padding:0;overflow:hidden}
    .sr-only{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(100%)}
</style>
