<script lang="ts">
    import { exportImageOnly, images, selectedIds, showToast, zenMode } from '$lib/stores';
    import { createExportManifest, getExportAsset } from '$lib/export-api';
    import type { ExportManifest, Slide } from '$lib/export-types';
    import { PROOF_TARGETS, proofTarget, orderProofManifest, type ProofTargetId, type ProofTemplate } from '$lib/proof-export';
    import { convertFileSrc, invoke } from '@tauri-apps/api/core';
    import { revealItemInDir } from '@tauri-apps/plugin-opener';
    import { toPng } from 'html-to-image';
    import { tick, untrack, onDestroy } from 'svelte';
    import { buildHtmlToImageOptions, formatExportError, imageSourceForExportAsset } from '$lib/export-renderer';
    import ExportSlideBleed from './ExportSlideBleed.svelte';
    import ExportSlideEditorial from './ExportSlideEditorial.svelte';
    import ExportSlideTerminal from './ExportSlideTerminal.svelte';

    type TextField = keyof Slide['text'];
    type TextOverrides = Record<string, Partial<Slide['text']>>;

    let loadedManifest: ExportManifest | null = $state(null);
    let imageSrcs: Record<string, string> = $state({});
    let template: ProofTemplate = $state('editorial');
    let targetId: ProofTargetId = $state('portfolio_pdf');
    let perImageText: TextOverrides = $state({});
    let exporting = $state(false);
    let progress = $state({ current: 0, total: 0, label: '' });
    let renderRefs: Record<string, HTMLDivElement> = $state({});
    let manifestRevision = 0;
    let manifestLoading = $state(false);
    let manifestError = $state('');
    let result = $state<{ title: string; path: string; detail: string; failed?: boolean } | null>(null);
    let lastAttempted = '';
    let destroyed = false;
    let queueWidth = $state(0);
    let textOpen = $state(false);
    let imageOnly = $derived($zenMode && $exportImageOnly);

    let selectedImages = $derived.by(() => {
        const seen = new Set<string>();
        return $images.filter(img => {
            const id = img.image.id;
            if (!$selectedIds.has(id) || seen.has(id)) return false;
            seen.add(id);
            return true;
        });
    });
    let selectionComplete = $derived($selectedIds.size > 0 && selectedImages.length === $selectedIds.size);
    let selectionKey = $derived(JSON.stringify(selectedImages.map(img => img.image.id)));
    let selectedTarget = $derived(proofTarget(targetId));
    let manifest = $derived.by((): ExportManifest | null => loadedManifest && ({
        ...loadedManifest,
        slides: loadedManifest.slides.map((slide, i) => ({
            ...slide,
            text: {...slide.text, ...perImageText[loadedManifest!.source.image_ids[i]]},
        })),
    }));
    let activeTarget = $derived(manifest?.targets[0]);
    let previewScale = $derived(activeTarget
        ? Math.min(1, Math.max(100, Math.min(340, (queueWidth || 360) - 28)) / activeTarget.width, 420 / activeTarget.height)
        : .2);
    let canExport = $derived(!exporting && !manifestLoading && !manifestError
        && selectionComplete && !!manifest && !!activeTarget && !imageOnly);
    let imageOnlySrcByImageId = $derived.by(() => Object.fromEntries(
        loadedManifest?.source.image_ids.map((id, i) => [
            id, imageSrcs[loadedManifest!.slides[i].image.asset_id] ?? '',
        ]) ?? []
    ));

    function imageLabel(path: string) { return path.split('/').pop() ?? 'image'; }

    function getSlideText(id: string, index: number) {
        return manifest?.slides[index]?.text ?? {...{ headline: '', body: '', caption: '' }, ...perImageText[id]};
    }

    function updateText(id: string, field: TextField, value: string) {
        perImageText = {...perImageText, [id]: {...perImageText[id], [field]: value}};
    }

    async function buildManifest(ids: string[] = JSON.parse(selectionKey), preset = targetId, layout = template) {
        const revision = ++manifestRevision;
        manifestError = '';
        loadedManifest = null;
        imageSrcs = {};
        if (!ids.length || !selectionComplete) { manifestLoading = false; return; }
        manifestLoading = true;
        try {
            const next = orderProofManifest(await createExportManifest(ids, [preset], undefined, layout), ids, preset);
            const nextSrcs: Record<string, string> = {};
            for (const asset of next.assets) {
                if (destroyed || revision !== manifestRevision) return;
                const response = await getExportAsset(asset.uri, 'preview');
                const src = imageSourceForExportAsset(response, convertFileSrc);
                if (!src) throw new Error('A selected preview is unavailable.');
                nextSrcs[asset.id] = src;
            }
            if (destroyed || revision !== manifestRevision) return;
            imageSrcs = nextSrcs;
            loadedManifest = next;
        } catch (error) {
            if (revision === manifestRevision && !destroyed) {
                manifestError = formatExportError(error);
            }
        } finally {
            if (revision === manifestRevision && !destroyed) manifestLoading = false;
        }
    }

    function proofStillCurrent(id: string, revision: number) {
        return !destroyed && !imageOnly && manifestRevision === revision && loadedManifest?.id === id && selectionComplete;
    }

    async function exportSlides() {
        if (!canExport || !manifest || !activeTarget) return;
        // A second attempt gets a new manifest/export folder. Partial and prior
        // generated files are never silently overwritten on retry.
        exporting = true;
        const chosenKey = selectionKey;
        const preset = targetId;
        const layout = template;
        result = null;
        const pngPaths: string[] = [];
        try {
            if (lastAttempted === manifest.id) {
                await buildManifest(JSON.parse(chosenKey), preset, layout);
                await tick();
            }
            if (destroyed || imageOnly || !manifest || !activeTarget || manifestLoading || manifestError
                || !selectionComplete || selectionKey !== chosenKey || preset !== targetId || layout !== template) {
                throw new Error(manifestError || 'The selected proof changed. Review it before saving.');
            }
            const plan = manifest;
            const target = activeTarget;
            const pdf = selectedTarget.pdf;
            const revision = manifestRevision;
            const elements = plan.slides.map(slide => renderRefs[slide.id]);
            if (elements.some(el => !el?.isConnected)) throw new Error('Wait for the proof preview to finish loading.');
            const ensureCurrent = () => {
                if (!proofStillCurrent(plan.id, revision) || selectionKey !== chosenKey) {
                    throw new Error('The proof selection changed; stopped before writing another file.');
                }
            };
            lastAttempted = plan.id;
            progress = { current: 0, total: plan.slides.length + (pdf ? 1 : 0), label: 'Preparing proof' };
            const pdfSlideIds: string[] = [];
            for (const [index, slide] of plan.slides.entries()) {
                ensureCurrent();
                const el = elements[index];
                const image = el.querySelector('img');
                if (!image) throw new Error(`Page ${index + 1} has no preview image.`);
                if (typeof image.decode === 'function') await image.decode();
                if (!image.complete || !image.naturalWidth) throw new Error(`Page ${index + 1} preview could not be decoded.`);
                progress = {...progress, label: `Rendering page ${index + 1}`};
                const dataUrl = await toPng(el, buildHtmlToImageOptions(target.width, target.height));
                const base64 = dataUrl.match(/^data:image\/png;base64,(.+)$/)?.[1];
                if (!base64) throw new Error('The proof renderer did not return a PNG.');
                ensureCurrent();
                const path = await invoke<string>('save_export_image', {
                    base64Data: base64, slideId: slide.id, targetId: target.id, manifestId: plan.id,
                });
                pngPaths.push(path);
                pdfSlideIds.push(slide.id);
                progress = {...progress, current: index + 1, label: `Saved page ${index + 1}`};
            }
            if (pdf) {
                ensureCurrent();
                progress = {...progress, label: 'Assembling raster PDF'};
                const path = await invoke<string>('assemble_export_pdf', {
                    slideIds: pdfSlideIds, widthPx: target.width, heightPx: target.height,
                    manifestId: plan.id, targetId: target.id,
                });
                result = { title: `Proof PDF · ${pngPaths.length} ${pngPaths.length === 1 ? 'page' : 'pages'}`,
                    path, detail: 'PDF and its PNG pages saved in Cull’s export folder.' };
            } else {
                result = { title: `${pngPaths.length} PNG ${pngPaths.length === 1 ? 'slide' : 'slides'} saved`,
                    path: pngPaths[0], detail: 'Saved in Cull’s export folder.' };
            }
            showToast(result.title, { type: 'success' });
        } catch (error) {
            const message = formatExportError(error, progress.label || 'Proof');
            result = { title: 'Proof export incomplete', path: pngPaths[0] ?? '',
                detail: pngPaths.length ? `${message}. ${pngPaths.length} PNG ${pngPaths.length === 1 ? 'page was' : 'pages were'} saved.` : message,
                failed: true };
            showToast(result.detail, { type: 'error' });
        } finally {
            exporting = false;
            progress = { current: 0, total: 0, label: '' };
        }
    }

    async function revealResult(path: string) {
        try { await revealItemInDir(path); }
        catch (error) { showToast(`Couldn’t reveal proof: ${formatExportError(error)}`, { type: 'error' }); }
    }

    $effect(() => {
        const key = selectionKey;
        const complete = selectionComplete;
        const preset = targetId;
        const layout = template;
        untrack(() => void buildManifest(complete ? JSON.parse(key) : [], preset, layout));
    });

    function handleExportLaunch() { void exportSlides(); }
    $effect(() => {
        window.addEventListener('cull-export-launch', handleExportLaunch);
        return () => window.removeEventListener('cull-export-launch', handleExportLaunch);
    });
    onDestroy(() => { destroyed = true; ++manifestRevision; });
