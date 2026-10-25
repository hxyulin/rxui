-- Run text_input_window with the native feature and select Pinyin - Simplified.
-- This test clears the demo's Name and Password fields. It requires permission
-- to control System Events. Run with: osascript crates/rxui/tests/native_ime_macos.applescript

on findNode(nodeRole, nodeTitle)
    repeat 10 times
        tell application "System Events"
            tell process "text_input_window"
                set allItems to entire contents of window "RXUI — controlled editing and IME"
                repeat with itemRef in allItems
                    set el to contents of itemRef
                    if role of el is nodeRole and title of el is nodeTitle then return el
                end repeat
            end tell
        end tell
        delay 0.1
    end repeat
    error "Cannot find " & nodeTitle & ". Run the text_input_window example first."
end findNode

on clickNode(el, inset)
    tell application "System Events"
        set p to position of el
    end tell
    set x to (item 1 of p) + inset
    set y to (item 2 of p) + 14
    set mouseScript to "import Foundation; import CoreGraphics; let p=CGPoint(x:" & x & ",y:" & y & "); for t: CGEventType in [.mouseMoved,.leftMouseDown,.leftMouseUp] { CGEvent(mouseEventSource:nil,mouseType:t,mouseCursorPosition:p,mouseButton:.left)?.post(tap:.cghidEventTap); Thread.sleep(forTimeInterval:0.05) }"
    do shell script "/usr/bin/swift -e " & quoted form of mouseScript
    delay 0.2
end clickNode

on sendKeys(codes)
    tell application "System Events"
        repeat with code in codes
            key code (contents of code)
            delay 0.1
        end repeat
    end tell
end sendKeys

on expectName(expectedValue, stage)
    set el to my findNode("AXTextField", "Name")
    tell application "System Events" to set actualValue to value of el
    if actualValue is not expectedValue then error stage & ": expected '" & expectedValue & "', got '" & actualValue & "'."
end expectName

tell application "System Events" to tell process "text_input_window" to set frontmost to true
delay 0.3
my clickNode(my findNode("AXTextField", "Name"), 18)
tell application "System Events" to keystroke "a" using command down
my sendKeys({51, 45, 34}) -- Delete, N, I: begin a Pinyin composition.
my expectName("ni", "Initial composition")

my clickNode(my findNode("AXTextField", "Password"), 18)
tell application "System Events" to keystroke "a" using command down
my sendKeys({51, 0}) -- Clear the password, then type A without IME.
my clickNode(my findNode("AXTextField", "Name"), 18)
my sendKeys({4}) -- H must start a new composition, without the old prefix.
my expectName("h", "Composition after password focus")

my sendKeys({53, 45, 34}) -- Escape, then start another composition.
my clickNode(my findNode("AXTextField", "Name"), 45)
my sendKeys({4})
my expectName("h", "Composition after caret movement")
my sendKeys({53})
return "PASS: native Pinyin composition resets after focus and caret changes."
