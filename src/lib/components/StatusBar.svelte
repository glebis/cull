<script lang="ts">
    import FirstPass from './FirstPass.svelte';
    let reviewing = $state(false);
    import { imageCountLabel } from '$lib/library-view-state';
    import { viewMode, totalCount, images, selectedCount, statusHint, activeCollection, collections, activeFolder, folders, activeSmartCollection, activeDetectedClass, activeReferencedFolder, imageLoadState, showDetectionBoxes, nsfwMode, shortcutsOpen, undoHistoryOpen, agentPanelPinned, agentPanelVisible } from '$lib/stores';
    import { previewDisplayBlanked, previewDisplayFrozen, previewDisplayWebStreamStatus } from '$lib/preview-display-store';
    import { previewDisplayStatusLabel } from '$lib/preview-display';
    import { openCommandPalette } from '$lib/command-palette';
    import { getMcpStatus } from '$lib/api';
    import { derived } from 'svelte/store';
    import { onMount } from 'svelte';

    let { agentBusy = false }: { agentBusy?: boolean } = $props();
    let mcpActiveConnections = $state(0);
    let mcpStatusErrorLogged = false;

    const displayCount = derived(
        [images, totalCount, activeCollection, collections, activeFolder, folders, activeSmartCollection, activeDetectedClass, activeReferencedFolder, imageLoadState],
        ([$imgs, $total, $activeCollection, $collections, $activeFolder, $folders, $activeSmartCollection, $activeDetectedClass, $activeReferencedFolder, $imageLoadState]) => {
            const showing = $imgs.length;
            let scopeTotal: number | null = $total;
            if ($activeCollection) {
                scopeTotal = $collections.find(c => c[0] === $activeCollection)?.[2] ?? null;
            } else if ($activeFolder) {
                scopeTotal = $folders.find(f => f[0] === $activeFolder)?.[1] ?? null;
            } else if ($activeSmartCollection) {
                scopeTotal = $activeSmartCollection.image_count;
            } else if ($activeDetectedClass || $activeReferencedFolder) {
                scopeTotal = null;
            }
            if (scopeTotal !== null) {
                if (showing < scopeTotal && showing > 0) {
                    return `${showing} / ${scopeTotal} images`;
                }
                return imageCountLabel(scopeTotal);
            }
            return $imageLoadState.hasMore ? `${showing}+ images` : imageCountLabel(showing);
        }
    );

    const collectionName = derived(
        [activeCollection, collections],
        ([$id, $cols]) => {
            if (!$id) return null;
            const found = $cols.find(c => c[0] === $id);
            return found ? found[1] : null;
        }
    );

    const modeLabel = derived(viewMode, ($mode) => $mode === 'tinder' ? 'Speed Review' : $mode);
    const previewStatus = derived(
        [previewDisplayFrozen, previewDisplayBlanked],
        ([$frozen, $blanked]) => previewDisplayStatusLabel($frozen, $blanked)
    );
    const agentConnectionState = $derived(agentBusy ? 'active' : mcpActiveConnections > 0 ? 'connected' : 'idle');
    const agentStatusText = $derived(
        agentConnectionState === 'active'
            ? 'Active'
            : agentConnectionState === 'connected'
                ? `${mcpActiveConnections} connected`
                : 'Idle'
    );
    const agentButtonTitle = $derived(`Toggle Claude Agent panel (${agentStatusText})`);
    const agentButtonAriaLabel = $derived(`Toggle Claude Agent panel, status ${agentStatusText}`);

    function openShortcuts() {
        shortcutsOpen.set(true);
    }

    function openCommands() {
        openCommandPalette('commands');
    }

    function openUndoHistory() {
        undoHistoryOpen.set(true);
    }

    function toggleAgentPanel() {
        const open = $agentPanelVisible || $agentPanelPinned;
        agentPanelVisible.set(!open);
        agentPanelPinned.set(!open);
    }

    async function refreshMcpStatus() {
        try {
            const status = await getMcpStatus();
            mcpActiveConnections = status.active_connections;
        } catch (e) {
            if (!mcpStatusErrorLogged) {
                console.error('Failed to load MCP status:', e);
                mcpStatusErrorLogged = true;
            }
        }
    }

    onMount(() => {
        refreshMcpStatus();
        const interval = window.setInterval(refreshMcpStatus, 2000);
        return () => window.clearInterval(interval);
    });
</script>

