import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const exportSource = readFileSync(join(process.cwd(), 'src/lib/components/Export.svelte'), 'utf8');

describe('Proof composition UI contract', () => {
    it('renders proof controls and previews without unsupported output claims', () => {
        expect(exportSource).toContain('class="export-master"');
        expect(exportSource).toContain('Proofs &amp; slides');
        expect(exportSource).toContain('class="export-queue"');
        expect(exportSource).toContain('800 px image previews');
        expect(exportSource).toContain('Not full-resolution originals or Develop edits');
        for (const unsupported of ['Archive copy', 'CSV + captions', 'Editable HTML scaffold',
            'Include filenames and ratings', 'Page rhythm', 'Sequence spreads', 'Layout density']) {
            expect(exportSource).not.toContain(unsupported);
        }
        expect(exportSource).not.toContain('$images.slice(0, 10)');
    });

    it('keeps the existing proof renderer and save pipeline wired through exact selected manifest slides', () => {
        expect(exportSource).toContain('orderProofManifest');
        expect(exportSource).toContain('createExportManifest');
        expect(exportSource).toContain("getExportAsset(asset.uri, 'preview')");
        expect(exportSource).toContain('toPng');
        expect(exportSource).toContain('save_export_image');
        expect(exportSource).toContain('assemble_export_pdf');
        expect(exportSource).toContain('bind:this={renderRefs[slide.id]}');
        expect(exportSource).toContain('Create proof PDF');
        expect(exportSource).toContain('Save PNG slides');
        expect(exportSource).toContain('Reveal in Finder');
    });
});
