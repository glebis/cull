// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { invoke } from '@tauri-apps/api/core';
import Develop from './Develop.svelte';
import { fresh } from '../develop';
import { recipeKey } from '../develop-master';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('$lib/api', () => ({ getRafSensorPreview: vi.fn() }));

afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    localStorage.clear();
});

async function readyDevelop(viewport?:{width:number;height:number}) {
    // WKWebView can reject toDataURL on a canvas that ever drew the Loupe asset.
    const initial = new Image();
    Object.defineProperties(initial, {
        naturalWidth: {value: 32}, naturalHeight: {value: 24}, complete: {value: true}
    });
    const loupe = new Set<HTMLCanvasElement>();
    const rendered = new Set<HTMLCanvasElement>();
    if(viewport){
        vi.spyOn(HTMLElement.prototype,'clientWidth','get').mockImplementation(function(this:HTMLElement){
            return this.classList.contains('inspection-bounds')?viewport.width:0;
        });
        vi.spyOn(HTMLElement.prototype,'clientHeight','get').mockImplementation(function(this:HTMLElement){
            return this.classList.contains('inspection-bounds')?viewport.height:0;
        });
    }
    vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
    Object.assign(HTMLDialogElement.prototype, {
        showModal(this: HTMLDialogElement) { this.open = true; },
        close(this: HTMLDialogElement) { this.open = false; }
    });
    HTMLElement.prototype.scrollIntoView = vi.fn();
    const pixels = (width: number, height: number) => ({
        width, height, data: new Uint8ClampedArray(width * height * 4)
    });
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(function(this: HTMLCanvasElement) {
        return {
            drawImage: (img: CanvasImageSource) => { if (img === initial) loupe.add(this); },
            rotate: vi.fn(), translate: vi.fn(),
            createImageData: pixels,
            getImageData: (_x: number, _y: number, w: number, h: number) => pixels(w, h),
            putImageData: () => rendered.add(this)
        } as unknown as CanvasRenderingContext2D;
    });
    vi.spyOn(HTMLCanvasElement.prototype, 'toDataURL').mockImplementation(function(this: HTMLCanvasElement) {
        if (loupe.has(this)) throw new DOMException('Loupe surface', 'SecurityError');
        return rendered.has(this) ? 'data:image/png;base64,UkFX' : '';
    });

    const raw = new ArrayBuffer(28 + 32 * 24 * 6);
    const header = new DataView(raw);
    for (const [pos, value] of [[0,32],[4,24],[12,32],[16,24]]) header.setUint32(pos, value, true);
    header.setUint32(8, 0x484c4432);
    header.setFloat64(20, 1, true);
    let resolve!: (packet: ArrayBuffer) => void;
    const pending = new Promise<ArrayBuffer>(r => { resolve = r; });
    vi.mocked(invoke).mockImplementation(async (command, args) => {
        if (command === 'develop_export') return 'test.png';
        const route = (args as {route?: string}).route;
        if (route === 'film') return new ArrayBuffer(0);
        if (route === 'libraw-highlights') return pending;
        throw Error('Unsupported Apple RAW');
    });
    render(Develop, { id:'test', hash:'test', filename:'test.RAF', raf:true, close:vi.fn(), initial });
    expect(loupe.size).toBe(1);
    expect([...loupe][0].hidden).toBe(false);
    const publish = screen.getByRole('button', {name:'Export…'});
    expect(publish.hasAttribute('disabled')).toBe(true);
    resolve(raw);
    await waitFor(() => expect(publish.hasAttribute('disabled')).toBe(false));
    return {publish,loupe};
}

it('keeps the Loupe handoff out of PNG export even when both previews have identical sizes', async () => {
    const {publish,loupe}=await readyDevelop();
    await fireEvent.click(publish);
    await fireEvent.click(screen.getByRole('button', {name:'Export PNG copy'}));
    expect(invoke).toHaveBeenCalledWith('develop_export', expect.objectContaining({png:'UkFX'}));
    expect([...loupe][0].hidden).toBe(true);
});

