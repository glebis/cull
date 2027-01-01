#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>

// Decode a JPEG directly at cache size. All failures defer to Cull's Rust decoder.
bool cull_jpeg_thumbnail(const uint8_t *bytes, size_t len, uint32_t edge,
                         uint8_t *output, size_t capacity, uint32_t *width, uint32_t *height) {
    if (!edge || edge > 4096) return false;
    @autoreleasepool {
        @try {
            NSData *data = [NSData dataWithBytes:bytes length:len];
            __attribute__((objc_precise_lifetime)) id owner = CFBridgingRelease(CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL));
            CGImageSourceRef src = (__bridge CGImageSourceRef)owner;
            if (!src || !CGImageSourceGetType(src) || !CFEqual(CGImageSourceGetType(src), CFSTR("public.jpeg")))
                return false;
            NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src, 0, NULL));
            uint32_t w = [props[(__bridge id)kCGImagePropertyPixelWidth] unsignedIntValue];
            uint32_t h = [props[(__bridge id)kCGImagePropertyPixelHeight] unsignedIntValue];
            if (!w || !h || MAX(w, h) <= edge || (uint64_t)w * h > 150000000)
                return false;

            // The encoded image boundary applies EXIF orientation once on both
            // the scaled and full-resolution paths. Rust also ignores ICC.
            // Avoid converting wide-gamut, CMYK or grayscale sources on just this path.
            NSString *profile = props[(__bridge id)kCGImagePropertyProfileName];
            NSDictionary *exif = props[(__bridge id)kCGImagePropertyExifDictionary];
            NSNumber *colorSpace = exif[(__bridge id)kCGImagePropertyExifColorSpace];
            if (colorSpace && colorSpace.unsignedIntValue != 1)
                return false;
            if (![props[(__bridge id)kCGImagePropertyColorModel] isEqual:(__bridge id)kCGImagePropertyColorModelRGB] ||
                (profile && ![profile isEqualToString:@"sRGB IEC61966-2.1"]))
                return false;
            NSDictionary *options = @{
                (__bridge id)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
                (__bridge id)kCGImageSourceCreateThumbnailWithTransform: @YES,
                (__bridge id)kCGImageSourceShouldCacheImmediately: @YES,
                (__bridge id)kCGImageSourceThumbnailMaxPixelSize: @(edge),
            };
            __attribute__((objc_precise_lifetime)) id image = CFBridgingRelease(CGImageSourceCreateThumbnailAtIndex(
                src, 0, (__bridge CFDictionaryRef)options));
            if (!image || CGImageSourceGetStatusAtIndex(src, 0) != kCGImageStatusComplete)
                return false;

            // Match image::resize rounding even when ImageIO truncates an odd dimension.
            double scale = (double)edge / MAX(w, h);
            uint32_t tw = MAX(1, round(w * scale)), th = MAX(1, round(h * scale));
            // ImageIO transforms the scaled raster; EXIF 5–8 swap its axes.
            uint32_t orientation = [props[(__bridge id)kCGImagePropertyOrientation] unsignedIntValue];
            if (orientation >= 5 && orientation <= 8) {
                uint32_t swap = tw; tw = th; th = swap;
            }
            if ((size_t)tw * th * 4 > capacity) return false;
            __attribute__((objc_precise_lifetime)) id rgb = CFBridgingRelease(CGColorSpaceCreateWithName(kCGColorSpaceSRGB));
            if (!rgb) return false;
            __attribute__((objc_precise_lifetime)) id context = CFBridgingRelease(CGBitmapContextCreate(output, tw, th, 8, tw * 4,
                (__bridge CGColorSpaceRef)rgb, kCGBitmapByteOrder32Big | (CGBitmapInfo)kCGImageAlphaPremultipliedLast));
            if (!context) return false;
            CGContextDrawImage((__bridge CGContextRef)context, CGRectMake(0, 0, tw, th),
                               (__bridge CGImageRef)image);
            // A failed draw must not turn into a black cache entry.
            for (size_t i = 3; i < (size_t)tw * th * 4; i += 4)
                if (output[i] != 255) return false;
            *width = tw;
            *height = th;
            return true;
        } @catch (NSException *exception) {
            return false;
        }
    }
}
