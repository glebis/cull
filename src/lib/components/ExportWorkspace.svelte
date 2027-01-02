<script lang="ts">
    import FileExport from './FileExport.svelte';
    import Export from './Export.svelte';
    let proof=$state(false);
</script>
{#if proof}
    <div class="proof-workspace"><div class="return"><button onclick={()=>proof=false}>‹ Export files</button></div><Export /></div>
{:else}
    <FileExport onproof={()=>proof=true}/>
{/if}
<style>
    .proof-workspace{grid-area:main;min-height:0;min-width:0;display:flex;flex-direction:column;overflow:hidden}
    .return{padding:8px 16px;background:var(--surface);border-bottom:1px solid var(--border)}button{font:inherit;background:var(--bg);color:var(--text);border:1px solid var(--border);padding:6px 10px;border-radius:var(--radius);cursor:pointer}
</style>
