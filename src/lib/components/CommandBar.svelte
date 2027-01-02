<script module lang="ts">
    import type { SmartCollection, FilterNode as SearchFilter } from '$lib/api';
    import type { ReferencedFolderScope } from '$lib/stores';
    type ScopeSnapshot = {
        smart: SmartCollection | null;
        folder: string | null;
        collection: string | null;
        detected: string | null;
        referenced: ReferencedFolderScope | null;
        batch: string | null;
    };
    // Grid's toolbar unmounts while reviewing in Loupe. Preserve only an
    // owned, currently applied search; never carry a draft into another scope.
    let suspendedSearch: {
        before: ScopeSnapshot;
        id: string;
        filter: string;
        query: string;
        count: number;
        parsed: SearchFilter;
        savedId: string | null;
    } | null = null;
</script>
<script lang="ts">
    import { imageCountLabel } from '$lib/library-view-state';
    import { parseNlQuery, countSmartCollection, createSmartCollection, listSmartCollections, startDictation, stopDictation } from '$lib/api';
    import { listen } from '@tauri-apps/api/event';
    import { smartCollections, activeSmartCollection, activeFolder, activeCollection, activeDetectedClass, activeReferencedFolder, importBatchFilter, searchOpen, voiceDictationEnabled, showRejected, pendingGridSearch, selectionRun, selectionScopeTotal, selectionSourceSearch } from '$lib/stores';
    import type { FilterNode } from '$lib/api';
    import { buildSearchPresetLists, type SearchPreset, type SearchPresetKind } from '$lib/search-presets';
    import RuleBuilder from './RuleBuilder.svelte';
    import { onMount, onDestroy, tick, untrack } from 'svelte';
    import { loadImagesForCurrentScope } from '$lib/image-loading';
    import { setSelectionSourceSearch } from '$lib/selection-mode';

    let query = $state('');
    let parsedFilter: FilterNode | null = $state(null);
    let matchCount = $state(0);
    let showRules = $state(false);
    let applied = $state(false);
    let isCollapsed = $state(false);
    let isDirtyFromManualEdit = $state(false);
    let isApplying = $state(false);
    let isListening = $state(false);
    let voiceStarting = $state(false);
    let voiceRequestId = 0;
    let voiceSession: number | null = null;
    let voiceFinal = false;
    let error = $state('');
    let presetError = $state(false);
    let pending = $state(false);
    let appliedQuery = $state('');
    let appliedFilter: FilterNode | null = $state(null);
    let lastSavedId: string | null = null;
    let isSaving = $state(false);
    let hintEl: HTMLButtonElement | undefined = $state();
    let selectionActive = $derived($selectionRun?.status === 'active');
    let previousScope: ScopeSnapshot | null = null;
    let ownedScopeId: string | null = null;
    let ownedScopeFilter: string | null = null;
    let disposed = false;

    function captureScope(): ScopeSnapshot {
        return {
            smart: $activeSmartCollection, folder: $activeFolder,
            collection: $activeCollection, detected: $activeDetectedClass,
            referenced: $activeReferencedFolder, batch: $importBatchFilter,
        };
    }

    function ownsScope() {
        return !!ownedScopeId && $activeSmartCollection?.id === ownedScopeId
            && $activeSmartCollection.filter_json === ownedScopeFilter
            && !$activeCollection && !$activeFolder && !$activeDetectedClass
            && !$activeReferencedFolder && !$importBatchFilter;
    }

    function setScope(scope: ScopeSnapshot) {
        $activeSmartCollection = scope.smart;
        $activeFolder = scope.folder;
        $activeCollection = scope.collection;
        $activeDetectedClass = scope.detected;
        $activeReferencedFolder = scope.referenced;
        $importBatchFilter = scope.batch;
    }

    async function restoreScope() {
        const restore = previousScope && ownsScope() ? previousScope : null;
        previousScope = null;
        ownedScopeId = ownedScopeFilter = null;
        if (selectionActive) await setSelectionSourceSearch(null);
        else if (restore) {
            setScope(restore);
            await loadImagesForCurrentScope({ force: true, throwOnError: true });
        }
    }

    function rememberScope() {
        if (!previousScope || !ownsScope()) previousScope = captureScope();
    }

    function errorText(e: unknown) {
        return e instanceof Error ? e.message : String(e);
    }
    let applyRequestId = 0;
    let searchPresetRequestId = 0;
    let dictationLocale = $state('en-US');

    let saving = $state(false);
    let collectionName = $state('');
    let savedMessage = $state('');
    let savedTimeout: ReturnType<typeof setTimeout> | null = null;
    let savedSearchPresets: SearchPreset[] = $state([]);
    let autoSearchPresets: SearchPreset[] = $state([]);
    let isLoadingSearchPresets = $state(false);
    let activeAppliedPresetKind: SearchPresetKind | null = $state(null);

    let unlisteners: Array<() => void> = [];

    let inputEl: HTMLInputElement | undefined = $state();
    let nameInputEl: HTMLInputElement | undefined = $state();
    let barEl: HTMLDivElement | undefined = $state();

    let applyDebounceTimer: ReturnType<typeof setTimeout> | null = null;

    async function loadSearchPresets() {
        const reqId = ++searchPresetRequestId;
        const rejected = $showRejected;
        isLoadingSearchPresets = true;
        presetError = false;
        try {
            const updated = await listSmartCollections(rejected);
            const lists = await buildSearchPresetLists(updated, (filterJson) => countSmartCollection(filterJson, rejected));
            if (disposed || reqId !== searchPresetRequestId) return;
            $smartCollections = updated;
            savedSearchPresets = lists.saved;
            autoSearchPresets = lists.auto;
        } catch (e) {
            if (reqId === searchPresetRequestId) presetError = true;
            console.error('Failed to load search presets:', e);
        } finally {
            if (reqId === searchPresetRequestId) isLoadingSearchPresets = false;
        }
    }

    function activateAdHocFilter(filterJson: string, count: number, savedId: string | null = null) {
        const saved = savedId && $smartCollections.find(sc => sc.id === savedId);
        const scope = saved ? { ...saved, image_count: count } : {
            id: '__adhoc__',
            name: query.trim() || 'Search',
            description: null,
            collection_type: 'smart' as const,
            filter_json: filterJson,
            nl_query: query.trim() || null,
            is_preset: false,
            sort_order: 0,
            created_at: new Date().toISOString(),
            image_count: count,
        };
        rememberScope();
        setScope({ smart: scope, folder: null, collection: null, detected: null, referenced: null, batch: null });
        ownedScopeId = scope.id;
        ownedScopeFilter = scope.filter_json;
    }

    async function applyFilter(filterJson: string, reqId: number, savedId: string | null = null) {
        const q = query.trim();
        if (selectionActive) {
            await setSelectionSourceSearch(q);
            if (reqId === applyRequestId) {
                matchCount = $selectionScopeTotal ?? 0;
                appliedQuery = q;
                applied = true;
                pending = false;
            }
            return;
        }
        const previous = captureScope();
        const previousOwnedId = ownedScopeId;
        const previousOwnedFilter = ownedScopeFilter;
        // Count before changing the displayed scope. Failed parsing/counting
        // leaves the previous image set intact.
        const rejected = $showRejected;
        const count = await countSmartCollection(filterJson, rejected);
        if (reqId !== applyRequestId || disposed || selectionActive) return;
        if (rejected !== $showRejected) return handleApply();
        const current = captureScope();
        if (current.smart?.id !== previous.smart?.id || current.smart?.filter_json !== previous.smart?.filter_json
            || current.folder !== previous.folder || current.collection !== previous.collection
            || current.detected !== previous.detected || current.referenced !== previous.referenced || current.batch !== previous.batch) {
            pending = applied;
            return;
        }
        activateAdHocFilter(filterJson, count, savedId);
        try {
            await loadImagesForCurrentScope({ force: true, throwOnError: true });
        } catch (e) {
            if (reqId === applyRequestId && ownsScope()) {
                setScope(previous);
                ownedScopeId = previousOwnedId;
                ownedScopeFilter = previousOwnedFilter;
                if (!applied) {
                    previousScope = null;
                    ownedScopeId = ownedScopeFilter = null;
                }
                await loadImagesForCurrentScope({ force: true }).catch(() => {});
            }
            throw e;
        }
        if (reqId !== applyRequestId || disposed || !ownsScope()) return;
        matchCount = count;
        applied = true;
        pending = false;
        appliedQuery = q;
        appliedFilter = JSON.parse(filterJson);
    }

    // Open when searchOpen store becomes true
    $effect(() => {
        if ($searchOpen) {
            tick().then(() => inputEl?.focus());
        }
    });

    $effect(() => {
        if (saving) {
            tick().then(() => nameInputEl?.focus());
        }
    });

    // imageview-1i2k.2: Enter in the sidebar scope filter lands here. The
    // store (not an event) carries the query because this component only
    // mounts in grid view — the effect consumes and clears it.
    $effect(() => {
        const promoted = $pendingGridSearch;
        if (!promoted) return;
        pendingGridSearch.set(null);
        query = promoted;
        handleParse();
    });

    onMount(async () => {
        const resume = suspendedSearch;
        suspendedSearch = null;
        if ($searchOpen && resume && $activeSmartCollection?.id === resume.id
            && $activeSmartCollection.filter_json === resume.filter && !selectionActive) {
            previousScope = resume.before;
            ownedScopeId = resume.id;
            ownedScopeFilter = resume.filter;
            query = appliedQuery = resume.query;
            parsedFilter = appliedFilter = resume.parsed;
            matchCount = $activeSmartCollection.image_count ?? resume.count;
            applied = true;
            activeAppliedPresetKind = resume.savedId ? 'saved' : null;
            lastSavedId = resume.savedId;
        } else if ($searchOpen && selectionActive && $selectionSourceSearch) {
            query = appliedQuery = $selectionSourceSearch;
            applied = true;
            matchCount = $selectionScopeTotal ?? 0;
        }
        const grid = document.querySelector('.grid-container');
        if (grid) {
            const onScroll = () => {
                isCollapsed = grid.scrollTop > 50 && !barEl?.contains(document.activeElement) && applied && !pending && !saving && !isListening && !voiceStarting && !isApplying;
            };
            grid.addEventListener('scroll', onScroll, { passive: true });
            unlisteners.push(() => grid.removeEventListener('scroll', onScroll));
        }

        const register = (fn: () => void) => disposed ? fn() : unlisteners.push(fn);
        const unlistenResult = await listen<{ text: string; is_final: boolean; session?: number }>('dictation-result', (event) => {
            if (event.payload.session !== voiceSession || (!isListening && !voiceStarting)) return;
            invalidateQuery();
            query = event.payload.text;
            voiceFinal = event.payload.is_final;
        });
        register(unlistenResult);
        register(await listen('dictation-started', () => {
            if (!voiceStarting && !isListening) return;
            isListening = true;
            voiceStarting = false;
        }));
        register(await listen<{ message: string; session?: number }>('dictation-error', (event) => {
            if (event.payload.session !== voiceSession || (!isListening && !voiceStarting)) return;
            error = 'Voice input failed: ' + event.payload.message;
            void stopVoice();
        }));

        let recount = 0;
        const unlistenImagesChanged = await listen<'mcp-import' | null>('images:changed', ({payload}) => {
            void loadSearchPresets();
            const scope = $activeSmartCollection;
            if (payload !== 'mcp-import' || !scope?.filter_json || $selectionRun) return;
            const id = ++recount;
            const request = applyRequestId;
            const rejected = $showRejected;
            void countSmartCollection(scope.filter_json, rejected).then(count => {
                if (id === recount && request === applyRequestId && rejected === $showRejected
                    && scope === $activeSmartCollection && !$selectionRun) {
                    $activeSmartCollection = { ...scope, image_count: count };
                    if (applied && ownsScope()) matchCount = count;
                }
            }).catch(e => console.error('Failed to recount imported matches:', e));
        });
        register(unlistenImagesChanged);

        const onSessionEventsRefresh = () => loadSearchPresets();
        window.addEventListener('session-events-refresh', onSessionEventsRefresh);
        register(() => window.removeEventListener('session-events-refresh', onSessionEventsRefresh));

    });

    $effect(() => {
        const rejected = $showRejected;
        if (!$searchOpen) return;
        untrack(() => {
            void loadSearchPresets();
            if (!selectionActive && applied && ownsScope() && ownedScopeFilter) {
                const filter = ownedScopeFilter;
                const id = ownedScopeId;
                void countSmartCollection(filter, rejected).then(count => {
                    if ($showRejected === rejected && ownsScope() && ownedScopeId === id && ownedScopeFilter === filter) {
                        matchCount = count;
                        if ($activeSmartCollection) $activeSmartCollection = { ...$activeSmartCollection, image_count: count };
                    }
                }).catch(e => { error = 'Could not refresh results: ' + errorText(e); });
            }
        });
    });

    // A sidebar navigation supersedes our transient search; don't bring its
    // old scope back on close, or show an unrelated result count.
    $effect(() => {
        const current = $activeSmartCollection;
        const other = $activeFolder || $activeCollection || $activeDetectedClass || $activeReferencedFolder || $importBatchFilter;
        if (ownedScopeId && (other || current?.id !== ownedScopeId || current.filter_json !== ownedScopeFilter)) {
            untrack(() => {
                previousScope = null;
                ownedScopeId = ownedScopeFilter = null;
                resetDraft();
                $searchOpen = false;
            });
        }
    });

    $effect(() => {
        if (selectionActive && $selectionSourceSearch && applied) matchCount = $selectionScopeTotal ?? 0;
    });

    onDestroy(() => {
        if (!selectionActive && $searchOpen && ownsScope() && previousScope && ownedScopeId && ownedScopeFilter && appliedFilter) {
            suspendedSearch = {
                before: previousScope, id: ownedScopeId, filter: ownedScopeFilter,
                query: appliedQuery, count: matchCount, parsed: $state.snapshot(appliedFilter),
                savedId: ownedScopeId === '__adhoc__' ? null : ownedScopeId,
            };
        }
        disposed = true;
        cancelPendingSearch();
        if (isListening || voiceStarting) void stopVoice();
        unlisteners.forEach(fn => fn());
        if (savedTimeout) clearTimeout(savedTimeout);
        if (applyDebounceTimer) clearTimeout(applyDebounceTimer);
    });

    function generateName(q: string): string {
        if (isDirtyFromManualEdit && parsedFilter) {
            return chipSummary(parsedFilter);
        }
        return q.trim()
            .split(/\s+/)
            .map(w => w.charAt(0).toUpperCase() + w.slice(1))
            .join(' ')
            .replace(/\bMidjourney\b/i, 'MJ')
            .replace(/\bStable Diffusion\b/i, 'SD')
            .replace(/\bOr More\b/i, '+')
            .replace(/\bAnd Above\b/i, '+')
            .replace(/\bStars?\b/i, 'Stars');
    }

    // Produce a short human-readable summary from a FilterNode for dirty-edited names
    function chipSummary(node: FilterNode): string {
        if (node.type === 'group') {
            const parts = node.children.map(chipSummary).join(` ${node.op} `);
            return parts.length > 40 ? parts.slice(0, 37) + '…' : parts;
        }
        if (node.type === 'not') {
            return `NOT ${chipSummary(node.child)}`;
        }
        return `${node.field} ${node.op} ${node.value}`;
    }

    function cancelPendingSearch() {
        ++applyRequestId;
        if (applyDebounceTimer) clearTimeout(applyDebounceTimer);
        isApplying = false;
    }

    // A draft never silently clears the last successful result.
    function invalidateQuery() {
        cancelPendingSearch();
        parsedFilter = null;
        pending = applied;
        showRules = saving = isDirtyFromManualEdit = false;
        activeAppliedPresetKind = null;
        lastSavedId = null;
        error = '';
    }

    async function handleParse() {
        invalidateQuery();
        if (!query.trim()) {
            await handleClear();
            return;
        }
        const request = ++applyRequestId;
        isApplying = true;
        try {
            if (selectionActive) {
                await applyFilter('', request);
                return;
            }
            const filterJson = await parseNlQuery(query);
            if (request !== applyRequestId) return;
            parsedFilter = JSON.parse(filterJson);
            await applyFilter(filterJson, request);
        } catch (e) {
            if (request === applyRequestId) error = 'Search failed: ' + errorText(e);
        } finally {
            if (request === applyRequestId) isApplying = false;
        }
    }

    async function handleApply() {
        if (applyDebounceTimer) clearTimeout(applyDebounceTimer);
        if (!parsedFilter && !selectionActive) return;
        const reqId = ++applyRequestId;
        isApplying = true;
        error = '';
        try {
            await applyFilter(parsedFilter ? JSON.stringify(parsedFilter) : '', reqId, lastSavedId);
        } catch (e) {
            if (reqId === applyRequestId) error = 'Search failed: ' + errorText(e);
        } finally {
            if (reqId === applyRequestId) isApplying = false;
        }
    }

    function handleFilterChange(next: FilterNode) {
        parsedFilter = next;
        isDirtyFromManualEdit = true;
        activeAppliedPresetKind = null;
        lastSavedId = null;
        cancelPendingSearch();
        pending = applied;
        applyDebounceTimer = setTimeout(handleApply, 300);
    }

    function handleKeydown(e: KeyboardEvent) {
        if (e.key !== 'Enter' && e.key !== 'Escape') return;
        if (e.isComposing) return;
        e.stopPropagation();
        e.preventDefault();
        if (e.key === 'Enter') {
            if (isApplying || e.repeat || isSaving) return;
            if (isListening || voiceStarting) void finishVoice();
            else if (parsedFilter && !selectionActive) void handleApply();
            else void handleParse();
        } else {
            void handleClose();
        }
    }

    function handleWrapperKeydown(e: KeyboardEvent) {
        if (e.key !== 'Escape' || e.isComposing || e.defaultPrevented) return;
        e.preventDefault();
        e.stopPropagation();
        if (saving && !isSaving) handleSaveCancel();
        else void handleClose();
    }

    function resetDraft() {
        cancelPendingSearch();
        if (isListening || voiceStarting) void stopVoice();
        query = '';
        parsedFilter = appliedFilter = null;
        appliedQuery = '';
        showRules = applied = pending = saving = isDirtyFromManualEdit = false;
        savedMessage = '';
        matchCount = 0;
        activeAppliedPresetKind = null;
        lastSavedId = null;
        isCollapsed = false;
        error = '';
    }

    function openSearch() {
        $searchOpen = true;
        tick().then(() => inputEl?.focus());
    }

    async function handleClose() {
        if (isSaving) return;
        await handleClear();
        $searchOpen = false;
        await tick();
        hintEl?.focus();
    }

    async function handleClear() {
        if (isSaving) return;
        resetDraft();
        try { await restoreScope(); }
        catch (e) { error = 'Could not restore the previous view: ' + errorText(e); }
        await tick();
        inputEl?.focus();
    }

    function expandFromCollapse() {
        isCollapsed = false;
        const grid = document.querySelector('.grid-container');
        if (grid) grid.scrollTop = 0;
    }

    function handleSaveStart() {
        collectionName = generateName(query);
        if (isDirtyFromManualEdit) {
            collectionName += ' (edited)';
        }
        saving = true;
    }

    function handleSaveCancel() {
        saving = false;
        tick().then(() => inputEl?.focus());
    }

    async function handleSaveConfirm() {
        if (!parsedFilter || !collectionName.trim() || isSaving || pending || selectionActive) return;
        const filterJson = JSON.stringify(parsedFilter);
        const nlQuery = isDirtyFromManualEdit ? query + ' (edited)' : query;
        const name = collectionName.trim();
        isSaving = true;
        error = '';
        try {
            const id = await createSmartCollection(name, filterJson, nlQuery);
            // Once created, never invite a duplicate creation on list/refresh failure.
            savedMessage = `Saved as “${name}”`;
            saving = false;
            previousScope = null;
            ownedScopeId = ownedScopeFilter = null;
            try {
                const updated = await listSmartCollections($showRejected);
                $smartCollections = updated;
                const saved = updated.find(sc => sc.id === id);
                if (saved) {
                    setScope({ smart: saved, folder: null, collection: null, detected: null, referenced: null, batch: null });
                    await loadImagesForCurrentScope({ resetFocus: false, throwOnError: true });
                }
            } catch (e) {
                savedMessage += ' · Refresh the library to see it';
            }
            showRules = applied = pending = false;
            query = '';
            parsedFilter = appliedFilter = null;
            appliedQuery = '';
            isDirtyFromManualEdit = false;
            activeAppliedPresetKind = null;
            $searchOpen = false;
            if (savedTimeout) clearTimeout(savedTimeout);
            savedTimeout = setTimeout(() => { savedMessage = ''; tick().then(() => hintEl?.focus()); }, 3000);
        } catch (e) {
            error = 'Could not save search: ' + errorText(e);
        } finally { isSaving = false; }
    }

    async function handlePresetSelect(preset: SearchPreset) {
        invalidateQuery();
        query = preset.query;
        parsedFilter = JSON.parse(preset.filterJson);
        activeAppliedPresetKind = preset.kind;
        lastSavedId = preset.kind === 'saved' ? preset.id : null;
        await handleApply();
    }

    function handleNameKeydown(e: KeyboardEvent) {
        if (e.isComposing) return;
        if (e.key === 'Enter' || e.key === 'Escape') {
            e.preventDefault();
            e.stopPropagation();
            if (e.key === 'Enter') void handleSaveConfirm();
            else if (!isSaving) handleSaveCancel();
        }
    }

    function toggleVoice() {
        if (isListening || voiceStarting) void finishVoice();
        else void startVoice();
    }

    async function startVoice() {
        const id = ++voiceRequestId;
        const session = crypto.getRandomValues(new Uint32Array(1))[0];
        voiceSession = session;
        voiceStarting = true;
        voiceFinal = false;
        error = '';
        try {
            await startDictation(dictationLocale, false, session);
            if (id !== voiceRequestId) {
                // A close/stop request may have raced the native start.
                await stopDictation(session, true).catch(() => {});
            } else {
                isListening = true;
                voiceStarting = false;
            }
        } catch (e) {
            if (id === voiceRequestId) {
                error = 'Could not start voice input: ' + errorText(e);
                isListening = voiceStarting = false;
                voiceSession = null;
            }
        }
    }

    async function stopVoice() {
        ++voiceRequestId;
        const session = voiceSession;
        const wasStarting = voiceStarting;
        voiceSession = null;
        isListening = voiceStarting = false;
        if (session === null) return;
        try { await stopDictation(session, true); }
        catch (e) { if ($searchOpen && !wasStarting) error = 'Could not stop voice input: ' + errorText(e); }
    }

    async function finishVoice() {
        const final = voiceFinal;
        await stopVoice();
        // Keep partial transcripts editable; never run one automatically.
        if (final && query.trim()) await handleParse();
        await tick();
        inputEl?.focus();
    }

    function filterSummary(node: FilterNode): string {
        if (node.type === 'group') return '(' + node.children.map(filterSummary).join(' ' + node.op + ' ') + ')';
        if (node.type === 'not') return 'Not ' + filterSummary(node.child);
        const fields: Record<string, string> = { search_text: 'Text/content', source_label: 'Source', decision: 'Decision', rating: 'Rating', ai_prompt: 'Prompt' };
        const ops: Record<string, string> = { eq: '=', neq: '≠', gte: '≥', lte: '≤', gt: '>', lt: '<', contains: 'contains', in: 'is one of', is_empty: 'is empty', is_not_empty: 'is not empty', last_n_days: 'in last', this_week: 'this week', this_month: 'this month' };
        return [fields[node.field] ?? node.field.replaceAll('_', ' '), ops[node.op] ?? node.op,
            node.value == null ? '' : Array.isArray(node.value) ? node.value.join(', ') : String(node.value)].filter(Boolean).join(' ');
    }
