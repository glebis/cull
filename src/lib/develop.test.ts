import {expect,it} from 'vitest';
import {fresh,grade,parseCube,restore} from './develop';
const swap='LUT_3D_SIZE 2\n0 0 0\n0 0 1\n0 1 0\n0 1 1\n1 0 0\n1 0 1\n1 1 0\n1 1 1';
it('preserves identity, swaps red/blue at interior and endpoints, leaves alpha',()=>{
 const p=new Uint8ClampedArray([27,192,80,123,255,0,0,255]);
 const r=fresh(),copy=p.slice();grade(p,r,null);expect(p).toEqual(copy);
 grade(p,r,parseCube(swap));expect([...p]).toEqual([80,192,27,123,0,0,255,255]);
});
it('applies the master before channels and round trips',()=>{
 const r=fresh();r.curves[0][2]=192;r.curves[1][3]=5;
 const p=new Uint8ClampedArray([128,128,128,255]);grade(p,restore(JSON.stringify(r)),null);
 expect([...p]).toEqual([5,192,192,255]);
});
it('fails closed on malformed LUTs and invalid crops',()=>{
 for(const bad of ['',swap+'\n0 0 0',swap.replace('1 1 1','1 NaN 1'),swap.replace('SIZE 2','SIZE 99'),'DOMAIN_MIN -1 -1 -1\n'+swap])expect(()=>parseCube(bad)).toThrow();
 expect(()=>restore(JSON.stringify({...fresh(),crop:[80,0,60,0]}))).toThrow();
});
import {rotatedBounds,levelDelta} from './develop';
it('ignores short guides and treats nearly vertical lines as uprights',()=>{
 expect(levelDelta(5,2)).toBeNull();
 expect(levelDelta(2,100)).toBeCloseTo(1.146,2);
 expect(levelDelta(-100,-10)).toBeCloseTo(levelDelta(100,10)!,5);
});
it('keeps rotated corners inside the oriented original',()=>{
 expect(rotatedBounds(120,80,1,0).width).toBe(80);
 for(const t of [0,1,2,3])for(const deg of [-45,-7,0,23,45]){
   const b=rotatedBounds(2048,1536,t,deg),c=Math.abs(Math.cos(b.radians)),s=Math.abs(Math.sin(b.radians));
   expect(b.width*c+b.height*s).toBeLessThanOrEqual(2048.001);
   expect(b.width*s+b.height*c).toBeLessThanOrEqual(1536.001);
 }
});
it('accepts a generated identity cube without changing colour or alpha',()=>{
 const rows=['TITLE "Synthetic identity"','DOMAIN_MIN 0 0 0','DOMAIN_MAX 1 1 1','LUT_3D_SIZE 2'];
 for(const b of [0,1])for(const g of [0,1])for(const r of [0,1])rows.push([r,g,b].join(' '));
 const p=new Uint8ClampedArray([21,31,189,127,255,255,255,255,0,0,0,255]),copy=p.slice();
 grade(p,fresh(),parseCube(rows.join('\n')));expect(p).toEqual(copy);
});

import { EditHistory } from './develop-history';
import { cameraFilm } from './fuji-look';
it('undoes a gesture once and drops redo after a new edit',()=>{
 const h=new EditHistory<number>(0,Object.is);
 h.record(10); h.record(11,1); h.record(12,1); h.record(12);
 expect(h.step(false)).toBe(10);expect(h.step(false)).toBe(0);
 expect(h.step(true)).toBe(10);h.record(20);expect(h.canRedo).toBe(false);
 h.record(22,2);h.record(20,2);expect(h.step(false)).toBe(10);
});
it('keeps the Fuji interpretation independent of curves, negatives and baked previews',()=>{
 const r=fresh();r.look='provia';
 const p=new Uint8ClampedArray([192,64,64,255]),copy=p.slice();
 grade(p,r,null,false);expect(p).toEqual(copy);
 grade(p,restore(JSON.stringify(r)),null);expect(p[0]).toBeGreaterThan(192);expect(p[1]).toBeLessThan(64);
 r.film='mono';grade(copy,r,null);expect([...copy]).toEqual([192,64,64,255]);
 expect(restore(JSON.stringify({...fresh(),look:undefined})).look).toBe('off');
 expect(cameraFilm(Uint8Array.of(255,216,255,225,0,15))).toBe('');
});

import {centered,resizeCrop} from './crop-frame';
it('resizes and translates the whole oriented crop with fractional margins',()=>{
 const box=resizeCrop([0,0,0,0],'nw',11.25,8.75);
 expect(box).toEqual([11.25,8.75,0,0]);
 expect(restore(JSON.stringify({...fresh(),crop:box})).crop).toEqual(box);
 expect(resizeCrop(box,'move',-50,-50)).toEqual([0,0,11.25,8.75]);
 expect(resizeCrop(box,'se',-120,-120)).toEqual([11.25,8.75,83.75,86.25]);
});
it('keeps all eight grips inside a rotated portrait and holds square aspect',()=>{
 for(const grip of ['n','nw','w','sw','s','se','e','ne']){
  const [l,t,r,b]=resizeCrop(centered(600,800,1),grip,25,15,4/3);
  expect(Math.min(l,t,r,b)).toBeGreaterThanOrEqual(0);
  expect((100-l-r)*6).toBeCloseTo((100-t-b)*8,3);
 }
});

import {drawCrop} from './crop-frame';
it('draws a crop in either direction and keeps the anchor when constrained',()=>{
 expect(drawCrop(12,10,75,80)).toEqual([12,10,25,20]);
 expect(drawCrop(75,80,12,10)).toEqual([12,10,25,20]);
 expect(drawCrop(80,10,120,70,2)).toEqual([80,10,0,80]);
 expect(drawCrop(15,9,16,10)).toEqual([0,0,0,0]);
});

import {tonePresets,toneName,identity} from './develop';
it('round trips editable RGB presets with monotone gradients and independent channels',()=>{
 for(const preset of tonePresets){
  const r=fresh();r.curves[0]=[...preset.points];r.curves[1][2]=145;
  const parsed=restore(JSON.stringify(r));
  expect(toneName(parsed.curves[0])).toBe(preset.name);
  expect(parsed.curves[1][2]).toBe(145);
  const ramp=new Uint8ClampedArray(Array.from({length:256},(_,v)=>[v,v,v,255]).flat());
  grade(ramp,parsed,null);
  for(let n=1;n<256;n++)expect(ramp[n*4+1]).toBeGreaterThanOrEqual(ramp[(n-1)*4+1]);
  expect(identity().map(v=>ramp[v*4+1])).toEqual(preset.points);
  parsed.curves[0][2]++;expect(toneName(parsed.curves[0])).toBe('Custom');
 }
});
it('preserves explicit aspect locks and leaves legacy freeform crops unlocked',()=>{
 const recipe={...fresh(),crop:[12.5,0,12.5,0]};
 expect(restore(JSON.stringify(recipe)).cropAspect).toBeUndefined();
 expect(restore(JSON.stringify({...recipe,cropAspect:1})).cropAspect).toBe(1);
 expect(()=>restore(JSON.stringify({...recipe,cropAspect:0}))).toThrow();
});
