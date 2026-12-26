#import <Foundation/Foundation.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <ImageIO/ImageIO.h>
#import <CoreGraphics/CoreGraphics.h>
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

// In-process screenshot for Live control: one display, JPEG, at most max_px on the longest side,
// with Caprec's own windows and those of the `hidden` processes left out. Returns 0 on success (*out must be freed with
// caprec_live_free), 1 when ScreenCaptureKit stills are unavailable (macOS < 14), 2 on failure.

int caprec_live_capture_available(void) {
    if (@available(macOS 14.0, *)) {
        return [SCScreenshotManager respondsToSelector:
            @selector(captureImageWithFilter:configuration:completionHandler:)] ? 1 : 0;
    }
    return 0;
}

void caprec_live_free(uint8_t *ptr) { free(ptr); }

static uint32_t pick_display(double x, double y, double w, double h) {
    uint32_t ids[16];
    uint32_t count = 0;
    if (CGGetActiveDisplayList(16, ids, &count) != kCGErrorSuccess || count == 0) return 0;
    for (uint32_t i = 0; i < count; i++) {
        CGRect b = CGDisplayBounds(ids[i]);
        if (fabs(b.origin.x - x) <= 2.0 && fabs(b.origin.y - y) <= 2.0 &&
            fabs(b.size.width - w) <= 2.0 && fabs(b.size.height - h) <= 2.0) {
            return ids[i];
        }
    }
    // No match: fail, so Live uses the fallback. Another display's picture would misplace clicks.
    return 0;
}

int caprec_live_capture(double x, double y, double w, double h, uint32_t max_px, double quality,
                        const int32_t *hidden, size_t hidden_count, uint8_t **out, size_t *out_len) {
    if (out) *out = NULL;
    if (out_len) *out_len = 0;
    if (!out || !out_len) return 2;
    if (@available(macOS 14.0, *)) {
        @autoreleasepool {
            if (![SCScreenshotManager respondsToSelector:
                @selector(captureImageWithFilter:configuration:completionHandler:)]) return 1;
            uint32_t display_id = pick_display(x, y, w, h);
            if (!display_id) return 2;

            __block SCShareableContent *content = nil;
            dispatch_semaphore_t content_done = dispatch_semaphore_create(0);
            [SCShareableContent getShareableContentExcludingDesktopWindows:NO
                onScreenWindowsOnly:YES completionHandler:^(SCShareableContent *c, NSError *err) {
                (void)err;
                content = c;
                dispatch_semaphore_signal(content_done);
            }];
            if (dispatch_semaphore_wait(content_done, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC)) != 0
                || !content) {
                return 2;
            }

            SCDisplay *display = nil;
            for (SCDisplay *d in content.displays) {
                if (d.displayID == display_id) { display = d; break; }
            }
            if (!display) return 2;

            pid_t self = getpid();
            NSMutableArray<SCWindow *> *own = [NSMutableArray array];
            for (SCWindow *win in content.windows) {
                pid_t owner = win.owningApplication.processID;
                BOOL leave_out = owner == self;
                for (size_t i = 0; i < hidden_count && !leave_out; i++) leave_out = owner == hidden[i];
                if (leave_out) [own addObject:win];
            }
            SCContentFilter *filter = [[SCContentFilter alloc] initWithDisplay:display excludingWindows:own];
            if (!filter) return 2;

            size_t pw = 0, ph = 0;
            CGDisplayModeRef mode = CGDisplayCopyDisplayMode(display_id);
            if (mode) {
                pw = (size_t)CGDisplayModeGetPixelWidth(mode);
                ph = (size_t)CGDisplayModeGetPixelHeight(mode);
                CGDisplayModeRelease(mode);
            }
            if (pw == 0 || ph == 0) {
                pw = (size_t)CGDisplayPixelsWide(display_id);
                ph = (size_t)CGDisplayPixelsHigh(display_id);
            }
            if (pw == 0 || ph == 0) return 2;
            double scale = 1.0;
            if (max_px > 0) {
                double longest = (double)(pw > ph ? pw : ph);
                if (longest > (double)max_px) scale = (double)max_px / longest;
            }
            size_t cw = (size_t)((double)pw * scale + 0.5);
            size_t ch = (size_t)((double)ph * scale + 0.5);
            if (cw == 0) cw = 1;
            if (ch == 0) ch = 1;

            SCStreamConfiguration *config = [[SCStreamConfiguration alloc] init];
            config.width = cw;
            config.height = ch;
            config.showsCursor = NO;

            __block id held = nil; // ARC frees the image even when it arrives after the timeout
            dispatch_semaphore_t capture_done = dispatch_semaphore_create(0);
            [SCScreenshotManager captureImageWithFilter:filter configuration:config
                completionHandler:^(CGImageRef img, NSError *err) {
                (void)err;
                held = (__bridge id)img;
                dispatch_semaphore_signal(capture_done);
            }];
            if (dispatch_semaphore_wait(capture_done, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC)) != 0) {
                return 2;
            }
            CGImageRef image = (__bridge CGImageRef)held;
            if (!image) return 2;

            NSMutableData *jpeg = [NSMutableData data];
            CGImageDestinationRef dest = CGImageDestinationCreateWithData(
                (__bridge CFMutableDataRef)jpeg, CFSTR("public.jpeg"), 1, NULL);
            int status = 2;
            if (dest) {
                NSDictionary *opts = @{
                    (__bridge NSString *)kCGImageDestinationLossyCompressionQuality: @(quality)
                };
                CGImageDestinationAddImage(dest, image, (__bridge CFDictionaryRef)opts);
                if (CGImageDestinationFinalize(dest) && jpeg.length > 0) {
                    uint8_t *bytes = malloc(jpeg.length);
                    if (bytes) {
                        memcpy(bytes, jpeg.bytes, jpeg.length);
                        *out = bytes;
                        *out_len = jpeg.length;
                        status = 0;
                    }
                }
                CFRelease(dest);
            }
            return status;
        }
    }
    return 1;
}

