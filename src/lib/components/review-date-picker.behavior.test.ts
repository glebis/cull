// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import ReviewDatePicker from './ReviewDatePicker.svelte';

afterEach(() => {
    cleanup();
    vi.useRealTimers();
});

async function openBeforeMidnight() {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 11, 31, 23, 59, 59));
    const onchange = vi.fn();
    render(ReviewDatePicker, { value: '2026-12-29', end: '2026-12-31', onchange });
    await fireEvent.click(screen.getByRole('button', { name: /Review date/ }));
    return onchange;
}

it('moves the calendar marker at local midnight without changing the selected range', async () => {
    const onchange = await openBeforeMidnight();
    const marked = () => document.querySelector('[aria-current="date"]')?.getAttribute('data-day');
    expect(marked()).toBe('2026-12-31');
    await vi.advanceTimersByTimeAsync(1000);
    expect(marked()).toBe('2027-01-01');
    expect(onchange).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole('button', { name: 'Today' }));
    expect(onchange).toHaveBeenCalledWith('2027-01-01', '');
});

it('uses the current date even when the clock jumps before a timer fires', async () => {
    const onchange = await openBeforeMidnight();
    vi.setSystemTime(new Date(2027, 0, 2, 8));
    await fireEvent.click(screen.getByRole('button', { name: 'Today' }));
    expect(onchange).toHaveBeenCalledWith('2027-01-02', '');
});

it('refreshes the marker when reopening after midnight', async () => {
    const onchange = await openBeforeMidnight();
    const trigger = screen.getByRole('button', { name: /Review date/ });
    await fireEvent.click(trigger);
    vi.setSystemTime(new Date(2027, 0, 1, 8));
    await fireEvent.click(trigger);
    expect(document.querySelector('[aria-current="date"]')?.getAttribute('data-day')).toBe('2027-01-01');
    expect(onchange).not.toHaveBeenCalled();
});
