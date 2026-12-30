// Linear sRGB from Apple RAW with boost disabled. This is a simple transmission
// inversion, not a sensitometric density model or a scanner calibration.
export type Film='off'|'mono'|'colour';
export type Linear={width:number;height:number;data:Float32Array};
export function linearPacket(buffer:ArrayBuffer):Linear{
    if(buffer.byteLength<16)throw Error('Invalid linear RAW buffer');
    const header=new DataView(buffer),width=header.getUint32(4,true),height=header.getUint32(8,true);
    if(!width||!height||width>1024||height>1024||buffer.byteLength!==16+width*height*16)
        throw Error('Invalid linear RAW buffer');
    const data=new Float32Array(buffer,16);
    // A renderer can leave a zero-filled or partial RGBA buffer. Never
    // invert transparent black into a plausible white positive. Real scene
    // values outside 0..1 stay intact for the clipping warnings.
    for(let i=0;i<data.length;i+=4){
        if(!Number.isFinite(data[i])||!Number.isFinite(data[i+1])||
           !Number.isFinite(data[i+2])||!(Math.abs(data[i+3]-1)<.001))
            throw Error('Incomplete linear RAW preview');
    }
    return {width,height,data};
}
export function sampleBorder(src:Linear,x:number,y:number){
    const {width:w,height:h,data}=src;
    const values:number[][]=[[],[],[]];
    if(x<2||y<2||x>=w-2||y>=h-2)throw Error('Pick at least 2 pixels inside the scan');
    for(let j=y-2;j<=y+2;j++)for(let i=x-2;i<=x+2;i++)for(let k=0;k<3;k++){
        const v=data[(j*w+i)*4+k];
        if(!Number.isFinite(v)||v<=0.001||v>=0.995)throw Error('Base too dark or near clipping. Pick a clean film border.');
        values[k].push(v);
    }
    return values.map(a=>a.sort((a,b)=>a-b)[12]);
}
const encode=(v:number)=>255*(v<=0.0031308?12.92*v:1.055*Math.pow(v,1/2.4)-0.055);
export function convertFilm(src:Linear,mode:Film,mask:number[]|null){
    if(mode==='colour'&&!mask)throw Error('Pick unexposed film first');
    if(mask&&(mask.length!==3||mask.some(v=>!Number.isFinite(v)||v<=0.001||v>=0.995)))throw Error('Invalid film base');
    const pixels=new Uint8ClampedArray(src.data.length);
    let warnings=0;
    for(let i=0;i<pixels.length;i+=4){
        let unsafe=false;
        const read=(c:number)=>{
            const v=src.data[i+c];
            if(!Number.isFinite(v)||v<=0||v>=1)unsafe=true;
            return Number.isFinite(v)?Math.max(0,Math.min(1,v/(mode==='colour'?mask![c]:1))):0;
        };
        const r=read(0),g=read(1),b=read(2);
        if(unsafe)warnings++;
        if(mode==='mono'){
            const v=encode(1-(.2126*r+.7152*g+.0722*b));
            pixels[i]=pixels[i+1]=pixels[i+2]=v;
        }else{
            pixels[i]=encode(mode==='colour'?1-r:r);
            pixels[i+1]=encode(mode==='colour'?1-g:g);
            pixels[i+2]=encode(mode==='colour'?1-b:b);
        }
        pixels[i+3]=255;
    }
    return {pixels,warnings};
}
