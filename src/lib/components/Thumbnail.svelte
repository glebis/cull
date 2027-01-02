<script lang="ts">
    import { convertFileSrc } from '@tauri-apps/api/core';
    import type { ImageWithFile } from '$lib/api';
    import { isRawFormat, getMediaAssetForImage, regenerateSingleThumbnail } from '$lib/api';
    import { recordImageLoadFailure } from '$lib/diagnostics';
    import { buildThumbnailAriaLabel, safeAssetPreviewPath } from '$lib/view-utils';
    import { activeReferencedFolder, selectionRun, shortlistIds, images, focusedIndex } from '$lib/stores';
    import ContextMenu from './ContextMenu.svelte';

    interface Props {
        item: ImageWithFile;
        size: number;
        focused: boolean;
        selected: boolean;
        /** Selection Mode shortlist membership — independent of `selected`. */
        shortlisted?: boolean;
        onclick: (event: MouseEvent | KeyboardEvent) => void;
        ondblclick: () => void;
        loading?: 'lazy' | 'eager';
    }

    let { item, size, focused, selected, shortlisted = false, onclick, ondblclick, loading = 'lazy' }: Props = $props();

    const dpr = typeof window !== 'undefined' ? (window.devicePixelRatio || 1) : 1;
    // Base thumbnail (largest variant) and the size-appropriate variant for this tile.
    let basePreviewPath = $derived(safeAssetPreviewPath(item));
    let variantPreviewPath = $derived(safeAssetPreviewPath(item, { displayPx: size, dpr }));
    // If the size-specific variant fails to load, fall back to the base thumbnail.
    let useBaseFallback = $state(false);

    // Grid rows can be plain objects. Mutating a prop after repair does not
    // invalidate a previously empty derived preview path.
    let repaired = $state<{ id: string; path: string; thumbnail: string } | null>(null);
    let activePreviewPath = $derived(
        repaired?.id === item.image.id && repaired.path === item.path && !item.missing_at
            ? repaired.thumbnail
            : useBaseFallback ? basePreviewPath : variantPreviewPath
    );
    let src = $derived(activePreviewPath ? convertFileSrc(activePreviewPath) : '');

    let rating = $derived(item.selection?.star_rating ?? 0);
    let decision = $derived(item.selection?.decision ?? 'undecided');
    let filename = $derived(item.path.split('/').pop() ?? 'image');
    const SOURCE_LABELS: Record<string, string> = {
        gpt_image_2: 'GPT',
        dalle_3: 'DALL-E',
        dalle: 'DALL-E',
        openai: 'OpenAI',
        stable_diffusion: 'SD',
        comfyui: 'ComfyUI',
        midjourney: 'MJ',
        nanobanana: 'NB',
        camera: 'RAW',
    };
    let sourceTag = $derived(item.source_label ? SOURCE_LABELS[item.source_label] ?? item.source_label : null);
    // The shortlist state is announced only while Selection Mode is active;
    // outside the mode it would be meaningless noise on every tile.
    let shortlistState = $derived(
        $selectionRun !== null && $selectionRun.status === 'active'
            ? shortlisted
            : undefined
    );
    let a11yLabel = $derived(
        buildThumbnailAriaLabel({
            filename,
            rating,
            decision,
            sourceTag,
            selected,
            missing: !!item.missing_at,
            shortlisted: shortlistState,
        })
    );
    let imgError = $state(false);
    let regenerating = $state(false);
    let pdfPageCount = $state<number | null>(null);
    // Request identity is deliberately non-reactive. Making this a rune causes
    // the effect below to subscribe to its own increment and rerun forever.
    let pageLookupSeq = 0;
    const isPdf = $derived(item.image.format.toLowerCase() === 'pdf');

    $effect(() => {
        const imageId = item.image.id;

        if (!isPdf) {
            pageLookupSeq += 1;
            pdfPageCount = null;
            return;
        }

        const seq = ++pageLookupSeq;
        getMediaAssetForImage(imageId).then(asset => {
            if (seq !== pageLookupSeq) return;
            if (item.image.id !== imageId) return;
            pdfPageCount = asset?.page_count ?? null;
        }).catch(() => {
            if (seq === pageLookupSeq && item.image.id === imageId) {
                pdfPageCount = null;
            }
        });
    });

    const formatBadge = $derived(
        isPdf && pdfPageCount ? `PDF · ${pdfPageCount}p` : isPdf ? 'PDF' : null
    );

    let borderClass = $derived(
        focused ? 'focused' : selected ? 'selected' : ''
    );

    let ctxMenu = $state({ visible: false, x: 0, y: 0 });

    let attempted=$state(false);
    const raw=$derived(!isPdf&&isRawFormat(item.image.format));
    // When a source goes offline Cull evicts its thumbnails. Recovery can
    // reconnect a visible JPEG without another folder scan to rebuild it.
    const referencedJpeg = $derived(!!$activeReferencedFolder && /\.jpe?g$/i.test(item.path));
    $effect(() => {
        if ((raw || referencedJpeg) && !item.missing_at && !basePreviewPath &&
            !attempted && !regenerating && item.image.id) {
            void handleImgError();
        }
    });
    async function handleImgError() {
        if (regenerating) return;
        // Step 1: a size-specific variant may not exist (e.g. images thumbnailed before
        // multi-size generation). Fall back to the base thumbnail before regenerating.
        if (!useBaseFallback && variantPreviewPath && basePreviewPath && variantPreviewPath !== basePreviewPath) {
            useBaseFallback = true;
            return;
        }
        if(attempted||item.missing_at){imgError=true;return}
        attempted=true;
        const id=item.image.id;
        if(src)recordImageLoadFailure({
            view: 'thumbnail',
            image: item,
            assetKind: 'thumbnail',
            errorKind: 'img_onerror',
            fallbackUsed: false,
            fallbackSucceeded: null,
            phase: 'thumbnail',
        });
        regenerating = true;
        try {
            const path = item.path;
            const newPath = referencedJpeg
                ? await regenerateSingleThumbnail(id, path)
                : await regenerateSingleThumbnail(id);
            if (id !== item.image.id || path !== item.path || item.missing_at) return;
            if(!safeAssetPreviewPath({path:'',thumbnail_path:newPath}))throw Error('Invalid thumbnail path');
            useBaseFallback=true;
            repaired = { id, path, thumbnail: newPath };
        } catch {
            recordImageLoadFailure({
                view: 'thumbnail',
                image: item,
                assetKind: 'thumbnail',
                errorKind: 'thumbnail_regeneration_failed',
                fallbackUsed: false,
                fallbackSucceeded: false,
                phase: 'regenerate',
            });
            imgError = true;
        } finally {
            regenerating = false;
        }
    }

    function handleContextMenu(e: MouseEvent) {
        e.preventDefault();
        e.stopPropagation();
        const index = $images.findIndex(row => row.image.id === item.image.id);
        if (index < 0) return;
        // Align keyboard focus with the opener without replaying a selection click.
        focusedIndex.set(index);
        (e.currentTarget as HTMLElement).focus({ preventScroll: true });
        ctxMenu = { visible: true, x: e.clientX, y: e.clientY };
    }
