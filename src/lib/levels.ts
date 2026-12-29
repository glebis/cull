// Display-encoded RGBA. RGB counts a pixel once per endpoint even if two channels clip.
export function levels(p:Uint8ClampedArray){
    const bins=[new Uint32Array(256),new Uint32Array(256),new Uint32Array(256)];
    let low=0,high=0;
    for(let i=0;i<p.length;i+=4){
        const r=p[i],g=p[i+1],b=p[i+2];
        bins[0][r]++;bins[1][g]++;bins[2][b]++;
        if(!r||!g||!b)low++;
        if(r===255||g===255||b===255)high++;
    }
    const peak=Math.max(1,...bins.map(x=>Math.max(...x)));
    return {
        low:[low,...bins.map(x=>x[0])],high:[high,...bins.map(x=>x[255])],
        paths:bins.map(x=>'M0 100 '+Array.from(x,(n,i)=>'L'+i+' '+(100-99*Math.sqrt(n/peak)).toFixed(2)).join(' ')+' L255 100 Z')
    };
}
