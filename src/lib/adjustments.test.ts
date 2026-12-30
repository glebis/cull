import {it,expect} from 'vitest';
import {fresh,grade,restore} from './develop';
import {neutral,interpolate,transfer,sample,fields} from './adjustments';
it('leaves legacy recipes on the original path',()=>{
 const r=fresh(),old=JSON.parse(JSON.stringify(r));delete old.adjust;
 expect(restore(JSON.stringify(old))).toEqual(r);
 expect(transfer(r.adjust,r.curves).length).toBe(0);
});
it('adjusts exposure in linearized sRGB and normalizes a neutral sample',()=>{
 const r=fresh();r.adjust.basic[2]=1;
 const p=new Uint8ClampedArray([128,128,128,222]);grade(p,r,null);
 expect([...p]).toEqual([176,176,176,222]);
 r.adjust.basic[2]=0;
 r.adjust.basic.splice(0,2,...neutral(130,100,92));
 p.set([130,100,92]);grade(p,r,null);
 expect(Math.max(...p.slice(0,3))-Math.min(...p.slice(0,3))).toBeLessThanOrEqual(1);
 expect(()=>neutral(0,100,110)).toThrow();
});
it('keeps mapped levels precise, preserves monotonicity and rejects invalid points',()=>{
 const r=fresh();r.adjust.levels[1]=[2,0,222,10,240];
 const d=transfer(r.adjust,r.curves);
 expect(sample(d,4,2/255)*255).toBeCloseTo(10);
 expect(sample(d,4,112/255)*255).toBeCloseTo(125);
 expect(sample(d,4,222/255)*255).toBeCloseTo(240);
 expect(new Set(Array.from({length:4096},(_,i)=>sample(d,4,i/4095))).size).toBeGreaterThan(3000);
 const points=Array.from({length:256},(_,x)=>interpolate([[0,0],[30,100],[130,101],[255,255]],x));
 expect(points.every((n,i)=>!i||n>=points[i-1])).toBe(true);
 r.adjust.points[0]=[[0,0],[0,20],[255,255]];
 expect(()=>restore(JSON.stringify(r))).toThrow();
});
it('persists each independent correction and changes the ramp',()=>{
 fields.forEach((f,i)=>{
  const r=fresh();r.adjust.basic[i]=f[2];
  const p=new Uint8ClampedArray([16,35,61,255,124,145,98,255,210,220,200,255]),q=p.slice();
  grade(q,restore(JSON.stringify(r)),null);expect(q).not.toEqual(p);
 });
});
import {vignette} from './adjustments';
it('applies symmetric elliptical or circular falloff in crop coordinates',()=>{
 const r=fresh(),p=new Uint8ClampedArray(9*5*4).fill(128);
 vignette(p,9,5,r.adjust);expect(p.every(v=>v===128)).toBe(true);
 r.adjust.vignette=-1.67;vignette(p,9,5,r.adjust);
 expect(p[0]).toBe(p.at(-4));expect(p[0]).toBeLessThan(80);expect(p[4*22]).toBe(128);
 expect(p[4*4]).toBe(p[4*18]);expect(p[3]).toBe(128);
 r.adjust.circular=true;p.fill(128);vignette(p,9,5,r.adjust);
 expect(p[4*4]).toBe(p[4*20]);expect(p[4*4]).toBeGreaterThan(p[4*18]);
});
