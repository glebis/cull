let activeClose: (() => void) | null = null;

/** Ensures only one contextual menu owns focus anywhere in the app. */
export function claimContextMenu(close: () => void): () => void {
    activeClose?.();
    activeClose = close;
    return () => {
        if (activeClose === close) activeClose = null;
    };
}

export function hasContextMenu(): boolean {
    return activeClose !== null;
}

/** Keep native text commands scoped to actual editors and marked copyable text.
 * WebKit can select a word on secondary click, so selection alone isn't a signal. */
export function allowsNativeTextMenu(target: EventTarget | null): boolean {
    if (!(target instanceof Element)) return false;
    const input = target.closest('input');
    if (input) return ['text','search','password','number','email','url','tel'].includes(input.type);
    if (target.closest('textarea,[data-native-text-menu]')) return true;
    const editable = target.closest('[contenteditable]');
    return !!editable && ['', 'true', 'plaintext-only'].includes(editable.getAttribute('contenteditable')?.toLowerCase() ?? '');
}

export function insideOpenMenu(target: EventTarget | null): boolean {
    return target instanceof Element && !!target.closest('[role="menu"],[popover]');
}

/** Bubble only. Preserve app menus and native editing in both webviews. */
export function suppressBrowserMenu(event: MouseEvent): void {
    if (event.defaultPrevented || allowsNativeTextMenu(event.target)) return;
    event.preventDefault();
    if (!insideOpenMenu(event.target)) activeClose?.();
}

/** WKWebView can send a primary click after a Control-click. Only intercept
 * that activation inside a menu, never the preceding contextmenu event. */
export function guardMenuActivation(event: MouseEvent): void {
    if (event.button !== 0 || !event.ctrlKey || !insideOpenMenu(event.target) ||
        allowsNativeTextMenu(event.target)) return;
    event.preventDefault();
    event.stopPropagation();
}
