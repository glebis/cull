import { writable, derived, get, type Writable } from 'svelte/store';
import type { ClipboardMonitorStatus, ImageWithFile, SelectionRun, SmartCollection, Session, Canvas } from './api';

export type ViewMode = 'grid' | 'compare' | 'loupe' | 'canvas' | 'lineage' | 'embeddings' | 'publish' | 'export' | 'tinder';

export const images = writable<ImageWithFile[]>([]);

export interface SelectionStore extends Writable<Set<string>> {
    undo(): boolean;
    redo(): boolean;
    reset(ids?: Set<string>): void;
    clearHistory(): void;
}

function cloneSelection(ids: Set<string>): Set<string> {
    return new Set(ids);
}

function selectionsEqual(a: Set<string>, b: Set<string>): boolean {
    if (a.size !== b.size) return false;
    for (const id of a) {
        if (!b.has(id)) return false;
    }
    return true;
}

function createSelectionStore(historyLimit = 100): SelectionStore {
    const store = writable<Set<string>>(new Set());
    let current = new Set<string>();
    let undoStack: Set<string>[] = [];
    let redoStack: Set<string>[] = [];

    function publish(nextIds: Set<string>, recordHistory: boolean) {
        const next = cloneSelection(nextIds);
        if (selectionsEqual(current, next)) return;

        if (recordHistory) {
            undoStack.push(cloneSelection(current));
            if (undoStack.length > historyLimit) undoStack = undoStack.slice(-historyLimit);
            redoStack = [];
        }

        current = next;
        store.set(current);
    }

    return {
        subscribe: store.subscribe,
        set(ids: Set<string>) {
            publish(ids, true);
        },
        update(updater: (ids: Set<string>) => Set<string>) {
            publish(updater(cloneSelection(current)), true);
        },
        undo() {
            const previous = undoStack.pop();
            if (!previous) return false;
            redoStack.push(cloneSelection(current));
            current = cloneSelection(previous);
            store.set(current);
            return true;
        },
        redo() {
            const next = redoStack.pop();
            if (!next) return false;
            undoStack.push(cloneSelection(current));
            current = cloneSelection(next);
            store.set(current);
            return true;
        },
        reset(ids: Set<string> = new Set()) {
            undoStack = [];
            redoStack = [];
            current = cloneSelection(ids);
            store.set(current);
        },
        clearHistory() {
            undoStack = [];
            redoStack = [];
        },
    };
}

export const selectedIds = createSelectionStore();
export const selectionAnchorIndex = writable<number | null>(null);
export const focusedImageOverride = writable<ImageWithFile | null>(null);

function createFocusedIndexStore() {
    const store = writable<number>(0);

    return {
        subscribe: store.subscribe,
        set(index: number) {
            focusedImageOverride.set(null);
            store.set(index);
        },
        update(updater: (index: number) => number) {
            focusedImageOverride.set(null);
            store.update(updater);
        },
    };
}

export const focusedIndex = createFocusedIndexStore();
export const totalCount = writable<number>(0);
export const viewMode = writable<ViewMode>('grid');
export const gridScrollTop = writable<number>(0);

export interface ImageLoadState {
    loading: boolean;
    loadingMore: boolean;
    hasMore: boolean;
    /** Message of the last failed load; null when the last load succeeded. */
    error: string | null;
    /** True once at least one load has completed successfully. */
    loaded: boolean;
}

export const imageLoadState = writable<ImageLoadState>({
    loading: false,
    loadingMore: false,
    hasMore: false,
    error: null,
    loaded: false,
});

// Navigation history stack
export const viewHistory = writable<{ mode: ViewMode; focusedIndex: number; anchorId?: string }[]>([]);

export function navigateTo(mode: ViewMode) {
    const currentMode = get(viewMode);
    if (currentMode === mode) return;
    const index = get(focusedIndex);
    const anchorId = currentMode === 'lineage' ? get(images)[index]?.image.id : undefined;
    viewHistory.update(h => [...h, { mode: currentMode, focusedIndex: index, anchorId }]);
    if (mode === 'loupe') resetLoupeTransform();
    viewMode.set(mode);
}

export function openImageInLoupe(image: ImageWithFile) {
    const index = get(images).findIndex(item => item.image.id === image.image.id);
    if (index >= 0) {
        focusedIndex.set(index);
    } else {
        focusedImageOverride.set(image);
    }

    if (get(viewMode) === 'loupe') {
        resetLoupeTransform();
    } else {
        navigateTo('loupe');
    }
}

