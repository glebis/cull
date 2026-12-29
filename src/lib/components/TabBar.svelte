<script lang="ts">
    import { openPreviewDisplay } from '$lib/api';
    import { viewMode, thumbnailSize, canvasZoom, lineageImageScale, navigateTo, requestCanvasZoom, setGridThumbnailSize, showToast } from '$lib/stores';
    import type { ViewMode } from '$lib/stores';
    import {
        canvasZoomFromPosition,
        canvasZoomPositionFromZoom,
    } from '$lib/canvas-interactions';
    import { maybeShowShortcutReminder, VIEW_CYCLE_SHORTCUT_REMINDER_ID } from '$lib/shortcut-reminders';
    import { visibleViewTabs } from '$lib/view-tabs';
    import { tabRegistry } from '$lib/plugins/tab-registry';
    import {
        nudgeThumbnailSize,
        THUMBNAIL_ZOOM_MAX,
        THUMBNAIL_ZOOM_MIN,
        thumbnailSizeFromZoomPosition,
        zoomPositionFromThumbnailSize,
    } from '$lib/thumbnail-zoom';
    import ViewTabIcon from './ViewTabIcon.svelte';

    let registeredTabIds = $derived(new Set($tabRegistry.map(t => t.id)));
    let tabs = $derived(visibleViewTabs(registeredTabIds));
    const primary = new Set<ViewMode>(['grid','loupe','compare','export']);
    let frontTabs = $derived(tabs.filter(tab=>primary.has(tab.id)||tab.id===$viewMode));
    let moreTabs = $derived(tabs.filter(tab=>!primary.has(tab.id)&&tab.id!==$viewMode));
    let moreOpen=$state(false);

    let zoomPosition = $state(zoomPositionFromThumbnailSize(160));
    thumbnailSize.subscribe(v => {
        zoomPosition = zoomPositionFromThumbnailSize(v);
    });
    let canvasZoomPosition = $state(canvasZoomPositionFromZoom(1));
    canvasZoom.subscribe(v => {
        canvasZoomPosition = canvasZoomPositionFromZoom(v);
    });
    const LINEAGE_ZOOM_MIN = 0.5;
    const LINEAGE_ZOOM_MAX = 2.5;
    const LINEAGE_ZOOM_STEP = 0.1;

    function clampLineageImageScale(scale: number): number {
        return Math.min(LINEAGE_ZOOM_MAX, Math.max(LINEAGE_ZOOM_MIN, scale));
    }

    function lineageScaleToPosition(scale: number): number {
        const normalized = (clampLineageImageScale(scale) - LINEAGE_ZOOM_MIN) / (LINEAGE_ZOOM_MAX - LINEAGE_ZOOM_MIN);
        return Math.round(normalized * 100);
    }

    function lineagePositionToScale(position: number): number {
        const normalized = Math.max(0, Math.min(100, position)) / 100;
        return clampLineageImageScale(LINEAGE_ZOOM_MIN + normalized * (LINEAGE_ZOOM_MAX - LINEAGE_ZOOM_MIN));
    }

    let lineageZoomPosition = $state(lineageScaleToPosition(1));
    lineageImageScale.subscribe(v => {
        lineageZoomPosition = lineageScaleToPosition(v);
    });

    function setSize(e: Event) {
        const position = parseFloat((e.target as HTMLInputElement).value);
        const val = thumbnailSizeFromZoomPosition(position);
        zoomPosition = position;
        setGridThumbnailSize(val);
    }

    function stepGridZoom(direction: -1 | 1) {
        setGridThumbnailSize(nudgeThumbnailSize($thumbnailSize, direction));
    }

    function setCanvasZoom(e: Event) {
        const position = parseFloat((e.target as HTMLInputElement).value);
        canvasZoomPosition = position;
        requestCanvasZoom(canvasZoomFromPosition(position));
    }

    function setLineageZoom(e: Event) {
        const position = parseFloat((e.target as HTMLInputElement).value);
        lineageZoomPosition = position;
        lineageImageScale.set(lineagePositionToScale(position));
    }

    function stepLineageZoom(direction: -1 | 1) {
        const factor = 1 + (LINEAGE_ZOOM_STEP * direction);
        const nextScale = clampLineageImageScale($lineageImageScale * factor);
        if (nextScale !== $lineageImageScale) {
            lineageImageScale.set(nextScale);
        }
    }

    function selectTab(mode: ViewMode) {
        moreOpen=false;
        const changed = $viewMode !== mode;
        navigateTo(mode);
        if (!changed) return;
        maybeShowShortcutReminder(VIEW_CYCLE_SHORTCUT_REMINDER_ID, () => {
            showToast('Shortcut available', {
                detail: 'Ctrl+Tab cycles views. Ctrl+Shift+Tab goes back.',
                type: 'info',
                duration: 5000,
            });
        });
    }

    function openPreviewDisplayWindow() {
        openPreviewDisplay().catch((e) => {
            showToast('Preview Display failed', {
                detail: String(e),
                type: 'error',
                duration: 8000,
            });
        });
    }
