<!-- Copyright (c) 2026-present Gleb Kalinin. Architecture and design by author. -->
<!-- Implementation assisted by Claude (Anthropic). See AUTHORSHIP.md. -->
<script lang="ts">
    import '../app.css';
    import CaptureOneImport from '$lib/components/CaptureOneImport.svelte';
    import TabBar from '$lib/components/TabBar.svelte';
    import Sidebar from '$lib/components/Sidebar.svelte';
    import CaptureVersions from "$lib/components/CaptureVersions.svelte";
    import ReferencedSourceToolbar from '$lib/components/ReferencedSourceToolbar.svelte';
    import StatusBar from '$lib/components/StatusBar.svelte';
    import Grid from '$lib/components/Grid.svelte';
    import Today from '$lib/components/Today.svelte';
    import RecentItems from '$lib/components/RecentItems.svelte';
    import type { TodayItem } from '$lib/api';
    import Compare from '$lib/components/Compare.svelte';
    import Loupe from '$lib/components/Loupe.svelte';
    import Canvas from '$lib/components/Canvas.svelte';
    import EmbeddingExplorer from '$lib/components/EmbeddingExplorer.svelte';
    import UpdateBanner from '$lib/components/UpdateBanner.svelte';
    import CommandBar from '$lib/components/CommandBar.svelte';
    import CommandPalette from '$lib/components/CommandPalette.svelte';
    import KeyboardShortcuts from '$lib/components/KeyboardShortcuts.svelte';
    import ExportFolderDialog from '$lib/components/ExportFolderDialog.svelte';
    import ContactSheetDialog from '$lib/components/ContactSheetDialog.svelte';
    import GroupRankingDialog from '$lib/components/GroupRankingDialog.svelte';
    import ExportWorkspace from '$lib/components/ExportWorkspace.svelte';
    import PluginViewHost from '$lib/components/PluginViewHost.svelte';
    import Toast from '$lib/components/Toast.svelte';
    import ImportBanner from '$lib/components/ImportBanner.svelte';
    import LineageView from '$lib/components/LineageView.svelte';
    import Tinder from '$lib/components/Tinder.svelte';
    import McpSettings from '$lib/components/McpSettings.svelte';
    import { listenForRecovery } from '$lib/recovery-events';
    import UndoHistoryPanel from '$lib/components/UndoHistoryPanel.svelte';
    import AboutDialog from '$lib/components/AboutDialog.svelte';
    import AgentSkillsDialog from '$lib/components/AgentSkillsDialog.svelte';
    import ApplePhotosCatalogDialog from '$lib/components/ApplePhotosCatalogDialog.svelte';
    import AgentProposalDock from '$lib/components/AgentProposalDock.svelte';
    import ActionProposalReviewDialog from '$lib/components/ActionProposalReviewDialog.svelte';
    import JobProgressPanel from '$lib/components/JobProgressPanel.svelte';
    import TrashConfirmDialog from '$lib/components/TrashConfirmDialog.svelte';
    import TextInputDialog from '$lib/components/TextInputDialog.svelte';
    import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
    import CollectionTargetDialog from '$lib/components/CollectionTargetDialog.svelte';
    import SelectionModeBar from '$lib/components/SelectionModeBar.svelte';
    import SelectionStartDialog from '$lib/components/SelectionStartDialog.svelte';
    import SelectionFinishDialog from '$lib/components/SelectionFinishDialog.svelte';
    import SelectionResumeDialog from '$lib/components/SelectionResumeDialog.svelte';
    import GenerationResultsStrip from '$lib/components/GenerationResultsStrip.svelte';
    import { previewUpdates } from '$lib/preview-sync';
    import { handlePreviewDisplayPreset } from '$lib/preview-display-actions';
    import PreviewDisplay from '$lib/components/PreviewDisplay.svelte';
    import { hasContextMenu, guardMenuActivation, suppressBrowserMenu } from '$lib/context-menu-coordinator';
    import { handleKeydown } from '$lib/keys';
    import { images, focusedIndex, focusedImage, viewMode, sidebarVisible, zenMode, minSizeFilter, showToast, settingsOpen, aboutOpen, agentSkillsOpen, applePhotosCatalogOpen, searchOpen, showMissing, showRejected, smartCollections, activeSmartCollection, activeFolder, activeCollection, activeDetectedClass, staticPublishingEnabled, clientToolsEnabled, voiceDictationEnabled, pluginsEnabled, selectedIds, activeCanvas, activeSession, collections, windowLabel, agentPanelPinned, agentPanelVisible, agentVisualLevel, activeAgentProposalId, activeAgentSelectionPresetId, undoHistoryOpen, cycleAgentVisualLevel, selectionRun } from '$lib/stores';
    import { trashImagesDetailed, deleteImagesPermanently, getAppSetting, setAppSetting, checkLibraryHealth, regenerateThumbnailsByIds, listCollections, listSmartCollections, updatePreviewState, captureAgentWindowSnapshot, completeAgentViewSnapshot, failAgentViewSnapshot, createActionProposal, listActionProposals, applyActionProposal, dismissActionProposal, listAgentSelectionPresets, upsertAgentSelectionPreset, runClaudeAgentChatTurn, cancelClaudeAgentChatTurn, undo, type AgentActionProposal, type AgentChatImageContext, type AgentSelectionPreset, type AgentVisualLevel, type ClaudeAgentStreamEvent, type ImageWithFile, type PreviewState } from '$lib/api';
    import { initDeepLink } from '$lib/deeplink';
    import { initMenu } from '$lib/menu';
    import { loadInstalledPlugins, activateBundledPlugins } from '$lib/plugins/loader';
    import { registerCoreTabs, tabRegistry } from '$lib/plugins/tab-registry';
    import { BUNDLED_PLUGINS } from '$lib/plugins/bundled';
    import { isPreviewDisplayRoute, nextPreviewFocusPayload, previewSyncImageId, previewSyncImageIds } from '$lib/preview-display';
    import {
        PREVIEW_DISPLAY_ALWAYS_ON_TOP_SETTING,
        PREVIEW_DISPLAY_LAYOUT_SETTING,
        PREVIEW_DISPLAY_MODE_SETTING,
        PREVIEW_DISPLAY_OVERLAY_SETTING,
        parsePreviewDisplayLayout,
        parsePreviewDisplayMode,
        parsePreviewDisplayOverlay,
        loupePdfPage,
        previewDisplayAlwaysOnTop,
        previewDisplayBlanked,
        previewDisplayFrozen,
        previewDisplayLayout,
        previewDisplayMode,
        previewDisplayOverlay,
        setPreviewDisplayAlwaysOnTop,
        setPreviewDisplayLayout,
        setPreviewDisplayMode,
        setPreviewDisplayOverlay,
    } from '$lib/preview-display-store';
    import { saveAppState, restoreAppStateBeforeImages, applyRestoredViewState, type PersistedState } from '$lib/persistence';
    import { restoreMostRecentActiveRun, initSelectionModeEvents } from '$lib/selection-mode';
    import { invalidateImageCache, loadImagesForCurrentScope, refreshAfterMcpImport, refreshAfterSessionImport, refreshImageCount, type ImageLoadOptions } from '$lib/image-loading';
    import { clampFocusIndexToList, nextFocusIndexAfterFocusedRemoval } from '$lib/image-removal';
    import { buildAgentSnapshotManifest, collectVisibleImageTargets, drawAnnotatedSnapshot, type AgentSnapshotScope } from '$lib/agent-view-snapshot';
    import { proposalViewContextKey, type AgentProposalViewContext } from '$lib/agent-proposal-context';
    import { isShortlistProposalKind, applyShortlistProposal } from '$lib/agent-proposal-shortlist';
    import { estimateAgentBudget } from '$lib/agent-token-estimate';
    import { effectiveAgentVisualLevel } from '$lib/agent-visual-context';
    import { agentFailureCopy } from '$lib/agent-error-copy';
    import { listen } from '@tauri-apps/api/event';
    import { listenForPresentation } from '$lib/presentation-mcp';
    import { onMount } from 'svelte';
    import { requestTrashImages, resolveTrashRequestIds, TRASH_IMAGES_REQUESTED_EVENT, type TrashImagesRequestDetail } from '$lib/trash-actions';

    let dragOver = $state(false);
    let trashConfirmVisible = $state(false);
    let trashConfirmFileName = $state('');
    let pendingTrashIds = $state<string[]>([]);
    let pendingTrashProposal = $state<{ proposalId: string; approvedImageIds: string[] } | null>(null);
    let pendingTrashProposalCompletion = $state<{
        proposalId: string;
        approvedImageIds: string[];
        resultJson: string;
    } | null>(null);
    let trashProposalCompletionInFlight = $state(false);
    let trashInFlight = $state(false);
    let skipTrashConfirmSession = $state(false);
    const previewDisplayWindow = isPreviewDisplayRoute();


    let agentProposals = $state<AgentActionProposal[]>([]);
    let agentSelectionPresets = $state<AgentSelectionPreset[]>([]);
    let agentChatBusy = $state(false);
    let lastAgentMessage = $state<string | null>(null);
    let lastAgentInstruction = $state<string | null>(null);
    let activeAgentRequestId = $state<string | null>(null);
    let agentStreamEvents = $state<ClaudeAgentStreamEvent[]>([]);
    let cancelledAgentRequestIds = new Set<string>();
    let reviewProposalId = $state<string | null>(null);

    let immersive = $derived($viewMode === 'loupe' || $viewMode === 'compare');
    let todayReview:ReturnType<typeof Today>|undefined = $state();
    function openToday(item?:TodayItem){ void todayReview?.show(item); }
    async function loadRecent(){ return await todayReview?.recentItems() ?? []; }
    let viewportWidth = $state(1200);
    let noSidebar = $derived(immersive || !$sidebarVisible || ($viewMode==='export' && viewportWidth<900));
    let reviewProposal = $derived(agentProposals.find(p => p.id === reviewProposalId) ?? null);
    let agentCandidateCount = $derived(proposalCandidateIds().length);
    let agentProposalViewContext = $derived(currentAgentProposalViewContext());

    async function loadImages(options: ImageLoadOptions = {}) {
        await loadImagesForCurrentScope(options);
    }

    function appendAgentStreamEvent(payload: ClaudeAgentStreamEvent) {
        agentStreamEvents = [
            ...agentStreamEvents.filter(item => item.sequence !== payload.sequence),
            payload,
        ]
            .sort((a, b) => a.sequence - b.sequence)
            .slice(-24);
    }

    function appendLocalAgentEvent(requestId: string, phase: string, message: string) {
        const sequence = (agentStreamEvents.at(-1)?.sequence ?? 0) + 1;
        appendAgentStreamEvent({
            request_id: requestId,
            sequence,
            phase,
            message,
            details: { source: 'ui' },
            is_final: phase === 'cancelled',
            is_error: false,
        });
    }

    async function restoreSmartCollectionScope(restored: PersistedState | null) {
        if (!restored?.activeSmartCollectionId) return;
        const restoredSmartCollections = await listSmartCollections($showRejected);
        smartCollections.set(restoredSmartCollections);
        const active = restoredSmartCollections.find(sc => sc.id === restored.activeSmartCollectionId);
        if (!active) return;
        activeSmartCollection.set(active);
        activeFolder.set(null);
        activeCollection.set(null);
        activeDetectedClass.set(null);
    }

    function removeVisibleImageById(imageId: string, plannedFocusIndex: number) {
        let nextLength = 0;
        images.update(list => {
            const next = list.filter(item => item.image.id !== imageId);
            nextLength = next.length;
            return next;
        });
        focusedIndex.set(clampFocusIndexToList(plannedFocusIndex, nextLength));
    }

    async function refreshCollectionCountsAfterRemoval(context: string) {
        try {
            collections.set(await listCollections($showRejected));
        } catch (e) {
            console.error(`Failed to refresh collection counts after ${context}:`, e);
        }
    }

    function defaultTrashIds(): string[] {
        const imgs = $images;
        const idx = $focusedIndex;
        const img = imgs[idx];
        if (!img) return [];
        if ($selectedIds.has(img.image.id)) {
            return imgs
                .map(item => item.image.id)
                .filter(imageId => $selectedIds.has(imageId));
        }
        return [img.image.id];
    }

    async function executeTrash() {
        const ids = [...pendingTrashIds];
        if (ids.length === 0) return;
        const proposalContext = pendingTrashProposal;
        pendingTrashIds = [];
        pendingTrashProposal = null;
        trashInFlight = true;
        const imgs = $images;
        const idx = $focusedIndex;
        const nextFocusIndex = nextFocusIndexAfterFocusedRemoval(idx, imgs.length);
        let result: Awaited<ReturnType<typeof trashImagesDetailed>>;
        try {
            result = await trashImagesDetailed(ids);
        } catch (error) {
            showToast('Trash failed', { detail: String(error), type: 'error', duration: 8000 });
            if (proposalContext) reviewProposalId = proposalContext.proposalId;
            return;
        } finally {
            trashInFlight = false;
        }
        const trashed = new Set(result.results
            .filter(item => item.status === 'trashed')
            .map(item => item.image_id));
        const warning = result.results.find(item => item.status === 'trashed' && item.error)?.error;
        if (trashed.size > 0) {
            const detail = warning ?? (result.failed > 0
                ? `${result.succeeded} moved, ${result.failed} failed`
                : result.succeeded === 1
                    ? imgs.find(item => trashed.has(item.image.id))?.path.split('/').pop() ?? '1 image'
                    : `${result.succeeded} images`);
            if (!proposalContext) {
                showToast('Moved to Trash', {
                    detail,
                    type: result.failed > 0 || warning ? 'warning' : 'info',
                    duration: result.failed > 0 || warning ? 8000 : 5000,
                    actions: [{
                        label: 'Undo in Action History',
                        onclick: () => undoHistoryOpen.set(true),
                    }],
                });
            }
            invalidateImageCache();
            images.update(list => list.filter(item => !trashed.has(item.image.id)));
            focusedIndex.set(clampFocusIndexToList(nextFocusIndex, $images.length));
            selectedIds.update(selected => {
                const next = new Set(selected);
                for (const imageId of trashed) next.delete(imageId);
                return next;
            });
            refreshImageCount().catch(e => console.error('Failed to refresh image count after trash:', e));
            refreshCollectionCountsAfterRemoval('trash');
        } else if (result.failed > 0 && !proposalContext) {
            const firstError = result.results.find(item => item.error)?.error;
            showToast('Trash failed', {
                detail: firstError ?? `${result.failed} images could not be moved`,
                type: 'error',
                duration: 8000,
            });
        }
        if (proposalContext) {
            await finalizeTrashProposal({
                ...proposalContext,
                resultJson: JSON.stringify(result),
            }, result);
        }
    }

    async function finalizeTrashProposal(
        completion: { proposalId: string; approvedImageIds: string[]; resultJson: string },
        result?: Awaited<ReturnType<typeof trashImagesDetailed>>,
    ) {
        if (trashProposalCompletionInFlight) return;
        trashProposalCompletionInFlight = true;
        try {
            try {
                await applyActionProposal(
                    completion.proposalId,
                    completion.approvedImageIds,
                    completion.resultJson,
                );
            } catch (error) {
                pendingTrashProposalCompletion = completion;
                showToast('Images moved, but proposal update failed', {
                    detail: String(error),
                    type: 'error',
                    duration: 10000,
                    actions: [{
                        label: 'Retry update',
                        onclick: () => { void retryTrashProposalCompletion(); },
                    }],
                });
                return;
            }
            pendingTrashProposalCompletion = null;
            if (result) {
                showToast('Trash proposal applied', {
                    detail: `${result.succeeded} moved to Trash, ${result.failed} failed`,
                    type: result.failed > 0 ? 'warning' : 'info',
                    duration: 6000,
                    actions: [
                        { label: 'Undo', onclick: () => { void undoLastTrashProposal(); } },
                    ],
                });
            }
            reviewProposalId = null;
            activeAgentProposalId.set(null);
            try {
                await refreshAgentPanelData();
            } catch (error) {
                console.error('Failed to refresh agent proposals after Trash:', error);
                showToast('Proposal applied; refresh failed', {
                    detail: String(error),
                    type: 'warning',
                    duration: 8000,
                });
            }
        } finally {
            trashProposalCompletionInFlight = false;
        }
    }

    async function retryTrashProposalCompletion() {
        const completion = pendingTrashProposalCompletion;
        if (!completion) return;
        await finalizeTrashProposal(completion);
    }

    async function handleTrashRequest(event: Event) {
        if (trashInFlight || pendingTrashIds.length > 0 || trashConfirmVisible) {
            showToast('Trash is already in progress', { type: 'warning' });
            return;
        }
        const requestedIds = event instanceof CustomEvent
            ? (event as CustomEvent<TrashImagesRequestDetail>).detail?.imageIds ?? []
            : [];
        const ids = resolveTrashRequestIds(requestedIds, defaultTrashIds());
        if (ids.length === 0) return;
        pendingTrashIds = [...new Set(ids)];

        if (skipTrashConfirmSession) {
            await executeTrash();
            return;
        }

        let alwaysSkip: string | null = null;
        try {
            alwaysSkip = await getAppSetting('skip_trash_confirm');
        } catch (error) {
            console.warn('Could not read Trash confirmation setting:', error);
        }
        if (alwaysSkip === 'true') {
            await executeTrash();
            return;
        }

        trashConfirmFileName = pendingTrashIds.length === 1
            ? $images.find(item => item.image.id === pendingTrashIds[0])?.path.split('/').pop() ?? '1 image'
            : `${pendingTrashIds.length} images`;
        trashConfirmVisible = true;
    }

    async function handleTrashConfirm(suppress: 'none' | 'session' | 'always') {
        trashConfirmVisible = false;
        if (suppress === 'session') skipTrashConfirmSession = true;
        if (suppress === 'always') {
            try {
                await setAppSetting('skip_trash_confirm', 'true');
            } catch (error) {
                console.error('Could not save Trash confirmation preference:', error);
                showToast('Could not save Trash preference', {
                    detail: 'This Trash action will still continue.',
                    type: 'warning',
                    duration: 6000,
                });
            }
        }
        await executeTrash();
    }

    function cancelTrashConfirmation() {
        trashConfirmVisible = false;
        pendingTrashIds = [];
        if (pendingTrashProposal) {
            reviewProposalId = pendingTrashProposal.proposalId;
            pendingTrashProposal = null;
        }
    }

    async function handlePermanentDelete() {
        const imgs = $images;
        const idx = $focusedIndex;
        const img = imgs[idx];
        if (!img) return;
        const name = img.path.split('/').pop() ?? '';
        if (!confirm(`Permanently delete "${name}"? This cannot be undone.`)) return;
        const count = await deleteImagesPermanently([img.image.id]);
        if (count > 0) {
            showToast(`Deleted permanently`, { detail: name, type: 'warning', duration: 5000 });
            invalidateImageCache();
            removeVisibleImageById(img.image.id, nextFocusIndexAfterFocusedRemoval(idx, imgs.length));
            refreshImageCount().catch(e => console.error('Failed to refresh image count after delete:', e));
            refreshCollectionCountsAfterRemoval('delete');
        }
    }

    async function restorePreviewDisplaySettings() {
        const mode = parsePreviewDisplayMode(await getAppSetting(PREVIEW_DISPLAY_MODE_SETTING));
        setPreviewDisplayMode(mode);
        setPreviewDisplayLayout(parsePreviewDisplayLayout(await getAppSetting(PREVIEW_DISPLAY_LAYOUT_SETTING)));
        const overlay = parsePreviewDisplayOverlay(await getAppSetting(PREVIEW_DISPLAY_OVERLAY_SETTING));
        if (overlay) setPreviewDisplayOverlay(overlay);
        setPreviewDisplayAlwaysOnTop((await getAppSetting(PREVIEW_DISPLAY_ALWAYS_ON_TOP_SETTING)) === 'true');
    }

    async function syncFocusedImageToPreviewDisplay(image: ImageWithFile | null) {
        const payload = nextPreviewFocusPayload(image, null);
        const imageId = previewSyncImageId(image, null, false, $previewDisplayBlanked);
        const imageIds = previewSyncImageIds(image, $images, $selectedIds, null, false, $previewDisplayBlanked, $previewDisplayLayout);
        const pdfPageIndex = $loupePdfPage?.imageId === imageId ? $loupePdfPage.index : null;
        const syncKey = JSON.stringify({
            pdfPageIndex,
            imageId,
            imageIds,
            displayMode: $previewDisplayMode,
            layout: $previewDisplayLayout,
            overlay: $previewDisplayOverlay,
            frozen: $previewDisplayFrozen,
            blanked: $previewDisplayBlanked,
            alwaysOnTop: $previewDisplayAlwaysOnTop,
        });
        const args: Parameters<typeof updatePreviewState> = [
            imageId, $previewDisplayMode ?? payload.displayMode, $previewDisplayOverlay ?? payload.overlay,
            $previewDisplayFrozen, $previewDisplayBlanked, $previewDisplayLayout ?? payload.layout,
            imageIds, pdfPageIndex
        ];
        await previewUpdates.publish(syncKey, () => updatePreviewState(...args));
    }

    function handleWindowKeydown(event: KeyboardEvent) {
        // Also cover the interval before the positioned menu receives focus.
        if (previewDisplayWindow || hasContextMenu()) return;
        if (document.querySelector("dialog[data-today][open],dialog[data-develop][open],dialog[data-first-pass][open]")) return;
        handleKeydown(event);
    }

    type AgentSnapshotCaptureOptions = {
        requestId?: string;
        snapshotId?: string;
        clipboard?: boolean;
        captureReason?: string;
    };

    type AgentSnapshotSelectionPayload = {
        image_ids?: string[];
        imageIds?: string[];
        mode?: 'replace' | 'add' | 'toggle';
        focus_first?: boolean;
        focusFirst?: boolean;
    };

    function createAgentSnapshotId(): string {
        const stamp = new Date().toISOString().replace(/[-:.TZ]/g, '').slice(0, 17);
        const random = typeof crypto !== 'undefined' && 'randomUUID' in crypto
            ? crypto.randomUUID().replace(/-/g, '').slice(0, 8)
            : Math.random().toString(36).slice(2, 10);
        return `snap_${stamp}_${random}`;
    }

    function currentAgentSnapshotScope(): AgentSnapshotScope {
        if ($activeCanvas) {
            return { kind: 'canvas', id: $activeCanvas.id, label: $activeCanvas.name, path: null };
        }
        if ($activeSession) {
            return { kind: 'session', id: $activeSession.id, label: $activeSession.name, path: $activeSession.folder_path };
        }
        if ($activeSmartCollection) {
            return { kind: 'smart_collection', id: $activeSmartCollection.id, label: $activeSmartCollection.name, path: null };
        }
        if ($activeCollection) {
            const collection = $collections.find(([id]) => id === $activeCollection);
            return { kind: 'collection', id: $activeCollection, label: collection?.[1] ?? $activeCollection, path: null };
        }
        if ($activeFolder) {
            return {
                kind: 'folder',
                id: null,
                label: $activeFolder.split('/').filter(Boolean).pop() ?? $activeFolder,
                path: $activeFolder,
            };
        }
        if ($activeDetectedClass) {
            return { kind: 'detected_class', id: null, label: $activeDetectedClass, path: null };
        }
        return { kind: 'all', id: null, label: 'All Images', path: null };
    }

    function currentAgentProposalViewContext(): AgentProposalViewContext {
        const scope = currentAgentSnapshotScope();
        const activeRun = $selectionRun;
        return {
            kind: scope.kind,
            id: scope.id,
            label: scope.label,
            path: scope.path,
            view_mode: $viewMode,
            selected_count: $selectedIds.size,
            visible_count: $images.length,
            // Captured at request time so shortlist proposals made through
            // Claude chat target this exact run, never whichever run is open
            // when the proposal is later approved.
            ...(activeRun && activeRun.status === 'active' ? { selection_id: activeRun.id } : {}),
        };
    }

    function agentProposalSourceContext(source: string, viewContext: AgentProposalViewContext, candidateCount: number) {
        return {
            source,
            actor: { type: 'ui', name: 'Cull UI', role: 'copilot' },
            selected_count: $selectedIds.size,
            visible_count: $images.length,
            candidate_count: candidateCount,
            scope_key: proposalViewContextKey(viewContext),
            scope_label: viewContext.label,
            view_context: viewContext,
        };
    }

    async function captureAgentViewSnapshot(options: AgentSnapshotCaptureOptions = {}) {
        const snapshotId = options.snapshotId ?? createAgentSnapshotId();
        const clipboard = options.clipboard ?? false;
        try {
            const rawPngBase64 = await captureAgentWindowSnapshot();
            const visibleImages = collectVisibleImageTargets({
                viewMode: $viewMode,
                selectedIds: $selectedIds,
                focusedImageId: $focusedImage?.image.id ?? null,
            });
            const annotatedPngBase64 = await drawAnnotatedSnapshot(rawPngBase64, visibleImages);
            const packageHint = `Agent Snapshots/${snapshotId}`;
            const manifest = buildAgentSnapshotManifest({
                snapshotId,
                createdAt: new Date().toISOString(),
                viewMode: $viewMode,
                captureReason: options.captureReason ?? 'shortcut',
                destination: { kind: clipboard ? 'clipboard' : 'local', detail: packageHint },
                files: {
                    raw_png: `${packageHint}/raw.png`,
                    annotated_png: `${packageHint}/annotated.png`,
                    manifest_json: `${packageHint}/manifest.json`,
                },
                window: {
                    label: $windowLabel,
                    title: document.title || 'Cull',
                    width_css: window.innerWidth,
                    height_css: window.innerHeight,
                    device_pixel_ratio: window.devicePixelRatio || 1,
                },
                scope: currentAgentSnapshotScope(),
                visibleImages,
            });
            const written = await completeAgentViewSnapshot({
                request_id: options.requestId,
                snapshot_id: snapshotId,
                manifest,
                raw_png_base64: rawPngBase64,
                annotated_png_base64: annotatedPngBase64,
                clipboard,
            });
            showToast(clipboard ? 'Agent snapshot saved and copied' : 'Agent snapshot saved', {
                detail: String(written.package_dir),
                type: 'success',
                duration: 6000,
            });
        } catch (e) {
            showToast('Agent snapshot failed', { detail: String(e), type: 'error', duration: 8000 });
            // Tell the waiting caller why. Swallowing this turned a clear error
            // into a 15-second "timed out waiting for the visible app".
            if (options.requestId) {
                try {
                    await failAgentViewSnapshot(options.requestId, String(e));
                } catch (reportError) {
                    console.error('Failed to report agent snapshot failure:', reportError);
                }
            }
        }
    }

    function applyAgentViewSnapshotSelection(payload: AgentSnapshotSelectionPayload) {
        const ids = payload.image_ids ?? payload.imageIds ?? [];
        const mode = payload.mode ?? 'replace';
        const next = new Set(mode === 'replace' ? [] : $selectedIds);
        for (const imageId of ids) {
            if (mode === 'toggle') {
                if (next.has(imageId)) next.delete(imageId);
                else next.add(imageId);
            } else {
                next.add(imageId);
            }
        }
        selectedIds.set(next);

        const focusFirst = payload.focus_first ?? payload.focusFirst ?? true;
        if (focusFirst && ids.length > 0) {
            const idx = $images.findIndex(item => item.image.id === ids[0]);
            if (idx >= 0) focusedIndex.set(idx);
        }
    }

    async function refreshAgentPanelData() {
        const [proposals, presets] = await Promise.all([
            listActionProposals('pending', 20),
            listAgentSelectionPresets(),
        ]);
        agentProposals = proposals;
        agentSelectionPresets = presets;
        if (!$activeAgentSelectionPresetId && presets.length > 0) {
            activeAgentSelectionPresetId.set(presets[0].id);
        }
    }

    function proposalCandidateIds(): string[] {
        const selected = Array.from($selectedIds);
        if (selected.length > 0) return selected.slice(0, 24);
        return $images.slice(0, 12).map(item => item.image.id);
    }

    function proposalCandidateImages(ids: string[]): ImageWithFile[] {
        const wanted = new Set(ids);
        return $images.filter(item => wanted.has(item.image.id));
    }

    function visualLevelForAgentRequest(candidateImages: ImageWithFile[]) {
        return effectiveAgentVisualLevel({
            requestedVisualLevel: $agentVisualLevel,
            candidateCount: candidateImages.length,
            thumbnailCount: candidateImages.filter(item => !!item.thumbnail_path).length,
        });
    }

    function proposalKindForPreset(preset: AgentSelectionPreset | null, instruction: string) {
        const text = `${preset?.purpose ?? ''} ${instruction}`.toLowerCase();
        if (/\b(trash|cleanup|reject|remove)\b/.test(text)) return 'trash_images';
        return 'select_images';
    }

    function imageContextForAgent(candidateImages: ImageWithFile[], visualLevel: AgentVisualLevel): AgentChatImageContext[] {
        return candidateImages
            .map(item => ({
                image_id: item.image.id,
                filename: item.path.split(/[\\/]/).pop() ?? null,
                width: item.image.width ?? null,
                height: item.image.height ?? null,
                format: item.image.format ?? null,
                star_rating: item.selection?.star_rating ?? null,
                color_label: item.selection?.color_label ?? null,
                decision: item.selection?.decision ?? null,
                source_label: item.source_label ?? null,
                thumbnail_path: visualLevel === 'text' ? null : item.thumbnail_path,
            }));
    }

    async function createManualAgentProposal(presetId: string | null, instruction: string) {
        const preset = agentSelectionPresets.find(item => item.id === presetId) ?? agentSelectionPresets[0] ?? null;
        const ids = proposalCandidateIds();
        if (ids.length === 0) {
            showToast('No images available for proposal', { type: 'warning', duration: 5000 });
            return;
        }
        const candidateImages = proposalCandidateImages(ids);
        const visualLevel = visualLevelForAgentRequest(candidateImages);
        if (visualLevel !== $agentVisualLevel) agentVisualLevel.set(visualLevel);
        const kind = proposalKindForPreset(preset, instruction);
        const estimatedBudget = estimateAgentBudget({
            candidateCount: ids.length,
            instruction,
            visualLevel,
        });
        const viewContext = currentAgentProposalViewContext();
        const items = ids.map((image_id, index) => ({
            image_id,
            reason: `${preset?.name ?? 'Manual preset'} candidate ${index + 1}: ${instruction}`,
            confidence: 'manual',
        }));
        const proposal = await createActionProposal({
            kind,
            persona: 'copilot',
            lens: preset?.purpose ?? 'selection',
            criteria: `${preset?.prompt ?? 'Selection proposal'}\n\nUser: ${instruction}`,
            visual_level: visualLevel,
            selection_preset_id: preset?.id ?? null,
            estimated_input_tokens: estimatedBudget.inputTokens,
            estimated_output_tokens: estimatedBudget.outputTokens,
            estimated_cost_eur: estimatedBudget.costEur,
            source_context_json: JSON.stringify(agentProposalSourceContext('agent_chat_manual_seed', viewContext, ids.length)),
            items_json: JSON.stringify(items),
            guard_results_json: JSON.stringify({ blocked: [] }),
        });
        agentProposals = [proposal, ...agentProposals.filter(item => item.id !== proposal.id)];
        activeAgentProposalId.set(proposal.id);
        agentPanelVisible.set(true);
        agentPanelPinned.set(true);
        showToast('Agent proposal created', {
            detail: kind === 'trash_images' ? 'Review before moving files to Trash' : 'Review before changing selection',
            type: 'info',
            duration: 5000,
        });
    }

    async function handleCreateAgentProposal(presetId: string | null, instruction: string) {
        if (agentChatBusy) return;
        const preset = agentSelectionPresets.find(item => item.id === presetId) ?? agentSelectionPresets[0] ?? null;
        const ids = proposalCandidateIds();
        const rawCandidateImages = proposalCandidateImages(ids);
        const visualLevel = visualLevelForAgentRequest(rawCandidateImages);
        if (visualLevel !== $agentVisualLevel) agentVisualLevel.set(visualLevel);
        const candidateImages = imageContextForAgent(rawCandidateImages, visualLevel);
        if (candidateImages.length === 0) {
            showToast('No images available for Claude', { type: 'warning', duration: 5000 });
            return;
        }

        agentChatBusy = true;
        lastAgentMessage = null;
        lastAgentInstruction = instruction;
        const requestId = crypto.randomUUID?.() ?? `agent-${Date.now()}`;
        activeAgentRequestId = requestId;
        agentStreamEvents = [];
        try {
            const result = await runClaudeAgentChatTurn({
                request_id: requestId,
                instruction,
                visual_level: visualLevel,
                preset,
                candidate_images: candidateImages,
                selected_count: $selectedIds.size,
                visible_count: $images.length,
                view_context_json: JSON.stringify(currentAgentProposalViewContext()),
                model: null,
                max_budget_usd: null,
            });
            if (cancelledAgentRequestIds.has(requestId)) {
                lastAgentMessage = 'Request cancelled';
                return;
            }
            lastAgentMessage = result.message;

            if (result.proposal) {
                const createdProposal = result.proposal;
                agentProposals = [createdProposal, ...agentProposals.filter(item => item.id !== createdProposal.id)];
                activeAgentProposalId.set(createdProposal.id);
                agentPanelVisible.set(true);
                agentPanelPinned.set(true);
                showToast('Claude proposal created', {
                    detail: createdProposal.kind === 'trash_images'
                        ? 'Review before moving files to Trash'
                        : isShortlistProposalKind(createdProposal.kind)
                            ? 'Review before changing the shortlist'
                            : 'Review before changing selection',
                    type: 'info',
                    duration: 5000,
                });
            }

            if (result.updated_preset) {
                agentSelectionPresets = agentSelectionPresets.map(item => item.id === result.updated_preset?.id ? result.updated_preset : item);
                activeAgentSelectionPresetId.set(result.updated_preset.id);
                showToast('Claude updated preset', { detail: result.updated_preset.name, type: 'success', duration: 5000 });
            }

            if (!result.proposal && !result.updated_preset) {
                showToast('Claude replied', { detail: result.message, type: 'info', duration: 6000 });
            }
        } catch (e) {
            if (cancelledAgentRequestIds.has(requestId)) {
                lastAgentMessage = 'Request cancelled';
                return;
            }
            const failure = agentFailureCopy(e);
            lastAgentMessage = failure.detail;
            showToast(failure.title, { detail: failure.detail, type: 'error', duration: 9000 });
        } finally {
            agentChatBusy = false;
            if (activeAgentRequestId === requestId) activeAgentRequestId = null;
            cancelledAgentRequestIds.delete(requestId);
        }
    }

    async function handleCancelAgentTurn() {
        const requestId = activeAgentRequestId;
        if (!requestId || !agentChatBusy) return;
        cancelledAgentRequestIds.add(requestId);
        try {
            const cancelled = await cancelClaudeAgentChatTurn(requestId);
            if (!cancelled) {
                cancelledAgentRequestIds.delete(requestId);
                showToast('Claude request already finished', {
                    type: 'warning',
                    duration: 4000,
                });
                return;
            }
            appendLocalAgentEvent(requestId, 'cancelled', 'Request cancelled');
            lastAgentMessage = 'Request cancelled';
            agentChatBusy = false;
            activeAgentRequestId = null;
            showToast('Claude request cancelled', {
                type: 'info',
                duration: 4000,
            });
        } catch (e) {
            cancelledAgentRequestIds.delete(requestId);
            showToast('Could not cancel Claude request', {
                detail: String(e),
                type: 'warning',
                duration: 6000,
            });
        }
    }

    async function undoLastTrashProposal() {
        try {
            const label = await undo();
            if (!label) {
                showToast('Nothing to undo', { type: 'warning', duration: 3000 });
                return;
            }
            await loadImages({ resetFocus: false, force: true, invalidateCache: true });
            refreshImageCount().catch(e => console.error('Failed to refresh image count after proposal undo:', e));
            refreshCollectionCountsAfterRemoval('proposal trash undo');
            showToast(`Undone: ${label}`, { type: 'info', duration: 4000 });
        } catch (e) {
            showToast('Undo failed', { detail: String(e), type: 'error', duration: 7000 });
        }
    }

    function undoSelectionProposal() {
        if (selectedIds.undo()) {
            showToast('Selection restored', { type: 'info', duration: 3500 });
        } else {
            showToast('Nothing to undo', { type: 'warning', duration: 3000 });
        }
    }

    async function handleUpdateAgentPreset(presetId: string, prompt: string) {
        const preset = agentSelectionPresets.find(item => item.id === presetId);
        if (!preset) return;
        const updated = await upsertAgentSelectionPreset({
            id: preset.id,
            name: preset.name,
            purpose: preset.purpose,
            prompt,
            criteria_json: preset.criteria_json,
            sort_order: preset.sort_order,
        });
        agentSelectionPresets = agentSelectionPresets.map(item => item.id === updated.id ? updated : item);
        showToast('Selection preset updated', { detail: updated.name, type: 'success', duration: 4000 });
    }

    async function handleDismissAgentProposal(proposalId: string) {
        await dismissActionProposal(proposalId);
        agentProposals = agentProposals.filter(item => item.id !== proposalId);
        if ($activeAgentProposalId === proposalId) activeAgentProposalId.set(null);
    }

    function handleCloseAgentPanel() {
        agentPanelVisible.set(false);
        agentPanelPinned.set(false);
    }

    function handleReviewAgentProposal(proposalId: string) {
        reviewProposalId = proposalId;
        activeAgentProposalId.set(proposalId);
    }

    async function handleApplyAgentProposal(proposalId: string, approvedImageIds: string[]) {
        const proposal = agentProposals.find(item => item.id === proposalId);
        if (!proposal) return;
        if (proposal.kind === 'trash_images') {
            if (
                trashInFlight
                || pendingTrashIds.length > 0
                || trashConfirmVisible
                || pendingTrashProposalCompletion
                || trashProposalCompletionInFlight
            ) {
                showToast('Trash is already in progress', { type: 'warning' });
                return;
            }
            if (approvedImageIds.length === 0) {
                showToast('No images approved for Trash', { type: 'warning' });
                return;
            }
            pendingTrashProposal = { proposalId, approvedImageIds: [...approvedImageIds] };
            reviewProposalId = null;
            requestTrashImages(approvedImageIds);
            return;
        }
        if (isShortlistProposalKind(proposal.kind)) {
            // Shortlist proposals mutate the captured run's membership through
            // the apply endpoint alone. Approved IDs are used exactly as
            // reviewed — no visibility filtering and no transient highlight
            // writes. A failed apply keeps the proposal pending for Retry.
            await applyShortlistProposal(proposal, approvedImageIds, {
                onApplied: async () => {
                    reviewProposalId = null;
                    activeAgentProposalId.set(null);
                    await refreshAgentPanelData();
                },
            });
            return;
        }
        {
            const visibleIds = new Set($images.map(item => item.image.id));
            const visibleApprovedIds = approvedImageIds.filter(id => visibleIds.has(id));
            if (visibleApprovedIds.length === 0) {
                showToast('Selection proposal no longer matches this view', {
                    detail: 'None of the approved images are currently loaded',
                    type: 'warning',
                    duration: 6000,
                });
                return;
            }
            selectedIds.set(new Set(visibleApprovedIds));
            const firstIndex = $images.findIndex(item => item.image.id === visibleApprovedIds[0]);
            if (firstIndex >= 0) focusedIndex.set(firstIndex);
            await applyActionProposal(
                proposalId,
                visibleApprovedIds,
                JSON.stringify({
                    selected: visibleApprovedIds.length,
                    missing: approvedImageIds.length - visibleApprovedIds.length,
                }),
            );
            showToast('Selection proposal applied', {
                detail: approvedImageIds.length === visibleApprovedIds.length
                    ? `${visibleApprovedIds.length} images selected`
                    : `${visibleApprovedIds.length} selected, ${approvedImageIds.length - visibleApprovedIds.length} no longer visible`,
                type: visibleApprovedIds.length === approvedImageIds.length ? 'success' : 'warning',
                duration: 6000,
                actions: [
                    { label: 'Undo', onclick: undoSelectionProposal },
                ],
            });
        }
        reviewProposalId = null;
        activeAgentProposalId.set(null);
        await refreshAgentPanelData();
    }

    $effect(() => {
        const image = $focusedImage;
        const frozen = $previewDisplayFrozen;
        const blanked = $previewDisplayBlanked;
        const alwaysOnTop = $previewDisplayAlwaysOnTop;
        const mode = $previewDisplayMode;
        const layout = $previewDisplayLayout;
        const overlay = $previewDisplayOverlay;
        const selection = $selectedIds;
        const loadedImages = $images;
        if (previewDisplayWindow) return;
        void frozen;
        void blanked;
        void alwaysOnTop;
        void mode;
        void layout;
        void overlay;
        void selection;
        void loadedImages;
        syncFocusedImageToPreviewDisplay(image).catch((e) => {
            console.debug('Failed to sync Preview Display focus:', e);
        });
    });

    onMount(() => {
        if (previewDisplayWindow) return;

        const init = async () => {
            // Register core tabs and activate first-party bundled plugins
            // (e.g. cull-publish) BEFORE any view renders, so their tabs are in
            // the registry-driven Ctrl+Tab cycle and command palette. Bundled
            // plugins activate regardless of the module_plugins flag.
            registerCoreTabs();
            await activateBundledPlugins(BUNDLED_PLUGINS, { pluginsFlagEnabled: false });
            await restorePreviewDisplaySettings();
            const restored = restoreAppStateBeforeImages();
            await restoreSmartCollectionScope(restored);
            const restoredLoadedCount = restored?.loadedImageCount ?? 0;
            const restoredFocusCount = (restored?.focusedIndex ?? 0) + 1;
            await loadImages({
                resetFocus: false,
                minItems: Math.max(restoredLoadedCount, restoredFocusCount),
            });
            applyRestoredViewState(restored);
            // Selection Mode: re-open the most recent active run after the
            // library view is ready. A run stays active across restarts, so
            // its chrome and Source/Shortlist views return coherently. If the
            // backend has no active run (or the command is unavailable) the
            // ordinary library view simply continues.
            try {
                await restoreMostRecentActiveRun();
            } catch (selectionError) {
                console.warn('Selection Mode restore skipped:', selectionError);
            }
            await initDeepLink();
            staticPublishingEnabled.set((await getAppSetting('module_static_publishing')) === 'true');
            clientToolsEnabled.set((await getAppSetting('module_client_tools')) === 'true');
            voiceDictationEnabled.set((await getAppSetting('module_voice_dictation')) === 'true');
            // Plugin runtime: default OFF. When off, no plugin code loads and
            // no plugin surface (palette commands, views) is reachable.
            const pluginsRuntimeEnabled = (await getAppSetting('module_plugins')) === 'true';
            pluginsEnabled.set(pluginsRuntimeEnabled);
            if (pluginsRuntimeEnabled) {
                loadInstalledPlugins().catch((e) => console.error('[plugins] load failed:', e));
            }
            await refreshAgentPanelData();

            try {
                const health = await checkLibraryHealth();
                if (health.purged > 0) {
                    showToast(`Cleaned up library`, {
                        detail: `Removed ${health.purged} image${health.purged === 1 ? '' : 's'} with missing source files`,
                        type: 'info',
                        duration: 7000,
                    });
                    await loadImages({ force: true, invalidateCache: true });
                }
                if (health.to_regenerate.length > 0) {
                    regenerateThumbnailsByIds(health.to_regenerate).then((count) => {
                        if (count > 0) {
                            loadImages({ force: true });
                        }
                    });
                }
            } catch (e) {
                console.error('Library health check failed:', e);
            }
        };
        const initPromise = init();
        initPromise.catch(e => {
            console.error('Failed to initialize app:', e);
            showToast('App initialization failed', { detail: String(e), type: 'error', duration: 10000 });
        });
        if (import.meta.env.CULL_NATIVE_INTERACTION_SMOKE) {
            initPromise.finally(() => {
                getAppSetting('recovery_disconnect_smoke')
                    .then(async enabled => {
                        if (enabled === '1') {
                            const { observeRecovery } = await import('$lib/native-recovery-smoke');
                            await observeRecovery();
                        } else {
                            const { runNativeInteractionSmoke } = await import('$lib/native-interaction-smoke');
                            await runNativeInteractionSmoke();
                        }
                    })
                    .catch(e => console.error('[native-interaction-smoke] failed to start:', e));
            }).catch(() => {});
        }
        initMenu().catch(e => console.error('Failed to init menu:', e));

        const presentationUnlisten = listenForPresentation();
        const presetUnlisten = listen<string>('preview-display:preset', ({payload}) => {
            if (payload === 'image_only' || payload === 'metadata_review' || payload === 'client_review') {
                void handlePreviewDisplayPreset(payload);
            }
        });
        const dragUnlisten = listen<boolean>('drag-hover', (event) => {
            dragOver = event.payload;
        });

        const selectionEventsUnlisten = initSelectionModeEvents().catch((e) => {
            console.warn('Selection Mode events unavailable:', e);
            return () => {};
        });

        window.addEventListener(TRASH_IMAGES_REQUESTED_EVENT, handleTrashRequest);
        window.addEventListener('delete-focused-image', handlePermanentDelete);
        const handleReloadImages = () => loadImages({ resetFocus: false, force: true, invalidateCache: true }).catch(e => console.error('Failed to reload:', e));
        window.addEventListener('reload-images', handleReloadImages);
        const handleCreateAgentTestProposal = () => {
            createManualAgentProposal($activeAgentSelectionPresetId, 'Create a test proposal from the current selection')
                .catch(e => console.error('Failed to create test proposal:', e));
        };
        window.addEventListener('create-agent-test-proposal', handleCreateAgentTestProposal);
        const handleOpenAgentPanel = () => {
            agentPanelVisible.set(true);
            agentPanelPinned.set(true);
        };
        window.addEventListener('open-agent-panel', handleOpenAgentPanel);
        const handleAgentSnapshotCommand = (event: Event) => {
            const detail = event instanceof CustomEvent ? event.detail : {};
            captureAgentViewSnapshot({ clipboard: Boolean(detail?.clipboard) })
                .catch(e => console.error('Failed to capture agent snapshot:', e));
        };
        window.addEventListener('capture-agent-view-snapshot', handleAgentSnapshotCommand);

        const collectionUnlisten = listen<void>("collections-changed", () => { void refreshCollectionCountsAfterRemoval("MCP collection update"); });
        const stopRecovery = listenForRecovery();
        const watcherUnlisten = listen<'mcp-import' | null>('images:changed', ({payload}) => {
            if (payload === 'mcp-import') {
                window.dispatchEvent(new Event('cull:catalog-imported'));
                void refreshAfterMcpImport().catch(e => console.error('Failed to refresh MCP import:', e));
                return;
            }
            loadImages({ resetFocus: false, force: true, invalidateCache: true }).catch(e => console.error('Failed to reload after fs change:', e));
        });

        const captureImportUnlisten = listen<void>('capture-one:catalog-changed', () => {
            refreshAfterSessionImport().catch(e => console.error('Failed to refresh Session images', e));
            listCollections($showRejected).then(rows=>collections.set(rows))
                .catch(e=>console.error('Failed to refresh Session collections', e));
        });
        const developUnlisten = listen<string>('develop:local-request', async ({payload}) => {
            const { handleDevelopRequest } = await import('$lib/develop-local');
            await handleDevelopRequest(payload);
        });
        const agentSnapshotRequestUnlisten = listen<{
            request_id: string;
            snapshot_id: string;
            clipboard: boolean;
            capture_reason: string;
        }>('agent-view-snapshot:request', (event) => {
            captureAgentViewSnapshot({
                requestId: event.payload.request_id,
                snapshotId: event.payload.snapshot_id,
                clipboard: event.payload.clipboard,
                captureReason: event.payload.capture_reason,
            }).catch(e => console.error('Failed to complete requested agent snapshot:', e));
        });

        const agentSnapshotSelectionUnlisten = listen<AgentSnapshotSelectionPayload>('agent-view-snapshot:select-images', (event) => {
            applyAgentViewSnapshotSelection(event.payload);
        });

        const agentStreamUnlisten = listen<ClaudeAgentStreamEvent>('claude-agent:stream-event', (event) => {
            if (event.payload.request_id !== activeAgentRequestId) return;
            appendAgentStreamEvent(event.payload);
        });

        const panicUnlisten = listen<{thread: string, location: string | null, message: string}>('rust-panic', (event) => {
            console.error('[rust-panic]', event.payload);
            showToast('Background thread crashed', { detail: event.payload.message, type: 'error', duration: 10000 });
        });

        const taskFailUnlisten = listen<{task: string, message: string, recoverable: boolean}>('background-task-failed', (event) => {
            console.error('[task-failed]', event.payload);
            showToast(`${event.payload.task} failed`, { detail: event.payload.message, type: 'error', duration: 8000 });
        });

        let cloudWarningShown = false;
        const cloudUnlisten = listen<{path: string, provider: string}>('watcher:cloud-eviction', (event) => {
            if (!cloudWarningShown) {
                cloudWarningShown = true;
                showToast(`Cloud files detected`, {
                    detail: `Some images in your ${event.payload.provider} folder are stored in the cloud. Open them in Finder to download locally.`,
                    type: 'info',
                    duration: 10000,
                });
            }
        });

        let first = true;
        const unsub = minSizeFilter.subscribe(() => {
            if (first) { first = false; return; }
            loadImages({ force: true }).catch(e => console.error('Failed to reload images with filter:', e));
        });

        let firstMissing = true;
        const unsubMissing = showMissing.subscribe(() => {
            if (firstMissing) { firstMissing = false; return; }
            loadImages({ force: true }).catch(e => console.error('Failed to reload images with missing filter:', e));
        });

        const saveTimer = setInterval(saveAppState, 5000);
        const handleBeforeUnload = () => saveAppState();
        window.addEventListener('beforeunload', handleBeforeUnload);

        return () => {
            unsub();
            unsubMissing();
            presentationUnlisten.then(fn => fn());
            presetUnlisten.then(fn => fn());
            dragUnlisten.then(fn => fn());
            selectionEventsUnlisten.then(fn => fn());
            collectionUnlisten.then(fn => fn());
            stopRecovery();
            watcherUnlisten.then(fn => fn());
            captureImportUnlisten.then(fn => fn());
            developUnlisten.then(fn => fn());
            agentSnapshotRequestUnlisten.then(fn => fn());
            agentSnapshotSelectionUnlisten.then(fn => fn());
            agentStreamUnlisten.then(fn => fn());
            panicUnlisten.then(fn => fn());
            taskFailUnlisten.then(fn => fn());
            cloudUnlisten.then(fn => fn());
            window.removeEventListener(TRASH_IMAGES_REQUESTED_EVENT, handleTrashRequest);
            window.removeEventListener('delete-focused-image', handlePermanentDelete);
            window.removeEventListener('reload-images', handleReloadImages);
            window.removeEventListener('create-agent-test-proposal', handleCreateAgentTestProposal);
            window.removeEventListener('open-agent-panel', handleOpenAgentPanel);
            window.removeEventListener('capture-agent-view-snapshot', handleAgentSnapshotCommand);
            clearInterval(saveTimer);
            window.removeEventListener('beforeunload', handleBeforeUnload);
            saveAppState();
        };
    });
