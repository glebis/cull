import { describe, expect, it, vi } from 'vitest';
import { runWorkflow, selectPair, versionToken, workflowOwner } from './workflow-mcp';

const cleanup = vi.hoisted(() => [] as (() => void)[]);
vi.mock('svelte', () => ({
    onMount: (mount: () => () => void) => cleanup.push(mount()),
    tick: async () => {}
}));

describe('local MCP editor routing', () => {
    it('never applies a command to a missing, stale or ambiguous player', async () => {
        const handle = vi.fn(() => ({ loaded: true }));
        const req = { captions: { action: 'state' as const } };
        await expect(runWorkflow(req)).rejects.toThrow('exactly one');
        workflowOwner(({ captions }) => captions && handle);
        workflowOwner(({ captions }) => captions && handle);
        await expect(runWorkflow(req)).rejects.toThrow('exactly one');
        expect(handle).not.toHaveBeenCalled();
        cleanup.pop()!();
        expect(await runWorkflow(req)).toEqual({ loaded: true });
        expect(handle).toHaveBeenCalledOnce();
        cleanup.pop()!();
    });

    it('checks both pane IDs before selecting a side', () => {
        const right = { left: 'a', right: 'b', active: 'b' };
        expect(selectPair({}, 'a', 'b', 0)).toBe(0);
        expect(selectPair(right, 'a', 'b', 0)).toBe(1);
        expect(() => selectPair(right, 'b', 'a', 1)).toThrow();
        expect(() => selectPair(right, 'a', '', 1)).toThrow();
        expect(() => selectPair({active:'a'}, 'a', 'b', 1)).toThrow();
        expect(() => selectPair({...right,active:'c'}, 'a', 'b', 0)).toThrow();
    });

    it('invalidates an observed revision on change, return or remount', () => {
        const version = versionToken();
        const first = version('one');
        expect(version('one')).toBe(first);
        expect(version('two')).not.toBe(first);
        expect(version('one')).not.toBe(first);
        expect(versionToken()('one')).not.toBe(first);
    });
});
