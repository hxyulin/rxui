import AppKit
let env = ProcessInfo.processInfo.environment
let mode = env["MODE"] ?? "idle"
let N = 400
/// No label takes over the recent text of another one, because then a cache of shaped text
/// would do most of the work. With `resize`, each text is longer or shorter than the last one
/// of its label.
let resize = mode.hasSuffix("resize") || mode.hasSuffix("resizes")
func value(_ t: Int, _ i: Int) -> String {
  let n = (t * 401 + i * 7919) % 100_000, more = resize ? (t + t / N + i) % 4 : 0
  return "\(n / 100)." + (n % 100 < 10 ? "0" : "") + "\(n % 100)" + "...".prefix(more)
}
func ready() { print("READY \(Date().timeIntervalSince1970)"); fflush(stdout) }
@main final class App: NSObject, NSApplicationDelegate {
  var window: NSWindow!, cells: [NSTextField] = [], n = 0, tick = 0, timer: DispatchSourceTimer?
  let count = NSTextField(labelWithString: "Count: 0")
  static func main() { let a = NSApplication.shared; let d = App(); a.delegate = d; a.setActivationPolicy(.regular); a.run() }
  @objc func inc() { n += 1; count.stringValue = "Count: \(n)" }
  func applicationDidFinishLaunching(_: Notification) {
    window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 1100, height: 520), styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
    let root = NSView(frame: window.contentLayoutRect); root.wantsLayer = true
    if mode == "idle" {
      count.frame = NSRect(x: 24, y: 480, width: 200, height: 20); root.addSubview(count)
      let b = NSButton(title: "Increase", target: self, action: #selector(inc)); b.frame = NSRect(x: 24, y: 440, width: 100, height: 28); root.addSubview(b)
    } else if resize {
      let rows = NSStackView(); rows.orientation = .vertical; rows.alignment = .leading; rows.spacing = 5; rows.translatesAutoresizingMaskIntoConstraints = false
      for r in 0..<20 { let row = NSStackView(); row.spacing = 2
        for c in 0..<20 { let t = NSTextField(labelWithString: "\(r * 20 + c).00"); t.font = .systemFont(ofSize: 13); row.addArrangedSubview(t); cells.append(t) }
        rows.addArrangedSubview(row) }
      root.addSubview(rows)
      NSLayoutConstraint.activate([rows.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 10), rows.topAnchor.constraint(equalTo: root.topAnchor, constant: 10)])
    } else {
      for i in 0..<N { let t = NSTextField(labelWithString: "\(i).00"); t.font = .systemFont(ofSize: 13)
        t.frame = NSRect(x: 10 + (i % 20) * 54, y: 490 - (i / 20) * 25, width: 52, height: 20); root.addSubview(t); cells.append(t) }
    }
    window.contentView = root
    CATransaction.begin(); CATransaction.setCompletionBlock { ready() }
    window.makeKeyAndOrderFront(nil); window.displayIfNeeded(); CATransaction.commit(); NSApp.activate(ignoringOtherApps: true)
    if mode != "idle" {
      let t = DispatchSource.makeTimerSource(flags: .strict, queue: .main); t.schedule(deadline: .now() + 1, repeating: 1.0/120, leeway: .nanoseconds(0))
      t.setEventHandler { self.tick += 1
        if mode.hasPrefix("one") { let i = self.tick % N; self.cells[i].stringValue = appkit.value(self.tick, i) }
        else { for i in 0..<N { self.cells[i].stringValue = appkit.value(self.tick, i) } } }
      t.resume(); timer = t }
  }
}
