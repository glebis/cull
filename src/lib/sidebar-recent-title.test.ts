import { describe, expect, it } from 'vitest';
import { recentTitle } from './sidebar-utils';

describe('Recent title presentation', () => {
    it('keeps the calendar day and separates a valid date from the name', () => {
        expect(recentTitle('20240229 Ufer', 2024, 'en-GB')).toEqual({
            title: 'Ufer', iso: '2024-02-29', label: '29 Feb',
        });
        expect(recentTitle('20240229 Ufer', 2026, 'en-GB').label).toBe('29 Feb 2024');
        expect(recentTitle('20260209 SD import', 2026, 'en-US').label).toBe('Feb 9');
    });

    it.each(['20250229 Ufer', '20261301 Studio', '20260001 Wrong', '20260209',
        '20260209a', 'Winter selects', '20260101   ', '20260431 Ufer'])('preserves %s', name => {
        expect(recentTitle(name)).toEqual({ title: name });
    });
});