export function navigateBack(): boolean {
    const history = get(viewHistory);
    if (history.length === 0) return false;
    const prev = history[history.length - 1];
    viewHistory.update(h => h.slice(0, -1));
    viewMode.set(prev.mode);
    if (prev.anchorId) {
        const items = get(images);
        const anchor = items.findIndex(item => item.image.id === prev.anchorId);
        focusedIndex.set(anchor >= 0 ? anchor : Math.min(prev.focusedIndex, Math.max(0, items.length - 1)));
    } else {
        focusedIndex.set(prev.focusedIndex);
    }
    return true;
}

// Window identity
export const windowName = writable<string>('Cull');
export const windowLabel = writable<string>('main');

export const thumbnailSize = writable<number>(160);

export const selectedCount = derived(selectedIds, ($ids) => $ids.size);
export const statusHint = writable<string | null>(null);

export const sidebarVisible = writable<boolean>(true);
export const staticPublishingEnabled = writable<boolean>(false);
export const clientToolsEnabled = writable<boolean>(false);
export const voiceDictationEnabled = writable<boolean>(false);
export const pluginsEnabled = writable<boolean>(false);
/** Ids of plugins that loaded and activated this session (set by the plugin
 * loader). Drives plugin-presence gates like the publish surface. */
export const activePluginIds = writable<ReadonlySet<string>>(new Set());
export const showLoupeHistogram = writable<boolean>(false);

export type AgentVisualLevel = 'text' | 'tiny' | 'preview' | 'full';

export const agentPanelPinned = writable<boolean>(false);
export const agentPanelVisible = writable<boolean>(false);
export const activeAgentProposalId = writable<string | null>(null);
export const activeAgentSelectionPresetId = writable<string | null>('selpreset_portfolio');
export const agentVisualLevel = writable<AgentVisualLevel>('tiny');

const AGENT_VISUAL_LEVELS: AgentVisualLevel[] = ['tiny', 'preview', 'full', 'text'];

export function cycleAgentVisualLevel() {
    agentVisualLevel.update(current => {
        const index = AGENT_VISUAL_LEVELS.indexOf(current);
        return AGENT_VISUAL_LEVELS[(index + 1) % AGENT_VISUAL_LEVELS.length];
    });
}

export const GRID_PRESETS = [
    { name: 'pixels', size: 4, gap: 0 },
    { name: 'overview', size: 12, gap: 0 },
    { name: 'contact', size: 32, gap: 1 },
    { name: 'compact', size: 80, gap: 2 },
    { name: 'normal', size: 160, gap: 4 },
    { name: 'large', size: 320, gap: 8 },
    { name: 'detail', size: 640, gap: 12 },
];

export const gridPreset = writable<number>(4);
export const gridGap = writable<number>(4);

export function setGridThumbnailSize(size: number) {
    let closest = 0;
    let distance = Number.POSITIVE_INFINITY;
    for (let i = 0; i < GRID_PRESETS.length; i += 1) {
        const nextDistance = Math.abs(GRID_PRESETS[i].size - size);
        if (nextDistance < distance) {
            closest = i;
            distance = nextDistance;
        }
    }
    thumbnailSize.set(size);
    gridPreset.set(closest);
    gridGap.set(GRID_PRESETS[closest]?.gap ?? 0);
}

export const zenMode = writable<boolean>(false);
export const showRejected = writable<boolean>(false);

export const compareImages = writable<ImageWithFile[]>([]);
export const compareIndex = writable<number>(0);
export const compareActiveSide = writable<0 | 1>(0);
export const compareImageOnly = writable<boolean>(false);
export const exportImageOnly = writable<boolean>(false);
export const loupeScale = writable<number>(1);
export const loupePanX = writable<number>(0);
export const loupePanY = writable<number>(0);
export const canvasZoom = writable<number>(1);

export interface CanvasZoomRequest {
    id: number;
    zoom: number;
}

let canvasZoomRequestId = 0;
export const canvasZoomRequest = writable<CanvasZoomRequest | null>(null);

export function requestCanvasZoom(zoom: number) {
    canvasZoomRequest.set({
        id: ++canvasZoomRequestId,
        zoom,
    });
}
export type LoupeZoomRequestMode = 'actual-size' | 'fit-in' | 'natural-scale' | 'zoom-in' | 'zoom-out';
export interface LoupeZoomRequest {
    id: number;
    mode: LoupeZoomRequestMode;
    scale?: number;
}

let loupeZoomRequestId = 0;
export const loupeZoomRequest = writable<LoupeZoomRequest | null>(null);

export function resetLoupeTransform() {
    loupeScale.set(1);
    loupePanX.set(0);
    loupePanY.set(0);
}

