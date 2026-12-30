<script lang="ts">
    import { recoveryFolders, previewFolderRecovery, applyFolderRecovery, type RecoveryPreview } from '$lib/api';
    import { referencedSources, referencedSourceIndexing } from '$lib/referenced-sources';
    import { loadImagesForCurrentScope } from '$lib/image-loading';
    import { showToast } from '$lib/stores';

    let { sourceId, folder }: {sourceId: string; folder: string} = $props();
    let dialog: HTMLDialogElement;
    let folders = $state<string[]>([]);
    let original = $state('');
    let to = $state('');
    let destination = $state('');
    let busy = $state(false);
    let error = $state('');
    let result = $state<RecoveryPreview | null>(null);
    let connected = $derived($referencedSources.filter(s => !s.offline_at));
    let request = $derived({from: sourceId, folder: original, to, destination});

    async function open() {
        original = folder;
        to = '';
        destination = '';
        error = '';
        result = null;
        folders = folder ? [folder] : [];
        dialog.showModal();
        busy = true;
        try {
            const paths = await recoveryFolders(sourceId);
            folders = [...new Set([...folders, ...paths])];
        } catch (e) { error = String(e); }
        finally { busy = false; }
    }

    async function run() {
        if (busy) return;
        busy = true;
        error = '';
        try {
            if (!result) {
                result = await previewFolderRecovery(request);
                return;
            }
            const count = await applyFolderRecovery(request, result.token);
            dialog.close();
            showToast(`Located ${count} files. Undo is available in History.`, {type: 'info'});
            void loadImagesForCurrentScope({force: true, invalidateCache: true}).catch(e =>
                showToast('Could not refresh the folder', {type:'error', detail:String(e)}));
        } catch (e) { result = null; error = String(e); }
        finally { busy = false; }
    }
</script>

<button onclick={open} disabled={$referencedSourceIndexing || busy}>Locate folder…</button>
<dialog bind:this={dialog} aria-label="Locate folder" oncancel={e => { if (busy) e.preventDefault(); }}>
    <h2>Locate folder</h2>
    <p>Source · {$referencedSources.find(s => s.id === sourceId)?.display_name} · {sourceId}</p>
    <p>Update catalog links only. Includes all subfolders, hidden files and rejected images. Files stay on disk.</p>
    {#if !connected.length}<p>Connect a drive or add a referenced folder before previewing.</p>{/if}
    <fieldset disabled={busy} onchange={() => { result = null; error = ''; }}>
        <label>Original folder
            <select bind:value={original}>
                <option value="">Entire source</option>
                {#each folders as path}<option value={path}>{path}</option>{/each}
            </select>
        </label>
        <label>Connected source
            <select bind:value={to}>
                <option value="">Select a source</option>
                {#each connected as s}<option value={s.id}>{s.display_name} · {s.last_mount_path} · {s.platform_volume_id ?? s.id}</option>{/each}
            </select>
        </label>
        <label>Destination folder relative to source
            <input bind:value={destination} oninput={() => result = null} placeholder="Leave empty for the source root" />
        </label>
    </fieldset>
    {#if error}<p role="alert">{error}</p>{/if}
    {#if busy}<p role="status">Checking catalog and files…</p>
    {:else if result}
        <p role="status">{result.matched.length} verified · {result.conflicts.length} {result.conflicts.length === 1 ? 'conflict' : 'conflicts'} · {result.missing.length} missing</p>
        <p>Only verified files will be relinked. Other links remain in the original folder.</p>
        {#each [['Verified',result.matched],['Conflicts',result.conflicts],['Missing',result.missing]] as group}
            {#if group[1].length}<details><summary>{group[0]}</summary><pre>{(group[1] as string[]).join('\n')}</pre></details>{/if}
        {/each}
    {/if}
    <footer>
        <button disabled={busy} onclick={() => dialog.close()}>Cancel</button>
        <button disabled={busy || !connected.some(s => s.id === to) || result?.matched.length === 0} onclick={run}>
            {result ? `Relink ${result.matched.length} verified files` : 'Preview'}
        </button>
    </footer>
</dialog>

<style>
    dialog, button, input, select { background:var(--surface); color:var(--text); font:inherit; border:1px solid var(--border); border-radius:var(--radius); padding:var(--spacing); }
    button, summary { cursor:pointer; }
    button { padding:4px 7px; white-space:nowrap; }
    button:hover:enabled { border-color:var(--blue); }
    button:disabled { opacity:.5; cursor:default; }
    dialog { margin:auto; overflow-wrap:anywhere; width:min(480px,85vw); max-height:80vh; overflow:auto; padding:calc(2 * var(--spacing)); font-size:12px; }
    dialog::backdrop { background:rgba(0,0,0,.45); }
    h2, p, fieldset { margin-bottom:var(--spacing); }
    fieldset, label { display:grid; gap:var(--spacing); min-width:0; border:0; padding:0; }
    input, select { min-width:0; width:100%; box-sizing:border-box; background:var(--bg); }
    pre { max-height:20vh; overflow:auto; white-space:pre-wrap; overflow-wrap:anywhere; }
    footer { display:flex; justify-content:flex-end; gap:var(--spacing); margin-top:calc(2 * var(--spacing)); }
    [role=alert] { color:var(--red); }
</style>