<div class="statusbar" class:quiet={$viewMode==='grid'}>
    <div class="left">
        {#if $viewMode==='grid' && $images.length}
            <button type="button" class="shortcut-button" onclick={()=>reviewing=true} title="Review selected photos or up to 100 loaded photos">First pass</button>
        {/if}
        {#if $viewMode!=='grid'}<span class="mode">{$modeLabel}</span>{/if}
        {#if $collectionName}
            <span class="sep">|</span>
            <span class="collection-name">{$collectionName}</span>
        {/if}
        <span class="sep">|</span>
        <span>{$displayCount}</span>
        {#if $selectedCount > 0}
            <span class="sep">|</span>
            <span class="selected">{$selectedCount} selected</span>
        {/if}

        {#if $statusHint}
            <span class="sep">|</span>
            <span class="status-hint">{$statusHint}</span>
        {/if}
        {#if $previewStatus}
            <span class="sep">|</span>
            <span class="preview-status">{$previewStatus}</span>
        {/if}
        {#if $previewDisplayWebStreamStatus.active}
            <span class="sep">|</span>
            <span class="preview-status" title={$previewDisplayWebStreamStatus.url ?? ''}>Preview web live</span>
        {/if}
    </div>
    <div class="right">
        {#if $showDetectionBoxes}
            <span class="state-chip active-hint">D:boxes</span>
        {/if}
        {#if $viewMode!=='grid'}<span class="state-chip">B:nsfw:{$nsfwMode}</span>{/if}
        <button
            class="shortcut-button agent-toggle"
            class:active={$agentPanelVisible || $agentPanelPinned}
            class:connected={agentConnectionState === 'connected'}
            class:busy={agentConnectionState === 'active'}
            type="button"
            onclick={toggleAgentPanel}
            title={agentButtonTitle}
            aria-label={agentButtonAriaLabel}
            aria-pressed={$agentPanelVisible || $agentPanelPinned}
        >
            <span class="agent-status-dot" aria-hidden="true"></span>
            <kbd>AI</kbd>
            <span>Agent</span>
            <span class="agent-state">{agentStatusText}</span>
        </button>
        <button
            class="shortcut-button"
            type="button"
            onclick={openUndoHistory}
            title="⌘+Shift+H: history"
            aria-label="Open undo history"
        >
            <kbd>⌘+Shift+H</kbd>
            <span>History</span>
        </button>
        <button class="shortcut-button" type="button" onclick={openShortcuts} title="?:help" aria-label="Open keyboard shortcuts">
            <kbd>?</kbd>
            <span>Shortcuts</span>
        </button>
        <button class="shortcut-button" type="button" onclick={openCommands} title="⌘+P:commands" aria-label="Open command palette">
            <kbd>⌘+P</kbd>
            <span>Commands</span>
        </button>
    </div>
</div>

{#if reviewing}<FirstPass close={()=>reviewing=false}/>{/if}
<style>
    .statusbar {
        height: 32px;
        background: var(--surface);
        border-top: 1px solid var(--border);
        display: flex;
        align-items: center;
        justify-content: space-between;
        padding: 0 12px;
        font-size: 11px;
        grid-area: statusbar;
        gap: 12px;
        min-width: 0;
        overflow: hidden;
        box-sizing: border-box;
    }
    .left {
        display: flex;
        align-items: center;
        gap: 8px;
        flex: 1 1 auto;
        min-width: 0;
        overflow: hidden;
    }
    .mode {
        color: var(--green);
        font-weight: 700;
        text-transform: uppercase;
    }
    .sep {
        color: var(--border);
    }
    .selected {
        color: var(--blue);
    }
    .right {
        display: flex;
        align-items: center;
        gap: 8px;
        overflow: hidden;
        flex: 0 1 auto;
        min-width: 0;
    }
    .state-chip,
    .shortcut-button {
        color: var(--text-secondary);
        font-size: 10px;
        white-space: nowrap;
    }
    .state-chip {
        display: inline-flex;
        align-items: center;
        min-height: 18px;
    }
    .shortcut-button {
        display: inline-flex;
        align-items: center;
        gap: 5px;
        height: 22px;
        padding: 0 6px;
        border: 1px solid var(--border);
        border-radius: var(--radius);
        background: var(--surface);
        font: inherit;
        line-height: 1;
        cursor: default;
    }
    .shortcut-button:hover,
    .shortcut-button:focus-visible {
        color: var(--text);
        border-color: var(--blue);
        outline: none;
    }
    .shortcut-button.active {
        color: var(--text);
        border-color: var(--green);
        background: var(--bg);
    }
    .shortcut-button kbd {
        color: var(--blue);
        font: inherit;
    }
    .shortcut-button.active kbd {
        color: var(--green);
    }
    .agent-toggle {
        min-width: 112px;
    }
    .agent-status-dot {
        width: 6px;
        height: 6px;
        border-radius: 999px;
        background: var(--text-secondary);
        opacity: 0.75;
        flex: none;
    }
    .agent-state {
        color: var(--text-secondary);
        font-size: 10px;
    }
    .agent-toggle.connected .agent-status-dot {
        background: var(--green);
        opacity: 1;
    }
    .agent-toggle.connected .agent-state {
        color: var(--green);
    }
    .agent-toggle.busy .agent-status-dot {
        background: var(--orange);
        opacity: 1;
    }
    .agent-toggle.busy .agent-state {
        color: var(--orange);
    }
    .active-hint {
        color: var(--green);
    }
    .status-hint {
        color: var(--orange);
        font-weight: 700;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .preview-status {
        color: var(--orange);
        font-weight: 700;
        white-space: nowrap;
    }
    .collection-name {
        color: var(--blue);
        font-weight: 600;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }

    .quiet .left .sep:first-child,.quiet .shortcut-button kbd,.quiet .agent-state{display:none}
    .quiet .shortcut-button,.quiet .left{font:12px -apple-system,BlinkMacSystemFont,Arial,sans-serif;color:var(--text-caption)}
    .quiet .right{gap:12px}
    .quiet{padding-inline:16px}
</style>