</script>

<svelte:window bind:innerWidth={viewportWidth} onkeydown={handleWindowKeydown} oncontextmenu={suppressBrowserMenu} onclickcapture={guardMenuActivation} />

{#if previewDisplayWindow}
    <PreviewDisplay />
{:else}
    <UpdateBanner />
    <Today bind:this={todayReview} />
    <div class="app-shell" class:no-sidebar={noSidebar} class:selection-active={!!$selectionRun} class:zen={$zenMode} class:agent-pinned={$agentPanelPinned && !$zenMode}>
        {#if !$zenMode}
            <TabBar />
        {/if}
        {#if !noSidebar && !$zenMode}
            <Sidebar onToday={()=>openToday()} />
        {/if}
        <ImportBanner />
        {#if $selectionRun}
            <SelectionModeBar />
        {/if}
        {#if $viewMode === 'grid'}
            <div class="main-with-commandbar">
                <div class="command-bar-area">
                    <CommandBar />
                </div>
                <ReferencedSourceToolbar />
                {#if $activeCollection?.startsWith("capture-one-") && $focusedImage}
                    <CaptureVersions collection={$activeCollection} imageId={$focusedImage.image.id} name={$focusedImage.path.split("/").pop() ?? ""} />
                {/if}
                {#if !$zenMode && !$selectionRun && !$activeSmartCollection && !$activeFolder && !$activeCollection && !$activeDetectedClass && !$minSizeFilter}
                    <RecentItems {loadRecent} {openToday} />
                {/if}
                <Grid />
            </div>
        {:else if $viewMode === 'compare'}
            <Compare />
        {:else if $viewMode === 'loupe'}
            <Loupe />
        {:else if $viewMode === 'embeddings'}
            <EmbeddingExplorer />
        {:else if $tabRegistry.find(t => t.id === $viewMode && t.source === 'plugin')}
            <div class="plugin-view">
                <PluginViewHost pluginId={$viewMode} />
            </div>
        {:else if $viewMode === 'export'}
            <ExportWorkspace />
        {:else if $viewMode === 'lineage'}
            <LineageView />
        {:else if $viewMode === 'canvas'}
            <Canvas />
        {:else if $viewMode === 'tinder'}
            <Tinder />
        {:else}
            <div class="placeholder">
                <span class="placeholder-label">{$viewMode}</span>
                <span class="placeholder-text">Coming soon</span>
            </div>
        {/if}
        <div class="agent-dock-area">
            <AgentProposalDock
                proposals={agentProposals}
                presets={agentSelectionPresets}
                selectedCount={$selectedIds.size}
                pinned={$agentPanelPinned}
                visible={$agentPanelVisible}
                busy={agentChatBusy}
                lastMessage={lastAgentMessage}
                lastInstruction={lastAgentInstruction}
                streamEvents={agentStreamEvents}
                visualLevel={$agentVisualLevel}
                activePresetId={$activeAgentSelectionPresetId}
                activeProposalId={$activeAgentProposalId}
                candidateCount={agentCandidateCount}
                currentViewContext={agentProposalViewContext}
                visibleImages={$images}
                onreviewproposal={handleReviewAgentProposal}
                ondismissproposal={handleDismissAgentProposal}
                oncreateproposal={handleCreateAgentProposal}
                onupdatepreset={handleUpdateAgentPreset}
                onselectpreset={(presetId) => activeAgentSelectionPresetId.set(presetId)}
                onselectproposal={(proposalId) => activeAgentProposalId.set(proposalId)}
                onvisuallevelcycle={cycleAgentVisualLevel}
                oncancelturn={handleCancelAgentTurn}
                onclose={handleCloseAgentPanel}
            />
        </div>
        {#if !$zenMode}
            <StatusBar agentBusy={agentChatBusy} />
        {/if}

        <Toast />

        {#if dragOver}
            <div class="drop-overlay">
                <div class="drop-label">Drop to browse in place</div>
            </div>
        {/if}
    </div>

    <JobProgressPanel />
    <GenerationResultsStrip />
    <CommandPalette />
    <KeyboardShortcuts />
    <ExportFolderDialog />
    <ContactSheetDialog />
    <GroupRankingDialog />
    <UndoHistoryPanel />

    {#if $settingsOpen}
        <McpSettings onclose={() => settingsOpen.set(false)} />
    {/if}

    {#if $aboutOpen}
        <AboutDialog onclose={() => aboutOpen.set(false)} />
    {/if}

    {#if $agentSkillsOpen}
        <AgentSkillsDialog onclose={() => agentSkillsOpen.set(false)} />
    {/if}

    {#if $applePhotosCatalogOpen}
        <ApplePhotosCatalogDialog onclose={() => applePhotosCatalogOpen.set(false)} />
    {/if}

    <TrashConfirmDialog
        visible={trashConfirmVisible}
        fileName={trashConfirmFileName}
        onconfirm={handleTrashConfirm}
        oncancel={cancelTrashConfirmation}
    />

    <ActionProposalReviewDialog
        proposal={reviewProposal}
        visible={reviewProposal !== null}
        currentViewContext={agentProposalViewContext}
        visibleImages={$images}
        onapplyproposal={handleApplyAgentProposal}
        oncancelreview={() => reviewProposalId = null}
    />

    <TextInputDialog />
    <ConfirmDialog />
    <CollectionTargetDialog />
    <SelectionStartDialog />
    <SelectionFinishDialog />
    <SelectionResumeDialog />
{/if}

<style>
    .app-shell {
        display: grid;
        grid-template-areas:
            "tabbar tabbar"
            "sidebar main"
            "statusbar statusbar";
        grid-template-rows: var(--macos-titlebar-safe-area) 1fr 32px;
        grid-template-columns: 220px 1fr;
        height: 100vh;
        width: 100vw;
        background: var(--bg);
    }
    .app-shell.no-sidebar {
        grid-template-areas:
            "tabbar"
            "main"
            "statusbar";
        grid-template-columns: 1fr;
    }
    .app-shell.agent-pinned {
        grid-template-areas:
            "tabbar tabbar tabbar"
            "sidebar main agent"
            "statusbar statusbar statusbar";
        grid-template-columns: 220px minmax(0, 1fr) 360px;
    }
    .app-shell.no-sidebar.agent-pinned {
        grid-template-areas:
            "tabbar tabbar"
            "main agent"
            "statusbar statusbar";
        grid-template-columns: minmax(0, 1fr) 360px;
    }
    .app-shell.zen {
        grid-template-areas: "main";
        grid-template-rows: 1fr;
        grid-template-columns: 1fr;
        padding-top: var(--macos-titlebar-safe-area);
    }
    .app-shell.selection-active {
        grid-template-areas:
            "tabbar tabbar"
            "selection selection"
            "sidebar main"
            "statusbar statusbar";
        grid-template-rows: var(--macos-titlebar-safe-area) auto minmax(0, 1fr) 32px;
    }
    .app-shell.selection-active.no-sidebar {
        grid-template-areas: "tabbar" "selection" "main" "statusbar";
    }
    .app-shell.selection-active.agent-pinned {
        grid-template-areas:
            "tabbar tabbar tabbar"
            "selection selection selection"
            "sidebar main agent"
            "statusbar statusbar statusbar";
    }
    .app-shell.selection-active.no-sidebar.agent-pinned {
        grid-template-areas:
            "tabbar tabbar"
            "selection selection"
            "main agent"
            "statusbar statusbar";
    }
    .app-shell.selection-active.zen {
        grid-template-areas: "selection" "main";
        grid-template-rows: auto minmax(0, 1fr);
    }
    .placeholder {
        grid-area: main;
        display: flex;
        flex-direction: column;
        align-items: center;
        justify-content: center;
        gap: 8px;
        color: var(--text-secondary);
    }
    .placeholder-label {
        text-transform: uppercase;
        font-size: 14px;
        color: var(--text-secondary);
        font-weight: 700;
    }
    .placeholder-text {
        font-size: 12px;
        opacity: 0.5;
    }
    .plugin-view {
        grid-area: main;
        overflow-y: auto;
        background: var(--bg);
    }
    .agent-dock-area {
        display: contents;
    }
    .app-shell.agent-pinned .agent-dock-area {
        display: block;
        grid-area: agent;
        min-width: 0;
        overflow: hidden;
    }
    .app-shell.agent-pinned .agent-dock-area :global(.agent-dock) {
        height: 100%;
        min-width: 0;
    }
    .drop-overlay {
        position: fixed;
        inset: 0;
        background: color-mix(in srgb, var(--bg) 72%, transparent);
        border: 3px solid var(--blue);
        display: flex;
        align-items: center;
        justify-content: center;
        z-index: var(--z-drag-overlay);
        pointer-events: none;
    }
    .drop-label {
        font-size: 18px;
        font-weight: 700;
        color: var(--blue);
        text-transform: uppercase;
        letter-spacing: 0;
    }
    .main-with-commandbar {
        grid-area: main;
        display: flex;
        flex-direction: column;
        overflow: hidden;
    }
    .main-with-commandbar :global(.grid-container) {
        grid-area: unset;
        flex: 1;
        min-height: 0;
    }
    .main-with-commandbar:has(:global(.recent)) .command-bar-area:has(:global(.search-hint)){
        position:absolute;right:16px;top:10px;width:clamp(210px,26%,320px);padding:0;z-index:2
    }
    .main-with-commandbar{position:relative}
    .main-with-commandbar :global(.recent .top){min-height:56px;border-bottom:1px solid var(--border)}
    .command-bar-area {
        padding: 10px 16px;
        flex-shrink: 0;
    }
</style>

<CaptureOneImport />
