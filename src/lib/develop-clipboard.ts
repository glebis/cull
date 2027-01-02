import { restore, type Recipe } from './develop';

// In-memory colour and tone only. Never transfer source-specific geometry,
// film masks, retouch strokes, custom LUT files or camera renderer settings.
let copied: string | undefined;
export const hasCopiedAdjustments = () => copied !== undefined;
export function copyAdjustments({ adjust, curves }: Recipe) {
    copied = JSON.stringify({ adjust, curves });
}
export function pasteAdjustments(target: Recipe) {
    if (!copied) throw new Error('Copy adjustments first');
    return restore(JSON.stringify({ ...target, ...JSON.parse(copied) }));
}
