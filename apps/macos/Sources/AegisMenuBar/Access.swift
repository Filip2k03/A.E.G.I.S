import AppKit
@preconcurrency import ApplicationServices
import AVFoundation
import CoreGraphics
import Darwin
import os
import Speech

/// Accessibility control. These calls do not move the pointer and do not activate an app.
enum Access {
    private static let nodeCap = 80
    private static let childCap = 24
    private static let chromeBundleID = "com.google.Chrome"

    static func trusted() -> Bool {
        AXIsProcessTrusted()
    }

    static func requestPrompt() {
        let options = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(options)
    }

    /// Prompts for full Screen Recording. Does not grant System Audio Recording Only.
    @discardableResult
    static func requestScreen() -> Bool {
        CGRequestScreenCaptureAccess()
    }

    static let menuBarBundleID = "city.aegis.menubar"

    static func canCapture() -> Bool {
        isRunningMenuBarApp() && trusted() && screenGranted()
    }

    /// True only for the menu-bar bundle. Helpers must not be treated as the capturer.
    static func isRunningMenuBarApp() -> Bool {
        let bundle = Bundle.main.bundleIdentifier ?? ""
        return bundle == menuBarBundleID && runningAppPath().hasSuffix("/Aegis.app")
    }

    /// The .app bundle for this process. Ad-hoc rebuilds change the signature, so this
    /// path is the only app the user should add in Privacy & Security.
    static func runningAppPath() -> String {
        Bundle.main.bundleURL.standardizedFileURL.resolvingSymlinksInPath().path
    }

    /// Read both grants for this process. Does not prompt. A prompt can file this app
    /// under System Audio Recording Only instead of the main Screen Recording list.
    static func logLaunchGrants() {
        let path = runningAppPath()
        let bundle = Bundle.main.bundleIdentifier ?? ""
        let access = trusted()
        let screen = screenGranted()
        let audioOnly = systemAudioOnly()
        let microphone = microphoneGranted()
        let speech = speechGranted()
        grantLog.log("bundle=\(bundle, privacy: .public) access=\(access, privacy: .public) screen=\(screen, privacy: .public) audioOnly=\(audioOnly, privacy: .public) microphone=\(microphone, privacy: .public) speech=\(speech, privacy: .public) path=\(path, privacy: .public)")
    }

    static func logRunningApp() {
        NSLog("AEGIS bundle path \(runningAppPath())")
    }

    static func revealRunningApp() {
        let url = URL(fileURLWithPath: runningAppPath(), isDirectory: true)
        NSLog("AEGIS reveal \(url.path)")
        NSWorkspace.shared.activateFileViewerSelecting([url])
    }

