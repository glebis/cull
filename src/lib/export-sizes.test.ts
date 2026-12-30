import {it,expect} from 'vitest';
import {sizes,place,aspect} from './export-sizes';
it('keeps separate photo, page and print targets',()=>{
    expect(sizes.map(x=>[x.w,x.h])).toEqual([[1080,1440],[1080,1350],[1080,1080],[1080,1920],[1584,396],[3840,2160],[2480,3508],[3508,4961]]);
    expect(aspect(1584,396)).toBe('4:1');
    expect(aspect(1080,1440)).toBe('3:4');
});
it('fits without stretch and positions a banner crop',()=>{
    expect(place(1080,1440,4000,3000,false,50,50)).toEqual([0,315,1080,810]);
    expect(place(1584,396,4000,3000,true,50,25)).toEqual([0,-198,1584,1188]);
});
