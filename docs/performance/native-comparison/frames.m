// Loaded into each program to count what it draws. Writes five numbers to the file named by
// FRAMES: window buffers it took from Metal, buffers that reached the screen, layers that
// AppKit or SwiftUI drew again, passes of the main loop that drew layers, and surfaces that the
// program filled itself and gave to a layer, as RXUI does with the CPU.
//
// With PICTURE, it also saves two pictures of the window as the system shows it, 4 s after the
// start and a little later. A program may do this with its own window without a permission.
#import <AppKit/AppKit.h>
#import <IOSurface/IOSurfaceObjC.h>
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#import <dlfcn.h>
#import <fcntl.h>
#import <objc/runtime.h>
#import <stdatomic.h>
#import <sys/mman.h>

static _Atomic uint64_t *count;
static IMP next_drawable, display, set_contents;
static bool drew;

static id counted_drawable(id self, SEL name) {
  id<CAMetalDrawable> drawable = ((id(*)(id, SEL))next_drawable)(self, name);
  if (drawable) {
    count[0]++;
    [drawable addPresentedHandler:^(id<MTLDrawable> shown) {
      if (shown.presentedTime > 0) count[1]++;
    }];
  }
  return drawable;
}
static void counted_display(id self, SEL name) {
  count[2]++;
  drew = true;
  ((void (*)(id, SEL))display)(self, name);
}
static void counted_contents(id self, SEL name, id contents) {
  if ([contents isKindOfClass:[IOSurface class]]) count[4]++;
  ((void (*)(id, SEL, id))set_contents)(self, name, contents);
}
static void picture(NSString *path) {
  // The headers of new systems leave this function out.
  CGImageRef (*create)(CGRect, uint32_t, uint32_t, uint32_t) = dlsym(RTLD_DEFAULT, "CGWindowListCreateImage");
  NSWindow *window = nil;
  for (NSWindow *each in NSApp.windows)
    if (each.visible && each.frame.size.width > 500) window = each;
  if (!create || !window) return;
  // Only this window, without its shadow, in all its pixels.
  CGImageRef image = create(CGRectNull, 1 << 3, (uint32_t)window.windowNumber, 1 << 0 | 1 << 3);
  if (!image) return;
  NSBitmapImageRep *pixels = [[NSBitmapImageRep alloc] initWithCGImage:image];
  [[pixels representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:path atomically:YES];
  CGImageRelease(image);
}
static void after(double seconds, dispatch_block_t f) {
  dispatch_after(dispatch_time(0, (int64_t)(seconds * NSEC_PER_SEC)), dispatch_get_main_queue(), f);
}
__attribute__((constructor)) static void start(void) {
  const char *prefix = getenv("PICTURE");
  if (prefix) {
    NSString *name = @(prefix);
    after(4, ^{ picture([name stringByAppendingString:@"-1.png"]); });
    after(4.5, ^{ picture([name stringByAppendingString:@"-2.png"]); });
  }
  const char *path = getenv("FRAMES");
  if (!path) return;
  int file = open(path, O_RDWR | O_CREAT, 0600);
  ftruncate(file, 40);
  count = mmap(NULL, 40, PROT_READ | PROT_WRITE, MAP_SHARED, file, 0);
  next_drawable = method_setImplementation(
      class_getInstanceMethod([CAMetalLayer class], @selector(nextDrawable)), (IMP)counted_drawable);
  display = method_setImplementation(
      class_getInstanceMethod([CALayer class], @selector(display)), (IMP)counted_display);
  set_contents = method_setImplementation(
      class_getInstanceMethod([CALayer class], @selector(setContents:)), (IMP)counted_contents);
  // Core Animation commits at order 2,000,000 of the same activities.
  CFRunLoopObserverRef observer = CFRunLoopObserverCreateWithHandler(
      NULL, kCFRunLoopBeforeWaiting | kCFRunLoopExit, true, 2000001,
      ^(CFRunLoopObserverRef _, CFRunLoopActivity __) {
        if (drew) count[3]++;
        drew = false;
      });
  CFRunLoopAddObserver(CFRunLoopGetMain(), observer, kCFRunLoopCommonModes);
}
