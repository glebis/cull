import { runWorkflow, type Workflow } from './workflow-mcp';
import { emit, listen } from '@tauri-apps/api/event';
import { tick } from 'svelte';
import type { PreviewDisplayMode } from './api';
import {
    setPreviewDisplayBlanked, setPreviewDisplayFrozen, setPreviewDisplayMode,
} from './preview-display-store';
import { previewUpdates } from './preview-sync';

export type PageChange = {
    action: 'state' | 'select' | 'next' | 'previous';
    image_id?: string;
    page?: number;
    result?: { image_id: string; page: number; page_count: number };
};
type Request = {
    workflow?:Workflow;
    loupe?: PageChange;
    display?: { mode?: PreviewDisplayMode; frozen?: boolean; blanked?: boolean };
    refresh?: boolean;
};
type Envelope = { request: Request; expires: number; reply: string };

export async function changePresentation({loupe, display}: Request) {
    if (loupe) {
        window.dispatchEvent(new CustomEvent('loupe-pdf-request', {detail: loupe}));
        if (!loupe.result) throw new Error('Open the requested PDF in Loupe and check the page range');
    } else if (display) {
        if (display.mode) setPreviewDisplayMode(display.mode);
        if (display.frozen != null) setPreviewDisplayFrozen(display.frozen);
        if (display.blanked != null) setPreviewDisplayBlanked(display.blanked);
    } else throw new Error('Unsupported request');
    await tick();
    await previewUpdates.flush();
    return loupe?.result ?? {};
}

export function listenForPresentation(refresh?: () => Promise<void>) {
    return listen<Envelope>(refresh ? 'presentation:refresh' : 'presentation:operator', async ({payload}) => {
        const {reply, expires, request} = payload;
        if (!/^presentation-reply-[0-9a-f-]{36}$/.test(reply) || Date.now() >= expires) return;
        try {
            if (refresh) {
                if (!request.refresh) throw new Error('Unsupported request');
                await refresh();
                await emit(reply, {});
            } else if (request.workflow) {
                await emit(reply, await runWorkflow(request.workflow));
            } else {
                await emit(reply, await changePresentation(request));
            }
        } catch (error) {
            await emit(reply, {error: String(error)});
        }
    });
}
