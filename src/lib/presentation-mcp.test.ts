import { expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { emit, listen } from '@tauri-apps/api/event';
import { changePresentation, listenForPresentation } from './presentation-mcp';
import { previewDisplayBlanked, previewDisplayFrozen, previewDisplayMode } from './preview-display-store';

vi.mock('@tauri-apps/api/event', () => ({ emit: vi.fn(), listen: vi.fn() }));

it('separates operator requests from refresh and rejects expired messages', async () => {
    const refresh = vi.fn();
    await listenForPresentation();
    await listenForPresentation(refresh);
    const [operator, audience] = vi.mocked(listen).mock.calls;
    expect(operator[0]).toBe('presentation:operator');
    expect(audience[0]).toBe('presentation:refresh');
    const send = async (expires: number) => audience[1]({
        event: audience[0], id: 1,
        payload: { expires, reply: 'presentation-reply-00000000-0000-0000-0000-000000000000', request: {refresh:true} }
    });
    await send(0);
    expect(refresh).not.toHaveBeenCalled();
    await send(Date.now() + 5000);
    expect(refresh).toHaveBeenCalledOnce();
    expect(emit).toHaveBeenCalledOnce();
});

it('preserves unspecified display flags and applies explicit false', async () => {
    await changePresentation({display:{mode:'client_review', frozen:true}});
    await changePresentation({display:{blanked:true}});
    expect(get(previewDisplayMode)).toBe('client_review');
    expect(get(previewDisplayFrozen)).toBe(true);
    expect(get(previewDisplayBlanked)).toBe(true);
    await changePresentation({display:{mode:'image_only', frozen:false, blanked:false}});
    expect(get(previewDisplayFrozen)).toBe(false);
    expect(get(previewDisplayBlanked)).toBe(false);
});