it('inspects rendered preview pixels without changing the saved recipe or export bitmap',async()=>{
    const initial={...fresh(),libRawHighlights:true};
    const stored=JSON.stringify(initial);
    localStorage.setItem(recipeKey('test','test'),stored);
    await readyDevelop({width:16,height:12});
    const readout=()=>screen.getByLabelText('Preview magnification').textContent;
    const canvas=screen.getByLabelText('Edited preview') as HTMLCanvasElement;
    const click=(name:string)=>fireEvent.click(screen.getByRole('button',{name}));
    const bounds=canvas.parentElement!.querySelector('.inspection-bounds')!;
    bounds.getBoundingClientRect=()=>new DOMRect(0,0,16,12);
    expect(readout()).toBe('50% preview');
    await click('100% preview');
    expect(readout()).toBe('100% preview');
    expect(canvas.style.transform).toBe('translate(0px,0px) scale(2)');
    expect([canvas.width,canvas.height]).toEqual([32,24]);
    await fireEvent(canvas,new WheelEvent('wheel',{bubbles:true,cancelable:true,deltaX:4,deltaY:3}));
    expect(canvas.style.transform).toBe('translate(-4px,-3px) scale(2)');
    const transform=canvas.style.transform;
    await click('Crop & straighten');
    expect(canvas.style.transform).toBe('');
    expect(screen.queryByLabelText('Preview magnification')).toBeNull();
    await click('Cancel');
    expect(canvas.style.transform).toBe(transform);
    expect(localStorage.getItem(recipeKey('test','test'))).toBe(stored);
    expect((screen.getByRole('button',{name:'Undo'}) as HTMLButtonElement).disabled).toBe(true);
    await click('Export…');
    expect(canvas.style.transform).toBe('');
    await click('Export PNG copy');
    expect(invoke).toHaveBeenCalledWith('develop_export',expect.objectContaining({png:'UkFX'}));
    expect([canvas.width,canvas.height]).toEqual([32,24]);
});

it('retains Original after Apply and offers the inverse of a rotated 4:5 crop', async () => {
    await readyDevelop();
    const click=(name:string)=>fireEvent.click(screen.getByRole('button',{name}));
    const lock=()=>screen.getByLabelText('Crop aspect') as HTMLSelectElement;
    await click('Crop & straighten');
    await fireEvent.change(lock(),{target:{value:'-1'}});
    await click('Apply crop');
    await click('Crop & straighten');
    expect(lock().value).toBe('-1');
    await fireEvent.change(lock(),{target:{value:'0.8'}});
    await click('Apply crop');
    await click('Rotate right');
    await click('Crop & straighten');
    expect(lock().selectedOptions[0].textContent).toBe('5:4');
    await click('Reset frame');
    expect(lock().value).toBe('0');
    await click('Undo');
    expect(lock().value).toBe('1.25');
});

it('shows the bounds of a custom MCP aspect in the preview and the crop tool', async () => {
    const recipe={...fresh(),libRawHighlights:true,cropAspect:1.2};
    localStorage.setItem(recipeKey('test','test'), JSON.stringify(recipe));
    await readyDevelop();
    const preview=screen.getByLabelText('Edited preview') as HTMLCanvasElement;
    expect([preview.width,preview.height]).toEqual([29,24]);
    await fireEvent.click(screen.getByRole('button',{name:'Crop & straighten'}));
    const lock=screen.getByLabelText('Crop aspect') as HTMLSelectElement;
    expect(lock.selectedOptions[0].textContent).toBe('1.2:1');
    expect([preview.width,preview.height]).toEqual([32,24]);
    await fireEvent.click(screen.getByRole('button',{name:'Cancel'}));
    expect([preview.width,preview.height]).toEqual([29,24]);
    expect(JSON.parse(localStorage.getItem(recipeKey('test','test'))!)).toEqual(recipe);
});


