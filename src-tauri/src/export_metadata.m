#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>

// ImageIO properties only; no raster decoding, input modification or time-zone
// conversion. Return the camera-local EXIF DateTimeOriginal when available.
bool cull_export_capture_date(const char *path, char *out, size_t capacity) {
    if (!path || !out || capacity < 20) return false;
    @autoreleasepool {
        @try {
            NSString *filename = [NSString stringWithUTF8String:path];
            if (!filename) return false;
            NSURL *url = [NSURL fileURLWithPath:filename];
            NSDictionary *options = @{(__bridge id)kCGImageSourceShouldCache: @NO};
            __attribute__((objc_precise_lifetime)) id owner = CFBridgingRelease(
                CGImageSourceCreateWithURL((__bridge CFURLRef)url, (__bridge CFDictionaryRef)options));
            CGImageSourceRef src = (__bridge CGImageSourceRef)owner;
            if (!src || CGImageSourceGetCount(src) == 0) return false;
            NSDictionary *props = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src, 0,
                (__bridge CFDictionaryRef)options));
            NSDictionary *exif = props[(__bridge id)kCGImagePropertyExifDictionary];
            NSString *date = exif[(__bridge id)kCGImagePropertyExifDateTimeOriginal];
            if (![date isKindOfClass:[NSString class]] || date.length != 19) return false;
            return [date getCString:out maxLength:capacity encoding:NSASCIIStringEncoding];
        } @catch (NSException *exception) {
            return false;
        }
    }
}