export function requestLoupeActualSize() {
    if (get(viewMode) !== 'loupe') return;
    loupeZoomRequest.set({ id: ++loupeZoomRequestId, mode: 'actual-size' });
}

export function requestLoupeFitIn() {
    resetLoupeTransform();
    if (get(viewMode) !== 'loupe') return;
    loupeZoomRequest.set({ id: ++loupeZoomRequestId, mode: 'fit-in' });
}

export function requestLoupeNaturalScale(scale: number) {
    if (get(viewMode) !== 'loupe') return;
    loupeZoomRequest.set({ id: ++loupeZoomRequestId, mode: 'natural-scale', scale });
}

export function requestLoupeZoomIn() {
    if (get(viewMode) !== 'loupe') return;
    loupeZoomRequest.set({ id: ++loupeZoomRequestId, mode: 'zoom-in' });
}

export function requestLoupeZoomOut() {
    if (get(viewMode) !== 'loupe') return;
    loupeZoomRequest.set({ id: ++loupeZoomRequestId, mode: 'zoom-out' });
}

export const folders = writable<[string, number][]>([]);
export const activeFolder = writable<string | null>(null);
export interface ReferencedFolderScope {
    source_id: string;
    source_name: string;
    relative_path: string;
    recursive: boolean;
}
export const activeReferencedFolder = writable<ReferencedFolderScope | null>(null);
export const minSizeFilter = writable<number>(0);
export const showMissing = writable<boolean>(false);
export const activeDetectedClass = writable<string | null>(null);
// Detected object classes with image counts, populated by the AI panel. Exposed
// globally so the command palette can offer them as navigation destinations.
export const detectedClasses = writable<[string, number][]>([]);

// Custom dialogs
export interface TextInputDialogOptions {
    title: string;
    label?: string;
    description?: string;
    initialValue?: string;
    placeholder?: string;
    confirmLabel?: string;
    cancelLabel?: string;
}

export interface TextInputDialogRequest extends TextInputDialogOptions {
    id: number;
    resolve: (value: string | null) => void;
}

export type CollectionTargetDialogResult =
    | { type: 'existing'; collectionId: string }
    | { type: 'new'; name: string };

export interface CollectionTargetDialogOptions {
    title: string;
    description?: string;
    collections: [string, string, number][];
    initialName?: string;
    confirmLabel?: string;
    cancelLabel?: string;
}

export interface CollectionTargetDialogRequest extends CollectionTargetDialogOptions {
    id: number;
    resolve: (value: CollectionTargetDialogResult | null) => void;
}

export const textInputDialog = writable<TextInputDialogRequest | null>(null);
export const collectionTargetDialog = writable<CollectionTargetDialogRequest | null>(null);

let textInputDialogId = 0;
let collectionTargetDialogId = 0;

function cancelActiveCollectionTargetDialog() {
    const active = get(collectionTargetDialog);
    if (!active) return;
    collectionTargetDialog.set(null);
    active.resolve(null);
}

function cancelActiveTextInputDialog() {
    const active = get(textInputDialog);
    if (!active) return;
    textInputDialog.set(null);
    active.resolve(null);
}

export function requestTextInput(options: TextInputDialogOptions): Promise<string | null> {
    cancelActiveCollectionTargetDialog();
    cancelActiveTextInputDialog();
    cancelActiveConfirmDialog();
    return new Promise(resolve => {
        textInputDialog.set({
            id: ++textInputDialogId,
            ...options,
            resolve,
        });
    });
}

export function resolveTextInputDialog(value: string | null) {
    const active = get(textInputDialog);
    if (!active) return;
    textInputDialog.set(null);
    active.resolve(value);
}

export function requestCollectionTarget(options: CollectionTargetDialogOptions): Promise<CollectionTargetDialogResult | null> {
    cancelActiveTextInputDialog();
    cancelActiveCollectionTargetDialog();
    cancelActiveConfirmDialog();
    return new Promise(resolve => {
        collectionTargetDialog.set({
            id: ++collectionTargetDialogId,
            ...options,
            collections: options.collections.map(([id, name, count]) => [id, name, count]),
            resolve,
        });
    });
}

export function resolveCollectionTargetDialog(value: CollectionTargetDialogResult | null) {
    const active = get(collectionTargetDialog);
    if (!active) return;
    collectionTargetDialog.set(null);
    active.resolve(value);
}

export interface ConfirmDialogOptions {
    title: string;
    description?: string;
    confirmLabel?: string;
    cancelLabel?: string;
    /** Styles the confirm button as destructive (red). */
    danger?: boolean;
}

export interface ConfirmDialogRequest extends ConfirmDialogOptions {
    id: number;
    resolve: (value: boolean) => void;
}

