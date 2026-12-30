// @vitest-environment jsdom
import { expect, it, vi } from 'vitest';
import { fitPixels, paintAtFit, sampleFactor } from './capture-fit';

it('fits a JPEG and RAF preview identically at 1× and Retina scale without stretching a crop',()=>{
    for (const ratio of [1,2]) {
        const fit=fitPixels(11648,8736,[352,279],ratio);
        expect(fit).toEqual([352*ratio,264*ratio]);
        expect(fitPixels(2048,1536,[352,279],ratio)).toEqual(fit);
        expect(fitPixels(3024,4032,[350,208],ratio)).toEqual([156*ratio,208*ratio]);
    }
    expect(fitPixels(11648,8736,[1200,900],3)).toEqual([2160,1620]);
    expect(fitPixels(11648,8736,[0,0],1)).toEqual([1,1]);
});

it('limits scratch memory and keeps the requested sample grid on integer centers',()=>{
    expect(sampleFactor(11648,8736,358,269)).toBe(4);
    expect(sampleFactor(2048,1536,358,269)).toBe(4);
    expect(sampleFactor(2048,1536,720,540)).toBe(2);
    expect(sampleFactor(11648,8736,1600,1200)).toBe(1);
    expect(sampleFactor(320,240,490,380)).toBe(1);
});

it('draws the requested floating-point area with the same sampling for a canvas and JPEG',()=>{
    const ctx={drawImage:vi.fn(),imageSmoothingEnabled:false,imageSmoothingQuality:'low'};
    const canvas={width:3,height:1,getContext:vi.fn(()=>ctx)} as unknown as HTMLCanvasElement;
    for (const name of ['img','canvas'] as const) {
        const src=document.createElement(name);
        paintAtFit(canvas,src,[131,186.25,600,450],[310,210],2);
        expect(canvas.getContext).toHaveBeenCalledWith('2d',{colorSpace:'srgb'});
        expect(ctx.imageSmoothingEnabled).toBe(true);
        expect(ctx.imageSmoothingQuality).toBe('high');
        expect(ctx.drawImage).toHaveBeenLastCalledWith(src,131,186.25,600,450,0,0,560,420);
        expect([canvas.width,canvas.height]).toEqual([560,420]);
    }
});
