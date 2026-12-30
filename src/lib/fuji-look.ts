// Cull's own display-sRGB interpretations. Coefficients travel with the export
// job, so a change of preset also invalidates the rendered raster cache.
export const looks = {
    off: [0,0,0],
    provia: [.06,.04,0],
    velvia: [.16,.22,0],
    astia: [-.10,-.04,.08]
} as const;
export type Look = keyof typeof looks;

// JPEG APP1 → TIFF ExifIFD → Fujifilm MakerNote (little-endian relative offsets).
// Never label a missing or malformed tag as Standard.
export function cameraFilm(bytes:Uint8Array): string {
    try {
        const d=new DataView(bytes.buffer,bytes.byteOffset,bytes.byteLength);
        if(d.getUint16(0)!==0xffd8)return '';
        for(let i=2;bytes[i]===255;){
            const marker=bytes[i+1];
            if(marker===0xda||marker===0xd9)return '';
            const end=i+2+d.getUint16(i+2);
            if(end<=i+3||end>bytes.length)return '';
            const start=i+10;
            i=end;
            if(marker!==225||d.getUint32(start-6)!==0x45786966||d.getUint16(start-2))continue;
            const t=new DataView(bytes.buffer,bytes.byteOffset+start,end-start);
            const le=t.getUint16(0)===0x4949;
            if((!le&&t.getUint16(0)!==0x4d4d)||t.getUint16(2,le)!==42)return '';
            function entry(offset:number,tag:number,type:number,little:boolean){
                const count=t.getUint16(offset,little);
                for(let j=offset+2;j<offset+2+count*12;j+=12){
                    if(t.getUint16(j,little)===tag&&t.getUint16(j+2,little)===type&&
                        (type===7||t.getUint32(j+4,little)===1))return j+8;
                }
                throw Error('Missing tag');
            }
            const exif=t.getUint32(entry(t.getUint32(4,le),0x8769,4,le),le);
            const note=t.getUint32(entry(exif,0x927c,7,le),le);
            if(t.getUint32(note)!==0x46554a49||t.getUint32(note+4)!==0x46494c4d)return '';
            const fuji=note+t.getUint32(note+8,true);
            const saturation=t.getUint16(entry(fuji,0x1003,3,true),true);
            if(saturation===0x310)return 'Sepia';
            if(saturation>=0x300){
                const family=saturation&0xff00, filter=saturation&255;
                if((family!==0x300&&family!==0x500)||filter>3)return '';
                return (family===0x500?'ACROS':'Monochrome')+['',' + Red',' + Yellow',' + Green'][filter];
            }
            const modes:Record<number,string>={0:'PROVIA',0x120:'ASTIA',0x200:'Velvia',0x400:'Velvia',
                0x500:'PRO Neg. Std',0x501:'PRO Neg. Hi',0x600:'Classic Chrome',0x700:'ETERNA',0x800:'Classic Neg.',
                0x900:'ETERNA Bleach Bypass',0xa00:'Nostalgic Neg.',0xb00:'REALA ACE',0xc00:'FORTE CHROME'};
            return modes[t.getUint16(entry(fuji,0x1401,3,true),true)]??'';
        }
    } catch {return ''}
    return '';
}

// Menu names are independent of stable saved recipe IDs.
export const filmGroups = [
    ['Standard', [
        ['provia','PROVIA'], ['velvia','Velvia'], ['astia','ASTIA'],
        ['ace-v1','REALA ACE'], ['forte-v1','FORTE CHROME']
    ]],
    ['Portrait', [['std-v1','PRO Neg. Std'], ['hi-v1','PRO Neg. Hi']]],
    ['Negative', [['classic-neg-v1','Classic Neg.'], ['neg-v1','Nostalgic Neg.']]],
    ['Documentary and cinema', [
        ['chrome-v1','Classic Chrome'], ['cine-v1','ETERNA'], ['bleach-v1','ETERNA Bleach Bypass']
    ]],
    ['Monochrome', [['acros-v1','ACROS'], ['mono-v1','Monochrome'], ['sepia-v1','Sepia']]]
] as const;
export const filters = [['','Standard'],['ye','Yellow'],['r','Red'],['g','Green']] as const;
export function filterFamily(id:string){
    return /^(acros|mono)(?:-(ye|r|g))?-v1$/.exec(id);
}
export function shotId(name:string){
    for(const [,items] of filmGroups)for(const [id,title] of items){
        if(name===title)return id;
        if(filterFamily(id))for(const [suffix,filter] of filters)
            if(suffix&&name===title+' + '+filter)return id.replace('-v1','-'+suffix+'-v1');
    }
    return '';
}
