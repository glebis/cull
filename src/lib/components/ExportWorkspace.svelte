<script lang="ts">
    import FileExport from './FileExport.svelte';
    import Export from './Export.svelte';
    import {zenMode} from '$lib/stores';
    let proof=$state(false);
</script>
{#if proof}
    <div class="proof-workspace">{#if !$zenMode}<div class="return"><button onclick={()=>proof=false}>‹ Export files</button></div>{/if}<Export /></div>
{:else}
    <FileExport onproof={()=>proof=true}/>
{/if}
<style>
    .proof-workspace{grid-area:main;min-height:0;min-width:0;display:flex;flex-direction:column;overflow:hidden}
    :global(.proof-workspace .export-view){flex:1;min-height:0}.return{padding:8px 16px;background:var(--surface);border-bottom:1px solid var(--border)}button{font:inherit;background:var(--bg);color:var(--text);border:1px solid var(--border);padding:6px 10px;border-radius:var(--radius);cursor:pointer}
</style>
