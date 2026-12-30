#import <Foundation/Foundation.h>
#import <CoreImage/CoreImage.h>

// Only prepare the system decoder. No outputImage, raster or file retained.
void cull_prepare_apple(const char *path) {
    @autoreleasepool {
        @try {
            if (@available(macOS 12.0, *)) {
                NSURL *url = [NSURL fileURLWithPath:[NSString stringWithUTF8String:path]];
                (void)[CIRAWFilter filterWithImageURL:url];
            }
        } @catch (NSException *exception) { /* Optional preparation. */ }
    }
}

static CIImage *scaledPreview(CIImage *image, CGRect b, bool linear) {
    CGFloat scale = MIN(1.0, (linear ? 1024.0 : 2048.0) / MAX(b.size.width,b.size.height));
    image = [image imageByApplyingTransform:CGAffineTransformMakeTranslation(-b.origin.x,-b.origin.y)];
    // A finite input is surrounded by transparent black. Extend only its
    // edge samples for Lanczos, then crop back to the intended pixel bounds.
    // Otherwise a film-base pick near an edge is premultiplied by that halo.
    image = [[image imageByClampingToExtent] imageByApplyingFilter:@"CILanczosScaleTransform"
        withInputParameters:@{@"inputScale":@(scale),@"inputAspectRatio":@1}];
    image = [image imageByCroppingToRect:CGRectMake(0,0,floor(b.size.width*scale),floor(b.size.height*scale))];
    return image;
}

// The caller owns the returned malloc buffer. Prefix the PNG with the two lens flags.
void cull_release_preview(void *p) { free(p); }
unsigned char *cull_apple_preview(const char *path, bool lens, bool linear, size_t *size) {
    @autoreleasepool {
        @try {
            if (@available(macOS 12.0, *)) {
                NSURL *url = [NSURL fileURLWithPath:[NSString stringWithUTF8String:path]];
                CIRAWFilter *raw = [CIRAWFilter filterWithImageURL:url];
                if (!raw) return NULL;
                if (raw.lensCorrectionSupported) {
                    raw.lensCorrectionEnabled = lens;
                    if (raw.lensCorrectionEnabled != lens) return NULL;
                }
                if (linear) {
                    raw.boostAmount=0;
                    raw.boostShadowAmount=0;
                    raw.gamutMappingEnabled=NO;
                }
                CIImage *image = raw.outputImage;
                CGRect b = image.extent;
                if (!image || CGRectIsEmpty(b) || CGRectIsInfinite(b)) return NULL;
                image = scaledPreview(image, b, linear);
                if (!image) return NULL;
                CIContext *ctx = [CIContext contextWithOptions:@{kCIContextWorkingFormat:@(kCIFormatRGBAh),kCIContextCacheIntermediates:@NO}];
                if (!ctx) return NULL;
                if (linear) {
                    size_t w = image.extent.size.width, h = image.extent.size.height;
                    if (!w || !h || w>1024 || h>1024) return NULL;
                    // Flags, two native little-endian u32 dimensions and aligned RGBA Float32.
                    *size = 16 + w*h*16;
                    NSMutableData *bytes = [NSMutableData dataWithLength:*size];
                    unsigned char *dst = bytes.mutableBytes;
                    if (!dst) return NULL;
                    dst[0] = raw.lensCorrectionSupported;
                    dst[1] = raw.lensCorrectionEnabled;
                    ((uint32_t *)dst)[1]=(uint32_t)w;
                    ((uint32_t *)dst)[2]=(uint32_t)h;
                    id rgb = CFBridgingRelease(CGColorSpaceCreateWithName(kCGColorSpaceExtendedLinearSRGB));
                    if (!rgb) return NULL;
                    [ctx render:image toBitmap:dst+16 rowBytes:w*16 bounds:image.extent format:kCIFormatRGBAf colorSpace:(__bridge CGColorSpaceRef)rgb];
                    unsigned char *copy = malloc(*size);
                    if (copy) memcpy(copy,dst,*size);
                    return copy;
                }
                id space = CFBridgingRelease(CGColorSpaceCreateWithName(kCGColorSpaceSRGB));
                NSData *data = [ctx PNGRepresentationOfImage:image format:kCIFormatRGBA8 colorSpace:(__bridge CGColorSpaceRef)space options:@{}];
                if (!data.length || data.length > 24*1024*1024) return NULL;
                unsigned char *out = malloc(data.length+2);
                if (!out) return NULL;
                out[0] = raw.lensCorrectionSupported;
                out[1] = raw.lensCorrectionEnabled;
                memcpy(out+2,data.bytes,data.length);
                *size = data.length+2;
                return out;
            }
        } @catch (NSException *exception) { return NULL; }
        return NULL;
    }
}
