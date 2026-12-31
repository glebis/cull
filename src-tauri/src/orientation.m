#import <Vision/Vision.h>
#import <ImageIO/ImageIO.h>
#import <math.h>

// Input is a metadata-free, already displayed JPEG. Try each clockwise turn
// independently. Do not infer frame orientation from a tilted face alone.
static CGPoint center(VNFaceLandmarkRegion2D *r, CGRect box, double w, double h) {
    if (!r || r.pointCount < 3 || !r.normalizedPoints) return CGPointMake(NAN,NAN);
    CGPoint sum = CGPointZero;
    for (NSUInteger i=0; i<r.pointCount; i++) {
        sum.x += r.normalizedPoints[i].x;
        sum.y += r.normalizedPoints[i].y;
    }
    return CGPointMake(sum.x * box.size.width*w/r.pointCount, sum.y * box.size.height*h/r.pointCount);
}

// -1 means no reliable answer, -2 failed input/request. No identifiers or
// landmarks leave the local request. Never retain the borrowed JPEG pointer.
int cull_portrait_turn(const unsigned char *bytes, size_t count) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytes:bytes length:count];
        CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)data,NULL);
        if (!src) return -2;
        NSDictionary *meta = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src,0,NULL));
        CFRelease(src);
        NSUInteger width=[meta[(__bridge NSString*)kCGImagePropertyPixelWidth] unsignedIntegerValue];
        NSUInteger height=[meta[(__bridge NSString*)kCGImagePropertyPixelHeight] unsignedIntegerValue];
        if (!width || !height || width>1024 || height>1024) return -2;
        CGImagePropertyOrientation turns[] = {kCGImagePropertyOrientationUp,kCGImagePropertyOrientationRight,
            kCGImagePropertyOrientationDown,kCGImagePropertyOrientationLeft};
        int found = -1;
        for (int i=0;i<4;i++) {
            VNImageRequestHandler *handler=[[VNImageRequestHandler alloc] initWithData:data orientation:turns[i] options:@{}];
            VNDetectFaceLandmarksRequest *request=[VNDetectFaceLandmarksRequest new];
            if (![handler performRequests:@[request] error:nil]) return -2;
            if (request.results.count>1) return -1;
            VNFaceObservation *face=request.results.firstObject;
            if (!face || !face.landmarks) continue;
            CGRect box=face.boundingBox;
            double w=i%2?height:width, h=i%2?width:height;
            CGPoint l=center(face.landmarks.leftEye,box,w,h);
            CGPoint r=center(face.landmarks.rightEye,box,w,h);
            CGPoint mouth=center(face.landmarks.outerLips,box,w,h);
            double distance=hypot(l.x-r.x,l.y-r.y);
            double drop=((l.y+r.y)/2-mouth.y)/distance;
            double offset=fabs((l.x+r.x)/2-mouth.x)/distance;
            if (!(face.confidence>=0.9 && box.size.width*box.size.height>=0.025 &&
                  distance>=12 && fabs(l.y-r.y)<0.32*distance &&
                  drop>0.42 && drop<1.6 && offset<0.42)) continue;
            if (found!=-1) return -1;
            found=i;
        }
        return found;
    }
}
