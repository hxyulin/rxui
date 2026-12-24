import SwiftUI
import Observation
let mode = ProcessInfo.processInfo.environment["MODE"] ?? "idle"
let N = 400
/// No label takes over the recent text of another one, because then a cache of shaped text
/// would do most of the work. With `resize`, each text is longer or shorter than the last one
/// of its label.
let resize = mode.hasSuffix("resize") || mode.hasSuffix("resizes")
func value(_ t: Int, _ i: Int) -> String {
  let n = (t * 401 + i * 7919) % 100_000, more = resize ? (t + t / N + i) % 4 : 0
  return "\(n / 100)." + (n % 100 < 10 ? "0" : "") + "\(n % 100)" + "...".prefix(more)
}
@Observable final class Cell: Identifiable { let id: Int; var text: String; init(_ i: Int) { id = i; text = "\(i).00" } }
@Observable final class Count { var n = 0 }
let count = Count()
let cells = (0..<N).map(Cell.init)
var tick = 0
var timer: DispatchSourceTimer?
func ready() { CATransaction.begin(); CATransaction.setCompletionBlock { print("READY \(Date().timeIntervalSince1970)"); fflush(stdout) }; CATransaction.commit()
  if mode != "idle" { let t = DispatchSource.makeTimerSource(flags: .strict, queue: .main); t.schedule(deadline: .now() + 1, repeating: 1.0/120, leeway: .nanoseconds(0))
    t.setEventHandler { tick += 1
      if mode.hasPrefix("one") { cells[tick % N].text = value(tick, tick % N) } else { for i in 0..<N { cells[i].text = value(tick, i) } } }
    t.resume(); timer = t } }
struct CellView: View { let cell: Cell; var body: some View { let text = Text(cell.text).font(.system(size: 13)); if resize { text } else { text.frame(width: 52, height: 20, alignment: .leading) } } }
struct Root: View {
  var body: some View {
    Group { if mode == "idle" { VStack(alignment: .leading, spacing: 12) { Text("Count: \(count.n)"); Button("Increase") { count.n += 1 } }.padding(24) }
      else { VStack(alignment: .leading, spacing: 5) { ForEach(0..<20, id: \.self) { r in HStack(spacing: 2) { ForEach(0..<20, id: \.self) { c in CellView(cell: cells[r*20+c]) } } } } } }
    .frame(width: 1100, height: 520).onAppear { ready() } } }
final class D: NSObject, NSApplicationDelegate { func applicationDidFinishLaunching(_: Notification) { NSApp.setActivationPolicy(.regular); NSApp.activate(ignoringOtherApps: true) } }
@main struct A: App { @NSApplicationDelegateAdaptor(D.self) var d; var body: some Scene { WindowGroup { Root() } } }
