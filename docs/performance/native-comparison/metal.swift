import AppKit
import QuartzCore
import Metal
// The floor for an app that draws itself: one clear per tick, nothing else.
let mode = ProcessInfo.processInfo.environment["MODE"] ?? "idle"
@main final class App: NSObject, NSApplicationDelegate {
  var window: NSWindow!, layer = CAMetalLayer(), q: MTLCommandQueue!, tick = 0, timer: DispatchSourceTimer?
  static func main() { let a = NSApplication.shared; let d = App(); a.delegate = d; a.setActivationPolicy(.regular); a.run() }
  func draw() { guard let d = layer.nextDrawable() else { return }; let p = MTLRenderPassDescriptor(); p.colorAttachments[0].texture = d.texture; p.colorAttachments[0].loadAction = .clear; p.colorAttachments[0].storeAction = .store
    p.colorAttachments[0].clearColor = MTLClearColor(red: Double(tick % 2) * 0.02, green: 0.1, blue: 0.1, alpha: 1); let b = q.makeCommandBuffer()!; b.makeRenderCommandEncoder(descriptor: p)!.endEncoding(); b.present(d); b.commit() }
  func applicationDidFinishLaunching(_: Notification) {
    window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 1100, height: 520), styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
    let dev = MTLCreateSystemDefaultDevice()!; q = dev.makeCommandQueue(); layer.device = dev; layer.drawableSize = CGSize(width: 2200, height: 1040)
    let v = NSView(frame: window.contentLayoutRect); v.layer = layer; v.wantsLayer = true; window.contentView = v; draw()
    window.makeKeyAndOrderFront(nil); print("READY \(Date().timeIntervalSince1970)"); fflush(stdout); NSApp.activate(ignoringOtherApps: true)
    if mode != "idle" { let t = DispatchSource.makeTimerSource(flags: .strict, queue: .main); t.schedule(deadline: .now() + 1, repeating: 1.0/120, leeway: .nanoseconds(0)); t.setEventHandler { self.tick += 1; self.draw() }; t.resume(); timer = t }
  }
}