export const confirmDialog = writable<ConfirmDialogRequest | null>(null);

let confirmDialogId = 0;

function cancelActiveConfirmDialog() {
    const active = get(confirmDialog);
    if (!active) return;
    confirmDialog.set(null);
    active.resolve(false);
}

export function requestConfirm(options: ConfirmDialogOptions): Promise<boolean> {
    cancelActiveTextInputDialog();
    cancelActiveCollectionTargetDialog();
    cancelActiveConfirmDialog();
    return new Promise(resolve => {
        confirmDialog.set({
            id: ++confirmDialogId,
            ...options,
            resolve,
        });
    });
}

export function resolveConfirmDialog(value: boolean) {
    const active = get(confirmDialog);
    if (!active) return;
    confirmDialog.set(null);
    active.resolve(value);
}

// Collections
export const collections = writable<[string, string, number][]>([]); // [id, name, count]
export const activeCollection = writable<string | null>(null);
/** Legacy Collect Mode state. User-facing Collect Mode was replaced by
 *  Selection Mode; the stores remain exported only for compatibility with
 *  older imports and are never set by current UI. */
export const collectMode = writable<boolean>(false);
export const collectModeTarget = writable<string | null>(null); // collection id being collected into

// Selection Mode — building a shortlist from an explicit source. The database
// is canonical; `shortlistIds` is the immediate marker cache so tiles update
// before a persistence round-trip completes.
export const selectionRun = writable<SelectionRun | null>(null);
export const selectionScope = writable<'source' | 'shortlist'>('source');
export const shortlistIds = writable<Set<string>>(new Set());
/** Plain text search constrained to the stable captured source. Null when the
 *  Source view is unfiltered. */
export const selectionSourceSearch = writable<string | null>(null);
/** Total backend-resolved items for the current Selection Mode scope page
 *  query (not inferred from the visible page). */
export const selectionScopeTotal = writable<number | null>(null);
/** True while the grid shows a transient similarity result list. That view
 *  cannot be captured as a Selection source, so Start Selection is disabled
 *  with an explanation while it is active. */
export const similarityViewActive = writable<boolean>(false);
export const clipboardMonitorStatus = writable<ClipboardMonitorStatus | null>(null);

// Smart Collections
export const smartCollections = writable<SmartCollection[]>([]);
export const activeSmartCollection = writable<SmartCollection | null>(null);

// Import batch filter (transient — shows only batch images after import)
export const importBatchFilter = writable<string | null>(null);
export const importBatchImageIds = writable<string[]>([]);

// Pinned (active) collection — new imports auto-append here
export const pinnedCollection = writable<string | null>(null);
// Sidebar collection pins, ordered by the time they were pinned.
export const pinnedCollections = writable<string[]>([]);

// Folder-tree rows the user has expanded, keyed by full folder path. Persisted,
// so a deep working branch survives a relaunch.
export const expandedFolders = writable<Set<string>>(new Set());
// Sidebar sections the user has collapsed, keyed by section id. Collapsed (not
// expanded) is the stored state so a section added later defaults to open.
export const sidebarSectionsCollapsed = writable<Set<string>>(new Set());
// Free-text filter narrowing folders, collections and smart collections in the
// sidebar. Transient by design — a stale filter on launch reads as data loss.
export const sidebarFilter = writable<string>('');

// Hide sidebar rows with zero images (folders with empty subtrees, empty
// collections). Persisted: it's a density preference, not a query.
export const sidebarHideEmpty = writable<boolean>(false);

// imageview-1i2k.2: Enter in the sidebar scope filter hands the query to the
// CommandBar (grid search). A store, not an event, because the CommandBar is
// only mounted in grid view — the query must survive the view switch.
// Transient: consumed (set back to null) by the CommandBar on receipt.
export const pendingGridSearch = writable<string | null>(null);

// Recently used scopes (folders / collections / smart collections), newest
// first. Persisted: "what was I just working on" must survive a relaunch.
// Entries are pruned against live lists when browse counts refresh.
export const recentScopes = writable<import('./sidebar-utils').RecentScope[]>([]);

// Lineage tab layout preference
export type LineageLayout = 'timeline' | 'comparison';
export const lineageLayout = writable<LineageLayout>('timeline');
export const lineageImageScale = writable<number>(1);

// Detection overlay state
export type NsfwMode = 'blur' | 'hide' | 'show';
export const showDetectionBoxes = writable<boolean>(false);
export const showDetectionInspector = writable<boolean>(false);
export const nsfwMode = writable<NsfwMode>('blur');

// Toast notifications
export interface ToastAction {
    label: string;
    onclick: () => void;
}