// A real window can change between pointer-down and release (tiling, display
// change). Do not mix origins from the old photo with the new pixel scale.
async function cropGesture() {
    await readyDevelop();
    const canvas=screen.getByLabelText('Edited preview');
    canvas.setPointerCapture=vi.fn();
    await fireEvent.click(screen.getByRole('button',{name:'Crop & straighten'}));
    const frame=screen.getByRole('button',{name:'Crop frame'});
    frame.setPointerCapture=vi.fn();
    frame.parentElement!.getBoundingClientRect=frame.getBoundingClientRect=canvas.getBoundingClientRect=()=>new DOMRect(172,112,856,642);
    const point=(type:string,x:number,y:number,el=frame,ctrlKey=false)=>fireEvent(el,Object.assign(
        new MouseEvent(type,{bubbles:true,clientX:x,clientY:y,ctrlKey,buttons:type==='pointerup'?0:1}),
        {pointerId:11,isPrimary:true}
    ));
    const undo=()=>screen.getByRole('button',{name:'Undo'}) as HTMLButtonElement;
    return {canvas,frame,point,undo};
}

it('fits the overlay to the visible photo before a ResizeObserver callback or an immediate drag', async()=>{
    const {frame,point,undo}=await cropGesture();
    expect(frame.parentElement!.parentElement!.style.getPropertyValue('--photo-width')).toBe('32px');
    expect(Number(frame.parentElement!.parentElement!.style.getPropertyValue('--photo-ratio'))).toBeCloseTo(4/3);
    await point('pointerdown',386,272.5);
    await point('pointerup',814,593.5);
    expect(undo().disabled).toBe(false);
    await fireEvent.click(screen.getByRole('button',{name:'Apply crop'}));
    expect(grade().crop).toEqual([25,25,25,25]);
});

it('cancels an interrupted frame on resize and accepts the next complete gesture',async()=>{
    const {frame,point,undo}=await cropGesture();
    await point('pointerdown',379,289);
    await point('pointermove',439,369);
    await fireEvent(window,new Event('resize'));
    await point('pointerup',482,422);
    expect(undo().disabled).toBe(true);
    await point('pointerdown',379,289,frame,true);
    await point('pointerup',482,422,frame,true);
    expect(undo().disabled).toBe(true);
    await point('pointerdown',379,289);
    await point('pointerup',482,422);
    expect(undo().disabled).toBe(false);
});

it('does not straighten from stale screen coordinates after the window resizes',async()=>{
    const {point,canvas,undo}=await cropGesture();
    await fireEvent.click(screen.getByRole('button',{name:'Straighten'}));
    await point('pointerdown',423,294,canvas);
    await point('pointermove',530,280,canvas);
    await fireEvent(window,new Event('resize'));
    await point('pointerup',562,277,canvas);
    expect(undo().disabled).toBe(true);
    await point('pointerdown',423,294,canvas);
    await point('pointerup',562,277,canvas);
    expect(undo().disabled).toBe(false);
    expect((screen.getByLabelText('Angle') as HTMLInputElement).value).toBe('6.97');
});

const grade = () => JSON.parse(localStorage.getItem(recipeKey('test', 'test'))!);
const neutralCube = 'LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n';
const press = (name:string) => fireEvent.click(screen.getByRole('button',{name}));
const supply = (name:string, getText:()=>Promise<string>) =>
    fireEvent.change(screen.getByLabelText('Load LUT'),{target:{files:[{name,size:140,text:getText}]}});

it('keeps typed white balance in single kelvins, aligned with the keyboard slider and saved recipe', async()=>{
    await readyDevelop();
    const kelvin=screen.getByLabelText('Kelvin value') as HTMLInputElement;
    const slider=screen.getByLabelText('Kelvin') as HTMLInputElement;
    await fireEvent.change(kelvin,{target:{value:'5364'}});
    expect(grade().adjust.basic[0]).toBe(5364);
    expect(kelvin.value).toBe('5364');
    expect(slider.value).toBe('5364');
    expect(slider.getAttribute('aria-valuetext')).toBe('5364 K');
    await fireEvent.input(slider,{target:{value:'5365'}});
    expect(grade().adjust.basic[0]).toBe(5365);
    expect(kelvin.value).toBe('5365');
    await fireEvent.change(kelvin,{target:{value:'15000'}});
    expect(kelvin.value).toBe('12000');
    expect(slider.value).toBe('12000');
    expect(grade().adjust.basic[0]).toBe(12000);
    await fireEvent.dblClick(slider);
    expect(kelvin.value).toBe('5500');
    expect(slider.getAttribute('aria-valuetext')).toBe('5500 K');
});

