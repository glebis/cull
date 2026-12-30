// macOS · run from the repository root, with a private output location
// xcrun clang -O3 -fno-strict-aliasing -fobjc-arc tests/native/develop-film-smoke.m src-tauri/src/master.m -framework CoreImage -framework Foundation -framework CoreGraphics -o "$TMPDIR/cull-film-test"
// Synthetic Core Image and linear sensor-domain values only. No camera or files.
#import "../../src-tauri/src/develop.m"
#include <assert.h>
#include <math.h>
#include <stdio.h>

extern bool cull_positive(float *src, size_t count, const float *mask, bool mono);

// A colour negative is sampled right at the film edge. Lanczos must not mix
// transparency into a uniform unexposed border (or into a regular preview).
static bool flatField(CIContext *ctx, CGColorSpaceRef rgb, int w, int h, bool linear) {
    CGRect bounds = CGRectMake(17, 31, w, h);
    CIColor *base = [CIColor colorWithRed:.79 green:.48 blue:.23 alpha:1];
    CIImage *patch = [[CIImage imageWithColor:base] imageByCroppingToRect:bounds];
    CIImage *image = scaledPreview(patch, patch.extent, linear);
    size_t width = image.extent.size.width, height = image.extent.size.height;
    CGFloat scale = MIN(1., (linear ? 1024. : 2048.) / MAX(w, h));
    assert(width && height && width == floor(w * scale) && height == floor(h * scale));
    assert(image.extent.origin.x == 0 && image.extent.origin.y == 0);
    float *data = calloc(width * height * 4, sizeof(float));
    assert(data);
    [ctx render:image toBitmap:data rowBytes:width*16 bounds:image.extent format:kCIFormatRGBAf colorSpace:rgb];
    size_t errors = 0;
    float peak = 0, alphaError = 0;
    const float *center = data + (height / 2 * width + width / 2) * 4;
    assert(center[0] > center[1] && center[1] > center[2] && center[2] > .01);
    for (size_t i = 0; i < width * height; ++i) {
        const float *p = data + 4 * i;
        // One half-float ULP near 1.0 is still opaque at PNG precision.
        alphaError = fmaxf(alphaError, fabsf(p[3] - 1));
        if (!isfinite(p[3]) || fabsf(p[3] - 1) >= .001f) errors++;
        for (int j = 0; j < 3; ++j) {
            assert(isfinite(p[j]));
            peak = fmaxf(peak, fabsf(p[j] - center[j]));
        }
    }
    free(data);
    printf("%s %dx%d → %zux%zu  alpha errors %zu  peak alpha Δ %.7f  largest RGB difference %.7f\n",
           linear ? "linear" : "ordinary", w, h, width, height, errors, alphaError, peak);
    return errors == 0 && peak <= .001f;
}

static void ramp(bool mono) {
    const int count = 4097;
    float *source = calloc(count * 4, sizeof(float));
    assert(source);
    const float base[] = {.79f, .48f, .23f};
    for (int i = 0; i < count; ++i) {
        const float t = (float)i / (count - 1);
        for (int j = 0; j < 3; ++j) source[i*4+j] = t * (mono ? 1 : base[j]);
        source[i*4+3] = 1;
    }
    assert(cull_positive(source, count, base, mono));
    const uint16_t *output = (const uint16_t *)source;
    for (int i = 0; i < count; ++i) {
        assert(output[i*4+3] == 65535);
        const double v = 1. - (double)i / (count-1);
        const double encoded = v <= .0031308 ? 12.92*v : 1.055*pow(v, 1./2.4)-.055;
        for (int j = 0; j < 3; ++j) {
            assert(labs(output[i*4+j] - lround(encoded*65535)) <= 1);
            if (i) assert(output[i*4+j] < output[(i-1)*4+j]);
        }
    }
    source[1] = NAN;
    assert(!cull_positive(source, 1, base, mono));
    free(source);
    printf("%s · 4097 distinct RGB16 steps within one code, NaN rejected\n", mono ? "mono" : "colour");
}

int main(void) {
    @autoreleasepool {
        CIContext *ctx = [CIContext contextWithOptions:@{kCIContextWorkingFormat:@(kCIFormatRGBAh),
                                                         kCIContextCacheIntermediates:@NO}];
        CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceExtendedLinearSRGB);
        assert(ctx && rgb);
        bool ok = true;
        for (int k = 0; k < 2; ++k) @autoreleasepool {
            ok &= flatField(ctx, rgb, 11648, 8736, k);
            ok &= flatField(ctx, rgb, 11662, 8752, k);
            ok &= flatField(ctx, rgb, 3037, 5095, k);
            ok &= flatField(ctx, rgb, 480, 640, k);
            ramp(k);
        }
        CGColorSpaceRelease(rgb);
        return ok ? 0 : 1;
    }
}
