import { expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { handlePreviewDisplayPreset } from './preview-display-actions';
import {
    PREVIEW_DISPLAY_MODE_SETTING, PREVIEW_DISPLAY_OVERLAY_SETTING, previewDisplayMode,
    previewDisplayOverlay, setPreviewDisplayMode, parsePreviewDisplayMode, parsePreviewDisplayOverlay,
} from './preview-display-store';
import { overlayForPreviewDisplayMode } from './preview-display';

const settings = vi.hoisted(() => new Map<string,string>());
vi.mock('./api', () => ({
    setAppSetting: async (key: string, value: string) => settings.set(key,value),
}));
vi.mock('./stores', () => ({ showToast: vi.fn() }));

it('round trips the centrally persisted preset and overlay after reopening', async () => {
    await handlePreviewDisplayPreset('metadata_review');
    const expected = overlayForPreviewDisplayMode('metadata_review');
    expect(get(previewDisplayOverlay)).toEqual(expected);
    setPreviewDisplayMode('image_only');
    setPreviewDisplayMode(parsePreviewDisplayMode(settings.get(PREVIEW_DISPLAY_MODE_SETTING)!));
    expect(get(previewDisplayMode)).toBe('metadata_review');
    expect(parsePreviewDisplayOverlay(settings.get(PREVIEW_DISPLAY_OVERLAY_SETTING)!)).toEqual(expected);
    setPreviewDisplayMode('image_only');
});
