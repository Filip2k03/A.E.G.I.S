import AppKit
import ApplicationServices
import CoreGraphics
import CoreVideo
import ScreenCaptureKit

struct Shot {
    var png: Data
    var width: Int
    var height: Int
    var scale: CGFloat
}

enum ScreenGrab {
    static func capture(scope: String) async throws -> Shot {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let display = content.displays.first else {
            throw CaptureFailure("No display is available.")
        }
        let filter: SCContentFilter
        if scope == "front_app" {
            let bundle = NSWorkspace.shared.frontmostApplication?.bundleIdentifier
            let windows = content.windows.filter {
                $0.owningApplication?.bundleIdentifier == bundle && $0.frame.width > 2
            }
            filter = windows.isEmpty
                ? SCContentFilter(display: display, excludingWindows: [])
                : SCContentFilter(display: display, including: windows)
        } else {
            filter = SCContentFilter(display: display, excludingWindows: [])
        }
        let backing = NSScreen.main?.backingScaleFactor ?? 2
        let config = SCStreamConfiguration()
        // SCDisplay width and height are already pixels. One shot, BGRA, no stream.
        config.width = max(1, display.width)
        config.height = max(1, display.height)
        config.pixelFormat = kCVPixelFormatType_32BGRA
        config.queueDepth = 1
        config.showsCursor = false
        config.scalesToFit = false
        let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
        let fitted = fitForBrain(image)
        guard let png = pngData(fitted) else {
            throw CaptureFailure("Could not encode the screenshot.")
        }
        // Screenshot pixels per screen point. Clicks divide by this, so a smaller image still lands on the same point.
        let pointsWide = CGFloat(image.width) / backing
        let scale = pointsWide > 1 ? CGFloat(fitted.width) / pointsWide : backing
        return Shot(png: png, width: fitted.width, height: fitted.height, scale: scale)
    }

    /// Keep the PNG under the brain cap and the long edge at 1440 pixels.
    private static func fitForBrain(_ image: CGImage) -> CGImage {
        let maxEdge = 1440
        let maxBytes = 3_500_000
        var current = image
        let longest = max(current.width, current.height)
        if longest > maxEdge {
            let ratio = Double(maxEdge) / Double(longest)
            current = resized(current, width: Int((Double(current.width) * ratio).rounded()), height: Int((Double(current.height) * ratio).rounded())) ?? current
        }
        var encoded = pngData(current)
        var passes = 0
        while let data = encoded, data.count > maxBytes, min(current.width, current.height) > 480, passes < 4 {
            current = resized(current, width: current.width * 3 / 4, height: current.height * 3 / 4) ?? current
            encoded = pngData(current)
            passes += 1
        }
        return current
    }

    private static func resized(_ image: CGImage, width: Int, height: Int) -> CGImage? {
        let w = max(1, width)
        let h = max(1, height)
        let space = image.colorSpace ?? CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
        guard let context = CGContext(
            data: nil,
            width: w,
            height: h,
            bitsPerComponent: 8,
            bytesPerRow: 0,
            space: space,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else { return nil }
        context.interpolationQuality = .medium
        context.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        return context.makeImage()
    }
}

private func pngData(_ image: CGImage) -> Data? {
    let rep = NSBitmapImageRep(cgImage: image)
    return rep.representation(using: .png, properties: [:])
}

struct CaptureFailure: LocalizedError {
    var message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

enum FocusProbe {
    static func isSecure() -> Bool? {
        Access.focusedIsSecure()
    }
}

@MainActor
enum Pointer {
    private static var saved: CGPoint?

    static func perform(_ action: [String: Any], scale: CGFloat, restore: Bool, pointer: String = "ax") -> [String: Any] {
        if pointer != "hid" {
            return Access.act(action)
        }
        let kind = (action["kind"] as? String ?? "").lowercased()
        if restore { saved = CGEvent(source: nil)?.location }
        defer { if restore, let saved { place(saved) } }
        do {
            switch kind {
            case "drag":
                guard let x = number(action["x"]), let y = number(action["y"]) else {
                    throw PointerError("Drag needs a start point.")
                }
                let start = CGPoint(x: x / scale, y: y / scale)
                let end = CGPoint(x: (x + (number(action["dx"]) ?? 0)) / scale, y: (y + (number(action["dy"]) ?? 0)) / scale)
                place(start)
                drag(from: start, to: end)
            case "click", "double_click", "right_click", "move":
                guard let x = number(action["x"]), let y = number(action["y"]) else {
                    throw PointerError("The action has no coordinates.")
                }
                let point = CGPoint(x: x / scale, y: y / scale)
                if kind != "move" && Access.hitIsSecure(x: point.x, y: point.y) {
                    return ["ok": false, "executed": false, "detail": "The control is a secure password field."]
                }
                place(point)
                if kind != "move" {
                    click(point, button: kind == "right_click" ? .right : .left, times: kind == "double_click" ? 2 : 1)
                }
            case "type":
                if let refused = refusePasswordEntry() { return refused }
                let text = action["text"] as? String ?? ""
                try type(text)
            case "key":
                if let refused = refusePasswordEntry() { return refused }
                try key(action["key"] as? String ?? "", modifiers: action["modifiers"] as? [String] ?? [])
            case "scroll":
                scroll(dx: Int32(number(action["dx"]) ?? 0), dy: Int32(number(action["dy"]) ?? 0))
            case "open_app", "switch_app":
                let opened = Access.openApp(action["app"] as? String ?? "", activate: true)
                if opened["ok"] as? Bool != true {
                    throw PointerError(opened["detail"] as? String ?? "Could not open the application.")
                }
            case "wait":
                let seconds = number(action["seconds"]) ?? 0
                Thread.sleep(forTimeInterval: min(max(seconds, 0), 3))
            default:
                throw PointerError("Unsupported action \(kind).")
            }
        } catch {
            return ["ok": false, "executed": false, "detail": error.localizedDescription]
        }
        return ["ok": true, "executed": true, "detail": kind]
    }

