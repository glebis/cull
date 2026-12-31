<script lang="ts">
    import { onMount, tick } from 'svelte';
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
    let path = $state('');
    let heading = $state<HTMLHeadingElement>();
    let prepared = $state<number | null>(null);

    // WebKit can drop focus when the picker button disappears or becomes
    // disabled. Keep Escape and Tab inside the current step of the dialog.
    async function focusStep() {
        await tick();
        if (visible) heading?.focus({ preventScroll: true });
    }

    function back() {
        if (pending) return;
        path = error = '';
        preview = null;
        void focusStep();
    }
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
        heading?.focus();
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
            void focusStep();
        }
    }

    async function confirm() {
        if (!preview?.originals || pending) return;
        heading?.focus();
        prepared = 0;
        pending = 'Importing and building previews…';
        error = '';
        let result: Receipt;
        try {
            const progress = new Channel<number>();
            const total = preview.originals;
            const request = preview;
            progress.onmessage = (n) => {
                if (prepared === null || preview !== request || !Number.isInteger(n) || n<prepared || n>total) return;
                prepared = n;
                pending = n===total ? 'Finishing import…' : `Preparing ${n} of ${total}…`;
            };
            result = await importCaptureOne(path, preview.token, progress);
        } catch (e) {
            error = String(e);
            preview = null;
            void focusStep();
            return;
        } finally {
            prepared = null;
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
    <ModalDialog titleId="c1-title" onclose={close} closeOnEscape={!pending} overlayClass="capture-import-overlay">
        <section>
            <h2 id="c1-title" tabindex="-1" data-modal-initial-focus bind:this={heading}>Import Capture One Session</h2>
            <div class="content" aria-busy={!!pending}>
                {#if preview}
                    <details class="source">
                        <summary title={preview.root}>{path.split(/[/\\]/).filter(Boolean).at(-1) || preview.root}</summary>
                        <p class="path" data-native-text-menu>{preview.root}</p>
                    </details>
                    <dl>
                        <div><dt>Originals</dt><dd>{preview.originals}</dd></div>
                        <div><dt>Rated</dt><dd>{preview.rated}</dd></div>
                        <div><dt>Settings files</dt><dd>{preview.settings}</dd></div>
                        <div><dt>Linked JPEGs</dt><dd>{preview.linked}</dd></div>
                        <div><dt>Global edits</dt><dd>{preview.drafts}</dd></div>
                        <div><dt>Local masks</dt><dd>{preview.masks}</dd></div>
                    </dl>
                    <p>Files and Cull ratings stay unchanged.{preview.trash ? ` Skipping ${preview.trash} in Trash.` : ''}</p>
                    {#if preview.linked || preview.masks || preview.drafts}
                        <p>Review {preview.drafts || preview.masks ? 'approximate edits' : 'linked JPEGs'} in <strong>Compare versions</strong>.</p>
                    {/if}
                    {#if preview.outputs > preview.linked}<p>{preview.outputs-preview.linked} unlinked {preview.outputs-preview.linked===1?'output':'outputs'}</p>{/if}
                    {#if !preview.originals}<p role="alert">No supported originals found.</p>{/if}
                    {#if preview.warnings.length}
                        <details class="notes">
                            <summary>Review import notes ({preview.warnings.length})</summary>
                            <ul>
                                {#each preview.warnings.slice(0, 30) as warning}<li>{warning}</li>{/each}
                            </ul>
                            {#if preview.warnings.length > 30}<p>Showing the first 30 warnings</p>{/if}
                        </details>
                    {/if}
                {:else}
                    <p class="lead">Choose a .cosessiondb file or a Session folder to review the photos before importing.</p>
                    <p>Supports RAF, JPEG, TIFF and PNG. Catalogs and EIP packages are unsupported.</p>
                {/if}
                {#if error}<p role="alert">{error}</p>{/if}
            </div>
            {#if pending}
                <div role="status">
                    <span>{pending}</span>
                    {#if preview && prepared!==null}
                        <progress aria-label="Current original" max={preview.originals} value={prepared}></progress>
                    {/if}
                </div>
            {/if}
            <footer>
                <button disabled={!!pending} onclick={close}>Cancel</button>
                {#if preview}
                    <button disabled={!!pending} onclick={back}>Back</button>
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
    :global(.capture-import-overlay) { background:color-mix(in srgb,var(--bg) 72%,transparent) }
    section {
        box-sizing:border-box; display:flex; flex-direction:column; width:min(484px,94vw);
        max-height:92vh; padding:22px 24px; overflow:hidden; font:14px/1.45 -apple-system,BlinkMacSystemFont,system-ui,sans-serif;
        color:var(--text); background:var(--surface); border:1px solid var(--border); border-radius:14px;
        box-shadow:0 14px 38px #0005; color-scheme:dark; font-variant-numeric:tabular-nums;
    }
    h2 { font:600 18px/1.25 -apple-system,BlinkMacSystemFont,system-ui,sans-serif; margin:0 0 12px; outline:none }
    .content { min-height:0; overflow:auto; overflow-wrap:anywhere }
    p,ul,dl { margin:0 }
    p,li { color:var(--text-caption); font-size:13px }
    p+p, details.notes, .path, [role=alert] { margin-top:8px }
    .lead, strong, summary { color:var(--text) }
    .lead { font-size:14px }
    summary { cursor:pointer; padding-block:3px; line-height:1.4 }
    summary:focus-visible { outline:2px solid var(--blue); outline-offset:-2px }
    .source summary { font-weight:500 }
    .path { user-select:text }
    .notes summary { position:sticky; top:0; background:var(--surface); font-size:13px }
    ul { padding-left:18px }
    li { margin:7px 0 }
    [role=alert] { color:var(--orange) }
    [role=status] { margin-top:14px; font-size:13px }
    progress { display:block; margin-top:4px; width:100%; accent-color:var(--blue) }
    dl { display:grid; grid-template-columns:repeat(3,minmax(0,1fr)); gap:12px; margin:14px 0;
        border-block:1px solid var(--border); padding:14px 0 }
    dt { color:var(--text-caption); font-size:13px }
    dd { margin:2px 0 0; font-size:19px; line-height:1.2; font-weight:500 }
    footer { display:flex; gap:8px; align-items:center; margin-top:18px; flex-wrap:wrap }
    button { padding:6px 12px; min-height:32px; color:inherit; border:0; border-radius:6px;
        background:color-mix(in srgb,var(--text) 8%,var(--surface)); font:inherit; font-size:13px; cursor:pointer }
    button:first-child { margin-right:auto; background:transparent }
    button:hover:enabled { background:color-mix(in srgb,var(--text) 14%,var(--surface)) }
    button:focus-visible { outline:2px solid var(--blue); outline-offset:3px }
    button.primary,button.primary:hover:enabled { background:var(--blue); color:var(--bg); font-weight:600 }
    button.primary:hover:enabled { filter:brightness(1.08) }
    button:disabled { opacity:.5; cursor:default }
    @media(max-width:480px) {
        section { padding:18px }
        dl { grid-template-columns:repeat(2,minmax(0,1fr)) }
        footer { gap:6px }
        button { padding-inline:8px }
    }
</style>
