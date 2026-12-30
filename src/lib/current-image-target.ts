import { get } from 'svelte/store';
import {
    compareActiveSide,
    focusedIndex,
    focusedImage,
    images,
    selectedIds,
    viewMode,
} from './stores';

// The displayed pair and every keyboard action must resolve the same IDs,
// including when filtering removes only one of the two selected images.
export function comparePairIndices(
    rows: { image: { id: string } }[], selected: Set<string>, index: number,
): [number, number] {
    if (selected.size >= 2) {
        const [left, right] = selected;
        const a = rows.findIndex(row => row.image.id === left);
        const b = rows.findIndex(row => row.image.id === right);
        if (a >= 0 && b >= 0) return [a, b];
    }
    return [index, index + 1];
}

export function currentImageIndex(side = get(compareActiveSide)): number {
    const index = get(focusedIndex);
    if (get(viewMode) !== 'compare') return index;
    return comparePairIndices(get(images), get(selectedIds), index)[side];
}

export function currentImageTarget() {
    return get(viewMode) === 'compare' ? get(images)[currentImageIndex()] : get(focusedImage);
}
