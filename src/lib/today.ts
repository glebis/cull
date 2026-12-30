import type { TodayItem } from './api';

export function dayKey(date: Date) {
    return [date.getFullYear(), String(date.getMonth()+1).padStart(2,'0'), String(date.getDate()).padStart(2,'0')].join('-');
}

export function reviewDay(kind: 'today' | 'yesterday', now = new Date()) {
    // Step by local calendar date, including days with a daylight-saving transition.
    const date = new Date(now);
    if (kind === 'yesterday') date.setDate(date.getDate() - 1);
    return dayKey(date);
}

export type MediaScope = 'all' | 'videos' | 'codex-images' | 'generated';

export function visible(items: TodayItem[], day: string, search: string, scope: MediaScope, rangeEnd = '') {
    return items.filter(i => {
        if (day) {
            const key = dayKey(new Date(i.modified));
            if (!(key >= day && key <= (rangeEnd || day))) return false;
        }
        return (scope === 'all' || (scope === 'videos' ? i.video : !i.video && (i.generated || (scope === 'codex-images' && i.codex_project))))
        && [i.title ?? '', i.path].join(' ').toLowerCase().includes(search.trim().toLowerCase());
    });
}

const words = [
    ['one','один','первый'], ['two','два','второй'], ['three','три','третий'],
    ['four','четыре'], ['five','пять'], ['six','шесть'], ['seven','семь'],
    ['eight','восемь'], ['nine','девять'], ['ten','десять']
];
const simple = {
    today:['today','show me everything we generated today','сегодня','покажи всё за сегодня'],
    yesterday:['yesterday','show me everything we generated yesterday','вчера','покажи всё за вчера','покажи все за вчера'],
    playlist:['play all','play all picks','включи все выбранное','включи все выбранное видео'],
    undo:['undo','отмени','отмена'], pause:['pause','пауза'], resume:['play','продолжить'],
    back:['back two seconds','назад на две секунды'], prepare:['prepare share','подготовь к отправке'],
    chat:['open chat','открой чат']
};
type Simple = keyof typeof simple;
type Action = {kind:Simple} | {kind:'note'; text:string} |
    {kind:'mark'|'unmark'|'keep'|'drop'|'first'|'open'|'play'; ids:string[]};

export function parseAction(raw: string, ids: string[]): Action | null {
    const line=raw.trim().replace(/[.!?]+$/,'').toLowerCase();
    for(const [kind, phrases] of Object.entries(simple)) {
        if(phrases.includes(line)) return {kind:kind as Simple};
    }
    const note=raw.trim().match(/^(?:note|заметка)[,:]?\s+(.+)$/i);
    if(note) return {kind:'note', text:note[1]};
    const match=line.match(/^(mark for deletion|mark|unmark|пометь|сними метку|keep|оставь|drop|убери|open|select|открой|выдели|play|включи|first|сначала|put)\s+(.+)$/);
    if(!match) return null;
    const kinds = {'mark for deletion':'mark',mark:'mark',unmark:'unmark',пометь:'mark','сними метку':'unmark',keep:'keep',оставь:'keep',drop:'drop',убери:'drop',open:'open',select:'open',открой:'open',выдели:'open',
        play:'play',включи:'play',first:'first',сначала:'first',put:'first'} as const;
    const kind = kinds[match[1] as keyof typeof kinds];
    if(match[1]==='put' && !match[2].endsWith(' first')) return null;
    const args=match[1]==='put'?match[2].slice(0,-6):match[2];
    const tokens=args.split(/(?:,\s*(?:(?:and|и)\s+)?|\s+(?:and|и)\s+|\s+)/);
    if(tokens.length>1 && !['keep','drop','mark','unmark'].includes(kind)) return null;
    const numbers=tokens.map(t=>/^\d+$/.test(t)?Number(t)-1:words.findIndex(group=>group.includes(t)));
    if(numbers.some(n=>!ids[n])) return null;
    return {kind,ids:[...new Set(numbers.map(n=>ids[n]))]};
}

export function changeSet(before:string[], kind:'keep'|'drop'|'first', ids:string[]) {
    const rest=before.filter(id=>!ids.includes(id));
    return kind==='keep'?[...new Set([...before,...ids])]:kind==='drop'?rest:[...ids,...rest];
}

export function clipDuration(seconds: number | null): string {
    if (!seconds || !Number.isFinite(seconds) || seconds < 0) return '';
    const total = Math.max(1, Math.round(seconds));
    const hours = Math.floor(total / 3600);
    const minutes = Math.floor(total / 60) % 60;
    const pad = (n: number) => String(n).padStart(2, '0');
    return (hours ? hours + ':' + pad(minutes) : minutes) + ':' + pad(total % 60);
}

// Keep versioned IDs for the backend. A Pick follows its original path only
// when that path is present in the current scan, never just a matching name.
export function resolvePicks(ids: string[], paths: Record<string,string>, byPath: Map<string,string>) {
    return [...new Set(ids.map(id => byPath.get(paths[id]) ?? id))];
}
