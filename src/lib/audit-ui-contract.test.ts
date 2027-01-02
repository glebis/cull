import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

function source(path: string): string {
    return readFileSync(join(process.cwd(), path), 'utf8');
}

// Measure the explicit pixel floor on the intended base selector, not an
// incidental declaration anywhere in the file. Both fixed and minimum sizes
// are valid, including grouped rules. A later exact-selector rule can amend it.
function declaredSizeFloor(component: string, selector: string, axis: 'width' | 'height'): number {
    const css = component.split('<style>')[1]?.split('</style>')[0] ?? '';
    let fixed = 0;
    let minimum = 0;
    for (const match of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
        if (!match[1].split(',').some(part => part.trim() === selector)) continue;
        for (const decl of match[2].matchAll(new RegExp(`(?:^|;)\\s*(min-)?${axis}\\s*:\\s*(\\d+)px\\s*(?=;|$)`, 'g'))) {
            if (decl[1]) minimum = Number(decl[2]);
            else fixed = Number(decl[2]);
        }
    }
    return Math.max(fixed, minimum);
}

const compare = source('src/lib/components/Compare.svelte');
const commandPalette = source('src/lib/components/CommandPalette.svelte');
const trashDialog = source('src/lib/components/TrashConfirmDialog.svelte');
const settings = source('src/lib/components/McpSettings.svelte');
const generalSettings = source('src/lib/components/GeneralSettings.svelte');
const agentAccessSettings = source('src/lib/components/AgentAccessSettings.svelte');
const staticPublishing = source('src/lib/plugins/cull-publish/PublishView.svelte');
const embeddingExplorer = source('src/lib/components/EmbeddingExplorer.svelte');
const lineage = source('src/lib/components/LineageView.svelte');
const toast = source('src/lib/components/Toast.svelte');
const commandBar = source('src/lib/components/CommandBar.svelte');
const ruleBuilder = source('src/lib/components/RuleBuilder.svelte');
const tabBar = source('src/lib/components/TabBar.svelte');
const sidebar = source('src/lib/components/Sidebar.svelte');
const aiSettings = source('src/lib/components/AiSettings.svelte');
const importBanner = source('src/lib/components/ImportBanner.svelte');
const paletteRegistry = source('src/lib/command-palette.ts');
const tauriConfig = JSON.parse(source('src-tauri/tauri.conf.json'));

