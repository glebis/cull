// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import '@testing-library/jest-dom/vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import CaptionedVideo from './CaptionedVideo.svelte';

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
});

describe('Today preview captions', () => {
    it('keeps the playlist player but drops its local track on advance', async () => {
        const revokeObjectURL = vi.fn();
        vi.stubGlobal('URL', class extends URL {
            static createObjectURL = () => 'blob:local-captions';
            static revokeObjectURL = revokeObjectURL;
        });
        const props = { label: 'Selected video player', src: 'first.mp4', onended: vi.fn() };
        const { container, rerender } = render(CaptionedVideo, { props });
        const video = screen.getByLabelText(props.label) as HTMLVideoElement;
        expect(video.muted).toBe(false);
        expect(video.querySelector('track')).toBeNull();
        const file = new File(['WEBVTT\n\n00:00.000 --> 00:01.000\nHello'], 'first.vtt');
        await fireEvent.change(container.querySelector('input')!, { target: { files: [file] } });
        expect(video.querySelector('track[kind="captions"]')).toHaveAttribute('src', 'blob:local-captions');
        await fireEvent.ended(video);
        expect(props.onended).toHaveBeenCalledOnce();
        await rerender({ ...props, src: 'second.mp4' });
        expect(screen.getByLabelText(props.label)).toBe(video);
        expect(video.querySelector('track')).toBeNull();
        expect(revokeObjectURL).toHaveBeenCalledWith('blob:local-captions');
    });

    it('rejects non-WebVTT files without changing the share preview', async () => {
        const { container } = render(CaptionedVideo, { props: { label: 'Copy', src: 'copy.mp4' } });
        await fireEvent.change(container.querySelector('input')!, {
            target: { files: [new File(['other'], 'other.txt')] },
        });
        expect(screen.getByRole('alert')).toHaveTextContent('WebVTT');
        expect(screen.getByLabelText('Copy')).toHaveAttribute('src', 'copy.mp4');
        expect(container.querySelector('track')).toBeNull();
    });
});

it('starts each selected track even when WebKit disables captions before loading', async () => {
    let count = 0;
    vi.stubGlobal('URL', class extends URL {
        static createObjectURL = () => 'blob:captions-' + ++count;
        static revokeObjectURL = vi.fn();
    });
    const tracks = new WeakMap<HTMLTrackElement, { mode: TextTrackMode; cues: unknown[] }>();
    const prototype = HTMLTrackElement.prototype;
    const original = Object.getOwnPropertyDescriptor(prototype, 'track');
    Object.defineProperty(prototype, 'track', {
        configurable: true,
        get(this: HTMLTrackElement) {
            if (!tracks.has(this)) tracks.set(this, {mode: 'disabled', cues: [{}]});
            return tracks.get(this);
        },
    });
    try {
        const { container } = render(CaptionedVideo, { props: { label: 'Preview', src: 'clip.mp4' } });
        for (const name of ['one.vtt', 'two.vtt']) {
            await fireEvent.change(container.querySelector('input')!, {
                target: { files: [new File(['WEBVTT'], name)] },
            });
            const element = container.querySelector('track')!;
            // A disabled track can wait forever for a load event.
            expect(element.track.mode).toBe('showing');
            await fireEvent.load(element);
            element.track.mode = 'disabled';
            await fireEvent.play(container.querySelector('video')!);
            expect(element.track.mode).toBe('disabled');
        }
        await fireEvent.click(screen.getByText('Remove captions'));
        expect(container.querySelector('track')).toBeNull();
    } finally {
        if (original) Object.defineProperty(prototype, 'track', original);
        else Reflect.deleteProperty(prototype, 'track');
    }
});