it('resets Fuji intensity and starts a new custom LUT at full strength',async()=>{
    await readyDevelop();
    await fireEvent.change(screen.getByLabelText('Fuji look'),{target:{value:'slide-v1'}});
    await press('Before');
    await fireEvent.input(screen.getByLabelText('Fuji LUT mix'),{target:{value:'44'}});
    expect(screen.getByRole('button',{name:'Before',pressed:false})).toBeTruthy();
    expect(grade().amount).toBe(44);
    await press('Reset fuji look');
    expect(grade()).toMatchObject({look:'off',amount:100,lut:''});
    await press('Import LUT…');
    await supply('Neutral.cube',async()=>neutralCube);
    await waitFor(()=>expect(grade()).toMatchObject({amount:100,label:'Neutral.cube'}));
    await press('Before');
    await fireEvent.input(screen.getByLabelText('Mix'),{target:{value:'33'}});
    expect(screen.getByRole('button',{name:'Before',pressed:false})).toBeTruthy();
    await press('Reset custom lut');
    expect(grade()).toMatchObject({amount:100,lut:'',label:''});
    await press('Undo');
    expect(grade()).toMatchObject({amount:33,label:'Neutral.cube'});
    await press('Redo');
    expect(grade()).toMatchObject({amount:100,label:''});
});

it('keeps LUT warnings at the picker, rejects F-Log and never replaces a valid table on error',async()=>{
    localStorage.setItem(recipeKey('test','test'),JSON.stringify({...fresh(),libRawHighlights:true,amount:44}));
    await readyDevelop();
    await press('Import LUT…');
    await supply('Neutral.cube',async()=>neutralCube);
    await waitFor(()=>expect(grade().label).toBe('Neutral.cube'));
    expect(grade().amount).toBe(100);
    const saved=grade();
    await press('Replace LUT…');
    const block=screen.getByLabelText('Load LUT').closest('[data-tool]');
    await supply('Bad.cube',async()=>'LUT_3D_SIZE 2\n0 0 0');
    await waitFor(()=>expect(block?.querySelector('[role=alert]')?.textContent).toContain('Incomplete'));
    expect(grade()).toEqual(saved);
    await supply('F-Log.cube',async()=>neutralCube);
    await waitFor(()=>expect(block?.querySelector('[role=alert]')?.textContent).toContain('F-Log'));
    expect(grade()).toEqual(saved);
    await press('Cancel');
    expect(block?.querySelector('[role=alert]')).toBeNull();
    expect(screen.queryByLabelText('Load LUT')).toBeNull();
});

it('ignores an unfinished LUT read after cancellation and reopening',async()=>{
    await readyDevelop();
    let complete!:(s:string)=>void;
    const text=new Promise<string>(resolve=>{complete=resolve});
    await press('Import LUT…');
    await supply('Slow.cube',()=>text);
    await press('Cancel');
    await press('Import LUT…');
    await supply('Second.cube',async()=>neutralCube);
    await waitFor(()=>expect(grade().label).toBe('Second.cube'));
    complete(neutralCube);
    await text;
    await Promise.resolve();
    expect(grade().label).toBe('Second.cube');
});

