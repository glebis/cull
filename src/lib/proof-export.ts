import type { ExportManifest, ManifestDefaults, Slide } from './export-types';

export type ProofTemplate = ManifestDefaults['template'];
export const PROOF_TARGETS = [
    { id: 'portfolio_pdf', label: 'Proof PDF · Portrait', width: 2480, height: 3508, pdf: true },
    { id: 'ig_post', label: 'PNG · Portrait', width: 1080, height: 1350, pdf: false },
    { id: 'ig_square', label: 'PNG · Square', width: 1080, height: 1080, pdf: false },
    { id: 'ig_story', label: 'PNG · Tall', width: 1080, height: 1920, pdf: false },
    { id: 'web_responsive', label: 'PNG · Landscape', width: 1600, height: 1000, pdf: false },
] as const;
export type ProofTargetId = typeof PROOF_TARGETS[number]['id'];

export function proofTarget(id: ProofTargetId) {
    return PROOF_TARGETS.find(target => target.id === id)!;
}

/**
 * The manifest declares the requested IDs but the native lookup may return
 * unordered rows or omit files whose source is missing. Bind each slide to
 * its canonical asset URI rather than assuming positional identity.
 */
export function orderProofManifest(manifest: ExportManifest, ids: string[], targetId: ProofTargetId): ExportManifest {
    const target = proofTarget(targetId);
    if (!ids.length || new Set(ids).size !== ids.length
        || manifest.source.image_ids.length !== ids.length
        || !ids.every(id => manifest.source.image_ids.includes(id))) {
        throw new Error('The proof selection changed. Return to Grid and select the images again.');
    }
    const actual = manifest.targets[0];
    if (manifest.targets.length !== 1 || actual.id !== target.id
        || actual.width !== target.width || actual.height !== target.height
        || (actual.mime === 'application/pdf') !== target.pdf) {
        throw new Error('The requested proof layout is unavailable.');
    }
    const assets = new Map<string, string>();
    const allowed = new Set(ids);
    for (const asset of manifest.assets) {
        const match = /^cull:\/\/images\/([^/]+)\/(?:original|preview|thumbnail)$/.exec(asset.uri);
        const id = match?.[1];
        if (asset.kind !== 'source' || !id || !allowed.has(id) || assets.has(asset.id)) {
            throw new Error('The proof returned an unexpected source image.');
        }
        assets.set(asset.id, id);
    }
    const byId = new Map<string, Slide>();
    const slideIds = new Set<string>();
    for (const slide of manifest.slides) {
        const id = assets.get(slide.image.asset_id);
        if (!id || byId.has(id) || slideIds.has(slide.id)) throw new Error('The proof returned duplicate or unexpected pages.');
        byId.set(id, slide);
        slideIds.add(slide.id);
    }
    if (assets.size !== ids.length || byId.size !== ids.length || ids.some(id => !byId.has(id))) {
        throw new Error('One or more selected images are unavailable. Reconnect missing files or select available images in Grid.');
    }
    return { ...manifest, source: { ...manifest.source, image_ids: [...ids] }, slides: ids.map(id => byId.get(id)!) };
}
