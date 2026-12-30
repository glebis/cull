export type Point = [number, number];
export interface Eye {
    x: number;
    y: number;
    sharpness: number;
    openness: number | null;
    crop: string;
    crop_width: number;
}
export interface Inspection {
    preview: string;
    eyes: [Eye, Eye] | null;
    note: string | null;
}
export interface Frame {
    id: string;
    name: string;
    index: number;
    result?: Inspection;
    error?: string;
    blink?: 'open' | 'closed';
    automatic?: Inspection;
}

export function evidence(frame: Frame) {
    const eyes = frame.result?.eyes;
    if (!eyes) return { score: null, status: frame.error ?? frame.result?.note ?? 'Scanning', eligible: false };
    const [left, right] = eyes;
    const score = Number(Math.min(left.sharpness, right.sharpness).toFixed(2));
    const blink = frame.blink ? frame.blink === 'closed' : eyes.some(eye => eye.openness !== null && eye.openness < 0.16);
    const unknown = !frame.blink && eyes.some(eye => eye.openness === null);
    const status = frame.blink ? (blink ? 'Blink · manual' : 'Open · manual') : blink ? 'Possible blink' : unknown ? 'Blink unknown' : 'No blink flagged';
    return { score, status, eligible: !blink && !unknown && score > 0 };
}

export function rankBurst(frames: Frame[]) {
    const ranked = frames.map(frame => ({ frame, ...evidence(frame) }))
        .sort((a, b) => Number(b.eligible) - Number(a.eligible) || (b.score ?? -1) - (a.score ?? -1) || a.frame.index - b.frame.index);
    const complete = frames.every(f => f.result || f.error);
    const eligible = ranked.filter(item => item.eligible);
    const suggestion = complete && eligible.length >= 2 && eligible[0].score! > eligible[1].score! * 1.05
        ? eligible[0] : null;
    return { ranked, suggestion, complete, comparable: eligible.length };
}
