export type Size = {group:string,title:string,w:number,h:number,source?:string};
const instagram='https://srt.facebook.com/help/instagram/1631821640426723';
// Roles describe still-image delivery targets. A target is a canvas, never a stretch.
export const sizes:Size[]=[
    {group:'Instagram',title:'Portrait 3:4',w:1080,h:1440,source:instagram},
    {group:'Instagram',title:'Portrait 4:5',w:1080,h:1350,source:instagram},
    {group:'Instagram',title:'Square',w:1080,h:1080,source:instagram},
    {group:'Instagram',title:'Story still',w:1080,h:1920},
    {group:'Pages',title:'LinkedIn banner',w:1584,h:396,source:'https://www.linkedin.com/help/linkedin/answer/a549049'},
    {group:'Pages',title:'YouTube thumbnail',w:3840,h:2160,source:'https://support.google.com/youtube/answer/72431'},
    {group:'Print',title:'A4',w:2480,h:3508},
    {group:'Print',title:'A3',w:3508,h:4961},
];
export function aspect(w:number,h:number){
    if(!w||!h)return '';
    let a=w,b=h;
    while(b){const r=a%b;a=b;b=r;}
    return w/a>50||h/a>50?(w/h).toFixed(3)+':1':w/a+':'+h/a;
}
export function place(W:number,H:number,w:number,h:number,fill:boolean,x:number,y:number){
    const scale=(fill?Math.max:Math.min)(W/w,H/h);
    return [(W-w*scale)*x/100,(H-h*scale)*y/100,w*scale,h*scale] as const;
}