// One square of a JPEG as 24x24 grey pixels. `cx`, `cy` are the square's centre and `hw`, `hh` half its
// size, all as fractions of the picture. Returns 1 on success.
static int patch(const uint8_t *jpeg, size_t len, double cx, double cy, double hw, double hh, uint8_t grey[576]) {
    NSData *data = [NSData dataWithBytesNoCopy:(void *)jpeg length:len freeWhenDone:NO];
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
    if (!source) return 0;
    CGImageRef image = CGImageSourceCreateImageAtIndex(source, 0, NULL);
    CFRelease(source);
    if (!image) return 0;
    double w = (double)CGImageGetWidth(image), h = (double)CGImageGetHeight(image);
    CGRect square = CGRectMake((cx - hw) * w, (cy - hh) * h, 2 * hw * w, 2 * hh * h);
    CGImageRef part = CGImageCreateWithImageInRect(image, square);
    CGImageRelease(image);
    if (!part) return 0;
    CGColorSpaceRef space = CGColorSpaceCreateDeviceGray();
    CGContextRef context = CGBitmapContextCreate(grey, 24, 24, 8, 24, space, (CGBitmapInfo)kCGImageAlphaNone);
    CGColorSpaceRelease(space);
    if (context) {
        CGContextDrawImage(context, CGRectMake(0, 0, 24, 24), part);
        CGContextRelease(context);
    }
    CGImageRelease(part);
    return context != NULL;
}

// How different two pictures are in one square: 0 (the same) to 255, or -1 when one can't be read.
double caprec_patch_difference(const uint8_t *a, size_t a_len, const uint8_t *b, size_t b_len,
                                double cx, double cy, double hw, double hh) {
    @autoreleasepool {
        uint8_t one[576] = {0}, two[576] = {0};
        if (!patch(a, a_len, cx, cy, hw, hh, one) || !patch(b, b_len, cx, cy, hw, hh, two)) return -1;
        double sum = 0;
        for (int i = 0; i < 576; i++) sum += fabs((double)one[i] - (double)two[i]);
        return sum / 576;
    }
}
