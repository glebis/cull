#include <errno.h>
#include <unistd.h>
#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <ImageIO/ImageIO.h>

// The worker writes either page sizes in points or one lossless sRGB raster.
static CGRect visibleBox(CGPDFPageRef page) {
    return CGRectIntersection(CGPDFPageGetBoxRect(page, kCGPDFCropBox),
                              CGPDFPageGetBoxRect(page, kCGPDFMediaBox));
}

static CGSize visibleSize(CGPDFPageRef page) {
    CGRect crop = visibleBox(page);
    if (CGRectIsEmpty(crop) || !isfinite(crop.size.width) || !isfinite(crop.size.height))
        return CGSizeZero;
    if (CGPDFPageGetRotationAngle(page) % 180)
        return CGSizeMake(crop.size.height, crop.size.width);
    return crop.size;
}

static bool drawPage(CGPDFPageRef page, unsigned edge, int fd) {
    CGSize size = visibleSize(page);
    if (!size.width || !edge || edge > 4096) return false;
    double scale = edge / MAX(size.width, size.height);
    if (!isfinite(scale)) return false;
    CGRect dest = CGRectMake(0, 0, MAX(1, round(size.width * scale)),
                             MAX(1, round(size.height * scale)));
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef ctx = CGBitmapContextCreate(NULL, dest.size.width, dest.size.height,
                                             8, 0, rgb, (CGBitmapInfo)kCGImageAlphaNoneSkipLast);
    CGColorSpaceRelease(rgb);
    if (!ctx) return false;
    CGContextSetRGBFillColor(ctx, 1, 1, 1, 1);
    CGContextFillRect(ctx, dest);
    // Apply the raster scale separately. Core Graphics can center a page at
    // its original point size when given a larger destination rectangle.
    CGContextScaleCTM(ctx, dest.size.width / size.width, dest.size.height / size.height);
    CGRect points = CGRectMake(0, 0, size.width, size.height);
    CGContextConcatCTM(ctx, CGPDFPageGetDrawingTransform(page, kCGPDFCropBox, points, 0, true));
    CGContextClipToRect(ctx, visibleBox(page));
    CGContextDrawPDFPage(ctx, page);
    CGImageRef image = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (!image) return false;
    NSMutableData *data = [NSMutableData data];
    CGImageDestinationRef out = CGImageDestinationCreateWithData(
        (__bridge CFMutableDataRef)data, CFSTR("public.png"), 1, NULL);
    bool ok = false;
    if (out) {
        CGImageDestinationAddImage(out, image, NULL);
        ok = CGImageDestinationFinalize(out);
        CFRelease(out);
    }
    CGImageRelease(image);
    const uint8_t *bytes = data.bytes;
    size_t remaining = data.length;
    while (ok && remaining) {
        ssize_t written = write(fd, bytes, remaining);
        if (written < 0 && errno == EINTR) continue;
        if (written <= 0) return false;
        bytes += written;
        remaining -= written;
    }
    return ok;
}

bool cull_pdf(const char *path, unsigned index, unsigned edge, int fd) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        CGPDFDocumentRef doc = CGPDFDocumentCreateWithURL((__bridge CFURLRef)url);
        if (!doc) return false;
        size_t count = CGPDFDocumentGetNumberOfPages(doc);
        bool ok = CGPDFDocumentIsUnlocked(doc) && count > 0;
        if (ok && edge) {
            CGPDFPageRef page = index < count ? CGPDFDocumentGetPage(doc, (size_t)index + 1) : NULL;
            ok = page && drawPage(page, edge, fd);
        } else if (ok) {
            for (size_t i = 1; i <= count && ok; ++i) {
                CGPDFPageRef page = CGPDFDocumentGetPage(doc, i);
                CGSize size = page ? visibleSize(page) : CGSizeZero;
                ok = dprintf(fd, "%.8g %.8g\n", size.width, size.height) > 0;
            }
        }
        CGPDFDocumentRelease(doc);
        return ok;
    }
}