</script>

{#snippet searchGlyph()}
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" aria-hidden="true"><circle cx="10.5" cy="10.5" r="6.5"/><path d="m16 16 4 4"/></svg>
{/snippet}
{#snippet closeGlyph()}
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" aria-hidden="true"><path d="m6 6 12 12M18 6 6 18"/></svg>
{/snippet}

{#if savedMessage}
    <div class="saved-toast" role="status">{savedMessage}</div>
{:else if isCollapsed && applied && !pending}
    <div class="collapsed-pill">
        <button class="pill-expand" onclick={expandFromCollapse} title="Expand search">
            {@render searchGlyph()} <span class="pill-query">{appliedQuery || 'Filter active'}</span>
            <span class="match-count">{imageCountLabel(matchCount)}</span>
        </button>
        <button class="pill-close" onclick={handleClose} aria-label="Remove filter" title="Remove filter">{@render closeGlyph()}</button>
    </div>
{:else if $searchOpen}
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions (Escape is delegated from the search controls) -->
    <div class="command-bar-wrapper" bind:this={barEl} role="search" aria-label="Image search" onkeydown={handleWrapperKeydown}>
        <div class="command-bar">
            <div class="search-field">
                <span class="command-icon">{@render searchGlyph()}</span>
                <input autocapitalize="off" autocorrect="off" spellcheck={false}
                    bind:this={inputEl} bind:value={query} oninput={invalidateQuery}
                    onkeydown={handleKeydown} placeholder={selectionActive ? 'Search selection…' : 'Search images…'}
                    class="command-input" role="searchbox" aria-label="Search images" disabled={isSaving}
                    />
                {#if query}
                    <button class="clear-btn" onclick={handleClear} aria-label="Clear query" title="Clear query" disabled={isSaving}>⌫</button>
                {/if}
                {#if $voiceDictationEnabled}
                    <select class="locale-btn" aria-label="Dictation language" title={dictationLocale === 'en-US' ? 'Dictation language: English' : 'Dictation language: Russian'}
                        bind:value={dictationLocale} disabled={isListening || voiceStarting || isSaving}>
                        <option value="en-US" title="English">EN</option><option value="ru-RU" title="Russian">RU</option>
                    </select>
                    <button class="mic-btn" class:listening={isListening || voiceStarting}
                        onclick={toggleVoice} aria-label={isListening || voiceStarting ? 'Stop voice input' : 'Start voice input'}
                        aria-pressed={isListening || voiceStarting} title={isListening || voiceStarting ? 'Stop voice input' : 'Start voice input'}
                        disabled={isSaving}>
                        {#if isListening || voiceStarting}
                            <svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><rect x="7" y="7" width="10" height="10" rx="1"/></svg>
                        {:else}
                            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" aria-hidden="true"><rect x="9" y="3" width="6" height="12" rx="3"/><path d="M5 11v1a7 7 0 0 0 14 0v-1M12 19v3M9 22h6"/></svg>
                        {/if}
                    </button>
                {/if}
            </div>
            <button class="close-btn" onclick={handleClose} aria-label="Close search" title="Close search (Esc)" disabled={isSaving}>{@render closeGlyph()}</button>
        </div>

        {#if isListening || voiceStarting}
            <div class="search-status voice-status" role="status">{voiceStarting ? 'Starting' : 'Listening'} · {dictationLocale === 'en-US' ? 'English' : 'Russian'} · Stop to review or search</div>
        {/if}
        {#if error}
            <div class="search-status error" role="alert">{error}</div>
        {/if}
        {#if !query.trim() && !selectionActive && !saving && (savedSearchPresets.length || autoSearchPresets.length || isLoadingSearchPresets || presetError)}
            <div class="search-presets-panel">
                {#if savedSearchPresets.length}
                    <div class="preset-section">
                        <span class="preset-section-header">Saved searches</span>
                        <div class="preset-list">
                            {#each savedSearchPresets as preset}
                                <button class="search-preset-btn" onclick={() => handlePresetSelect(preset)} title={preset.name + ' · ' + imageCountLabel(preset.imageCount)}>
                                    <span class="preset-name">{preset.name}</span><span class="preset-count">{preset.imageCount}</span>
                                </button>
                            {/each}
                        </div>
                    </div>
                {/if}
                {#if autoSearchPresets.length}
                    <div class="preset-section">
                        <span class="preset-section-header">Suggested</span>
                        <div class="preset-list">
                            {#each autoSearchPresets as preset}
                                <button class="search-preset-btn auto" onclick={() => handlePresetSelect(preset)} title={preset.name + ' · ' + imageCountLabel(preset.imageCount)}>
                                    <span class="preset-name">{preset.name}</span><span class="preset-count">{preset.imageCount}</span>
                                </button>
                            {/each}
                        </div>
                    </div>
                {/if}
                {#if isLoadingSearchPresets}<span class="search-status" role="status">Loading presets…</span>{/if}
                {#if presetError}<span class="search-status">Could not load suggestions. <button class="text-btn" onclick={loadSearchPresets}>Retry</button></span>{/if}
            </div>
        {/if}

        {#if query.trim() || parsedFilter || applied}
            <div class="parsed-rules">
                <div class="rules-header">
                    <div class="result-status" role="status">
                        {#if isApplying}<span>Searching…</span>
                        {:else if applied}
                            <span class="match-count">{imageCountLabel(matchCount)}</span>{#if pending}<span> · Previous results</span>{/if}
                        {:else}<span>Press Enter to search</span>{/if}
                        <span class="scope-label"> · {selectionActive ? 'Selection' : 'Library'}{!selectionActive && $showRejected ? ' · Includes rejects' : ''}</span>
                    </div>
                    <div class="rules-actions">
                        {#if parsedFilter && !selectionActive}
                            <button class="text-btn" aria-expanded={showRules} onclick={() => showRules = !showRules} disabled={saving}>{showRules ? 'Hide filters' : 'Edit filters'}</button>
                        {/if}
                        <button class="text-btn apply-btn" onclick={() => parsedFilter || selectionActive ? handleApply() : handleParse()} disabled={isApplying || saving || isListening || voiceStarting || !query.trim()}>{applied && !pending ? 'Refresh' : 'Search'}</button>
                        {#if applied && !pending && parsedFilter && !saving && !selectionActive && activeAppliedPresetKind !== 'saved'}
                            <button class="text-btn save-btn" onclick={handleSaveStart}>Save Collection</button>
                        {/if}
                    </div>
                </div>
                {#if (parsedFilter || appliedFilter) && !selectionActive && !showRules}
                    <div class="filter-summary" title={filterSummary((parsedFilter || appliedFilter)!)}>{filterSummary((parsedFilter || appliedFilter)!)}</div>
                {/if}
                {#if showRules && parsedFilter && !selectionActive}
                    <RuleBuilder filter={parsedFilter} onchange={handleFilterChange} />
                {/if}
            </div>
        {/if}

        {#if saving}
            <div class="name-bar">
                <label for="search-collection-name">Collection name</label>
                <input id="search-collection-name" type="text" bind:this={nameInputEl} bind:value={collectionName}
                    onkeydown={handleNameKeydown} class="name-input" disabled={isSaving}/>
                <button class="text-btn save-confirm-btn" onclick={handleSaveConfirm} disabled={isSaving || !collectionName.trim()}>{isSaving ? 'Saving…' : 'Save'}</button>
                <button class="text-btn" onclick={handleSaveCancel} disabled={isSaving}>Cancel</button>
            </div>
        {/if}
    </div>
{:else}
    <button class="search-hint" bind:this={hintEl} onclick={openSearch} title="Search images (/, Cmd+F)">
        {@render searchGlyph()} <span>Search images</span><span class="hint-slash">/</span>
    </button>
{/if}

<style>
    .command-bar-wrapper { display:flex; flex-direction:column; min-width:0; color:var(--text); font-family:var(--font); font-size:12px; }
    .command-bar { display:flex; align-items:center; gap:4px; min-width:0; }
    .search-field { display:flex; align-items:center; flex:1; min-width:0; height:40px; padding:0 4px 0 10px; gap:4px; border:1px solid var(--border); border-radius:6px; background:var(--surface); }
    .search-field:focus-within { border-color:var(--blue); box-shadow:0 0 0 1px var(--blue); }
    .command-icon { display:flex; align-items:center; flex-shrink:0; color:var(--text-secondary); }
    svg { width:17px; height:17px; flex-shrink:0; }
    .command-input { min-width:0; flex:1; border:none; outline:none; background:none; color:var(--text); font:inherit; font-size:14px; height:100%; padding:0; }
    .command-input::placeholder { color:var(--text-secondary); opacity:1; }
    button, select { font:inherit; color:var(--text-secondary); background:none; border:none; cursor:pointer; border-radius:4px; }
    button:hover:not(:disabled), select:hover:not(:disabled) { background:color-mix(in srgb,var(--text) 7%,transparent); color:var(--text); }
    button:focus-visible, select:focus-visible, .name-input:focus-visible { outline:2px solid var(--blue); outline-offset:1px; }
    button:disabled, select:disabled { opacity:.5; cursor:default; }
    .clear-btn,.close-btn,.mic-btn,.pill-close { display:inline-flex; align-items:center; justify-content:center; width:32px; height:32px; padding:0; flex-shrink:0; }
    .close-btn { height:40px; }
    .clear-btn { font-size:16px; }
    .locale-btn { min-width:37px; height:32px; padding:0 2px; font-size:11px; flex-shrink:0; color:var(--text-secondary); }
    .locale-btn option { color:var(--text); background:var(--surface); }
    .mic-btn.listening { color:var(--orange); background:color-mix(in srgb,var(--orange) 12%,transparent); }
    .search-presets-panel,.parsed-rules { padding:8px 10px; background:var(--surface); border-radius:4px; min-width:0; }
    .search-presets-panel { display:flex; flex-direction:column; gap:7px; }
    .preset-section { display:flex; flex-direction:column; gap:3px; }
    .preset-section-header,.search-status,.scope-label { color:var(--text-secondary); font-size:11px; }
    .preset-list { display:flex; flex-wrap:wrap; gap:2px 6px; }
    .search-preset-btn { min-height:28px; display:inline-flex; gap:6px; align-items:center; padding:0 4px; max-width:100%; color:var(--text); }
    .preset-name { min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
    .preset-count { color:var(--text-secondary); font-variant-numeric:tabular-nums; flex-shrink:0; font-size:11px; }
    .rules-header { display:flex; flex-wrap:wrap; justify-content:space-between; align-items:center; gap:4px 12px; }
    .result-status { min-width:0; color:var(--text-secondary); }
    .match-count { color:var(--text); font-weight:600; }
    .rules-actions { display:flex; flex-wrap:wrap; gap:2px; align-items:center; }
    .text-btn { min-height:28px; padding:0 6px; color:var(--text-secondary); }
    .apply-btn,.save-confirm-btn { color:var(--blue); }
    .save-btn { color:var(--text); }
    .filter-summary { margin-top:3px; color:var(--text-secondary); font-size:11px; overflow-wrap:anywhere; }
    .search-status { padding:5px 10px; }
    .voice-status { color:var(--orange); }
    .error { color:var(--red); overflow-wrap:anywhere; }
    .name-bar { display:flex; flex-wrap:wrap; gap:6px; align-items:center; padding:8px 10px; background:var(--surface); color:var(--text-secondary); }
    .name-input { flex:1 1 10em; min-width:0; height:30px; border:1px solid var(--border); border-radius:4px; padding:0 6px; background:var(--bg); color:var(--text); font:inherit; }
    .saved-toast { padding:10px; color:var(--green); font-size:12px; }
    .search-hint { display:flex; text-align:left; align-items:center; gap:8px; width:100%; height:36px; padding:0 12px; background:var(--surface); border:1px solid var(--border); border-radius:6px; }
    .hint-slash { margin-left:auto; }
    .collapsed-pill { display:flex; align-items:center; gap:4px; background:var(--surface); border:1px solid var(--border); border-radius:6px; max-width:420px; }
    .pill-expand { display:flex; min-width:0; flex:1; align-items:center; gap:8px; padding:0 8px; height:32px; font-size:12px; }
    .pill-query { color:var(--text); overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
</style>
