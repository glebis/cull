// @vitest-environment jsdom
import { expect, it, vi } from 'vitest';
import { installDevelopZoomGestures } from './develop-zoom-gestures';

it('anchors modified wheel and native cumulative magnification, deduplicating wheel during pinch', () => {
    const stage = document.createElement('div'), bounds = document.createElement('div');
    bounds.getBoundingClientRect = () => new DOMRect(100, 50, 800, 600);
    stage.append(bounds);
    const pan = vi.fn(), magnify = vi.fn(), enabled = vi.fn(()=>true);
    const controller = installDevelopZoomGestures(stage, bounds, {enabled, magnify, pan});
    const wheel = (options: WheelEventInit) => stage.dispatchEvent(new WheelEvent('wheel', {
        cancelable: true, clientX: 600, clientY: 280, ...options,
    }));
    const pinch = (type:string, scale:number) => stage.dispatchEvent(Object.assign(
        new Event(type,{cancelable:true}), {scale,clientX:600,clientY:280}
    ));
    try {
        expect(wheel({deltaX:30,deltaY:-15})).toBe(false);
        expect(pan).toHaveBeenLastCalledWith({x:-30,y:15});
        expect(magnify).not.toHaveBeenCalled();
        wheel({deltaY:-30,ctrlKey:true});
        expect(magnify).toHaveBeenLastCalledWith(expect.closeTo(Math.exp(30/110)),{x:100,y:-70});
        magnify.mockClear();
        pinch('gesturestart',1);
        pinch('gesturechange',1.25);
        wheel({deltaY:-100,ctrlKey:true});
        pinch('gesturechange',2);
        expect(magnify.mock.calls).toEqual([[1.25,{x:100,y:-70}],[1.6,{x:100,y:-70}]]);
        pinch('gestureend',2);
        wheel({deltaY:-1,deltaMode:1});
        expect(magnify).toHaveBeenCalledTimes(3);
        enabled.mockReturnValue(false);
        wheel({deltaY:10});
        expect(wheel({deltaY:-10,ctrlKey:true})).toBe(false);
        expect(pinch('gesturestart',1)).toBe(false);
        expect(magnify).toHaveBeenCalledTimes(3);
        expect(pan).toHaveBeenCalledTimes(1);
    } finally {controller.dispose();}
    wheel({deltaY:10});
    expect(pan).toHaveBeenCalledTimes(1);
});

it('owns one touch stream, pans its midpoint, and resets on cancellation', () => {
    const stage = document.createElement('div'), bounds = document.createElement('div');
    bounds.getBoundingClientRect = () => new DOMRect(0,0,500,500);
    stage.append(bounds);
    const magnify=vi.fn(),pan=vi.fn();
    const controller=installDevelopZoomGestures(stage,bounds,{enabled:()=>true,magnify,pan});
    const touch=(type:string,left:number,right:number)=>stage.dispatchEvent(Object.assign(
        new Event(type,{cancelable:true}),{touches:[{clientX:left,clientY:200},{clientX:right,clientY:200}]}
    ));
    try{
        touch('touchstart',100,200);
        touch('touchmove',90,240);
        expect(magnify).toHaveBeenLastCalledWith(1.5,{x:-100,y:-50});
        expect(pan).toHaveBeenLastCalledWith({x:15,y:0});
        stage.dispatchEvent(Object.assign(new Event('gesturestart',{cancelable:true}),{scale:1,clientX:200,clientY:200}));
        stage.dispatchEvent(Object.assign(new Event('gesturechange',{cancelable:true}),{scale:3,clientX:200,clientY:200}));
        expect(magnify).toHaveBeenCalledTimes(1);
        touch('touchcancel',90,240);
        touch('touchmove',60,270);
        expect(magnify).toHaveBeenCalledTimes(1);
    } finally {controller.dispose();}
});
