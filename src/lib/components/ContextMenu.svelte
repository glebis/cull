<script lang="ts">
    import { onMount, tick, untrack } from 'svelte';
    import { open as openDialog } from '@tauri-apps/plugin-dialog';
    import { setDecision, listCollections, addToCollection, removeFromCollection, createCollection, moveImage, renameImage, listFolders, shareImages, openImagesWithApplication, listOpenWithApplications, resolveImageOriginalPath } from '$lib/api';
    import { loadSimilarImages } from '$lib/similarity';
    import type { ImageWithFile, OpenWithApplication } from '$lib/api';
    import { images, focusedIndex, selectedIds, activeCollection, activeSession, collections, folders, showToast, requestTextInput, showRejected } from '$lib/stores';
    import { invalidateImageCache, loadImagesForCurrentScope } from '$lib/image-loading';
    import { clampFloatingPosition, placeAdjacentSubmenu } from '$lib/floating-position';
    import { filterMoveFolders, folderDisplayName, folderParentPath } from '$lib/move-menu-utils';
    import { withDecision, type ImageDecision } from '$lib/selection-updates';
    import { saveRating } from '$lib/rating-actions';
    import { applyDecisionToCurrentView } from '$lib/rejected-visibility';
    import { requestTrashImages } from '$lib/trash-actions';
    import { commandShortcutHints, eventMatchesShortcut } from '$lib/command-palette';
    import { copyImageWithToast } from '$lib/image-copy-action';
    import { claimContextMenu } from '$lib/context-menu-coordinator';
    import { originalActionError } from '$lib/menu';

    interface Props {
        image: ImageWithFile;
        x: number;
        y: number;
        onclose: () => void;
    }

    let { image, x, y, onclose }: Props = $props();

    const opener = typeof document !== 'undefined'
        && document.activeElement instanceof HTMLElement
        && document.activeElement !== document.body
        ? document.activeElement
        : null;
    let menuEl: HTMLDivElement | undefined = $state();
    let openSubmenu = $state<string | null>(null);
    let collectionList = $state<[string, string, number][]>([]);
    let collectionSearch = $state('');
    let collectionLoading = $state(false);
    let folderList = $state<[string, number][]>([]);
    let openWithApps = $state<OpenWithApplication[]>([]);
    let openWithLoading = $state(false);
    let openWithLoadedFor = $state<string | null>(null);
    let folderSearch = $state('');
    let rateSubmenuEl: HTMLDivElement | undefined = $state();
    let collectionSubmenuEl: HTMLDivElement | undefined = $state();
    let copySubmenuEl: HTMLDivElement | undefined = $state();
    let openWithSubmenuEl: HTMLDivElement | undefined = $state();
    let moveSubmenuEl: HTMLDivElement | undefined = $state();
    let rateSubmenuPlacement = $state('');
    let collectionSubmenuPlacement = $state('');
    let copySubmenuPlacement = $state('');
    let openWithSubmenuPlacement = $state('');
    let moveSubmenuPlacement = $state('');
    let menuX = $state(0);
    let menuY = $state(0);
    let menuReady = $state(false);
    let activeIndex = $state(0);
    let placementRun = 0;
    const shortcutHints = commandShortcutHints([
        ...[0, 1, 2, 3, 4, 5].map(rating => `image.rating.${rating}`),
        'image.decision.accept',
        'image.decision.reject',
        'image.decision.undecided',
        'image.copy',
        'image.trash',
    ]);

    let currentRating = $derived(image.selection?.star_rating ?? 0);
    let currentDecision = $derived(image.selection?.decision ?? 'undecided');
    let filteredCollectionList = $derived(filterCollections(collectionList, collectionSearch));
    let filteredFolderList = $derived(filterMoveFolders(folderList, folderSearch));

    // Keep the opening selection stable even if a library refresh changes it.
    const targetIds = untrack(() =>
        $selectedIds.size > 0 && $selectedIds.has(image.image.id)
            ? [...$selectedIds]
            : [image.image.id]
    );
    let multiCount = $derived(targetIds.length);
    let inCollection = $derived($activeCollection !== null);

    function rootMenuItems(): HTMLButtonElement[] {
        return menuEl
            ? Array.from(menuEl.querySelectorAll<HTMLButtonElement>('button[data-menu-index]'))
            : [];
    }

    function rootMenuButton(key: string): HTMLButtonElement | null {
        return menuEl?.querySelector<HTMLButtonElement>(`button[data-submenu-key="${key}"]`) ?? null;
    }

    function submenuElement(key: string): HTMLDivElement | undefined {
        if (key === 'rate') return rateSubmenuEl;
        if (key === 'collections') return collectionSubmenuEl;
        if (key === 'copy') return copySubmenuEl;
        if (key === 'openwith') return openWithSubmenuEl;
        if (key === 'moveto') return moveSubmenuEl;
        return undefined;
    }

    function submenuFocusables(submenu: HTMLElement): HTMLElement[] {
        return Array.from(submenu.querySelectorAll<HTMLElement>(
            'button:not(:disabled), input:not(:disabled)',
        ));
    }

    async function closeSubmenuAndFocusTrigger(key: string) {
        openSubmenu = null;
        await tick();
        rootMenuButton(key)?.focus();
    }

    function handleSubmenuNavigation(e: KeyboardEvent, submenu: HTMLElement): boolean {
        const key = openSubmenu;
        if (!key) return false;
        if (e.key === 'Escape' || e.key === 'ArrowLeft') {
            e.preventDefault();
            e.stopPropagation();
            void closeSubmenuAndFocusTrigger(key);
            return true;
        }

        const items = submenuFocusables(submenu);
        if (items.length === 0) return false;
        const currentIndex = Math.max(0, items.indexOf(document.activeElement as HTMLElement));
        let nextIndex: number | null = null;
        if (e.key === 'ArrowDown') nextIndex = (currentIndex + 1) % items.length;
        else if (e.key === 'ArrowUp') nextIndex = (currentIndex - 1 + items.length) % items.length;
        else if (e.key === 'Home') nextIndex = 0;
        else if (e.key === 'End') nextIndex = items.length - 1;
        else if (e.key === 'Enter' && document.activeElement instanceof HTMLButtonElement) {
            e.preventDefault();
            e.stopPropagation();
            document.activeElement.click();
            return true;
        }
        if (nextIndex === null) return false;
        e.preventDefault();
        e.stopPropagation();
        items[nextIndex]?.focus();
        return true;
    }

    async function openKeyboardSubmenu(key: string) {
        if (key === 'rate' || key === 'copy') {
            openSubmenu = key;
            await placeOpenSubmenu();
        } else if (key === 'collections') {
            await loadCollections();
        } else if (key === 'openwith') {
            await loadOpenWithApps();
        } else if (key === 'moveto') {
            await loadFolders();
        }
        await tick();
        if (openSubmenu !== key) return;
        await new Promise<void>(resolve => requestAnimationFrame(() => resolve()));
        if (openSubmenu !== key) return;
        const submenu = submenuElement(key);
        if (submenu) submenuFocusables(submenu)[0]?.focus();
    }

    function restoreOpenerFocus() {
        if (!opener?.isConnected) return;

        const activeElement = document.activeElement;
        const menuOwnsFocus = !!menuEl
            && activeElement instanceof Node
            && menuEl.contains(activeElement);
        if (activeElement !== document.body && activeElement !== menuEl && !menuOwnsFocus) return;

        opener.focus({ preventScroll: true });
    }

    async function placeMenu(anchorX: number, anchorY: number) {
        const run = ++placementRun;
        menuReady = false;
        menuX = anchorX;
        menuY = anchorY;
        await tick();

        if (run !== placementRun || !menuEl) return;

        const rect = menuEl.getBoundingClientRect();
        const next = clampFloatingPosition(
            { x: anchorX, y: anchorY },
            { width: rect.width, height: rect.height },
            { width: window.innerWidth, height: window.innerHeight },
        );

        menuX = next.x;
        menuY = next.y;
        await tick();

        if (run === placementRun && menuEl) {
            menuReady = true;
            const focusActiveItem = () => {
                if (run !== placementRun || !menuEl) return;
                const activeElement = document.activeElement;
                if (activeElement !== opener && activeElement !== menuEl && activeElement !== document.body) return;
                const activeItem = menuEl.querySelector<HTMLButtonElement>(
                    `button[data-menu-index="${activeIndex}"]`,
                );
                (activeItem ?? menuEl).focus();
            };
            focusActiveItem();
            requestAnimationFrame(focusActiveItem);
        }
    }

    $effect(() => {
        if (!menuEl) return;
        void placeMenu(x, y);
    });

    $effect(() => {
        if (openSubmenu !== 'rate') return;
        rateSubmenuEl;
        void placeRateSubmenu();
    });

    $effect(() => {
        if (openSubmenu !== 'collections') return;
        collectionSearch;
        collectionLoading;
        filteredCollectionList.length;
        collectionSubmenuEl;
        void placeCollectionSubmenu();
    });

    $effect(() => {
        if (openSubmenu !== 'copy') return;
        copySubmenuEl;
        void placeCopySubmenu();
    });

    $effect(() => {
        if (openSubmenu !== 'openwith') return;
        openWithLoading;
        openWithApps.length;
        openWithSubmenuEl;
        void placeOpenWithSubmenu();
    });

    $effect(() => {
        if (openSubmenu !== 'moveto') return;
        folderSearch;
        filteredFolderList.length;
        moveSubmenuEl;
        void placeMoveSubmenu();
    });

    onMount(() => {
        const releaseMenuClaim = claimContextMenu(onclose);
        function handleClickOutside(e: MouseEvent) {
            if (menuEl && !menuEl.contains(e.target as Node)) onclose();
        }
        function handleWindowKeydown(e: KeyboardEvent) {
            // WKWebView can return focus to the opener after right mouse-up.
            // Leave events inside the menu (including search fields) to their own handlers.
            if (!menuEl || (e.target instanceof Node && menuEl.contains(e.target))) return;
            if (e.target instanceof HTMLElement && e.target.closest('input,textarea,[contenteditable=true]') && e.key !== 'Escape') return;
            handleMenuKeydown(e);
        }
        function handleResize() {
            void placeMenu(x, y);
            void placeOpenSubmenu();
        }
        window.addEventListener('keydown', handleWindowKeydown, true);
        const outsideTimer = setTimeout(() => {
            window.addEventListener('click', handleClickOutside);
            window.addEventListener('contextmenu', handleClickOutside);
            window.addEventListener('resize', handleResize);
        });
        return () => {
            clearTimeout(outsideTimer);
            releaseMenuClaim();
            window.removeEventListener('click', handleClickOutside);
            window.removeEventListener('contextmenu', handleClickOutside);
            window.removeEventListener('keydown', handleWindowKeydown, true);
            window.removeEventListener('resize', handleResize);
            restoreOpenerFocus();
        };
    });

    async function revealInFinder(path: string) {
        const { revealItemInDir } = await import('@tauri-apps/plugin-opener');
        await revealItemInDir(path);
    }

    function handleMenuKeydown(e: KeyboardEvent) {
        // A submenu arrow must never reach Loupe navigation or Grid selection.
        e.stopPropagation();
        const targetSubmenu = e.target instanceof HTMLElement
            ? e.target.closest<HTMLElement>('.submenu')
            : null;
        if (targetSubmenu && handleSubmenuNavigation(e, targetSubmenu)) return;

        if (e.key === 'Escape') {
            e.preventDefault();
            e.stopPropagation();
            if (openSubmenu !== null) {
                void closeSubmenuAndFocusTrigger(openSubmenu);
            } else {
                onclose();
            }
            return;
        }

        const shortcutAction = [
            ...[0, 1, 2, 3, 4, 5].map(rating => ({
                id: `image.rating.${rating}`,
                run: () => handleRate(rating),
            })),
            { id: 'image.decision.accept', run: () => handleDecision('accept') },
            { id: 'image.decision.reject', run: () => handleDecision('reject') },
            { id: 'image.decision.undecided', run: () => handleDecision('undecided') },
            { id: 'image.copy', run: act(() => copyImageWithToast(image)) },
            { id: 'image.trash', run: handleTrash },
        ].find(action => {
            const shortcut = shortcutHints[action.id];
            return shortcut ? eventMatchesShortcut(e, shortcut) : false;
        });
        if (shortcutAction) {
            e.preventDefault();
            e.stopPropagation();
            void shortcutAction.run();
            return;
        }

        const items = rootMenuItems();
        const count = items.length;
        if (count === 0) return;
        const focusedRootIndex = items.indexOf(document.activeElement as HTMLButtonElement);
        if (focusedRootIndex >= 0) activeIndex = focusedRootIndex;

        if (e.key === 'ArrowDown') {
            e.preventDefault();
            activeIndex = (activeIndex + 1) % count;
            items[activeIndex]?.focus();
        } else if (e.key === 'ArrowUp') {
            e.preventDefault();
            activeIndex = (activeIndex - 1 + count) % count;
            items[activeIndex]?.focus();
        } else if (e.key === 'ArrowRight') {
            e.preventDefault();
            // Find which submenu-parent the active button belongs to
            const activeBtn = items[activeIndex];
            if (activeBtn?.classList.contains('has-submenu')) {
                const parentEl = activeBtn.closest('.submenu-parent');
                if (parentEl) {
                    // Determine submenu key from data attribute or order
                    const key = activeBtn.dataset.submenuKey;
                    if (key) void openKeyboardSubmenu(key);
                }
            }
        } else if (e.key === 'ArrowLeft') {
            e.preventDefault();
            if (openSubmenu !== null) {
                void closeSubmenuAndFocusTrigger(openSubmenu);
            } else {
                onclose();
            }
        } else if (e.key === 'Enter') {
            e.preventDefault();
            const activeBtn = items[activeIndex];
            activeBtn?.click();
        }
    }

    function act(fn: () => void | Promise<void>) {
        return async () => {
            onclose();
            await fn();
        };
    }

    function filterCollections(list: [string, string, number][], query: string) {
        const q = query.trim().toLowerCase();
        if (!q) return list;
        return list.filter(([, name]) => name.toLowerCase().includes(q));
    }

    function submenuPlacementStyle(el: HTMLElement | undefined, preferredMaxHeight: number) {
        if (!el) return '';
        const parent = el.closest<HTMLElement>('.submenu-parent');
        if (!parent) return '';

        const parentRect = parent.getBoundingClientRect();
        const rect = el.getBoundingClientRect();
        const placement = placeAdjacentSubmenu(
            {
                x: parentRect.left,
                y: parentRect.top,
                width: parentRect.width,
                height: parentRect.height,
            },
            { width: rect.width, height: rect.height },
            { width: window.innerWidth, height: window.innerHeight },
            preferredMaxHeight,
        );

        return [
            `--submenu-left: ${placement.left}px`,
            `--submenu-top: ${placement.top}px`,
            `--submenu-max-height: ${placement.maxHeight}px`,
        ].join('; ');
    }

    function placeOpenSubmenu() {
        if (openSubmenu === 'rate') return placeRateSubmenu();
        if (openSubmenu === 'collections') return placeCollectionSubmenu();
        if (openSubmenu === 'copy') return placeCopySubmenu();
        if (openSubmenu === 'openwith') return placeOpenWithSubmenu();
        if (openSubmenu === 'moveto') return placeMoveSubmenu();
    }

    async function placeRateSubmenu() {
        await tick();
        rateSubmenuPlacement = submenuPlacementStyle(rateSubmenuEl, 460);
    }

    async function placeCollectionSubmenu() {
        await tick();
        collectionSubmenuPlacement = submenuPlacementStyle(collectionSubmenuEl, 460);
    }

    async function placeCopySubmenu() {
        await tick();
        copySubmenuPlacement = submenuPlacementStyle(copySubmenuEl, 460);
    }

    async function placeOpenWithSubmenu() {
        await tick();
        openWithSubmenuPlacement = submenuPlacementStyle(openWithSubmenuEl, 460);
    }

    async function placeMoveSubmenu() {
        await tick();
        moveSubmenuPlacement = submenuPlacementStyle(moveSubmenuEl, 460);
    }

    async function handleRate(n: number) {
        const imageId = image.image.id;
        const sessionId = $activeSession?.id ?? null;
        onclose();
        // The shared action serializes same-image writes and repaints by id;
        // it only touches stores, so the save stays safe if this component
        // unmounts while the queued write is in flight.
        await saveRating(imageId, n, sessionId);
    }

    async function handleDecision(d: ImageDecision) {
        onclose();
        await setDecision(image.image.id, d, $activeSession?.id ?? null);
        invalidateImageCache();
        const result = applyDecisionToCurrentView(image.image.id, d);
        if (!result.hidden) image.selection = withDecision(image, d).selection;
    }

    async function loadCollections() {
        const opening = openSubmenu !== 'collections';
        openSubmenu = 'collections';
        if (opening) collectionSearch = '';
        collectionLoading = true;
        await placeCollectionSubmenu();
        try {
            collectionList = await listCollections($showRejected);
        } catch (e) {
            collectionList = [];
            showToast('Collection list unavailable', { detail: String(e), type: 'warning', duration: 8000 });
        } finally {
            collectionLoading = false;
            await placeCollectionSubmenu();
        }
    }

    async function handleAddToCollection(colId: string) {
        onclose();
        await addToCollection(colId, targetIds);
        invalidateImageCache();
        const c = await listCollections($showRejected);
        collections.set(c);
    }

    async function handleNewCollection() {
        onclose();
        const imageLabel = targetIds.length === 1 ? '1 image' : `${targetIds.length} images`;
        const name = await requestTextInput({
            title: 'New Collection',
            label: 'Collection name',
            description: `${imageLabel} will be added.`,
            placeholder: 'Collection name',
            confirmLabel: 'Create and Add',
        });
        if (!name?.trim()) return;
        const colId = await createCollection(name.trim());
        await addToCollection(colId, targetIds);
        invalidateImageCache();
        const c = await listCollections($showRejected);
        collections.set(c);
    }

    async function handleRemoveFromCollection() {
        const colId = $activeCollection;
        if (!colId) return;
        onclose();
        await removeFromCollection(colId, targetIds);
        await loadImagesForCurrentScope({ resetFocus: false, force: true, invalidateCache: true });
        focusedIndex.update(i => Math.max(0, Math.min(i, $images.length - 1)));
        const c = await listCollections($showRejected);
        collections.set(c);
    }

    async function handleFindSimilar() {
        onclose();
        try {
            await loadSimilarImages(image.image.id, 20);
        } catch {
            await navigator.clipboard.writeText(image.image.id);
        }
    }

    async function handleCopyPath() {
        onclose();
        await navigator.clipboard.writeText(targetImages().map(img => img.path).join('\n'));
    }

    async function handleCopyFilename() {
        onclose();
        await navigator.clipboard.writeText(targetImages().map(img => img.path.split('/').pop() ?? img.path).join('\n'));
    }

    function toFileUrl(path: string) {
        return `file://${path.split('/').map((part, index) => index === 0 ? '' : encodeURIComponent(part)).join('/')}`;
    }

    async function handleCopyFileUrl() {
        onclose();
        await navigator.clipboard.writeText(targetImages().map(img => toFileUrl(img.path)).join('\n'));
    }

    function targetImages() {
        const byId = new Map($images.map(img => [img.image.id, img]));
        return targetIds.map(id => byId.get(id) ?? (id === image.image.id ? image : null)).filter((img): img is ImageWithFile => img !== null);
    }

    async function handleShare() {
        onclose();
        try {
            await shareImages([...new Set(targetIds)]);
        } catch (e) {
            showToast('Share failed', { detail: String(e), type: 'error', duration: 8000 });
        }
    }

    async function openInDefaultApp(imageId: string) {
        try {
            const path = await resolveImageOriginalPath(imageId);
            const { openPath } = await import('@tauri-apps/plugin-opener');
            await openPath(path);
        } catch (e) {
            const formatted = originalActionError(e, 'Open failed');
            showToast(formatted.title, {
                detail: formatted.detail,
                type: formatted.detail ? 'error' : 'warning',
                duration: 8000,
            });
        }
    }

    async function handleOpenWith() {
        onclose();
        const selected = await openDialog({
            title: 'Open With',
            directory: true,
            multiple: false,
            defaultPath: '/Applications',
            fileAccessMode: 'scoped',
        });
        if (!selected || Array.isArray(selected)) return;

        await handleOpenWithApp(selected);
    }

    async function loadOpenWithApps() {
        openSubmenu = 'openwith';
        if (openWithLoadedFor === image.image.id) return;

        openWithLoading = true;
        try {
            openWithApps = await listOpenWithApplications(image.image.id);
            openWithLoadedFor = image.image.id;
        } catch (e) {
            openWithApps = [];
            const formatted = originalActionError(e, 'Open With app list unavailable');
            showToast(formatted.title, {
                detail: formatted.detail,
                type: 'warning',
                duration: 8000,
            });
        } finally {
            openWithLoading = false;
        }
    }

    async function handleOpenWithApp(appPath: string) {
        onclose();
        try {
            await openImagesWithApplication([image.image.id], appPath);
        } catch (e) {
            const formatted = originalActionError(e, 'Open With failed');
            showToast(formatted.title, {
                detail: formatted.detail,
                type: formatted.detail ? 'error' : 'warning',
                duration: 8000,
            });
        }
    }

    function handleTrash() {
        onclose();
        requestTrashImages(targetIds);
    }

    async function handleRename() {
        onclose();
        const currentName = image.path.split('/').pop() ?? '';
        const newName = await requestTextInput({
            title: 'Rename File',
            label: 'File name',
            initialValue: currentName,
            confirmLabel: 'Rename',
        });
        if (!newName?.trim() || newName.trim() === currentName) return;
        try {
            await renameImage(image.image.id, newName.trim());
            await loadImagesForCurrentScope({ resetFocus: false, force: true, invalidateCache: true });
            showToast(`Renamed to ${newName.trim()}`, { type: 'success' });
        } catch (e) {
            showToast(`Rename failed: ${e}`, { type: 'error' });
        }
    }

    async function loadFolders() {
        openSubmenu = 'moveto';
        folderList = await listFolders(true);
    }

    function currentFolderPath() {
        const parts = image.path.split('/');
        parts.pop();
        return parts.join('/') || undefined;
    }

    async function refreshAfterMove() {
        await loadImagesForCurrentScope({ resetFocus: false, force: true, invalidateCache: true });
        try {
            folders.set(await listFolders($showRejected));
        } catch (e) {
            console.error('Failed to refresh folders after move:', e);
        }
    }

    async function moveImagesToFolder(ids: string[], folder: string) {
        let moved = 0;
        try {
            for (const id of ids) {
                await moveImage(id, folder);
                moved += 1;
            }
        } catch (e) {
            if (moved > 0) {
                await refreshAfterMove();
            }
            showToast('Move incomplete', {
                detail: `${moved}/${ids.length} moved. ${String(e)}`,
                type: 'error',
                duration: 10000,
            });
            return;
        }

        await refreshAfterMove();
        const folderName = folderDisplayName(folder);
        const movedLabel = moved === 1 ? '1 image' : `${moved} images`;
        showToast(`Moved ${movedLabel} to ${folderName}`, { type: 'success' });
    }

    async function handleMoveTo(folder: string) {
        const ids = [...new Set(targetIds)];
        onclose();
        await moveImagesToFolder(ids, folder);
    }

    async function handleChooseMoveFolder() {
        const ids = [...new Set(targetIds)];
        const defaultPath = currentFolderPath();
        onclose();

        const selected = await openDialog({
            title: ids.length === 1 ? 'Move Image to Folder' : `Move ${ids.length} Images to Folder`,
            directory: true,
            multiple: false,
            defaultPath,
            canCreateDirectories: true,
            fileAccessMode: 'scoped',
        });
        if (!selected || Array.isArray(selected)) return;

        await moveImagesToFolder(ids, selected);
    }

    function handleFolderSearchKeydown(e: KeyboardEvent) {
        if (moveSubmenuEl && handleSubmenuNavigation(e, moveSubmenuEl)) return;
        e.stopPropagation();
    }

    function handleCollectionSearchKeydown(e: KeyboardEvent) {
        if (e.key === 'Enter' && filteredCollectionList.length > 0) {
            e.preventDefault();
            e.stopPropagation();
            void handleAddToCollection(filteredCollectionList[0][0]);
        } else if (collectionSubmenuEl && handleSubmenuNavigation(e, collectionSubmenuEl)) {
            return;
        } else {
            e.stopPropagation();
        }
    }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
    class="context-menu"
    style="left: {menuX}px; top: {menuY}px; visibility: {menuReady ? 'visible' : 'hidden'};"
    role="menu"
    tabindex="-1"
    bind:this={menuEl}
    onkeydown={handleMenuKeydown}
