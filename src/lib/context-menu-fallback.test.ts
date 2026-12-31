// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { claimContextMenu, guardMenuActivation, suppressBrowserMenu } from './context-menu-coordinator';

const close = vi.fn();
let release: () => void;
beforeEach(() => {
    close.mockClear();
    release = claimContextMenu(close);
    window.addEventListener('contextmenu', suppressBrowserMenu);
});
afterEach(() => {
    release();
    document.body.replaceChildren();
    window.removeEventListener('contextmenu', suppressBrowserMenu);
});
function send(html: string, ctrlKey: boolean, handled = false) {
    document.body.innerHTML = html;
    const target = document.body.querySelector('[data-target]') ?? document.body.firstElementChild!;
    if (handled) target.addEventListener('contextmenu', e => e.preventDefault());
    const event = new MouseEvent('contextmenu', { bubbles:true, cancelable:true, ctrlKey, button: ctrlKey ? 0 : 2 });
    target.dispatchEvent(event);
    return event.defaultPrevented;
}
for (const ctrl of [false,true]) {
    it('suppresses blank and non-editing surfaces, ctrl='+ctrl, () => {
        for (const html of ['<canvas>', '<div><img data-target></div>', '<input type=range>', '<input type=file>',
            '<input type=checkbox>', '<button>', '<select>', '<div contenteditable><span data-target contenteditable=false></span></div>']) {
            expect(send(html,ctrl),html).toBe(true);
            expect(close).toHaveBeenCalledOnce();
            close.mockClear();
        }
    });
    it('preserves only native editing and explicitly selectable text, ctrl='+ctrl, () => {
        for (const html of ['<input>', '<textarea>', '<input type=number>', '<input type=password>', '<input type=search>',
            '<section data-native-text-menu><span data-target>path</span></section>', '<div contenteditable><span data-target></span></div>',
            '<div role=menu><input data-target></div>']) expect(send(html,ctrl),html).toBe(false);
        expect(close).not.toHaveBeenCalled();
    });
    it('respects prior handlers and does not dismiss the current menu from inside, ctrl='+ctrl, () => {
        expect(send('<img>',ctrl,true)).toBe(true);
        expect(send('<div role=menu><button data-target></button></div>',ctrl)).toBe(true);
        expect(send('<div popover><span data-target></span></div>',ctrl)).toBe(true);
        expect(close).not.toHaveBeenCalled();
    });
}

it('blocks only Control-click activation in menus without disabling primary actions or text entry', () => {
    document.body.innerHTML = '<div role="menu"><button>Accept</button><input></div><div popover><button>Reset</button></div><canvas></canvas>';
    window.addEventListener('click',guardMenuActivation,true);
    try {
        for (const node of document.querySelectorAll('button,input,canvas')) {
            const action=vi.fn();
            node.addEventListener('click', action);
            node.dispatchEvent(new MouseEvent('click',{bubbles:true,cancelable:true,ctrlKey:true}));
            expect(action).toHaveBeenCalledTimes(node.matches('button')?0:1);
            action.mockClear();
            node.dispatchEvent(new MouseEvent('click',{bubbles:true,cancelable:true}));
            expect(action).toHaveBeenCalledOnce();
        }
    } finally {
        window.removeEventListener('click',guardMenuActivation,true);
    }
});
