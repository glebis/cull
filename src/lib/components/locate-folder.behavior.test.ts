// @vitest-environment jsdom
import { expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { writable } from 'svelte/store';
import LocateFolder from './LocateFolder.svelte';
import { applyFolderRecovery, previewFolderRecovery } from '$lib/api';

vi.mock('$lib/api', () => ({
    recoveryFolders: vi.fn().mockResolvedValue(['shoot']),
    previewFolderRecovery: vi.fn().mockResolvedValue({token:'verified', matched:['a','b'], conflicts:['c'], missing:['d']}),
    applyFolderRecovery: vi.fn().mockResolvedValue(2),
}));
vi.mock('$lib/referenced-sources', () => ({
    referencedSources: writable([{id:'connected', display_name:'Drive', last_mount_path:'/drive'}]),
    referencedSourceIndexing: writable(false),
}));
vi.mock('$lib/image-loading', () => ({loadImagesForCurrentScope: vi.fn().mockResolvedValue(undefined)}));
vi.mock('$lib/stores', () => ({showToast: vi.fn()}));

it('requires a new preview after an edit and relinks only on explicit confirmation', async () => {
    HTMLDialogElement.prototype.showModal = function () { this.open = true; };
    HTMLDialogElement.prototype.close = function () { this.open = false; };
    render(LocateFolder, {sourceId:'offline',folder:''});
    await fireEvent.click(screen.getByText('Locate folder…'));
    await screen.findByText('shoot');
    await fireEvent.change(screen.getByLabelText('Original folder'), {target:{value:'shoot'}});
    await fireEvent.change(screen.getByLabelText('Connected source'), {target:{value:'connected'}});
    await fireEvent.click(screen.getByText('Preview'));
    await screen.findByText('2 verified · 1 conflict · 1 missing');
    expect(applyFolderRecovery).not.toHaveBeenCalled();
    await fireEvent.input(screen.getByLabelText('Destination folder relative to source'), {target:{value:'found'}});
    await fireEvent.click(screen.getByText('Preview'));
    const request = {from:'offline',folder:'shoot',to:'connected',destination:'found'};
    expect(previewFolderRecovery).toHaveBeenLastCalledWith(request);
    await fireEvent.click(await screen.findByText('Relink 2 verified files'));
    await waitFor(() => expect(applyFolderRecovery).toHaveBeenCalledWith(request,'verified'));
});
