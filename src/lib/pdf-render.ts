// Each webview has one renderer. Skip intermediate page turns while it is busy.
export function latestRender<T extends unknown[], R>(render: (...args: T) => Promise<R>) {
    let active: Promise<void> | undefined;
    let latest = 0;
    return async (...args: T): Promise<R> => {
        const request = ++latest;
        if (active) await active;
        if (request !== latest) throw new Error('Superseded PDF render');
        const result = render(...args);
        active = result.then(() => {}, () => {});
        return result;
    };
}

export async function previewPage<T>(index: number, render: () => Promise<T>) {
    try {
        return { frame: await render(), unavailable: false };
    } catch {
        // Only the cover can safely fall back to the catalog thumbnail.
        return { frame: null, unavailable: index !== 0 };
    }
}
