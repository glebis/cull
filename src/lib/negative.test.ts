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

it('does not treat an unrendered or invalid linear buffer as opaque film',()=>{
 const packet=new ArrayBuffer(16+2*16);
 const size=new DataView(packet);
 size.setUint32(4,2,true);size.setUint32(8,1,true);
 const px=new Float32Array(packet,16);
 expect(()=>linearPacket(packet)).toThrow(/linear RAW/);
 px.set([.8,.5,.2,1,1.02,-.03,.6,1]);
 // A real over/under-range sample can be shown with an explicit warning.
 expect(convertFilm(linearPacket(packet),'mono',null).warnings).toBe(1);
 px[5]=NaN;
 expect(()=>linearPacket(packet)).toThrow(/linear RAW/);
 px[5]=.4;px[7]=0;
 expect(()=>linearPacket(packet)).toThrow(/linear RAW/);
});
