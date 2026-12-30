// WKWebView can exit after setItem returns but before the last write reaches disk.
// Keep one committed retry in the same WebKit profile until a subsequent launch
// observes it. Never replay it over a different, newer version.
type Snapshot = { previous: string | null; saved: string };

export function recoverPicks(key: string, checkpoint?: Snapshot): Promise<void> {
    return new Promise((resolve, reject) => {
        const open = indexedDB.open('cull-picks-recovery', 1);
        open.onupgradeneeded = () => open.result.createObjectStore('retry');
        open.onerror = () => reject(open.error);
        open.onsuccess = () => {
            const db = open.result;
            try {
                const tx = db.transaction('retry', 'readwrite', { durability: 'strict' });
                tx.oncomplete = () => resolve();
                tx.onabort = () => reject(tx.error);
                const store = tx.objectStore('retry');
                if (checkpoint) {
                    store.put(checkpoint, key);
                } else {
                    const read = store.get(key);
                    read.onsuccess = () => {
                        const pending: Snapshot | undefined = read.result;
                        if (!pending) return;
                        try {
                            const current = localStorage.getItem(key);
                            if (current === pending.previous && current !== pending.saved) {
                                localStorage.setItem(key, pending.saved);
                            } else {
                                store.delete(key);
                            }
                        } catch {
                            tx.abort();
                        }
                    };
                }
            } catch (error) {
                reject(error);
            } finally {
                db.close();
            }
        };
    });
}
