// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import { createRawSnippet } from 'svelte';
import { cleanup, fireEvent, render } from '@testing-library/svelte';
import EditBlock from './EditBlock.svelte';

afterEach(cleanup);

async function arrange(initial: boolean) {
    const move = vi.fn();
    const {container} = render(EditBlock, {
        name: 'Exposure', initial, move,
        children: createRawSnippet(() => ({render: () => '<span>Value</span>'}))
    });
    const summary = container.querySelector('summary')!;
    const details = container.querySelector('details')!;
    const neighbor = document.createElement('div');
    neighbor.dataset.tool = 'Levels';
    neighbor.getBoundingClientRect = () => new DOMRect(0, 44, 200, 44);
    container.appendChild(neighbor);
    summary.setPointerCapture = vi.fn();
    expect(details.open).toBe(initial);
    await fireEvent.click(summary);
    await fireEvent(details, new Event('toggle'));
    expect(details.open).toBe(!initial);
    const pointer = (type: string, clientY: number) => fireEvent(summary, Object.assign(
        new MouseEvent(type, {button:0, clientY, bubbles:true}), {pointerId:1, isPrimary:true}
    ));
    await pointer('pointerdown', 20);
    await pointer('pointermove', 34);
    // Highlighting the header must not reapply the initial open state.
    expect(details.open).toBe(!initial);
    await pointer('pointermove', 64);
    expect(neighbor.dataset.insert).toBe('after');
    return {details, summary, neighbor, move, pointer};
}

it.each([true, false])('retains the user’s fold state during and after a drag (initial %s)', async initial => {
    const {details, summary, neighbor, move, pointer} = await arrange(initial);
    await pointer('pointerup', 64);
    await fireEvent.click(summary, {detail:1});
    expect(details.open).toBe(!initial);
    expect(neighbor.dataset.insert).toBeUndefined();
    expect(move).toHaveBeenCalledExactlyOnceWith('Exposure', 1);
});

it('cancels placement on Escape and still supports keyboard moves', async () => {
    const {details, summary, neighbor, move, pointer} = await arrange(true);
    await fireEvent.keyDown(summary, {key:'Escape'});
    await pointer('pointerup', 64);
    expect(neighbor.dataset.insert).toBeUndefined();
    expect(move).not.toHaveBeenCalled();
    expect(details.open).toBe(false);
    await fireEvent.keyDown(summary, {key:'ArrowUp', altKey:true});
    expect(move).toHaveBeenCalledExactlyOnceWith('Exposure', -1);
});

it('restores focus after a keyboard move and tolerates closing the panel before the next frame', async () => {
    const {summary} = await arrange(true);
    await fireEvent.keyDown(summary, {key:'Escape'});
    const callbacks: FrameRequestCallback[] = [];
    const frame = vi.spyOn(window, 'requestAnimationFrame').mockImplementation(cb => callbacks.push(cb));
    try {
        await fireEvent.keyDown(summary, {key:'ArrowDown', altKey:true});
        callbacks.shift()!(0);
        expect(document.activeElement).toBe(summary);
        await fireEvent.keyDown(summary, {key:'ArrowUp', altKey:true});
        cleanup();
        expect(() => callbacks.shift()!(16)).not.toThrow();
    } finally {
        frame.mockRestore();
    }
});
