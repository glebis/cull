<script lang="ts">
    import { onMount } from 'svelte';
    import { Channel } from '@tauri-apps/api/core';
    import { open } from '@tauri-apps/plugin-dialog';
    import ModalDialog from './ModalDialog.svelte';
    import {
        importCaptureOne, listCollections, previewCaptureOne,
        type CaptureOnePreview as Preview, type CaptureImportReceipt as Receipt,
    } from '$lib/api';
    import { loadImagesForCurrentScope } from '$lib/image-loading';
    import {
        activeCanvas, activeCollection, activeDetectedClass, activeFolder, activeSession,
        activeSmartCollection, collections, focusedIndex, importBatchFilter, importBatchImageIds,
        selectedIds, sessionCanvases, showRejected, showToast, viewMode,
    } from '$lib/stores';

    let visible = $state(false);
    let pending = $state('');
    let error = $state('');
    let path = '';
    let preview = $state<Preview | null>(null);

    onMount(() => {
        const start = () => { visible = true; };
        window.addEventListener('open-capture-one', start);
        return () => window.removeEventListener('open-capture-one', start);
    });

    function close() {
        if (pending) return;
        visible = false;
        error = '';
        path = '';
        preview = null;
    }

    async function choose(directory: boolean) {
        if (pending) return;
        pending = 'Choosing source…';
        error = '';
        try {
            const source = await open(directory ? { directory: true } : {
                filters: [{ name: 'Capture One Session', extensions: ['cosessiondb'] }],
            });
            if (!source || Array.isArray(source)) return;
            path = source;
            preview = null;
            pending = 'Reading session…';
            preview = await previewCaptureOne(path);
        } catch (e) {
            error = String(e);
        } finally {
            pending = '';
        }
    }

    async function confirm() {
        if (!preview?.originals || pending) return;
        pending = 'Importing and building previews…';
        error = '';
        let result: Receipt;
        try {
            const progress = new Channel<number>();
            const total = preview.originals;
            progress.onmessage = (n) => { if (pending) pending = `Preparing ${n} of ${total}…`; };
            result = await importCaptureOne(path, preview.token, progress);
        } catch (e) {
            error = String(e);
            preview = null;
            return;
        } finally {
            pending = '';
        }
        close();
        try {
            collections.set(await listCollections($showRejected));
            activeSession.set(null);
            activeCanvas.set(null);
            sessionCanvases.set([]);
            importBatchFilter.set(null);
            importBatchImageIds.set([]);
            activeSmartCollection.set(null);
            activeDetectedClass.set(null);
            activeFolder.set(null);
            activeCollection.set(result.collection);
            selectedIds.set(new Set());
            focusedIndex.set(0);
            viewMode.set('grid');
            await loadImagesForCurrentScope({ force: true, invalidateCache: true });
            if (result.cache_errors) showToast('Imported. Some previews need rebuilding.', { type: 'warning' });
            else showToast(`${result.added} added · ${result.existing} already in Cull`, { type: 'info' });
        } catch (e) {
            showToast('Imported. Reopen the collection to refresh.', { type: 'warning', detail: String(e) });
        }
    }
</script>

{#if visible}
    <ModalDialog titleId="c1-title" onclose={close} closeOnEscape={!pending}>
        <section aria-busy={!!pending}>
            <h2 id="c1-title">Import Capture One Session</h2>
            {#if preview}
                <p title={preview.root} class="path">{preview.root}</p>
                <dl>
                    <div><dt>Originals</dt><dd>{preview.originals}</dd></div>
                    <div><dt>Rated</dt><dd>{preview.rated}</dd></div>
                    <div><dt>Settings files</dt><dd>{preview.settings}</dd></div>
                </dl>
                <p>Linked JPEGs {preview.linked} · Global edits {preview.drafts} · Local masks {preview.masks}</p>
                {#if preview.trash}<p>Excluded from Trash · {preview.trash}</p>{/if}
                <p>Files stay in place. Cull keeps your existing ratings.</p>
                {#if preview.linked || preview.masks}
                    <p>Open <strong>Compare versions</strong> to review approximate edits{preview.linked ? ' and match a JPEG' : ''}.</p>
                {/if}
                {#if preview.outputs > preview.linked}<p>{preview.outputs-preview.linked} unlinked outputs</p>{/if}
                {#if !preview.originals}<p role="alert">No supported originals found.</p>{/if}
                {#if preview.warnings.length}
                    <details><summary>Review import notes ({preview.warnings.length})</summary>
                        {#each preview.warnings.slice(0, 30) as warning}<p>{warning}</p>{/each}
                        {#if preview.warnings.length > 30}<p>Showing the first 30 warnings</p>{/if}
                    </details>
                {/if}
            {:else}
                <p>Choose a .cosessiondb file or a standard Session folder. You can preview the import first.</p>
                <p>Supports RAF, JPEG, TIFF and PNG. Catalogs and EIP packages are unsupported.</p>
            {/if}
            {#if error}<p role="alert">{error}</p>{/if}
            {#if pending}<p role="status">{pending}</p>{/if}
            <footer>
                <button disabled={!!pending} onclick={close}>Cancel</button>
                {#if preview}
                    <button disabled={!!pending} onclick={() => preview = null}>Back</button>
                    <button class="primary" disabled={!!pending || !preview.originals} onclick={confirm}>Import collection</button>
                {:else}
                    <button disabled={!!pending} onclick={() => choose(true)}>Choose folder…</button>
                    <button disabled={!!pending} class="primary" onclick={() => choose(false)}>Choose session…</button>
                {/if}
            </footer>
        </section>
    </ModalDialog>
{/if}

<style>
    section { width:min(460px,80vw); padding:24px; background:var(--surface); border:1px solid var(--border); border-radius:14px; color:var(--text); max-height:92vh; overflow:auto; }
    h2 { margin:0 0 16px; font-size:18px; font-weight:600 }
    p, summary { color:var(--text-secondary); font-size:13px; line-height:1.5; margin:10px 0; overflow-wrap:anywhere }
    summary { cursor:pointer }
    details[open] { max-height:clamp(88px, 85vh - 445px, 240px); overflow:auto; }
    details[open] summary { position:sticky; top:0; background:var(--surface); color:var(--text) }
    .path, [role=alert], [role=status] { color:var(--text) }
    dl, footer { display:flex; gap:10px; align-items:center }
    dl { justify-content:space-between; margin:20px 0; border-block:1px solid var(--border); padding:14px 0 }
    dt { color:var(--text-secondary); font-size:12px }
    dd { margin:4px 0 0; font-size:20px; font-variant-numeric:tabular-nums }
    footer { margin-top:22px; flex-wrap:wrap }
    button { padding:8px 12px; color:inherit; border-radius:7px; background:var(--border); font-size:13px; cursor:pointer }
    button:first-child { margin-right:auto; background:transparent }
    button:hover:enabled { outline:1px solid currentColor }
    button:focus-visible { outline:2px solid var(--blue); outline-offset:3px }
    button.primary { background:var(--blue); color:var(--bg); font-weight:600 }
    button:disabled { opacity:.5; cursor:default }
</style>