describe('impeccable audit UI contracts', () => {
    it('makes Compare panels keyboard-operable and named', () => {
        expect(compare).not.toContain('onkeydown={() => {}}');
        expect(compare).toContain('function handlePanelKeydown');
        expect(compare).toContain('aria-label={comparePanelLabel');
        expect(compare).toContain('aria-pressed={$compareActiveSide === 0}');
        expect(compare).toContain('aria-pressed={$compareActiveSide === 1}');
    });

    it('uses complete modal semantics for trash confirmation and settings', () => {
        expect(trashDialog).toContain('import ModalDialog');
        expect(trashDialog).toContain('<ModalDialog');
        expect(trashDialog).toContain('titleId="trash-confirm-title"');
        expect(trashDialog).toContain('aria-label="Close trash confirmation"');
        expect(trashDialog).toContain('data-modal-initial-focus');
        expect(trashDialog).toContain('id="trash-confirm-title"');

        expect(settings).toContain('import ModalDialog');
        expect(settings).toContain('<ModalDialog');
        expect(settings).toContain('titleId="settings-title"');
        expect(settings).toContain('initialFocus=".settings-tab.active"');
        expect(settings).toContain('aria-label="Close settings"');
    });

    it('uses shared modal semantics for the command palette', () => {
        expect(commandPalette).toContain('import ModalDialog');
        expect(commandPalette).toContain('onclose={closePalette}');
        expect(commandPalette).toContain('titleId={COMMAND_PALETTE_TITLE_ID}');
        expect(commandPalette).toContain('titleId="set-hotkey-title"');
        expect(commandPalette).toContain('onclose={closeHotkeyCapture}');
        expect(commandPalette).toContain('overlayClass="command-palette-overlay"');
        expect(commandPalette).toContain('overlayClass="hotkey-modal-overlay"');
    });

    it('exposes toggle state through accessible button state', () => {
        for (const state of ['closeToTray', 'confirmTrash', 'autoUpdate', 'autoPurge']) {
            expect(generalSettings).toContain(`aria-pressed={${state}}`);
        }
        expect(agentAccessSettings).toContain('aria-pressed={httpEnabled}');
        expect(staticPublishing).toContain('aria-pressed={indexable}');
        for (const state of ['largePreviewOpen', 'textOutputOpen', 'canvasLabelsOpen']) {
            expect(embeddingExplorer).toContain(`aria-pressed={${state}}`);
        }
    });

    it('keeps legacy surfaces on defined accessible design tokens', () => {
        expect(lineage).not.toMatch(/var\(--(?:text-primary|bg-elevated|accent-warm|bg-hover|accent),/);
        expect(toast).not.toContain('var(--text-primary');
        expect(toast).not.toContain('var(--accent');
        expect(toast).not.toContain('#565f89');
        expect(importBanner).toContain('background: var(--surface);');
        expect(importBanner).toContain('color: var(--green);');
        expect(importBanner).toContain('color: var(--text);');
        expect(importBanner).not.toMatch(/var\(--[^)]+,/);
    });

    it('removes audited visual anti-patterns from product chrome', () => {
        expect(toast).not.toMatch(/border-left:\s*[2-9]px/);
        expect(commandBar).not.toContain('linear-gradient');
        expect(embeddingExplorer).not.toContain('backdrop-filter');
    });

    it('defines minimum window size and usable dense control targets', () => {
        expect(tauriConfig.app.windows[0].minWidth).toBeGreaterThanOrEqual(960);
        expect(tauriConfig.app.windows[0].minHeight).toBeGreaterThanOrEqual(640);

        expect(declaredSizeFloor(commandBar, '.locale-btn', 'height')).toBeGreaterThanOrEqual(32);
        for (const selector of ['.clear-btn', '.mic-btn', '.close-btn']) {
            expect(declaredSizeFloor(commandBar, selector, 'width')).toBeGreaterThanOrEqual(32);
            expect(declaredSizeFloor(commandBar, selector, 'height')).toBeGreaterThanOrEqual(32);
        }
        // Clipboard has a 28px desktop target floor even in the narrow sidebar.
        for (const selector of ['.clipboard-chip', '.clipboard-primary', '.clipboard-secondary', '.clipboard-options summary']) {
            expect(declaredSizeFloor(sidebar, selector, 'height')).toBeGreaterThanOrEqual(28);
        }
        expect(ruleBuilder).toContain('width: 24px;');
        expect(ruleBuilder).toContain('height: 24px;');
        expect(tabBar).toContain('width: 16px;');
        expect(tabBar).toContain('height: 16px;');
    });

    it('clarifies destructive, privacy-sensitive, and publishing copy', () => {
        expect(sidebar).toContain('Remove Folder from Library');
        // Model setup must not imply an in-app auto-download (bd imageview-dkz.19
        // replaced the 'Install model manually' dead-end with a setup-guide link).
        expect(aiSettings).toContain('setup guide');
        expect(aiSettings).not.toMatch(/Download model/i);
        // Batch analysis actions are named distinctly in the command palette.
        expect(paletteRegistry).toContain('Detect Objects in Library');
        expect(paletteRegistry).toContain('Describe Images in Library');
        expect(sidebar).toContain('Publish');
        expect(agentAccessSettings).toContain('MCP Connection');
        expect(staticPublishing).toContain('Allow search indexing');
        expect(staticPublishing).toContain('Start Local Preview');
    });

    it('keeps the sidebar footer bounded and exposes sidebar control state', () => {
        expect(sidebar).toContain('class="sidebar-scroll"');
        expect(sidebar).toContain('class="import-btn"');
        expect(sidebar).toContain('<span aria-hidden="true">+</span>');
        expect(sidebar).toContain('aria-label={importing ? \'Importing folder\' : \'Import folder\'}');
        expect(sidebar).not.toContain('footer-secondary-actions');
        expect(sidebar).toContain('aria-expanded={foldersExpanded || filterActive}');
        expect(sidebar).not.toContain('aria-expanded={aiExpanded}');
        expect(sidebar).not.toContain('aria-controls="sidebar-folder-tree"');
        expect(sidebar).not.toContain('aria-controls="sidebar-ai-models"');
        // The footer opens a disclosure; it is not the capture toggle itself.
        expect(sidebar).toContain('aria-expanded={clipboardPopoverOpen}');
        expect(sidebar).toContain("aria-controls={clipboardPopoverOpen ? 'clipboard-panel' : undefined}");
        expect(sidebar).toContain('id="clipboard-panel" role="dialog"');
        // A start/stop action changes its accessible name. The footer announces
        // actual state and count even when the panel is closed.
        expect(sidebar).toContain('Clipboard: On, ${clipboardStatus.captured_count} captured');
        expect(sidebar).toContain("'Clipboard: Off'");
        expect(sidebar).toContain("'Stop capture' : 'Start capture'");
        expect(sidebar).toContain('onkeydown={handleClipboardEscape}');
        expect(sidebar).toContain('clipboardTrigger?.focus()');
        expect(sidebar).toContain('aria-busy={importing}');
    });
});
