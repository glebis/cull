type Collections = Record<string, string[]>;
type Snapshot = {
    name: string;
    sets: Collections;
    pickPaths: Record<string, string>;
    marked: string[];
    notes: Record<string, {at: number; text: string}[]>;
    history: {set: string; at: string; path: string}[];
    locale: string;
};

function same(a: unknown, b: unknown) {
    return JSON.stringify(a) === JSON.stringify(b);
}

export function copyName(name: string, ...sources: Collections[]) {
    const taken = new Set(sources.flatMap(s => Object.keys(s).map(k => k.toLowerCase())));
    let n = 2;
    while (taken.has(`${name} (${n})`.toLowerCase())) n++;
    return `${name} (${n})`;
}

// Preserve the saved version, including collections created in other windows.
// Only fork differing lists. A stale, untouched list must never replace a newer one.
export function keepBoth(base: Snapshot | null, remote: Snapshot, local: Snapshot): Snapshot {
    const sets = {...remote.sets};
    let name = local.name;
    for (const [key, ids] of Object.entries(local.sets)) {
        if (same(ids, sets[key])) continue;
        if (key !== local.name && same(ids, base?.sets[key])) continue;
        const fork = Object.hasOwn(sets, key) &&
            (key === local.name || !same(sets[key], base?.sets[key]));
        const dest = fork ? copyName(key, sets, local.sets) : key;
        sets[dest] = [...ids];
        if (key === local.name) name = dest;
    }

    // Private notes append, share history prepends. Keep additions from both.
    const notes = {...remote.notes};
    for (const [id, entries] of Object.entries(local.notes)) {
        const saved = notes[id] ?? [];
        const additions = entries.slice(base?.notes?.[id]?.length ?? 0);
        notes[id] = [...saved, ...additions.filter(note => !saved.some(n => same(n, note)))];
    }
    const history = remote.history ?? [];
    const added = local.history.slice(0, Math.max(0, local.history.length - (base?.history?.length ?? 0)));
    const original = base?.marked ?? [];
    const marked = (remote.marked ?? []).filter(id => !original.includes(id) || local.marked.includes(id));
    return {
        ...remote, name, sets, notes,
        pickPaths: {...local.pickPaths, ...remote.pickPaths},
        history: [...added.filter(item => !history.some(h => same(item, h))), ...history],
        marked: [...new Set([...marked, ...local.marked.filter(id => !original.includes(id))])],
        locale: local.locale !== base?.locale ? local.locale : remote.locale ?? local.locale,
    };
}