>
    {#if multiCount > 1}
        <div class="context-menu-header">{multiCount} images selected</div>
        <div class="separator"></div>
    {/if}

    <!-- Rate -->
    <div class="submenu-parent"
        onmouseenter={() => openSubmenu = 'rate'}
        onmouseleave={() => { if (openSubmenu === 'rate') openSubmenu = null; }}
    >
        <button
            class="context-menu-item has-submenu"
            role="menuitem"
            data-menu-index="0"
            data-submenu-key="rate"
            tabindex={activeIndex === 0 ? 0 : -1}
        >
            <span>Rate</span>
            <span class="current-value">{currentRating > 0 ? '★'.repeat(currentRating) : '—'}</span>
        </button>
        {#if openSubmenu === 'rate'}
            <div
                class="submenu"
                role="menu"
                bind:this={rateSubmenuEl}
                style={rateSubmenuPlacement}
            >
                <button class="context-menu-item" class:active={currentRating === 0} onclick={() => handleRate(0)} role="menuitem" tabindex="-1">
                    <span>☆ Unrated</span>
                    {#if shortcutHints['image.rating.0']}<kbd class="shortcut-hint" data-shortcut-for="image.rating.0">{shortcutHints['image.rating.0']}</kbd>{/if}
                </button>
                {#each [1, 2, 3, 4, 5] as n}
                    <button class="context-menu-item" class:active={currentRating === n} onclick={() => handleRate(n)} role="menuitem" tabindex="-1">
                        <span>{'★'.repeat(n)} {n} Star{n > 1 ? 's' : ''}</span>
                        {#if shortcutHints[`image.rating.${n}`]}<kbd class="shortcut-hint" data-shortcut-for={`image.rating.${n}`}>{shortcutHints[`image.rating.${n}`]}</kbd>{/if}
                    </button>
                {/each}
            </div>
        {/if}
    </div>

    <div class="separator"></div>

    <!-- Decision -->
    <button
        class="context-menu-item"
        class:active={currentDecision === 'accept'}
        onclick={() => handleDecision('accept')}
        role="menuitem"
        data-menu-index="1"
        tabindex={activeIndex === 1 ? 0 : -1}
    >
        <span>Accept</span>
        <span class="menu-item-meta">
            {#if currentDecision === 'accept'}<span class="check">✓</span>{/if}
            {#if shortcutHints['image.decision.accept']}<kbd class="shortcut-hint" data-shortcut-for="image.decision.accept">{shortcutHints['image.decision.accept']}</kbd>{/if}
        </span>
    </button>
    <button
        class="context-menu-item"
        class:active={currentDecision === 'reject'}
        onclick={() => handleDecision('reject')}
        role="menuitem"
        data-menu-index="2"
        tabindex={activeIndex === 2 ? 0 : -1}
    >
        <span>Reject</span>
        <span class="menu-item-meta">
            {#if currentDecision === 'reject'}<span class="check">✓</span>{/if}
            {#if shortcutHints['image.decision.reject']}<kbd class="shortcut-hint" data-shortcut-for="image.decision.reject">{shortcutHints['image.decision.reject']}</kbd>{/if}
        </span>
    </button>
    <button
        class="context-menu-item"
        onclick={() => handleDecision('undecided')}
        role="menuitem"
        data-menu-index="3"
        tabindex={activeIndex === 3 ? 0 : -1}
    >
        <span>Clear Decision</span>
        {#if shortcutHints['image.decision.undecided']}<kbd class="shortcut-hint" data-shortcut-for="image.decision.undecided">{shortcutHints['image.decision.undecided']}</kbd>{/if}
    </button>

    <div class="separator"></div>

    <!-- Collections -->
    <div class="submenu-parent"
        onmouseenter={loadCollections}
        onmouseleave={() => { if (openSubmenu === 'collections') openSubmenu = null; }}
    >
        <button
            class="context-menu-item has-submenu"
            role="menuitem"
            data-menu-index="4"
            data-submenu-key="collections"
            tabindex={activeIndex === 4 ? 0 : -1}
        >
            <span>Add to Collection</span>
            <span class="arrow">►</span>
        </button>
        {#if openSubmenu === 'collections'}
            <div
                class="submenu collection-submenu"
                role="menu"
                bind:this={collectionSubmenuEl}
                style={collectionSubmenuPlacement}
            >
                <button class="context-menu-item collection-new-item" onclick={handleNewCollection} role="menuitem" tabindex="-1">+ New Collection...</button>
                <div class="separator"></div>
                <div class="collection-search-row">
                    <input
                        class="collection-search"
                        type="search"
                        placeholder="Filter collections"
                        aria-label="Filter collections"
                        bind:value={collectionSearch}
                        onkeydown={handleCollectionSearchKeydown}
                    />
                </div>
                <div class="collection-list">
                    {#if collectionLoading}
                        <div class="context-menu-item empty-menu-item">Loading...</div>
                    {:else}
                        {#each filteredCollectionList as [id, name, count]}
                            <button class="context-menu-item collection-item" onclick={() => handleAddToCollection(id)} role="menuitem" tabindex="-1" title={name}>
                                <span class="collection-name">{name}</span>
                                <span class="count">({count})</span>
                            </button>
                        {/each}
                        {#if filteredCollectionList.length === 0}
                            <div class="context-menu-item empty-menu-item">
                                {collectionList.length === 0 ? 'No collections' : 'No matching collections'}
                            </div>
                        {/if}
                    {/if}
                </div>
            </div>
        {/if}
    </div>

    {#if inCollection}
        <button
            class="context-menu-item danger"
            onclick={handleRemoveFromCollection}
            role="menuitem"
            data-menu-index="5"
            tabindex={activeIndex === 5 ? 0 : -1}
        >Remove from Collection{multiCount > 1 ? ` (${multiCount})` : ''}</button>
    {/if}

    <div class="separator"></div>

    <!-- Search -->
    <button
        class="context-menu-item"
        onclick={handleFindSimilar}
        role="menuitem"
        data-menu-index="6"
        tabindex={activeIndex === 6 ? 0 : -1}
    >Find Similar</button>

    <div class="separator"></div>

    <!-- Copy -->
    <div class="submenu-parent"
        onmouseenter={() => openSubmenu = 'copy'}
        onmouseleave={() => { if (openSubmenu === 'copy') openSubmenu = null; }}
    >
        <button
            class="context-menu-item has-submenu"
            role="menuitem"
            data-menu-index="7"
            data-submenu-key="copy"
            tabindex={activeIndex === 7 ? 0 : -1}
        >
            <span>Copy</span>
            <span class="menu-item-meta">
                <span class="arrow">►</span>
            </span>
        </button>
        {#if openSubmenu === 'copy'}
            <div
                class="submenu"
                role="menu"
                bind:this={copySubmenuEl}
                style={copySubmenuPlacement}
            >
                <button class="context-menu-item" onclick={act(() => copyImageWithToast(image))} role="menuitem" tabindex="-1">
                    <span>Copy Image</span>
                    {#if shortcutHints['image.copy']}<kbd class="shortcut-hint" data-shortcut-for="image.copy">{shortcutHints['image.copy']}</kbd>{/if}
                </button>
                <div class="separator"></div>
                <button class="context-menu-item" onclick={handleCopyPath} role="menuitem" tabindex="-1">Copy Path{multiCount > 1 ? 's' : ''}</button>
                <button class="context-menu-item" onclick={handleCopyFilename} role="menuitem" tabindex="-1">Copy Filename{multiCount > 1 ? 's' : ''}</button>
                <button class="context-menu-item" onclick={handleCopyFileUrl} role="menuitem" tabindex="-1">Copy File URL{multiCount > 1 ? 's' : ''}</button>
            </div>
        {/if}
    </div>

    <button
        class="context-menu-item"
        onclick={handleShare}
        role="menuitem"
        data-menu-index="8"
        tabindex={activeIndex === 8 ? 0 : -1}
    >Share{multiCount > 1 ? ` (${multiCount})` : ''}...</button>

    <!-- File actions -->
    <button
        class="context-menu-item"
        onclick={act(() => revealInFinder(image.path))}
        role="menuitem"
        data-menu-index="9"
        tabindex={activeIndex === 9 ? 0 : -1}
    >Reveal in Finder</button>

    {#if multiCount === 1}
        <button
            class="context-menu-item"
            onclick={act(() => openInDefaultApp(image.image.id))}
            role="menuitem"
            data-menu-index="10"
            tabindex={activeIndex === 10 ? 0 : -1}
        >Open in Default App</button>
        <div class="submenu-parent"
            onmouseenter={loadOpenWithApps}
            onmouseleave={() => { if (openSubmenu === 'openwith') openSubmenu = null; }}
        >
            <button
                class="context-menu-item has-submenu"
                role="menuitem"
                data-menu-index="11"
                data-submenu-key="openwith"
                tabindex={activeIndex === 11 ? 0 : -1}
            >
                <span>Open With</span>
                <span class="arrow">►</span>
            </button>
            {#if openSubmenu === 'openwith'}
                <div
                    class="submenu open-with-submenu"
                    role="menu"
                    bind:this={openWithSubmenuEl}
                    style={openWithSubmenuPlacement}
                >
                    {#if openWithLoading}
                        <div class="context-menu-item empty-menu-item">Loading...</div>
                    {:else}
                        {#each openWithApps as app}
                            <button class="context-menu-item" onclick={() => handleOpenWithApp(app.path)} role="menuitem" tabindex="-1" title={app.path}>
                                <span>{app.name}</span>
                                {#if app.is_default}<span class="count">Default</span>{/if}
                            </button>
                        {/each}
                        {#if openWithApps.length > 0}
                            <div class="separator"></div>
                        {/if}
                        <button class="context-menu-item" onclick={handleOpenWith} role="menuitem" tabindex="-1">
                            Choose Application...
                        </button>
                    {/if}
                </div>
            {/if}
        </div>
    {/if}

    <button
        class="context-menu-item"
        onclick={handleRename}
        role="menuitem"
        data-menu-index="12"
        tabindex={activeIndex === 12 ? 0 : -1}
    >Rename...</button>

    <!-- Move to -->
    <div class="submenu-parent"
        onmouseenter={loadFolders}
        onmouseleave={() => { if (openSubmenu === 'moveto') openSubmenu = null; }}
    >
        <button
            class="context-menu-item has-submenu"
            role="menuitem"
            data-menu-index="13"
            data-submenu-key="moveto"
            tabindex={activeIndex === 13 ? 0 : -1}
        >
            <span>Move to...</span>
            <span class="arrow">►</span>
        </button>
        {#if openSubmenu === 'moveto'}
            <div
                class="submenu move-submenu"
                role="menu"
                bind:this={moveSubmenuEl}
                style={moveSubmenuPlacement}
            >
                <button class="context-menu-item" onclick={handleChooseMoveFolder} role="menuitem" tabindex="-1">
                    Choose Folder...
                </button>
                <div class="separator"></div>
                <div class="folder-search-row">
                    <input
                        class="folder-search"
                        type="search"
                        placeholder="Search folders"
                        aria-label="Search folders"
                        bind:value={folderSearch}
                        onkeydown={handleFolderSearchKeydown}
                    />
                </div>
                <div class="folder-list">
                    {#each filteredFolderList as [folder, count]}
                        <button class="context-menu-item folder-item" onclick={() => handleMoveTo(folder)} role="menuitem" tabindex="-1" title={folder}>
                            <span class="folder-text">
                                <span class="folder-name">{folderDisplayName(folder)}</span>
                                <span class="folder-path">{folderParentPath(folder)}</span>
                            </span>
                            <span class="count">({count})</span>
                        </button>
                    {/each}
                    {#if filteredFolderList.length === 0}
                        <div class="context-menu-item empty-menu-item">
                            {folderList.length === 0 ? 'No folders' : 'No matching folders'}
                        </div>
                    {/if}
                </div>
            </div>
        {/if}
    </div>

    <div class="separator"></div>

    <!-- Destructive -->
    <button
        class="context-menu-item danger"
        onclick={handleTrash}
        role="menuitem"
        data-menu-index="14"
        tabindex={activeIndex === 14 ? 0 : -1}
    >
        <span>Trash{multiCount > 1 ? ` (${multiCount})` : ''}</span>
        {#if shortcutHints['image.trash']}<kbd class="shortcut-hint" data-shortcut-for="image.trash">{shortcutHints['image.trash']}</kbd>{/if}
    </button>
</div>

<style>
    .context-menu {
        position: fixed;
        z-index: var(--z-context-menu);
        background: var(--surface);
        border: 1px solid var(--border);
        border-radius: var(--radius);
        padding: 4px 0;
        min-width: 200px;
        box-shadow: 0 4px 12px rgba(0, 0, 0, 0.5);
        font-size: 13px;
        font-family: inherit;
        outline: none;
    }
    .context-menu-item {
        display: flex;
        justify-content: space-between;
        align-items: center;
        width: 100%;
        box-sizing: border-box;
        padding: 6px 12px;
        background: none;
        border: none;
        color: var(--text);
        font-family: inherit;
        font-size: inherit;
        cursor: pointer;
        text-align: left;
        gap: 12px;
        min-height: 30px;
        white-space: nowrap;
    }
    .menu-item-meta {
        display: inline-flex;
        align-items: center;
        gap: var(--spacing);
    }
    .shortcut-hint {
        color: var(--text-secondary);
        font: inherit;
        font-size: 11px;
        line-height: 1;
    }
    .context-menu-item:hover,
    .context-menu-item:focus {
        background: var(--blue);
        color: var(--bg);
        outline: none;
    }
    .context-menu-item.active {
        color: var(--blue);
    }
    .context-menu-item.active:hover {
        color: var(--bg);
    }
    .context-menu-item.danger:hover {
        background: var(--red);
    }
    .context-menu-item.has-submenu {
        padding-right: 8px;
    }
    .context-menu-item:hover .count,
    .context-menu-item:focus .count,
    .context-menu-item:hover .folder-path,
    .context-menu-item:focus .folder-path,
    .context-menu-item:hover .shortcut-hint,
    .context-menu-item:focus .shortcut-hint {
        color: var(--bg);
    }
    .separator {
        height: 1px;
        background: var(--border);
        margin: 4px 0;
    }
    .submenu-parent {
        position: relative;
    }
    .submenu {
        position: absolute;
        left: var(--submenu-left, 100%);
        top: var(--submenu-top, -4px);
        background: var(--surface);
        border: 1px solid var(--border);
        border-radius: var(--radius);
        padding: 4px 0;
        min-width: 180px;
        box-shadow: 0 4px 12px rgba(0, 0, 0, 0.5);
    }
    .collection-submenu {
        display: flex;
        flex-direction: column;
        min-width: 380px;
        max-width: min(560px, calc(100vw - 32px));
        max-height: var(--submenu-max-height, min(460px, calc(100vh - 16px)));
        overflow: hidden;
    }
    .move-submenu {
        display: flex;
        flex-direction: column;
        min-width: 340px;
        max-width: min(460px, calc(100vw - 32px));
        max-height: var(--submenu-max-height, min(420px, calc(100vh - 24px)));
        overflow: hidden;
    }
    .open-with-submenu {
        min-width: 240px;
        max-width: min(360px, calc(100vw - 32px));
    }
    .collection-search-row,
    .folder-search-row {
        padding: 4px 8px 6px;
    }
    .collection-search,
    .folder-search {
        box-sizing: border-box;
        width: 100%;
        padding: 6px 8px;
        border: 1px solid var(--border);
        border-radius: var(--radius);
        background: var(--bg);
        color: var(--text);
        font: inherit;
        outline: none;
    }
    .collection-search:focus,
    .folder-search:focus {
        border-color: var(--blue);
    }
    .collection-list,
    .folder-list {
        min-height: 0;
        overflow-y: auto;
    }
    .collection-item {
        min-height: 30px;
    }
    .collection-name {
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .collection-new-item {
        color: var(--green);
    }
    .collection-new-item:hover,
    .collection-new-item:focus {
        color: var(--bg);
    }
    .folder-item {
        align-items: flex-start;
    }
    .folder-text {
        display: flex;
        flex-direction: column;
        min-width: 0;
        gap: 2px;
    }
    .folder-name,
    .folder-path {
        max-width: 260px;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
    }
    .folder-path {
        color: var(--text-secondary);
        font-size: 10px;
    }
    .empty-menu-item {
        color: var(--text-secondary);
        cursor: default;
    }
    .empty-menu-item:hover,
    .empty-menu-item:focus {
        background: none;
        color: var(--text-secondary);
    }
    .current-value {
        font-size: 11px;
        color: var(--orange);
    }
    .arrow {
        font-size: 9px;
        color: var(--text-secondary);
    }
    .check {
        font-size: 12px;
        color: var(--green);
    }
    .count {
        font-size: 11px;
        color: var(--text-secondary);
    }
    .context-menu-header {
        padding: 4px 12px;
        font-size: 11px;
        color: var(--blue);
        font-weight: 600;
    }
</style>