it.each(['mono','colour'])('keeps the last good RAW, recipe and Undo stack if %s requires an unavailable linear decode',async mode=>{
    const {publish}=await readyDevelop();
    await press('Rotate right');
    const saved=grade();
    const select=screen.getByLabelText('Film mode') as HTMLSelectElement;
    const tools=select.closest('[data-tool]');
    await fireEvent.change(select,{target:{value:mode}});
    await waitFor(()=>expect(tools?.querySelector('[role=alert]')?.textContent).toContain('linear RAW'));
    expect(grade()).toEqual(saved);
    expect(select.value).toBe('off');
    expect(publish.hasAttribute('disabled')).toBe(false);
    expect(screen.queryByText(/Render failed/)).toBeNull();
    expect(screen.getByText(/LibRaw · highlights protected/)).toBeTruthy();
    await press('Undo');
    expect(grade().turns).toBe(0);
    await press('Redo');
    expect(grade()).toEqual(saved);
});

it('only commits a negative after the linear packet is valid and restores the chosen positive renderer',async()=>{
    localStorage.setItem('develop.renderer.v1',JSON.stringify({route:'compat',lens:true}));
    const {publish}=await readyDevelop();
    await press('Rotate left');
    const saved=grade();
    vi.stubGlobal('ImageData',class {
        constructor(public data:Uint8ClampedArray,public width:number,public height:number){}
    });
    const packet=new ArrayBuffer(16+8*6*16);
    const view=new DataView(packet);
    view.setUint32(4,8,true);
    view.setUint32(8,6,true);
    const emulsion=[.79,.48,.23].map(Math.fround);
    const data=new Float32Array(packet,16);
    for(let i=0;i<data.length;i+=4)data.set([...emulsion,1],i);
    const select=screen.getByLabelText('Film mode') as HTMLSelectElement;
    const renderer=screen.getByLabelText('RAW renderer') as HTMLSelectElement;
    vi.mocked(invoke).mockResolvedValueOnce(new ArrayBuffer(16));
    await fireEvent.change(select,{target:{value:'mono'}});
    await waitFor(()=>expect(select.disabled).toBe(false));
    expect(grade()).toEqual(saved);
    expect(renderer.value).toBe('compat');
    let finish!:(packet:ArrayBuffer)=>void;
    vi.mocked(invoke).mockReturnValueOnce(new Promise(resolve=>{finish=resolve}));
    await fireEvent.change(select,{target:{value:'mono'}});
    expect(publish.hasAttribute('disabled')).toBe(true);
    expect(grade()).toEqual(saved);
    finish(packet);
    await waitFor(()=>expect(grade().film).toBe('mono'));
    expect(renderer.value).toBe('apple');
    expect(screen.getByText(/Linear Apple RAW/)).toBeTruthy();
    expect(publish.hasAttribute('disabled')).toBe(false);
    await fireEvent.change(select,{target:{value:'colour'}});
    expect(grade().film).toBe('colour');
    expect(publish.hasAttribute('disabled')).toBe(true);
    const image=screen.getByLabelText('Edited preview');
    image.getBoundingClientRect=()=>new DOMRect(10,20,80,60);
    const tap=(x:number,button=0,ctrlKey=false)=>fireEvent(image,Object.assign(
        new MouseEvent('pointerdown',{bubbles:true,clientX:x,clientY:50,button,ctrlKey}),{isPrimary:true}
    ));
    // Right-click and Control-click are context gestures on macOS.
    await tap(50,2);
    expect(grade().mask).toBeNull();
    await tap(50,0,true);
    expect(grade().mask).toBeNull();
    await tap(20);
    expect(screen.getByText(/2 pixels inside/)).toBeTruthy();
    expect(grade().mask).toBeNull();
    await tap(50);
    expect(grade().mask).toEqual(emulsion);
    expect(publish.hasAttribute('disabled')).toBe(false);
    await press('Pick film base');
    expect(publish.hasAttribute('disabled')).toBe(true);
    await press('Cancel pick');
    expect(publish.hasAttribute('disabled')).toBe(false);
    expect(grade().mask).toEqual(emulsion);
    await fireEvent.change(select,{target:{value:'off'}});
    await waitFor(()=>expect(publish.hasAttribute('disabled')).toBe(false));
    expect(grade()).toEqual(saved);
    expect(renderer.value).toBe('compat');
    expect(JSON.parse(localStorage.getItem('develop.renderer.v1')!).route).toBe('compat');
});