</script>

<div class="tabbar" data-tauri-drag-region="deep">
    <div class="tabbar-left">
        <button
            class="preview-display-launch"
            type="button"
            aria-label="Open Preview Display"
            title="Open Preview Display"
            onclick={openPreviewDisplayWindow}
        >
            <span class="preview-display-icon" aria-hidden="true">
                <span class="preview-display-screen"></span>
                <span class="preview-display-stand"></span>
            </span>
        </button>
    </div>
    <div class="tabbar-center"
        onfocusout={e=>{if(e.relatedTarget instanceof Node&&!e.currentTarget.contains(e.relatedTarget))moreOpen=false}}>
        <div class="tabs">
            {#each frontTabs as tab}
                <button
                    class="tab"
                    class:active={$viewMode === tab.id}
                    class:compact={tab.compact}
                    class:show-label={primary.has(tab.id)||$viewMode === tab.id}
                    aria-label={tab.label}
                    title={tab.compact ? tab.label : undefined}
                    onclick={() => selectTab(tab.id)}
                >
                    <ViewTabIcon icon={tab.icon} />
                    <span class="tab-label">{tab.label}</span>
                    {#if tab.compact}
                        <span class="tab-label-popover" aria-hidden="true">{tab.label}</span>
                    {/if}
                    {#if tab.key}<span class="tab-key">{tab.key}</span>{/if}
                </button>
            {/each}
            {#if $viewMode==='tinder'}<span class="tab active" aria-current="true">Speed Review</span>{/if}
        </div>
        <div class="more-views">
            <button type="button" class="view-trigger" aria-expanded={moreOpen} onclick={()=>moreOpen=!moreOpen}
                onkeydown={e=>{if(e.key==='Escape'&&moreOpen){e.preventDefault();moreOpen=false}}}>More <span aria-hidden="true">⌄</span></button>
            {#if moreOpen}
                <div class="view-options cull-surface-enter" aria-label="More views">
                    {#each moreTabs as tab}
                        <button onclick={()=>selectTab(tab.id)}><ViewTabIcon icon={tab.icon}/>{tab.label}<span>{tab.key??''}</span></button>
                    {/each}
                    {#if $viewMode!=='tinder'}<button onclick={()=>selectTab('tinder')}>Speed Review <span>⌘8</span></button>{/if}
                </div>
            {/if}
        </div>
    </div>
    <div class="tabbar-right">
        {#if $viewMode === 'grid'}
            <div class="slider-group">
                <button class="slider-icon" type="button" aria-label="Zoom thumbnails out" title="Zoom out" disabled={$thumbnailSize <= THUMBNAIL_ZOOM_MIN} onclick={() => stepGridZoom(-1)}>▪▪</button>
                <div class="slider-track">
                    <input
                        type="range"
                        min="0"
                        max="100"
                        step="1"
                        value={zoomPosition}
                        oninput={setSize}
                        aria-label="Thumbnail size"
                    />
                </div>
                <button class="slider-icon" type="button" aria-label="Zoom thumbnails in" title="Zoom in" disabled={$thumbnailSize >= THUMBNAIL_ZOOM_MAX} onclick={() => stepGridZoom(1)}>▪</button>
            </div>
        {:else if $viewMode === 'canvas'}
            <div class="slider-group">
                <span class="slider-marker">-</span>
                <div class="slider-track">
                    <input
                        type="range"
                        min="0"
                        max="100"
                        step="1"
                        value={canvasZoomPosition}
                        oninput={setCanvasZoom}
                        aria-label="Canvas zoom"
                    />
                </div>
                <span class="slider-marker">+</span>
            </div>
        {:else if $viewMode === 'lineage'}
            <div class="slider-group">
                <button class="slider-icon" type="button" aria-label="Zoom lineage images out" title="Zoom out lineage images" disabled={$lineageImageScale <= LINEAGE_ZOOM_MIN} onclick={() => stepLineageZoom(-1)}>▪▪</button>
                <div class="slider-track">
                    <input
                        type="range"
                        min="0"
                        max="100"
                        step="1"
                        value={lineageZoomPosition}
                        oninput={setLineageZoom}
                        aria-label="Lineage image scale"
                    />
                </div>
                <button class="slider-icon" type="button" aria-label="Zoom lineage images in" title="Zoom in lineage images" disabled={$lineageImageScale >= LINEAGE_ZOOM_MAX} onclick={() => stepLineageZoom(1)}>▪</button>
            </div>
        {/if}
    </div>
</div>

<style>
    .tabbar-center {display:flex;align-items:center;gap:8px}
    .more-views {position:relative}
    .view-trigger,.view-options button {font:inherit;background:transparent;color:var(--text);border:0;cursor:pointer;padding:6px 9px;border-radius:3px}
    .view-options {position:absolute;z-index:var(--z-panel);top:calc(100% + 6px);right:0;width:180px;padding:4px;background:var(--surface);box-shadow:0 12px 30px color-mix(in srgb,var(--bg) 75%,transparent)}
    .view-options button {display:flex;align-items:center;gap:8px;width:100%;text-align:left}
    .view-options button span {margin-left:auto;color:var(--text-caption)}
    .view-options button:hover,.view-trigger:hover {background:var(--border-subtle)}
    .view-options button:focus-visible,.view-trigger:focus-visible {outline:2px solid var(--blue)}
    .tabbar {
        height: var(--macos-titlebar-safe-area);
        background: var(--surface);
        border-bottom: 1px solid var(--border);
        display: grid;
        grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
        align-items: center;
        padding: 0 var(--spacing) 0 0;
        grid-area: tabbar;
    }

    .tabbar-left,
    .tabbar-right {
        display: flex;
        align-items: center;
        min-width: 0;
    }

    .tabbar-left {
        justify-self: start;
        padding-left: var(--macos-window-controls-width);
    }

    .tabbar-center {
        justify-self: center;
        min-width: 0;
    }

    .tabbar-right {
        justify-self: end;
    }

    .preview-display-launch {
        width: 28px;
        height: 28px;
        border: 1px solid transparent;
        border-radius: var(--radius);
        background: transparent;
        color: var(--text-secondary);
        display: grid;
        place-items: center;
        cursor: pointer;
        flex: 0 0 auto;
    }

    .preview-display-launch:hover {
        color: var(--blue);
        border-color: var(--border);
        background: color-mix(in srgb, var(--blue) 10%, transparent);
    }

    .preview-display-icon {
        width: 17px;
        height: 17px;
        display: grid;
        grid-template-rows: 12px 5px;
        justify-items: center;
        align-items: start;
    }

    .preview-display-screen {
        width: 17px;
        height: 11px;
        border: 1.5px solid currentColor;
        border-radius: 2px;
        box-shadow: inset 0 0 0 1px color-mix(in srgb, currentColor 16%, transparent);
    }

    .preview-display-stand {
        width: 9px;
        height: 5px;
        border-bottom: 1.5px solid currentColor;
        position: relative;
    }

    .preview-display-stand::before {
        content: '';
        position: absolute;
        left: 50%;
        top: -1px;
        width: 1.5px;
        height: 5px;
        background: currentColor;
        transform: translateX(-50%);
    }

    .tabs {
        display: flex;
        gap: 2px;
    }
    .tab {
        background: none;
        border: none;
        border-bottom: 2px solid transparent;
        color: var(--text-secondary);
        display: inline-flex;
        align-items: center;
        gap: 5px;
        font-family: var(--font);
        font-size: 12px;
        line-height: 1;
        padding: 8px 12px 6px;
        cursor: pointer;
        transition: all 0.15s;
        white-space: nowrap;
        position: relative;
    }
    .tab:hover:not(:disabled) {
        color: var(--text);
    }
    .tab.active {
        color: var(--green);
        border-bottom-color: var(--green);
    }
    .tab-label {
        display: inline-block;
        transition: opacity 0.16s ease, transform 0.16s ease, max-width 0.16s ease;
    }
    .tab.compact:not(.show-label) {
        width: 34px;
        justify-content: center;
        gap: 0;
        padding-left: 8px;
        padding-right: 8px;
    }
    .tab.compact:not(.show-label) .tab-label,
    .tab.compact:not(.show-label) .tab-key {
        max-width: 0;
        opacity: 0;
        overflow: hidden;
        transform: translateX(-2px);
    }
    .tab-label-popover {
        position: absolute;
        left: calc(100% - 2px);
        top: 50%;
        padding: 4px 7px;
        border: 1px solid var(--border);
        border-radius: var(--radius);
        background: var(--surface);
        color: var(--text);
        opacity: 0;
        pointer-events: none;
        transform: translate3d(-4px, -50%, 0);
        transition: opacity 0.14s ease, transform 0.14s ease;
        z-index: 3;
    }
    .tab.compact:hover .tab-label-popover,
    .tab.compact:focus-visible .tab-label-popover {
        opacity: 1;
        transform: translate3d(0, -50%, 0);
    }
    .tab.compact.show-label .tab-label-popover {
        display: none;
    }
    .tab-key {
        color: var(--text-secondary);
        font-size: 9px;
        opacity: 0.25;
    }
    .tab:hover .tab-key {
        opacity: 0.5;
    }
    .tab.active .tab-key {
        color: var(--green);
        opacity: 0.35;
    }
    .slider-group {
        display: flex;
        align-items: center;
        gap: 6px;
    }
    .slider-icon {
        display: grid;
        place-items: center;
        min-width: 18px;
        height: 22px;
        padding: 0 3px;
        border: 0;
        border-radius: var(--radius);
        background: transparent;
        color: var(--text-secondary);
        font-family: var(--font);
        font-size: 8px;
        opacity: 0.5;
        letter-spacing: 1px;
        cursor: pointer;
        transition: color 120ms, opacity 120ms, background 120ms, transform 80ms;
    }
    .slider-marker { color: var(--text-secondary); font-size: 8px; opacity: 0.5; }
    .slider-icon:hover { color: var(--text); background: color-mix(in srgb, var(--blue) 10%, transparent); opacity: 1; }
    .slider-icon:active { transform: scale(0.88); }
    .slider-icon:disabled { opacity: 0.18; cursor: default; }
    .slider-icon:disabled:hover { color: var(--text-secondary); background: transparent; }
    .slider-icon:focus-visible { outline: 1px solid var(--blue); outline-offset: 1px; }
    .slider-track {
        width: 80px;
        display: flex;
        align-items: center;
    }
    input[type="range"] {
        -webkit-appearance: none;
        appearance: none;
        width: 100%;
        height: 2px;
        background: var(--border);
        border-radius: 1px;
        outline: none;
        cursor: pointer;
    }
    input[type="range"]::-webkit-slider-thumb {
        -webkit-appearance: none;
        appearance: none;
        width: 16px;
        height: 16px;
        border-radius: 50%;
        background: var(--blue);
        cursor: pointer;
    }
    input[type="range"]::-webkit-slider-thumb:hover {
        background: var(--green);
    }
    @media (prefers-reduced-motion: reduce) {
        .tab,
        .tab-label,
        .tab-label-popover {
            transition: none;
        }
        .slider-icon { transition: none; }
    }

    .tabbar-center .tab-key{display:none}
    .tabbar-center .tab,.tabbar-center .view-trigger{font:13px -apple-system,BlinkMacSystemFont,Arial,sans-serif}
</style>