</script>

<div class="export-view" class:images-only={imageOnly}>
    {#if !imageOnly}
        <div class="export-master">
            <aside class="master-panel" aria-label="Proof controls">
                <header class="master-header">
                    <h2>Proofs &amp; slides</h2>
                    <p class="export-scope">{selectionComplete
                        ? `${selectedImages.length} selected ${selectedImages.length === 1 ? 'image' : 'images'}`
                        : $selectedIds.size > 0 ? 'Some selected images are not loaded. Return to Grid and select a visible set.'
                        : 'Select images in Grid to create a proof.'}</p>
                    <p class="preview-notice">Uses Cull’s 800 px image previews. Not full-resolution originals or Develop edits. One image per page or slide.</p>
                    <button class="export-btn" onclick={exportSlides} disabled={!canExport}>
                        {exporting ? 'Creating…' : selectedTarget.pdf ? 'Create proof PDF' : 'Save PNG slides'}
                    </button>
                    <p class="destination">Saves in Cull’s export folder.{selectedTarget.pdf ? ' PNG pages are retained with the PDF.' : ''}</p>
                </header>

                <fieldset disabled={exporting}>
                    <label class="control">
                        <span>Output</span>
                        <select bind:value={targetId}>
                            {#each PROOF_TARGETS as option}
                                <option value={option.id}>{option.label} · {option.width}×{option.height}</option>
                            {/each}
                        </select>
                    </label>
                    <label class="control">
                        <span>Composition</span>
                        <select bind:value={template}>
                            <option value="editorial">Editorial</option>
                            <option value="bleed">Full bleed · crops to fit</option>
                            <option value="terminal">Terminal</option>
                        </select>
                    </label>
                    <section class="text-section">
                        <button class="text-toggle" onclick={() => textOpen = !textOpen} aria-expanded={textOpen} disabled={!selectionComplete || exporting}>
                            <span>Page text</span><span>{textOpen ? '−' : '+'}</span>
                        </button>
                        {#if textOpen && selectionComplete}
                            <div class="image-text-list">
                                {#each selectedImages as img, i (img.image.id)}
                                    {@const text = getSlideText(img.image.id, i)}
                                    <div class="image-text-row">
                                        <span class="image-name" title={img.path}>{i + 1}. {imageLabel(img.path)}</span>
                                        <input aria-label={`Headline for ${imageLabel(img.path)}`} placeholder="Headline" value={text.headline}
                                            oninput={e => updateText(img.image.id, 'headline', e.currentTarget.value)} />
                                        <textarea aria-label={`Notes for ${imageLabel(img.path)}`} placeholder="Notes" value={text.body}
                                            oninput={e => updateText(img.image.id, 'body', e.currentTarget.value)} rows="2"></textarea>
                                        <input aria-label={`Caption for ${imageLabel(img.path)}`} placeholder="Caption" value={text.caption}
                                            oninput={e => updateText(img.image.id, 'caption', e.currentTarget.value)} />
                                    </div>
                                {/each}
                            </div>
                        {/if}
                    </section>
                </fieldset>
                {#if result}
                    <div class="result" class:failed={result.failed} role="status">
                        <strong>{result.title}</strong>
                        <span>{result.detail}</span>
                        {#if result.path}<button onclick={() => revealResult(result!.path)} class="secondary-btn">Reveal in Finder</button>{/if}
                    </div>
                {/if}
            </aside>

            <main class="export-queue" aria-label="Proof preview" bind:clientWidth={queueWidth}>
                <header class="queue-header">
                    <h3>Preview</h3>
                    <span>{selectedTarget.pdf ? 'Raster PDF' : 'PNG'} · {selectedTarget.width}×{selectedTarget.height}</span>
                </header>
                {#if exporting && progress.total > 0}
                    <div class="export-progress" role="status"><span>{progress.label}</span><progress max={progress.total} value={progress.current}></progress><span>{progress.current}/{progress.total}</span></div>
                {/if}
                {#if !selectionComplete}
                    <div class="empty-state"><span class="empty-title">No proof to preview</span><span>Return to Grid and select the images you want to use.</span></div>
                {:else if manifestError}
                    <div class="empty-state" role="alert"><span class="empty-title">Couldn’t load the proof</span><span>{manifestError}</span>
                        <button class="secondary-btn" onclick={() => void buildManifest()} disabled={exporting}>Retry</button>
                    </div>
                {:else if manifest && activeTarget}
                    <div class="preview-grid" style:--page-width={`${activeTarget.width * previewScale}px`}>
                        {#each manifest.slides as slide, i (manifest.id + ':' + slide.id)}
                            <div class="preview-card">
                                <div class="preview-label" title={selectedImages[i]?.path}>{i + 1}. {imageLabel(selectedImages[i]?.path ?? '')}</div>
                                <div class="preview-container" style:width={`${activeTarget.width * previewScale}px`} style:height={`${activeTarget.height * previewScale}px`}>
                                    <div class="render-target"
                                        style:width={`${activeTarget.width}px`} style:height={`${activeTarget.height}px`}
                                        style:transform={`scale(${previewScale})`} style:transform-origin="top left"
                                        bind:this={renderRefs[slide.id]}>
                                        {#if template === 'bleed'}
                                            <ExportSlideBleed {slide} defaults={manifest.defaults} target={activeTarget} imageSrc={imageSrcs[slide.image.asset_id] ?? ''}/>
                                        {:else if template === 'editorial'}
                                            <ExportSlideEditorial {slide} defaults={manifest.defaults} target={activeTarget} imageSrc={imageSrcs[slide.image.asset_id] ?? ''}/>
                                        {:else}
                                            <ExportSlideTerminal {slide} defaults={manifest.defaults} target={activeTarget} imageSrc={imageSrcs[slide.image.asset_id] ?? ''}/>
                                        {/if}
                                    </div>
                                </div>
                            </div>
                        {/each}
                    </div>
                {:else}
                    <div class="empty-state" role="status">Loading previews…</div>
                {/if}
            </main>
        </div>
    {:else if selectionComplete && manifest}
        <div class="image-only-grid">
            {#each selectedImages as selectedImage (selectedImage.image.id)}
                {@const src = imageOnlySrcByImageId[selectedImage.image.id] ?? ''}
                {#if src}<img src={src} alt="" draggable="false" />{/if}
            {/each}
        </div>
    {:else}
        <div class="empty-state" role="status">{manifestError || (selectionComplete ? 'Loading previews…' : 'Select images in Grid to create a proof.')}</div>
    {/if}
</div>

<style>
    .export-view { grid-area:main; min-width:0; min-height:0; display:flex; flex-direction:column; overflow:hidden; background:var(--bg); color:var(--text); font:inherit; }
    .export-master { display:grid; grid-template-columns:minmax(255px, 320px) minmax(0, 1fr); flex:1; min-height:0; min-width:0; }
    .master-panel { background:var(--surface); min-height:0; min-width:0; overflow:auto; border-right:1px solid var(--border); }
    .master-header { padding:16px; border-bottom:1px solid var(--border); display:grid; gap:9px; }
    .master-header h2,.queue-header h3 { margin:0; font-size:15px; font-weight:600; }
    .export-scope,.preview-notice,.destination { margin:0; line-height:1.55; font-size:12px; }
    .preview-notice,.destination { color:var(--text-secondary); font-size:11px; }
    .export-btn,.secondary-btn { background:var(--green); color:var(--bg); border:0; border-radius:var(--radius); min-height:34px; font:inherit; font-size:12px; font-weight:600; cursor:pointer; padding:6px 12px; }
    .secondary-btn { background:var(--surface); color:var(--text); border:1px solid var(--border); align-self:start; }
    .export-btn:disabled,button:disabled,fieldset:disabled { opacity:.55; cursor:default; }
    button:focus-visible,select:focus-visible,input:focus-visible,textarea:focus-visible { outline:2px solid var(--blue); outline-offset:2px; }
    fieldset { display:flex; flex-direction:column; gap:12px; border:0; margin:0; padding:16px; min-width:0; }
    .control { display:grid; gap:5px; font-size:12px; }
    select,input,textarea { box-sizing:border-box; width:100%; min-width:0; font:inherit; font-size:12px; padding:7px; color:var(--text); background:var(--bg); border:1px solid var(--border); border-radius:var(--radius); }
    textarea { resize:vertical; }
    .text-section { border-top:1px solid var(--border); padding-top:6px; min-width:0; }
    .text-toggle { color:var(--text); border:0; width:100%; background:none; display:flex; justify-content:space-between; text-align:left; font:inherit; font-size:12px; min-height:32px; cursor:pointer; }
    .image-text-list { display:grid; gap:14px; }
    .image-text-row { min-width:0; display:grid; gap:5px; }
    .image-name { color:var(--text-secondary); font-size:11px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
    .result { margin:8px 16px 16px; padding:10px; border:1px solid var(--border); border-radius:var(--radius); display:grid; gap:6px; font-size:11px; overflow-wrap:anywhere; }
    .result strong { color:var(--green); }.result.failed strong { color:var(--red); }
    .export-queue { display:flex; flex-direction:column; min-height:0; min-width:0; overflow:hidden; }
    .queue-header { display:flex; align-items:center; justify-content:space-between; flex-wrap:wrap; gap:6px; padding:16px; border-bottom:1px solid var(--border); }
    .queue-header span,.export-progress { color:var(--text-secondary); font-size:11px; }
    .export-progress { display:flex; align-items:center; gap:8px; padding:8px 16px; }
    progress { flex:1; min-width:0; accent-color:var(--green); }
    .preview-grid { flex:1; min-height:0; overflow:auto; display:grid; grid-template-columns:repeat(auto-fill, minmax(min(100%, var(--page-width)),1fr)); align-content:start; justify-items:center; gap:18px; padding:16px; }
    .preview-card { display:flex; flex-direction:column; min-width:0; gap:6px; max-width:100%; }
    .preview-label { color:var(--text-secondary); font-size:11px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; max-width:var(--page-width); }
    .preview-container { overflow:hidden; background:var(--surface); outline:1px solid var(--border); border-radius:2px; }
    .render-target { position:relative; }
    .image-only-grid { flex:1; min-height:0; display:grid; grid-template-columns:repeat(auto-fit,minmax(min(100%,360px),1fr)); grid-auto-rows:minmax(0,1fr); gap:2px; overflow:hidden; }
    .image-only-grid img { display:block; min-width:0; min-height:0; width:100%; height:100%; object-fit:contain; }
    .empty-state { flex:1; display:flex; flex-direction:column; align-items:center; justify-content:center; gap:9px; padding:20px; text-align:center; font-size:12px; color:var(--text-secondary); overflow-wrap:anywhere; }
    .empty-title { color:var(--text); font-size:14px; font-weight:600; }
    @media (max-width:760px) {
        .export-master { grid-template-columns:minmax(0,1fr); grid-template-rows:minmax(0, 42%) minmax(0,1fr); }
        .master-panel { border-right:0; border-bottom:1px solid var(--border); }
        .master-header { padding:12px; }
    }
</style>
