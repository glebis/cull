import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const sidebar = readFileSync(join(process.cwd(), 'src/lib/components/Sidebar.svelte'), 'utf8');

describe('clipboard monitor sidebar UI contract', () => {
    it('renders operational clipboard monitor controls in the sidebar', () => {
        expect(sidebar).toContain('Clipboard capture');
        expect(sidebar).toContain('startClipboardMonitor');
        expect(sidebar).toContain('stopClipboardMonitor');
        expect(sidebar).toContain('setClipboardMonitorCaptureExistingOnStart');
        expect(sidebar).toContain('Also save the current clipboard image');
        expect(sidebar).toContain('publishClipboardCollection');
        expect(sidebar).toContain('navigator.clipboard.writeText');
    });

    it('keeps start background-only and handles explicit view, pending and error states', () => {
        const backend = readFileSync(join(process.cwd(), 'src-tauri/src/commands/clipboard_monitor.rs'), 'utf8');
        const toggle = sidebar.slice(sidebar.indexOf('async function handleToggleClipboardMonitor'), sidebar.indexOf('async function toggleClipboardPopover'));
        expect(toggle).not.toContain('selectCollection');
        expect(toggle).not.toContain('applyClipboardMonitorCollection');
        expect(toggle).toContain('clipboardPending = true');
        expect(backend).not.toContain('"navigate-collection"');
        expect(backend).toContain('"clipboard-monitor:status-changed"');
        expect(sidebar).toContain("listen<{ message: string }>('clipboard-monitor:error'");
        expect(sidebar).toContain("register('clipboard-monitor:status-changed'");
        expect(sidebar).toContain('await leaveSelectionMode()');
        expect(sidebar).toContain('await selectCollection(collectionId)');
        expect(sidebar).toContain("title: 'Move capture folder?'");
        expect(sidebar).toContain('clipboardTrigger?.focus()');
    });
});