    /// Typing, pasting, and individual keys never enter a password field.
    private static func refusePasswordEntry() -> [String: Any]? {
        guard FocusProbe.isSecure() == true else { return nil }
        return ["ok": false, "executed": false, "detail": "The focused control is a secure password field."]
    }

    static func restore() {
        if let saved { place(saved) }
    }

    private static func click(_ point: CGPoint, button: CGMouseButton, times: Int) {
        let down: CGEventType = button == .right ? .rightMouseDown : .leftMouseDown
        let up: CGEventType = button == .right ? .rightMouseUp : .leftMouseUp
        for index in 1...times {
            for type in [down, up] {
                guard let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: button) else {
                    continue
                }
                event.setIntegerValueField(.mouseEventClickState, value: Int64(index))
                event.post(tap: .cghidEventTap)
            }
        }
    }

    private static func drag(from start: CGPoint, to end: CGPoint) {
        guard let down = CGEvent(mouseEventSource: nil, mouseType: .leftMouseDown, mouseCursorPosition: start, mouseButton: .left),
              let move = CGEvent(mouseEventSource: nil, mouseType: .leftMouseDragged, mouseCursorPosition: end, mouseButton: .left),
              let up = CGEvent(mouseEventSource: nil, mouseType: .leftMouseUp, mouseCursorPosition: end, mouseButton: .left) else {
            return
        }
        down.post(tap: .cghidEventTap)
        move.post(tap: .cghidEventTap)
        up.post(tap: .cghidEventTap)
    }

    /// Short glide to the exact point. Drive mode only. Four steps, then the exact coordinate.
    private static func place(_ point: CGPoint) {
        let start = CGEvent(source: nil)?.location ?? point
        let distance = hypot(point.x - start.x, point.y - start.y)
        if distance < 1 {
            postMove(point)
            return
        }
        let steps = 4
        for step in 1...steps {
            let t = CGFloat(step) / CGFloat(steps)
            let next = step == steps
                ? point
                : CGPoint(x: start.x + (point.x - start.x) * t, y: start.y + (point.y - start.y) * t)
            postMove(next)
            if step < steps { usleep(3_000) }
        }
    }

    private static func postMove(_ point: CGPoint) {
        guard let event = CGEvent(
            mouseEventSource: nil,
            mouseType: .mouseMoved,
            mouseCursorPosition: point,
            mouseButton: .left
        ) else { return }
        event.post(tap: .cghidEventTap)
    }

    private static func type(_ text: String) throws {
        for character in text {
            let utf16 = Array(String(character).utf16)
            guard let down = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: true),
                  let up = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: false) else {
                throw PointerError("Could not create a key event.")
            }
            utf16.withUnsafeBufferPointer { buffer in
                down.keyboardSetUnicodeString(stringLength: utf16.count, unicodeString: buffer.baseAddress!)
                up.keyboardSetUnicodeString(stringLength: utf16.count, unicodeString: buffer.baseAddress!)
            }
            down.post(tap: .cghidEventTap)
            up.post(tap: .cghidEventTap)
        }
    }

    private static func key(_ name: String, modifiers: [String]) throws {
        let codes: [String: CGKeyCode] = [
            "return": 36, "enter": 36, "escape": 53, "tab": 48, "space": 49,
            "delete": 51, "forwarddelete": 117, "left": 123, "right": 124, "down": 125, "up": 126,
        ]
        let flags = modifierFlags(modifiers)
        if let code = codes[name.lowercased()] {
            guard let down = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: true),
                  let up = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: false) else {
                throw PointerError("Could not create a key event.")
            }
            down.flags = flags
            up.flags = flags
            down.post(tap: .cghidEventTap)
            up.post(tap: .cghidEventTap)
            return
        }
        if name.count == 1 {
            try type(name)
            return
        }
        throw PointerError("Unsupported key \(name).")
    }

    private static func modifierFlags(_ names: [String]) -> CGEventFlags {
        var flags = CGEventFlags()
        for name in names {
            switch name.lowercased() {
            case "command", "cmd": flags.insert(.maskCommand)
            case "shift": flags.insert(.maskShift)
            case "option", "alt": flags.insert(.maskAlternate)
            case "control", "ctrl": flags.insert(.maskControl)
            default: break
            }
        }
        return flags
    }

    private static func scroll(dx: Int32, dy: Int32) {
        guard let event = CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 2, wheel1: dy, wheel2: dx, wheel3: 0) else {
            return
        }
        event.post(tap: .cghidEventTap)
    }

    private static func number(_ value: Any?) -> Double? {
        if let number = value as? NSNumber { return number.doubleValue }
        if let number = value as? Double { return number }
        if let number = value as? Int { return Double(number) }
        return nil
    }
}

struct PointerError: LocalizedError {
    var message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}