    /// The Privacy & Security list that actually grants this app.
    /// macOS 26 combines control and screen recording into one list.
    static func privacyListName() -> String {
        if #available(macOS 26.0, *) {
            return "Device Control and Data Access"
        }
        return "Privacy & Security"
    }

    static func screenRecordingPaneName() -> String {
        if #available(macOS 15.0, *) {
            return "Screen & System Audio Recording"
        }
        return "Screen Recording"
    }

    /// Full Screen Recording for this process. System Audio Recording Only does not count.
    static func screenGranted() -> Bool {
        guard isRunningMenuBarApp() else { return false }
        let preflight = CGPreflightScreenCaptureAccess()
        guard let code = tccPreflight("kTCCServiceScreenCapture") else { return preflight }
        // TCCAccessPreflight returns 0 when this process is allowed.
        return code == 0 && preflight
    }

    static func microphoneGranted() -> Bool {
        isRunningMenuBarApp() && AudioPermit.microphoneGranted()
    }

    static func speechGranted() -> Bool {
        isRunningMenuBarApp() && AudioPermit.speechGranted()
    }

    static func voiceGranted() -> Bool {
        microphoneGranted() && speechGranted()
    }

    /// True when this app may record system audio and may not record the screen.
    static func systemAudioOnly() -> Bool {
        guard isRunningMenuBarApp(), !screenGranted() else { return false }
        return tccPreflight("kTCCServiceAudioCapture") == 0
    }

    private static let grantLog = Logger(subsystem: "city.aegis.menubar", category: "grants")

    private typealias TCCPreflight = @convention(c) (CFString, CFDictionary?) -> Int32

    private static let tccPreflightFn: TCCPreflight? = {
        guard let handle = dlopen("/System/Library/PrivateFrameworks/TCC.framework/TCC", RTLD_LAZY) else {
            return nil
        }
        guard let sym = dlsym(handle, "TCCAccessPreflight") else { return nil }
        return unsafeBitCast(sym, to: TCCPreflight.self)
    }()

    /// 0 granted, 1 denied, 2 not determined. Nil when the symbol is unavailable.
    private static func tccPreflight(_ service: String) -> Int32? {
        guard let tccPreflightFn else { return nil }
        return tccPreflightFn(service as CFString, nil)
    }

    static func query(_ event: [String: Any]) -> [String: Any] {
        let op = (event["op"] as? String ?? "").lowercased()
        switch op {
        case "permissions":
            return [
                "ok": true,
                "accessibility": trusted(),
                "screen_recording": screenGranted(),
                "system_audio_only": systemAudioOnly(),
                "microphone": microphoneGranted(),
                "speech_recognition": speechGranted(),
            ]
        case "apps":
            return ["ok": true, "apps": apps(includeWindows: event["include_windows"] as? Bool ?? true)]
        case "windows":
            guard trusted() else { return denied() }
            guard let pid = resolvePid(event["pid"] ?? event["app"]) else {
                return ["ok": false, "detail": "No application is in front."]
            }
            return ["ok": true, "pid": Int(pid), "windows": windows(pid)]
        case "tree":
            guard trusted() else { return denied() }
            guard let pid = resolvePid(event["pid"] ?? event["app"]) else {
                return ["ok": false, "detail": "No application is in front."]
            }
            if event["scope"] as? String == "chrome_window" {
                guard isChrome(pid) else { return ["ok": false, "detail": "Google Chrome is no longer available."] }
                let snapshot = chromeControls(pid)
                let nodes = snapshot.controls.map {
                    ["role": $0.role, "title": clipped($0.title), "web": $0.web] as [String: Any]
                }
                return [
                    "ok": true,
                    "pid": Int(pid),
                    "window": snapshot.window,
                    "nodes": nodes,
                    "complete": snapshot.complete,
                ]
            }
            let depth = min(max(intValue(event["depth"]) ?? 3, 1), 4)
            var nodes: [[String: Any]] = []
            walk(AXUIElementCreateApplication(pid), path: [], depth: 0, maxDepth: depth, into: &nodes, match: nil)
            return ["ok": true, "pid": Int(pid), "nodes": nodes]
        case "find":
            guard trusted() else { return denied() }
            let query = (event["query"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            guard !query.isEmpty else {
                return ["ok": false, "detail": "find needs a query."]
            }
            guard let pid = resolvePid(event["pid"] ?? event["app"]) else {
                return ["ok": false, "detail": "No application is in front."]
            }
            var nodes: [[String: Any]] = []
            walk(AXUIElementCreateApplication(pid), path: [], depth: 0, maxDepth: 4, into: &nodes, match: query)
            return ["ok": true, "pid": Int(pid), "matches": nodes]
        default:
            return ["ok": false, "detail": "Unknown desktop read \(op)."]
        }
    }

    /// Background actions. A miss returns executed false instead of posting a mouse event.
    static func act(_ action: [String: Any]) -> [String: Any] {
        let kind = (action["kind"] as? String ?? "").lowercased()
        if !trusted() {
            return ["ok": false, "executed": false, "detail": "Grant Accessibility to Aegis.app. The pointer was not moved."]
        }
        switch kind {
        case "click", "ax_press":
            return press(action)
        case "set_value", "type":
            return setValue(action)
        case "scroll":
            return scroll(action)
        case "window":
            return window(action)
        case "open_app":
            return openApp(action["app"] as? String ?? "", activate: false)
        case "switch_app":
            return openApp(action["app"] as? String ?? "", activate: true)
        case "wait":
            let seconds = number(action["seconds"]) ?? 0
            Thread.sleep(forTimeInterval: min(max(seconds, 0), 3))
            return ["ok": true, "executed": false, "detail": "wait"]
        case "double_click", "right_click", "move", "drag", "key":
            return ["ok": false, "executed": false, "detail": "Drive mode is required to move the pointer or post a key."]
        default:
            return ["ok": false, "executed": false, "detail": "Unsupported background action \(kind)."]
        }
    }

    static func openApp(_ name: String, activate: Bool) -> [String: Any] {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !trimmed.contains("/"), !trimmed.contains("\n") else {
            return ["ok": false, "executed": false, "detail": "Application name is not valid."]
        }
        if let running = matchRunning(trimmed) {
            if activate {
                running.activate(options: [.activateAllWindows])
            }
            let title = running.localizedName ?? trimmed
            return ["ok": true, "executed": true, "detail": title]
        }
        guard let path = findBundle(trimmed) else {
            return ["ok": false, "executed": false, "detail": "Could not find \(trimmed)."]
        }
        let config = NSWorkspace.OpenConfiguration()
        config.activates = activate
        NSWorkspace.shared.openApplication(at: URL(fileURLWithPath: path), configuration: config) { _, error in
            if let error { NSLog("AEGIS open \(trimmed): \(error.localizedDescription)") }
        }
        return ["ok": true, "executed": true, "detail": activate ? "opened in front" : "opened without activating"]
    }

    private static func press(_ action: [String: Any]) -> [String: Any] {
        let element: AXUIElement?
        if let x = number(action["x"]), let y = number(action["y"]) {
            element = elementAt(x: x, y: y)
        } else if let path = indexPath(action["path"]), let pid = resolvePid(action["app"] ?? action["pid"]) {
            element = elementAt(path: path, pid: pid)
        } else if let title = action["text"] as? String, let pid = resolvePid(action["app"] ?? action["pid"]) {
            if isChrome(pid) {
                let snapshot = chromeControls(pid)
                let singleButton = action["key"] as? String == "single_web_button"
                let webButtons = snapshot.controls.filter { $0.web && $0.role == "AXButton" }
                if singleButton && (!snapshot.complete || webButtons.count != 1) {
                    return ["ok": false, "executed": false, "detail": "Name the button to press in Chrome."]
                }
                let controls = singleButton ? webButtons : snapshot.controls
                let exact = controls.filter { $0.title.localizedCaseInsensitiveCompare(title) == .orderedSame }
                let matches = exact.isEmpty && !singleButton && snapshot.complete
                    ? controls.filter { $0.title.localizedCaseInsensitiveContains(title) }
                    : exact
                guard !title.isEmpty, matches.count == 1, let match = matches.first else {
                    return [
                        "ok": false, "executed": false,
                        "detail": matches.count > 1
                            ? "More than one control matched in Chrome’s current window. Name the control more precisely."
                            : "No control with that name was found in Chrome’s current window.",
                    ]
                }
                element = match.element
            } else {
                element = findFirst(pid: pid, query: title)
            }
        } else {
            element = nil
        }
        guard let element else {
            return ["ok": false, "executed": false, "detail": "No accessibility element matched. The pointer was not moved."]
        }
        if secure(element) {
            return ["ok": false, "executed": false, "detail": "The control is a secure field."]
        }
        let err = AXUIElementPerformAction(element, kAXPressAction as CFString)
        if err != .success {
            return ["ok": false, "executed": false, "detail": "Accessibility press failed (\(err.rawValue))."]
        }
        return ["ok": true, "executed": true, "detail": "ax_press"]
    }

    private static func setValue(_ action: [String: Any]) -> [String: Any] {
        guard let element = focused() else {
            return ["ok": false, "executed": false, "detail": "No focused element to edit."]
        }
        if secure(element) {
            return ["ok": false, "executed": false, "detail": "The focused control is a secure password field."]
        }
        let text = action["text"] as? String ?? ""
        guard !text.isEmpty, !text.contains("\n"), text.count <= 2000 else {
            return ["ok": false, "executed": false, "detail": "Typed text is empty, too long, or contains a newline."]
        }
        var settable: DarwinBoolean = false
        AXUIElementIsAttributeSettable(element, kAXValueAttribute as CFString, &settable)
        guard settable.boolValue else {
            return ["ok": false, "executed": false, "detail": "The focused element has no settable value."]
        }
        let current = string(element, kAXValueAttribute) ?? ""
        let next = action["kind"] as? String == "set_value" ? text : current + text
        guard next.count <= 4000 else {
            return ["ok": false, "executed": false, "detail": "The resulting value is too long."]
        }
        let err = AXUIElementSetAttributeValue(element, kAXValueAttribute as CFString, next as CFString)
        if err != .success {
            return ["ok": false, "executed": false, "detail": "Could not set the value (\(err.rawValue))."]
        }
        return ["ok": true, "executed": true, "detail": "set_value"]
    }

    private static func scroll(_ action: [String: Any]) -> [String: Any] {
        guard let x = number(action["x"]), let y = number(action["y"]), let element = elementAt(x: x, y: y) else {
            return ["ok": false, "executed": false, "detail": "Scroll needs a point on an accessibility element."]
        }
        let dy = number(action["dy"]) ?? 0
        let name = dy >= 0 ? "AXScrollUpByPage" : "AXScrollDownByPage"
        let err = AXUIElementPerformAction(element, name as CFString)
        if err != .success {
            return ["ok": false, "executed": false, "detail": "The element does not scroll. Drive mode can post a scroll wheel event."]
        }
        return ["ok": true, "executed": true, "detail": "scroll"]
    }

    private static func window(_ action: [String: Any]) -> [String: Any] {
        guard let pid = resolvePid(action["app"] ?? action["pid"]) else {
            return ["ok": false, "executed": false, "detail": "No application matched."]
        }
        let verb = (action["key"] as? String ?? "raise").lowercased()
        let title = (action["text"] as? String ?? "").lowercased()
        let list = windowElements(pid)
        let window = list.first { element in
            title.isEmpty || (string(element, kAXTitleAttribute) ?? "").lowercased().contains(title)
        }
        guard let window else {
            return ["ok": false, "executed": false, "detail": "No window matched."]
        }
        switch verb {
        case "raise":
            let err = AXUIElementPerformAction(window, kAXRaiseAction as CFString)
            return err == .success
                ? ["ok": true, "executed": true, "detail": "raise"]
                : ["ok": false, "executed": false, "detail": "Could not raise the window."]
        case "minimize":
            let err = AXUIElementSetAttributeValue(window, kAXMinimizedAttribute as CFString, kCFBooleanTrue)
            return err == .success
                ? ["ok": true, "executed": true, "detail": "minimize"]
                : ["ok": false, "executed": false, "detail": "Could not minimize the window."]
        case "close":
            guard let button = copyElement(window, kAXCloseButtonAttribute) else {
                return ["ok": false, "executed": false, "detail": "The window has no close button."]
            }
            let err = AXUIElementPerformAction(button, kAXPressAction as CFString)
            return err == .success
                ? ["ok": true, "executed": true, "detail": "close"]
                : ["ok": false, "executed": false, "detail": "Could not press the close button."]
        default:
            return ["ok": false, "executed": false, "detail": "Window action must be raise, minimize, or close."]
        }
    }

    private static func apps(includeWindows: Bool) -> [[String: Any]] {
        let front = NSWorkspace.shared.frontmostApplication?.processIdentifier
        let canReadWindows = includeWindows && trusted()
        var apps = NSWorkspace.shared.runningApplications.filter { $0.activationPolicy == .regular }
        if let index = apps.firstIndex(where: { $0.processIdentifier == front }) {
            let frontApp = apps.remove(at: index)
            apps.insert(frontApp, at: 0)
        }
        return apps
            .prefix(40)
            .enumerated()
            .map { index, app in
                var item: [String: Any] = [
                    "name": app.localizedName ?? "",
                    "bundle_id": app.bundleIdentifier ?? "",
                    "pid": Int(app.processIdentifier),
                    "front": app.processIdentifier == front,
                ]
                if canReadWindows && index < 8 {
                    let titles = windows(app.processIdentifier)
                        .prefix(3)
                        .compactMap { $0["title"] as? String }
                        .filter { !$0.isEmpty }
                    if !titles.isEmpty {
                        item["windows"] = Array(titles)
                    }
                }
                return item
            }
    }

    private struct ChromeControl {
        let element: AXUIElement
        let role: String
        let title: String
        let web: Bool
    }

    private static func isChrome(_ pid: pid_t) -> Bool {
        NSRunningApplication(processIdentifier: pid)?.bundleIdentifier == chromeBundleID
    }

    private static func chromeControls(_ pid: pid_t) -> (controls: [ChromeControl], complete: Bool, window: String) {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 0.15)
        // Chrome requests its native accessibility APIs when an assistive client reads AXRole.
        _ = string(app, kAXRoleAttribute)
        guard let window = copyElement(app, kAXFocusedWindowAttribute) ?? copyElement(app, kAXMainWindowAttribute) else {
            return ([], false, "")
        }
        let windowTitle = string(window, kAXTitleAttribute) ?? ""
        let deadline = ProcessInfo.processInfo.systemUptime + 0.9
        var queue: [(element: AXUIElement, depth: Int, web: Bool)] = [(window, 0, false)]
        var controls: [ChromeControl] = []
        var complete = true
        var index = 0
        while index < queue.count && index < 400 && controls.count < nodeCap {
            guard ProcessInfo.processInfo.systemUptime < deadline else { break }
            let node = queue[index]
            index += 1
            let role = string(node.element, kAXRoleAttribute) ?? ""
            let web = node.web || role == "AXWebArea"
            if ["AXButton", "AXLink", "AXTextField", "AXTextArea", "AXCheckBox", "AXRadioButton", "AXPopUpButton", "AXTab", "AXMenuButton"].contains(role),
               !secure(node.element),
               !boolAttr(node.element, "AXHidden") {
                let title = [kAXTitleAttribute, kAXDescriptionAttribute, kAXIdentifierAttribute]
                    .lazy.compactMap { string(node.element, $0)?.trimmingCharacters(in: .whitespacesAndNewlines) }
                    .first { !$0.isEmpty }
                controls.append(ChromeControl(element: node.element, role: role, title: title ?? "", web: web))
            }
            let descendants = children(node.element)
            let limit = node.depth < 18 ? min(64, 400 - queue.count) : 0
            if descendants.count > limit { complete = false }
            queue.append(contentsOf: descendants.prefix(limit).map { ($0, node.depth + 1, web) })
        }
        return (controls, complete && index == queue.count, windowTitle)
    }

    private static func matchRunning(_ name: String) -> NSRunningApplication? {
        let needle = name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !needle.isEmpty else { return nil }
        let apps = NSWorkspace.shared.runningApplications.filter { $0.activationPolicy == .regular }
        var best: (Int, NSRunningApplication)?
        for app in apps {
            let score = appScore(app.localizedName ?? "", app.bundleIdentifier ?? "", needle)
            if score > (best?.0 ?? 0) {
                best = (score, app)
            }
        }
        return best?.1
    }

    private static func appScore(_ name: String, _ bundle: String, _ needle: String) -> Int {
        let title = name.lowercased()
        let bundle = bundle.lowercased()
        if title == needle || bundle == needle { return 100 }
        if bundle.split(separator: ".").last.map(String.init) == needle { return 80 }
        if title.split(separator: " ").contains(where: { $0 == Substring(needle) }) { return 70 }
        if needle.count >= 4 && (title.contains(needle) || bundle.contains(needle)) { return 50 }
        return 0
    }

    private static func findBundle(_ name: String) -> String? {
        let needle = name.lowercased()
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let roots = [
            "/Applications",
            "/System/Applications",
            "/System/Applications/Utilities",
            "\(home)/Applications",
        ]
        var best: (Int, String)?
        for root in roots {
            let names = (try? FileManager.default.contentsOfDirectory(atPath: root)) ?? []
            for file in names where file.lowercased().hasSuffix(".app") {
                let title = String(file.dropLast(4))
                let score = appScore(title, "", needle)
                if score > (best?.0 ?? 0) {
                    best = (score, "\(root)/\(file)")
                }
            }
        }
        return best?.1
    }

    private static func windows(_ pid: pid_t) -> [[String: Any]] {
        windowElements(pid).prefix(40).enumerated().map { index, element in
            var item: [String: Any] = [
                "title": string(element, kAXTitleAttribute) ?? "",
                "role": string(element, kAXRoleAttribute) ?? "",
                "index": index,
                "minimized": boolAttr(element, kAXMinimizedAttribute),
            ]
            if let origin = point(element, kAXPositionAttribute) {
                item["x"] = Int(origin.x)
                item["y"] = Int(origin.y)
            }
            if let size = point(element, kAXSizeAttribute) {
                item["width"] = Int(size.x)
                item["height"] = Int(size.y)
            }
            return item
        }
    }

    private static func walk(
        _ element: AXUIElement,
        path: [Int],
        depth: Int,
        maxDepth: Int,
        into nodes: inout [[String: Any]],
        match query: String?
    ) {
        if nodes.count >= (query == nil ? nodeCap : 8) { return }
        let described = describe(element, path: path)
        let hay = "\(described["role"] ?? "") \(described["title"] ?? "") \(described["identifier"] ?? "")"
        if query == nil || hay.localizedCaseInsensitiveContains(query!) {
            nodes.append(described)
        }
        if query != nil && nodes.count >= 8 { return }
        if depth >= maxDepth { return }
        for (index, child) in children(element).prefix(childCap).enumerated() {
            walk(child, path: path + [index], depth: depth + 1, maxDepth: maxDepth, into: &nodes, match: query)
            if nodes.count >= (query == nil ? nodeCap : 8) { return }
        }
    }

    private static func describe(_ element: AXUIElement, path: [Int]) -> [String: Any] {
        var item: [String: Any] = [
            "role": string(element, kAXRoleAttribute) ?? "",
            "title": clipped(string(element, kAXTitleAttribute) ?? ""),
            "identifier": clipped(string(element, kAXIdentifierAttribute) ?? ""),
            "path": path,
            "secure": secure(element),
        ]
        if !secure(element), let value = string(element, kAXValueAttribute) {
            item["value"] = clipped(value)
        }
        return item
    }

    private static func findFirst(pid: pid_t, query: String) -> AXUIElement? {
        var found: AXUIElement?
        seek(AXUIElementCreateApplication(pid), depth: 0, query: query, found: &found)
        return found
    }

    private static func seek(_ element: AXUIElement, depth: Int, query: String, found: inout AXUIElement?) {
        if found != nil || depth > 6 { return }
        let title = string(element, kAXTitleAttribute) ?? ""
        let ident = string(element, kAXIdentifierAttribute) ?? ""
        if title.localizedCaseInsensitiveContains(query) || ident.localizedCaseInsensitiveContains(query) {
            found = element
            return
        }
        for child in children(element).prefix(childCap) {
            seek(child, depth: depth + 1, query: query, found: &found)
            if found != nil { return }
        }
    }

    private static func elementAt(path: [Int], pid: pid_t) -> AXUIElement? {
        var current = AXUIElementCreateApplication(pid)
        for index in path.prefix(12) {
            let kids = children(current)
            guard index >= 0, index < kids.count else { return nil }
            current = kids[index]
        }
        return path.isEmpty ? nil : current
    }

    private static func elementAt(x: Double, y: Double) -> AXUIElement? {
        var element: AXUIElement?
        let err = AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(x), Float(y), &element)
        return err == .success ? element : nil
    }

    private static func focused() -> AXUIElement? {
        copyElement(AXUIElementCreateSystemWide(), kAXFocusedUIElementAttribute)
    }

    private static func windowElements(_ pid: pid_t) -> [AXUIElement] {
        var value: CFTypeRef?
        let app = AXUIElementCreateApplication(pid)
        guard AXUIElementCopyAttributeValue(app, kAXWindowsAttribute as CFString, &value) == .success,
              let value else { return [] }
        return value as? [AXUIElement] ?? []
    }

    private static func children(_ element: AXUIElement) -> [AXUIElement] {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXChildrenAttribute as CFString, &value) == .success,
              let value else { return [] }
        return value as? [AXUIElement] ?? []
    }

    private static func copyElement(_ element: AXUIElement, _ attribute: String) -> AXUIElement? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success,
              let value else { return nil }
        guard CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        return (value as! AXUIElement)
    }

    private static func string(_ element: AXUIElement, _ attribute: String) -> String? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success else { return nil }
        return value as? String
    }

    private static func boolAttr(_ element: AXUIElement, _ attribute: String) -> Bool {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success,
              let number = value as? NSNumber else { return false }
        return number.boolValue
    }

    private static func point(_ element: AXUIElement, _ attribute: String) -> CGPoint? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success,
              let value, CFGetTypeID(value) == AXValueGetTypeID() else { return nil }
        let ax = value as! AXValue
        if AXValueGetType(ax) == .cgPoint {
            var point = CGPoint.zero
            guard AXValueGetValue(ax, .cgPoint, &point) else { return nil }
            return point
        }
        if AXValueGetType(ax) == .cgSize {
            var size = CGSize.zero
            guard AXValueGetValue(ax, .cgSize, &size) else { return nil }
            return CGPoint(x: size.width, y: size.height)
        }
        return nil
    }

    /// True when focus is a password field, false when it is not, nil when Accessibility has no focus.
    static func focusedIsSecure() -> Bool? {
        guard let element = focused() else { return nil }
        return isSecureControl(element)
    }

    /// True when the element under a screen point is a password field.
    static func hitIsSecure(x: Double, y: Double) -> Bool {
        guard let element = elementAt(x: x, y: y) else { return false }
        return isSecureControl(element)
    }

    private static func secure(_ element: AXUIElement) -> Bool {
        isSecureControl(element)
    }

    /// Password fields, including web fields whose role is a plain text field but whose
    /// placeholder or description says password. A button titled Password is not a field.
    private static func isSecureControl(_ element: AXUIElement) -> Bool {
        if passwordField(element) { return true }
        if let parent = copyElement(element, kAXParentAttribute), passwordField(parent) {
            return true
        }
        return false
    }

    private static func passwordField(_ element: AXUIElement) -> Bool {
        let role = (string(element, kAXRoleAttribute) ?? "").lowercased()
        let sub = (string(element, kAXSubroleAttribute) ?? "").lowercased()
        let roleDescription = (string(element, kAXRoleDescriptionAttribute) ?? "").lowercased()
        if role.contains("secure") || sub.contains("secure") || roleDescription.contains("secure")
            || role.contains("password") || sub.contains("password") || roleDescription.contains("password") {
            return true
        }
        let entry = role.contains("text") || role.contains("combo") || role.contains("search")
        guard entry else { return false }
        let hints = [
            string(element, kAXPlaceholderValueAttribute),
            string(element, kAXDescriptionAttribute),
            string(element, kAXTitleAttribute),
            string(element, kAXIdentifierAttribute),
            string(element, kAXHelpAttribute),
        ]
        .compactMap { $0?.lowercased() }
        .joined(separator: " ")
        return hints.contains("password") || hints.contains("passwd") || hints.contains("passcode")
    }

    private static func resolvePid(_ raw: Any?) -> pid_t? {
        if let number = raw as? NSNumber, number.int32Value > 0 {
            return number.int32Value
        }
        if let text = raw as? String {
            let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
            if let number = Int32(trimmed), number > 0 { return number }
            if !trimmed.isEmpty {
                return matchRunning(trimmed)?.processIdentifier
            }
        }
        return NSWorkspace.shared.frontmostApplication?.processIdentifier
    }

    private static func indexPath(_ raw: Any?) -> [Int]? {
        guard let list = raw as? [Any] else { return nil }
        return list.compactMap { item in
            (item as? NSNumber)?.intValue
        }
    }

    private static func intValue(_ raw: Any?) -> Int? {
        (raw as? NSNumber)?.intValue
    }

    private static func number(_ raw: Any?) -> Double? {
        (raw as? NSNumber)?.doubleValue
    }

    private static func clipped(_ text: String) -> String {
        String(text.prefix(180))
    }

    private static func denied() -> [String: Any] {
        ["ok": false, "detail": "Grant Accessibility to Aegis.app in System Settings."]
    }
}
