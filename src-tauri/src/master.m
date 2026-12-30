#import <CoreImage/CoreImage.h>
#import <Foundation/Foundation.h>
#include <math.h>

static inline float unit(float x) { return fmaxf(0, fminf(1, x)); }
static inline uint16_t encodePositive(float x) {
    return lroundf(65535 * (x <= .0031308f ? 12.92f*x : 1.055f*powf(x,1/2.4f)-.055f));
}

// In-place forward compaction. Every source pixel is read before the shorter write.
bool cull_positive(float *src, size_t count, const float *mask, bool mono) {
    uint16_t *dst=(uint16_t *)src;
    for (size_t i=0;i<count;i++,src+=4,dst+=4) {
        float v[3];
        for(int k=0;k<3;k++) {
            if (!isfinite(src[k])) return false;
            v[k]=unit(src[k]/(mono?1:mask[k]));
        }
        float y=.2126f*v[0]+.7152f*v[1]+.0722f*v[2];
        for(int k=0;k<3;k++) dst[k]=encodePositive(unit(1-(mono?y:v[k])));
        dst[3]=65535;
    }
    return true;
}

// Full-size top-down RGBA16 sRGB. Film conversion precedes geometry and grading.
uint16_t *cull_master_source(const char *path, bool raw, bool lens, int film,
                             const float *mask, uint32_t *w, uint32_t *h) {
    void *pixels=NULL;
    @autoreleasepool {
        @try {
            if (@available(macOS 12.0,*)) {
                NSURL *url=[NSURL fileURLWithPath:[NSString stringWithUTF8String:path]];
                CIImage *im;
                if (raw) {
                    CIRAWFilter *f=[CIRAWFilter filterWithImageURL:url];
                    if(!f) return NULL;
                    if(f.lensCorrectionSupported) {
                        f.lensCorrectionEnabled=lens;
                        if(f.lensCorrectionEnabled!=lens) return NULL;
                    }
                    if(film) { f.boostAmount=0; f.boostShadowAmount=0; f.gamutMappingEnabled=NO; }
                    im=f.outputImage;
                } else {
                    im=[CIImage imageWithContentsOfURL:url options:@{kCIImageApplyOrientationProperty:@YES}];
                }
                CGRect b=im.extent;
                if(!im || CGRectIsInfinite(b) || CGRectIsEmpty(b) || b.size.width>30000 ||
                   b.size.height>30000 || b.size.width*b.size.height>150000000) return NULL;
                *w=b.size.width; *h=b.size.height;
                CIContext *ctx=[CIContext contextWithOptions:@{kCIContextWorkingFormat:@(kCIFormatRGBAf),kCIContextCacheIntermediates:@NO}];
                id cs=CFBridgingRelease(CGColorSpaceCreateWithName(film?kCGColorSpaceExtendedLinearSRGB:kCGColorSpaceSRGB));
                if(!ctx || !cs) return NULL;
                size_t stride=*w*(film?16:8), count=(size_t)*w * *h;
                pixels=calloc(*h,stride);
                if(!pixels) return NULL;
                [ctx render:im toBitmap:pixels rowBytes:stride bounds:b format:film?kCIFormatRGBAf:kCIFormatRGBA16 colorSpace:(__bridge CGColorSpaceRef)cs];
                // A failed render must not become a valid-looking black master.
                for(size_t i=3;i<count*4;i+=4) {
                    if(film ? !(fabsf(((float*)pixels)[i]-1.f)<1e-5f) : ((uint16_t*)pixels)[i]!=65535) {
                        free(pixels); return NULL;
                    }
                }
                if(film && !cull_positive(pixels,count,mask,film==1)) { free(pixels);return NULL; }
                return pixels;
            }
        } @catch(NSException *exception) { free(pixels); }
        return NULL;
    }
}

static inline float lerp(float x,float y,float t){ return x+(y-x)*t; }
static inline float curve(const uint8_t *p,float v){
    float a=v*255;
    int i=MIN(3,(int)(a/64));
    return lerp(p[i],p[i+1],(a-i*64)/(i==3?63:64))/255;
}