export interface Toast {
    id: number;
    message: string;
    detail?: string;
    type: 'info' | 'success' | 'warning' | 'error';
    duration: number;
    actions?: ToastAction[];
}
export const toasts = writable<Toast[]>([]);
let toastId = 0;
export function showToast(message: string, opts?: { detail?: string; type?: Toast['type']; duration?: number; actions?: ToastAction[] }) {
    const id = ++toastId;
    const toast: Toast = {
        id,
        message,
        detail: opts?.detail,
        type: opts?.type ?? 'info',
        duration: opts?.duration ?? 7000,
        actions: opts?.actions,
    };
    toasts.update(t => [...t, toast]);
    setTimeout(() => {
        toasts.update(t => t.filter(x => x.id !== id));
    }, toast.duration);
}

// Embedding view state (persists across tab switches)
export type EmbeddingInteractionMode = 'map' | 'stack' | 'review' | 'text';
export type EmbeddingZPreset = 'projection' | 'cluster' | 'source' | 'rating' | 'decision' | 'recency' | 'resolution';
export type EmbeddingSpacePreset = 'balanced' | 'compact' | 'gallery' | 'deep' | 'custom';
export type EmbeddingProvider = 'clip' | 'dinov2' | 'gemini' | 'cohere' | 'openai' | 'ollama';

export interface EmbeddingViewState {
    panX: number;
    panY: number;
    scale: number;
    selectedPointId: string | null;
    highlightedCluster: number | null;
    provider: EmbeddingProvider;
    projectionKey: string | null;
    hasUserView: boolean;
    interactionMode: EmbeddingInteractionMode;
    zPreset: EmbeddingZPreset;
    activeZLayerKey: string | null;
    focusActiveLayer: boolean;
    largePreviewOpen: boolean;
    textOutputOpen: boolean;
    canvasLabelsOpen: boolean;
    spacePreset: EmbeddingSpacePreset;
    spaceSpacing: number;
    spaceDepth: number;
    spaceScale: number;
    spacePerspective: number;
}

export const embeddingViewState = writable<EmbeddingViewState>({
    panX: 0,
    panY: 0,
    scale: 1,
    selectedPointId: null,
    highlightedCluster: null,
    provider: 'clip',
    projectionKey: null,
    hasUserView: false,
    interactionMode: 'map',
    zPreset: 'cluster',
    activeZLayerKey: null,
    focusActiveLayer: false,
    largePreviewOpen: true,
    textOutputOpen: false,
    canvasLabelsOpen: false,
    spacePreset: 'balanced',
    spaceSpacing: 1,
    spaceDepth: 0.35,
    spaceScale: 1,
    spacePerspective: 0.3,
});

// Sessions
export const sessions = writable<Session[]>([]);
export const activeSession = writable<Session | null>(null);
export const sessionCanvases = writable<Canvas[]>([]);
export const activeCanvas = writable<Canvas | null>(null);

// Settings panel
export const settingsOpen = writable<boolean>(false);
// File-browser preference. The backend is authoritative for filtering; this
// store keeps Settings and the mounted-device browser in sync.
export const showHiddenFiles = writable<boolean>(false);
export const aboutOpen = writable<boolean>(false);
export const agentSkillsOpen = writable<boolean>(false);
// Read-only Apple Photos metadata catalog; macOS exposes the native File menu action.
export const applePhotosCatalogOpen = writable<boolean>(false);
export const searchOpen = writable<boolean>(false);
export type CommandPaletteMode = 'all' | 'commands';
export const commandPaletteOpen = writable<boolean>(false);
export const commandPaletteMode = writable<CommandPaletteMode>('all');
// Searchable keyboard-shortcuts reference / customization panel.
export const shortcutsOpen = writable<boolean>(false);
// Undo history side panel (read-only action history).
export const undoHistoryOpen = writable<boolean>(false);
// Collection/scope export-to-folder dialog.
export const exportFolderOpen = writable<boolean>(false);
// Optional explicit smart-collection target for the sidebar's Export Results action.
export const exportFolderSmartCollection = writable<SmartCollection | null>(null);
// Contact sheet export dialog.
export const contactSheetOpen = writable<boolean>(false);
// Best-of-group ranking dialog.
export const groupRankingOpen = writable<boolean>(false);
// Selection Mode dialogs.
export const selectionStartOpen = writable<boolean>(false);
export const selectionFinishOpen = writable<boolean>(false);
export const selectionResumeOpen = writable<boolean>(false);

export const focusedImage = derived(
    [images, focusedIndex, focusedImageOverride],
    ([$images, $idx, $override]) => $override ?? $images[$idx] ?? null
);
