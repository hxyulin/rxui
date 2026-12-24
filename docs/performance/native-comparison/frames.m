// Loaded into each program to count what it draws. Writes three numbers to the file named by
// FRAMES: window buffers it took from Metal, buffers that reached the screen, and layers that
// AppKit or SwiftUI drew again. A fourth counts the passes of the main loop that drew layers.
#import <AppKit/AppKit.h>
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#import <fcntl.h>
#import <objc/runtime.h>
#import <stdatomic.h>
#import <sys/mman.h>

static _Atomic uint64_t *count;
static IMP next_drawable, display;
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
__attribute__((constructor)) static void start(void) {
  const char *path = getenv("FRAMES");
  if (!path) return;
  int file = open(path, O_RDWR | O_CREAT, 0600);
  ftruncate(file, 32);
  count = mmap(NULL, 32, PROT_READ | PROT_WRITE, MAP_SHARED, file, 0);
  next_drawable = method_setImplementation(
      class_getInstanceMethod([CAMetalLayer class], @selector(nextDrawable)), (IMP)counted_drawable);
  display = method_setImplementation(
      class_getInstanceMethod([CALayer class], @selector(display)), (IMP)counted_display);
  // Core Animation commits at order 2,000,000 of the same activities.
  CFRunLoopObserverRef observer = CFRunLoopObserverCreateWithHandler(
      NULL, kCFRunLoopBeforeWaiting | kCFRunLoopExit, true, 2000001,
      ^(CFRunLoopObserverRef _, CFRunLoopActivity __) {
        if (drew) count[3]++;
        drew = false;
      });
  CFRunLoopAddObserver(CFRunLoopGetMain(), observer, kCFRunLoopCommonModes);
}
