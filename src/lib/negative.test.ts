import {expect,it} from 'vitest';
import {convertFilm,sampleBorder,linearPacket} from './negative';
it('inverts in linear light before encoding the positive and keeps input unchanged',()=>{
 const src={width:4,height:1,data:Float32Array.from([0,.5,1,NaN].flatMap(x=>[x,x,x,1]))}, copy=src.data.slice();
 const {pixels,warnings}=convertFilm(src,'mono',null);
 expect([pixels[0],pixels[4],pixels[8]]).toEqual([255,188,0]);
 expect(warnings).toBe(3);expect(src.data).toEqual(copy);
 expect(()=>linearPacket(new ArrayBuffer(16))).toThrow();
});
it('rebalance from the median of a clean orange border, refuse clipped patches',()=>{
 const src={width:6,height:5,data:Float32Array.from(Array.from({length:30},()=>[.8,.5,.2,1]).flat())};
 src.data.set([.4,.25,.1,1],20);
 const mask=sampleBorder(src,2,2);
 const p=convertFilm(src,'colour',mask).pixels;
 expect([...p.slice(20,23)]).toEqual([188,188,188]);
 expect([...p.slice(0,3)]).toEqual([0,0,0]);
 src.data[0]=1;expect(()=>sampleBorder(src,2,2)).toThrow();
 expect(()=>convertFilm(src,'colour',null)).toThrow();
});