// Coordinates refer to pixel centres in a top-left raster, as in Canvas2D.
// Shared float tables from adjustments.ts. Preserve the old unadjusted fast path.
static inline float mapped(const float *d,int c,float x){
    float f=unit(x)*4080;
    int i=MIN(4079,(int)f);
    const float *p=d+c*4081+i;
    return lerp(p[0],p[1],f-i);
}
void cull_master_grade(const uint16_t *src,int channels,int width,int height,
                       uint16_t *out,int w,int h,double ox,double oy,double radians,
                       const uint8_t *curves,float vignette,bool circular,const float *d,const float *look,const float *lut,int n,float amount) {
    // Integer-aligned, ungraded crops preserve every 16-bit code directly.
    static const uint8_t identity[5]={0,64,128,192,255};
    int left=(int)(ox+(width-1)*.5),top=(int)(oy+(height-1)*.5);
    const int styled=look[0]!=0||look[1]!=0||look[2]!=0;
    if(!vignette && !d && !styled && radians==0 && (!n || amount==0) && left>=0 && top>=0 && left+w<=width && top+h<=height &&
       !memcmp(curves,identity,5) && !memcmp(curves+5,identity,5) &&
       !memcmp(curves+10,identity,5) && !memcmp(curves+15,identity,5)) {
        for(int j=0;j<h;j++) {
            const uint16_t *row=src+((top+j)*width+left)*channels;
            if(channels==3) memcpy(out,row,w*3*sizeof(uint16_t));
            else for(int i=0;i<w;i++){
                out[3*i]=row[4*i];out[3*i+1]=row[4*i+1];out[3*i+2]=row[4*i+2];
            }
            out+=w*3;
        }
        return;
    }
    float vw=MAX(1,w-1),vh=MAX(1,h-1);
    float weight=circular?vw*vw/(vw*vw+vh*vh):.5f;
    double c=cos(radians),s=sin(radians);
    for(int j=0;j<h;j++) for(int i=0;i<w;i++,out+=3) {
        double x=(ox+i)*c+(oy+j)*s+(width-1)*.5;
        double y=(oy+j)*c-(ox+i)*s+(height-1)*.5;
        x=fmin(width-1,fmax(0,x)); y=fmin(height-1,fmax(0,y));
        int a=x,b=y,dx=a+1<width?channels:0,dy=b+1<height?channels*width:0;
        const uint16_t *p=src+(b*width+a)*channels;
        float v[3],t[3]; int idx=0,step=3;
        for(int k=0;k<3;k++,p++) {
            float r=lerp(lerp(*p,p[dx],x-a),lerp(p[dy],p[dy+dx],x-a),y-b)/65535;
            v[k]=r;
        }
        if(d){
            for(int k=0;k<3;k++)v[k]=mapped(d,k,v[k]);
            const float *q=d+8*4081;
            float y=.2126f*v[0]+.7152f*v[1]+.0722f*v[2],h=1-y,m=4*y*h;
            float shift=m*((y-.5f)*q[0]*.8f+.28f*q[1]+.45f*y*y*q[3]+.45f*h*h*q[4])
                       +.22f*(y*y*y*y*q[5]+h*h*h*h*q[6]);
            for(int k=0;k<3;k++)v[k]=unit(y+shift+(1+q[2])*(v[k]-y));
        }
        // Display-referred look before user curves and .cube, as in develop.ts.
        if(styled){
            float y=.2126f*v[0]+.7152f*v[1]+.0722f*v[2];
            float shift=(4*look[0]*(y-.5f)+look[2])*y*(1-y);
            for(int k=0;k<3;k++)v[k]=unit(v[k]+look[1]*(v[k]-y)+shift);
        }
        float lumaShift=0;
        if(d){
            float y=.2126f*v[0]+.7152f*v[1]+.0722f*v[2];
            lumaShift=mapped(d,7,y)-y;
        }
        for(int k=0;k<3;k++){
            v[k]=d?mapped(d,4+k,mapped(d,3,v[k]+lumaShift)):curve(curves+5*(k+1),curve(curves,v[k]));
            if(n) {
                float f=v[k]*(n-1);
                int m=MIN(n-2,(int)f);
                idx+=step*m;step*=n;t[k]=f-m;
            }
        }
        float gain=1,ev=0;
        if(vignette){
            float u=2*i/vw-1,z=2*j/vh-1,r2=weight*u*u+(1-weight)*z*z;
            ev=vignette*r2*r2;gain=exp2f(ev/2.4f);
        }
        for(int k=0;k<3;k++) {
            if(n) {
                const float *q=lut+idx+k;
                float layer[2];
                for(int z=0;z<2;z++) {
                    const float *r=q+z*3*n*n;
                    layer[z]=lerp(lerp(r[0],r[3],t[0]),lerp(r[3*n],r[3*n+3],t[0]),t[1]);
                }
                v[k]=lerp(v[k],lerp(layer[0],layer[1],t[2]),amount);
            }
            if(vignette){
                float x=unit(v[k]),hi=(x+.055f)*gain-.055f;
                if(x>.04045f&&hi>.04045f)v[k]=hi;
                else{
                    float l=(x<=.04045f?x/12.92f:powf((x+.055f)/1.055f,2.4f))*exp2f(ev);
                    out[k]=encodePositive(unit(l));continue;
                }
            }
            out[k]=lroundf(unit(v[k])*65535);
        }
    }
}

// Uniform fit with white padding or fill with movable crop. Integrate source
// footprints on minification and bilinearly interpolate on enlargement.
void cull_place(const uint16_t *src,int w,int h,uint16_t *out,int W,int H,bool fill,
                double px,double py) {
    double sx=(double)W/w,sy=(double)H/h,scale=fill?fmax(sx,sy):fmin(sx,sy);
    double dx=(W-w*scale)*px,dy=(H-h*scale)*py,r=.5/scale;
    for(int j=0;j<H;j++) for(int i=0;i<W;i++,out+=3) {
        double x=(i+.5-dx)/scale,y=(j+.5-dy)/scale;
        if(x<0||x>=w||y<0||y>=h){out[0]=out[1]=out[2]=65535;continue;}
        if(scale>=1) {
            x=fmax(0,x-.5);y=fmax(0,y-.5);
            int a=x,b=y,u=a+1<w?3:0,v=b+1<h?w*3:0;
            const uint16_t *p=src+3*(b*w+a);
            for(int k=0;k<3;k++,p++) out[k]=lroundf(lerp(lerp(*p,p[u],x-a),lerp(p[v],p[v+u],x-a),y-b));
        } else {
            double l=fmax(0,x-r),t=fmax(0,y-r),right=fmin(w,x+r),bottom=fmin(h,y+r);
            double sum[3]={0};
            for(int b=t;b<bottom;b++)for(int a=l;a<right;a++){
                double area=(fmin(right,a+1)-fmax(l,a))*(fmin(bottom,b+1)-fmax(t,b));
                for(int k=0;k<3;k++)sum[k]+=area*src[3*(b*w+a)+k];
            }
            for(int k=0;k<3;k++)out[k]=lround(sum[k]/((right-l)*(bottom-t)));
        }
    }
}
