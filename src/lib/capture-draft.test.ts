import {expect,it} from 'vitest';
import {fromCos} from './capture-draft';
import {fresh,restore} from './develop';
it('translates composite levels and curve and bounds centered crop',()=>{
 const {recipe:r,skipped}=fromCos({Exposure:'.21',Shadow:'0;0;0;.008',Highlight:'1;1;1;.87',Vignetting:'-1.67|1|0|1',GradationCurve:'0,0;.21,.17;1,1',Width:'400',Height:'300',Crop:'220;150;380;285',Midtone:'0;0;0;.16'});
 expect(r.adjust.basic[2]).toBe(.21);
 expect(r.adjust.levels[0]).toEqual([2,0,222,0,255]);
 expect(r.adjust.points[0]?.[1]).toEqual([54,43]);
 expect(r.adjust.vignette).toBe(-1.67);
 expect(r.crop[0]).toBeCloseTo(10);
 expect(skipped).toEqual(['Midtone']);
 expect(restore(JSON.stringify(r))).toEqual(r);
});
it('rejects invalid fields independently',()=>{
 const {recipe,skipped}=fromCos({Exposure:'Infinity',Shadow:'1',GradationCurve:'0,0;0,1',Crop:'a',Vignetting:'9'});
 expect(recipe).toEqual(fresh()); expect(skipped).toHaveLength(5);
});
