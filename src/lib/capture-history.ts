import { EditHistory } from './develop-history';

// Session drafts share Develop's limit and gesture semantics. Keep immutable
// recipe strings, never image pixels or live Svelte proxies. Source changes
// can fail while a saved RAF is offline. Only advance after a successful load.
export class CaptureHistory {
    private edits: EditHistory<string>;
    private slider?: EventTarget;
    private gesture = 0;
    private restoring = false;

    constructor(initial: string) {
        this.edits = new EditHistory(initial, Object.is);
    }
    get canUndo() { return this.edits.canUndo; }
    get canRedo() { return this.edits.canRedo; }
    endGesture() { this.slider = undefined; }
    record(draft: string, slider?: EventTarget) {
        if (this.restoring) return;
        if (slider && slider !== this.slider) this.gesture++;
        this.slider = slider;
        this.edits.record(draft, slider ? this.gesture : undefined);
    }
    async step(redo: boolean, apply: (text:string) => Promise<boolean>) {
        if (this.restoring) return;
        this.endGesture();
        const next = this.edits.step(redo);
        if (next === undefined) return;
        this.restoring = true;
        let ok = false;
        try { ok = await apply(next); }
        finally {
            if (!ok) this.edits.step(!redo);
            this.restoring = false;
        }
    }
}
