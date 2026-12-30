// @vitest-environment jsdom
import { afterAll, afterEach, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { emptyWork, projection, type LocalEdits } from '../retouch';
import RetouchEditor from './RetouchEditor.svelte';

const proto=HTMLDialogElement.prototype;
const original=Object.getOwnPropertyDescriptors(proto);
afterAll(()=>{
    for (const key of ['showModal','close'] as const) {
        if(original[key])Object.defineProperty(proto,key,original[key]);
        else Reflect.deleteProperty(proto,key);
    }
});
afterEach(()=>{
    cleanup();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
});

function openEditor(imported?:string) {
    vi.stubGlobal('ResizeObserver',class {observe(){} unobserve(){} disconnect(){}});
    Object.assign(proto,{
        showModal(this:HTMLDialogElement){this.open=true;},
        close(this:HTMLDialogElement){this.open=false;}
    });
    const commit=vi.fn<(value:LocalEdits)=>void>();
    render(RetouchEditor,{
        label:'portrait.RAF',imported,initial:{work:emptyWork(),cuts:[]},commit,dismiss:vi.fn(),
        paint:(canvas)=>{
            canvas.width=400;canvas.height=300;
            return projection(400,300);
        }
    });
    const stage=screen.getByRole('application');
    const canvas=screen.getByLabelText('Retouch preview');
    canvas.getBoundingClientRect=()=>new DOMRect(10,20,400,300);
    stage.setPointerCapture=vi.fn();
    stage.hasPointerCapture=()=>false;
    async function stamp(opts:MouseEventInit={}){
        for (const type of ['pointerdown','pointerup']) {
            await fireEvent(stage,Object.assign(
                new MouseEvent(type,{bubbles:true,clientX:200,clientY:150,button:0,...opts}),
                {pointerId:1,isPrimary:true}
            ));
        }
    }
    return {commit,stamp};
}
const button=(name:string)=>screen.getByRole('button',{name}) as HTMLButtonElement;
const light=(n:number)=>fireEvent.input(screen.getByRole('slider',{name:/Light/}),{target:{value:String(n)}});

it('keeps native Space on Show mask and reserves panning for the photo',async()=>{
    openEditor();
    const overlay=screen.getByRole('checkbox',{name:'Show mask'});
    const stage=screen.getByRole('application');
    const space=()=>new KeyboardEvent('keydown',{key:' ',bubbles:true,cancelable:true});
    overlay.focus();
    expect(await fireEvent(overlay,space())).toBe(true);
    expect(screen.getByText(/Paint the mask/)).toBeTruthy();
    expect(await fireEvent(stage,space())).toBe(false);
    expect(screen.getByText('Drag to pan')).toBeTruthy();
    await fireEvent.keyUp(stage,{key:' '});
    expect(screen.getByText(/Paint the mask/)).toBeTruthy();
});

it('announces the displayed diameter, light and repair mix in their visible units',async()=>{
    openEditor();
    const slider=(name:string)=>screen.getByRole('slider',{name});
    const text=(name:string)=>slider(name).getAttribute('aria-valuetext');
    expect(text('Size')).toBe('1.8%');
    await fireEvent.input(slider('Size'),{target:{value:'62'}});
    expect(text('Size')).toBe('1.24%');
    await light(-.1);
    expect(text('Light')).toBe('-0.10 EV');
    await fireEvent.click(button('Heal'));
    expect(text('Size')).toBe('1.28%');
    await fireEvent.input(slider('Mix'),{target:{value:'64'}});
    expect(text('Mix')).toBe('64%');
    await fireEvent.click(button('Brush'));
    expect(text('Size')).toBe('1.24%');
});

it.each(['Brush','Teeth','Heal'])('drops the interrupted %s gesture when the window resizes',async mode=>{
    vi.spyOn(HTMLElement.prototype,'clientWidth','get').mockReturnValue(400);
    vi.spyOn(HTMLElement.prototype,'clientHeight','get').mockReturnValue(300);
    const {stamp}=openEditor(mode==='Teeth'?'Teeth':undefined);
    if(mode==='Heal')await fireEvent.click(button('Heal'));
    const stage=screen.getByRole('application');
    const point=(type:string,x:number)=>fireEvent(stage,Object.assign(
        new MouseEvent(type,{bubbles:true,clientX:x,clientY:150,buttons:type==='pointerup'?0:1}),
        {pointerId:1,isPrimary:true}
    ));
    await point('pointerdown',190);
    await point('pointermove',214);
    await fireEvent(window,new Event('resize'));
    await point('pointerup',245);
    expect(button('Undo retouch').disabled).toBe(true);
    expect(button('Apply').disabled).toBe(true);

    if(mode==='Heal'){
        await point('pointerdown',190);
        await point('pointerup',245);
    }else await stamp();
    expect(button('Undo retouch').disabled).toBe(false);
    expect(button('Apply').disabled).toBe(false);
});

it('treats an unpainted EV as a tool setting and only applies the intended edit',async()=>{
    const {stamp,commit}=openEditor();
    await fireEvent.click(screen.getByRole('checkbox',{name:'Show mask'}));
    await light(-.1);
    expect(button('Apply').disabled).toBe(true);
    await stamp();
    expect(button('Apply').disabled).toBe(false);
    await fireEvent.click(button('Clear paint'));
    expect(button('Apply').disabled).toBe(true);
    await fireEvent.click(button('Undo retouch'));
    await fireEvent.click(button('Apply'));
    expect(commit).toHaveBeenCalledOnce();
    const {work}=commit.mock.calls[0][0];
    expect(work.ev).toBe(-.1);
    expect(work.strokes.map(s=>s.add)).toEqual([true]);
});

it('ignores a context click and refuses to subtract from an unpainted brush',async()=>{
    const {stamp}=openEditor();
    await stamp({ctrlKey:true});
    await stamp({button:2});
    expect(button('Undo retouch').disabled).toBe(true);
    await stamp({altKey:true});
    expect(button('Apply').disabled).toBe(true);
    expect(button('Clear paint').disabled).toBe(true);
    expect(screen.getByText(/Paint an area first/)).toBeTruthy();
    await fireEvent.click(button('Subtract'));
    await stamp();
    expect(button('Undo retouch').disabled).toBe(true);
});

it('allows restoration of a Session mask only after subtraction',async()=>{
    const {stamp,commit}=openEditor('Teeth');
    await fireEvent.click(button('Restore'));
    await stamp();
    expect(button('Undo retouch').disabled).toBe(true);
    expect(screen.getByText(/Subtract an area first/)).toBeTruthy();
    await stamp({altKey:true});
    expect(button('Apply').disabled).toBe(false);
    await stamp({clientX:193});
    await fireEvent.click(button('Apply'));
    expect(commit.mock.calls[0][0].cuts.map(s=>s.add)).toEqual([false,true]);
});