</script>

<div
    class="thumb {borderClass}"
    class:micro={size < 40}
    style="width: {size}px; height: {size}px;"
    role="gridcell"
    tabindex={focused ? 0 : -1}
    aria-label={a11yLabel}
    aria-selected={selected}
    onclick={(e) => e.ctrlKey && e.button === 0 ? handleContextMenu(e) : onclick(e)}
    {ondblclick}
    oncontextmenu={handleContextMenu}
    onkeydown={(e) => {
        if (e.key === ' ') {
            e.preventDefault();
            onclick(e);
            return;
        }
        if (e.key === 'Enter') onclick(e);
    }}
>
    {#if imgError}
        <div class="fallback-text">{filename}{#if raw}<br/>{item.missing_at?'Missing':'No local preview'}{/if}</div>
    {:else if regenerating}
        <div class="regenerating"></div>
    {:else if src}
        <img {src} alt={filename} {loading} decoding="async" draggable="false" onerror={handleImgError} />
    {:else}
        <div class="fallback-text">{filename}{#if raw}<br/>{item.missing_at?'Missing':'No local preview'}{/if}</div>
    {/if}

    {#if formatBadge}
        <div class="pdf-badge">{formatBadge}</div>
    {/if}

    {#if item.missing_at}
        <div class="missing-overlay">
            <span class="missing-badge">Missing</span>
        </div>
    {/if}

    {#if rating > 0}
        <div class="rating">
            {#each Array(rating) as _}
                <span class="star">&#9733;</span>
            {/each}
        </div>
    {/if}

    {#if sourceTag}
        <div class="source-tag">{sourceTag}</div>
    {/if}

    {#if decision === 'accept'}
        <div class="badge accept">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round">
                <polyline points="6 12 10 16 18 8" />
            </svg>
        </div>
    {:else if decision === 'reject'}
        <div class="badge reject">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round">
                <line x1="7" y1="7" x2="17" y2="17" />
                <line x1="17" y1="7" x2="7" y2="17" />
            </svg>
        </div>
    {/if}

    {#if shortlisted}
        <!-- Bookmark/pick marker: shape + accessible name carry the state, not
             colour alone (the tile's aria label announces "Shortlisted"). -->
        <div class="badge shortlisted" data-shortlisted="true" title="Shortlisted">
            <svg viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M6 3h12v18l-6-4.5L6 21z" />
            </svg>
        </div>
    {/if}
</div>

{#if ctxMenu.visible}
    {#key ctxMenu}
        <ContextMenu
            image={item}
            x={ctxMenu.x}
            y={ctxMenu.y}
            onclose={() => ctxMenu.visible = false}
        />
    {/key}
{/if}

<style>
    .thumb {
        position: relative;
        border: 2px solid transparent;
        border-radius: 0;
        overflow: hidden;
        cursor: pointer;
        background: var(--surface);
        transition: border-color 0.1s;
        flex-shrink: 0;
        display: flex;
        align-items: center;
        justify-content: center;
    }
    .thumb.focused {
        border-color: var(--blue);
    }
    .thumb.selected {
        border-color: var(--green);
    }
    .thumb.focused.selected {
        border-color: var(--blue);
        box-shadow: 0 0 0 1px var(--green);
    }
    .thumb.micro { border-width: 1px; }
    .thumb.micro .rating,
    .thumb.micro .source-tag,
    .thumb.micro .pdf-badge,
    .thumb.micro .badge,
    .thumb.micro .missing-badge,
    .thumb.micro .fallback-text { display: none; }
    img {
        max-width: 100%;
        max-height: 100%;
        object-fit: contain;
        display: block;
    }
    .fallback-text {
        font-size: 10px;
        color: var(--text-secondary);
        text-align: center;
        word-break: break-all;
        padding: 4px;
        overflow: hidden;
    }
    .regenerating {
        width: 24px;
        height: 24px;
        border: 2px solid var(--border);
        border-top-color: var(--blue);
        border-radius: 50%;
        animation: spin 0.8s linear infinite;
    }
    @keyframes spin {
        to { transform: rotate(360deg); }
    }
    .rating {
        position: absolute;
        bottom: 4px;
        left: 4px;
        display: flex;
        gap: 1px;
    }
    .star {
        color: var(--orange);
        font-size: 10px;
        text-shadow: 0 1px 2px rgba(0,0,0,0.8);
    }
    .source-tag {
        position: absolute;
        top: 4px;
        left: 4px;
        font-size: 9px;
        font-weight: 600;
        letter-spacing: 0.03em;
        padding: 1px 5px;
        border-radius: 3px;
        background: rgba(0, 0, 0, 0.65);
        color: var(--purple);
        backdrop-filter: blur(4px);
        line-height: 1.4;
    }
    .pdf-badge {
        position: absolute;
        top: 4px;
        right: 4px;
        font-size: 9px;
        line-height: 1.2;
        padding: 2px 5px;
        border-radius: 3px;
        background: rgba(0, 0, 0, 0.7);
        color: var(--blue);
        letter-spacing: 0.02em;
        font-weight: 600;
    }
    .badge {
        position: absolute;
        top: 0;
        right: 0;
        width: 24px;
        height: 22px;
        border: 1px solid var(--border);
        border-top: 0;
        border-right: 0;
        border-radius: 0 0 0 var(--radius);
        background: var(--surface);
        color: var(--text-secondary);
        display: flex;
        align-items: center;
        justify-content: center;
        box-shadow: 0 0 0 1px var(--bg);
        opacity: 0.96;
        pointer-events: none;
    }
    .badge svg {
        width: 12px;
        height: 12px;
        stroke-width: 2.4;
    }
    .badge.accept, .badge.reject {
        border-start-start-radius: 0;
        border-end-start-radius: 0;
    }
    .badge.accept {
        border-left-color: var(--green);
        border-bottom-color: var(--green);
        color: var(--green);
    }
    .badge.reject {
        border-left-color: var(--red);
        border-bottom-color: var(--red);
        color: var(--red);
    }
    /* Shortlist membership: distinct bookmark shape and --purple token. The
       state is carried by the accessible name, never colour alone. */
    .badge.shortlisted {
        top: auto;
        bottom: 0;
        border-left-color: var(--purple);
        border-top-color: var(--purple);
        border-right: 0;
        border-bottom: 0;
        border-radius: 0 var(--radius) 0 0;
        color: var(--purple);
    }
    .missing-overlay {
        position: absolute;
        inset: 0;
        background: rgba(0, 0, 0, 0.5);
        display: flex;
        align-items: center;
        justify-content: center;
        pointer-events: none;
    }
    .missing-badge {
        font-size: 9px;
        font-weight: 600;
        color: var(--red);
        background: color-mix(in srgb, var(--red) 60%, transparent);
        padding: 1px 6px;
        border-radius: 3px;
    }
</style>
