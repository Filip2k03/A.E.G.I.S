import AppKit

@MainActor
final class OverlayPanel {
    private let panel: NSPanel
    private let label = NSTextField(labelWithString: "A.E.G.I.S.")
    private let hint = NSTextField(wrappingLabelWithString: "")
    private let reticle = ReticleView()
    private let permissions = PermissionCard()
    var onOpenAccessibility: () -> Void = {}
    var onOpenScreenRecording: () -> Void = {}
    var onOpenMicrophone: () -> Void = {}
    var onRevealApp: () -> Void = {}
    var onRelaunch: () -> Void = {}

    init() {
        panel = NSPanel(
            contentRect: NSScreen.main?.frame ?? .zero,
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        panel.level = .statusBar
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.ignoresMouseEvents = true
        panel.hidesOnDeactivate = false
        let root = NSView(frame: panel.contentView?.bounds ?? .zero)
        root.autoresizingMask = [.width, .height]
        label.font = NSFont.systemFont(ofSize: 12, weight: .medium)
        label.textColor = NSColor(calibratedWhite: 0.93, alpha: 1)
        label.drawsBackground = true
        label.backgroundColor = NSColor(calibratedWhite: 0.08, alpha: 0.88)
        label.alignment = .center
        label.wantsLayer = true
        label.layer?.cornerRadius = 6
        hint.font = NSFont.systemFont(ofSize: 11, weight: .regular)
        hint.textColor = NSColor(calibratedWhite: 0.93, alpha: 1)
        hint.drawsBackground = true
        hint.backgroundColor = NSColor(calibratedWhite: 0.08, alpha: 0.88)
        hint.alignment = .center
        hint.maximumNumberOfLines = 4
        hint.isHidden = true
        reticle.isHidden = true
        root.addSubview(label)
        root.addSubview(hint)
        root.addSubview(reticle)
        panel.contentView = root
        permissions.onAccess = { [weak self] in self?.onOpenAccessibility() }
        permissions.onScreen = { [weak self] in self?.onOpenScreenRecording() }
        permissions.onReveal = { [weak self] in self?.onRevealApp() }
        permissions.onMicrophone = { [weak self] in self?.onOpenMicrophone() }
        permissions.onRelaunch = { [weak self] in self?.onRelaunch() }
    }

    func setAppPath(_ path: String) {
        permissions.setAppPath(path)
    }

    func setPermissionNote(_ text: String) {
        permissions.setNote(text)
    }

    func setPermissionPrompt(_ visible: Bool) {
        permissions.show(visible)
    }

    func setRelaunchTitle(_ title: String) {
        permissions.setRelaunchTitle(title)
    }

    func orderFront() {
        resize()
        panel.orderFrontRegardless()
    }

    func setPermissionTitle(_ title: String) {
        permissions.setTitle(title)
    }

    func setStatus(_ text: String) {
        resize()
        label.stringValue = "  A.E.G.I.S.   \(text)  "
        label.sizeToFit()
        guard let screen = NSScreen.main else { return }
        let width = max(160, label.frame.width + 16)
        let frame = screen.visibleFrame
        label.frame = NSRect(x: frame.midX - panel.frame.minX - width / 2, y: frame.maxY - panel.frame.minY - 48, width: width, height: 24)
    }

    func setHint(_ text: String?) {
        resize()
        guard let text, !text.isEmpty, let screen = NSScreen.main else {
            hint.isHidden = true
            return
        }
        hint.stringValue = text
        hint.isHidden = false
        let frame = screen.visibleFrame
        let width = min(520, frame.width - 80)
        hint.frame = NSRect(x: frame.midX - panel.frame.minX - width / 2, y: frame.maxY - panel.frame.minY - 112, width: width, height: 52)
    }

    func setTarget(x: Double, y: Double) {
        resize()
        guard let screen = NSScreen.main else { return }
        let size: CGFloat = 36
        let localX = CGFloat(x) - panel.frame.minX - size / 2
        let localY = (screen.frame.height - CGFloat(y)) - panel.frame.minY - size / 2
        reticle.frame = NSRect(x: localX, y: localY, width: size, height: size)
        reticle.isHidden = false
        reticle.needsDisplay = true
    }

    func clearTarget() {
        reticle.isHidden = true
    }

    private func resize() {
        guard let screen = NSScreen.main else { return }
        panel.setFrame(screen.frame, display: true)
    }
}

@MainActor
private final class PermissionCard: NSObject {
    private let panel: NSPanel
    var onAccess: () -> Void = {}
    var onScreen: () -> Void = {}
    var onReveal: () -> Void = {}
    var onMicrophone: () -> Void = {}
    var onRelaunch: () -> Void = {}
    private let note = NSTextField(wrappingLabelWithString: "")
    private let path = NSTextField(wrappingLabelWithString: "")
    private let relaunchButton: NSButton

    override init() {
        panel = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: 480, height: 400),
            styleMask: [.titled, .nonactivatingPanel, .utilityWindow],
            backing: .buffered,
            defer: false
        )
        let button = NSButton(title: "Quit and reopen", target: nil, action: #selector(relaunch))
        button.frame = NSRect(x: 16, y: 20, width: 448, height: 32)
        button.bezelStyle = .rounded
        relaunchButton = button
        super.init()
        button.target = self
        panel.title = "A.E.G.I.S. Permissions · Capture off"
        panel.level = .floating
        panel.isFloatingPanel = true
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.isReleasedWhenClosed = false
        note.frame = NSRect(x: 16, y: 268, width: 448, height: 116)
        note.font = .systemFont(ofSize: 12)
        note.maximumNumberOfLines = 8
        let caption = NSTextField(labelWithString: "Running app")
        caption.frame = NSRect(x: 16, y: 246, width: 448, height: 18)
        caption.font = .systemFont(ofSize: 11, weight: .semibold)
        caption.textColor = .secondaryLabelColor
        path.frame = NSRect(x: 16, y: 196, width: 448, height: 48)
        path.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        path.textColor = .labelColor
        path.maximumNumberOfLines = 3
        path.isSelectable = true
        path.lineBreakMode = .byCharWrapping
        let settings = NSButton(title: "Open Screen Recording", target: self, action: #selector(openScreen))
        settings.frame = NSRect(x: 16, y: 156, width: 448, height: 32)
        settings.bezelStyle = .rounded
        let access = NSButton(title: "Open Accessibility", target: self, action: #selector(openAccess))
        access.frame = NSRect(x: 16, y: 116, width: 216, height: 28)
        access.bezelStyle = .rounded
        let reveal = NSButton(title: "Reveal Aegis.app in Finder", target: self, action: #selector(revealApp))
        reveal.frame = NSRect(x: 244, y: 116, width: 220, height: 28)
        reveal.bezelStyle = .rounded
        let microphone = NSButton(title: "Open Microphone", target: self, action: #selector(openMicrophone))
        microphone.frame = NSRect(x: 16, y: 76, width: 448, height: 28)
        microphone.bezelStyle = .rounded
        panel.contentView?.addSubview(note)
        panel.contentView?.addSubview(caption)
        panel.contentView?.addSubview(path)
        panel.contentView?.addSubview(settings)
        panel.contentView?.addSubview(access)
        panel.contentView?.addSubview(reveal)
        panel.contentView?.addSubview(microphone)
        panel.contentView?.addSubview(relaunchButton)
    }

    func setTitle(_ title: String) {
        panel.title = title
    }

    func setRelaunchTitle(_ title: String) {
        guard relaunchButton.title != title else { return }
        relaunchButton.title = title
    }

    func setAppPath(_ text: String) {
        path.stringValue = text
        path.toolTip = text
    }

    func setNote(_ text: String) {
        note.stringValue = text
    }

    func show(_ visible: Bool) {
        guard visible else {
            panel.orderOut(nil)
            return
        }
        if let screen = NSScreen.main {
            let visibleFrame = screen.visibleFrame
            let size = panel.frame.size
            panel.setFrameOrigin(NSPoint(
                x: visibleFrame.midX - size.width / 2,
                y: visibleFrame.maxY - size.height - 24
            ))
        }
        if !panel.isVisible { panel.orderFrontRegardless() }
    }

    @objc private func openAccess() { onAccess() }
    @objc private func openScreen() { onScreen() }
    @objc private func openMicrophone() { onMicrophone() }
    @objc private func revealApp() { onReveal() }
    @objc private func relaunch() { onRelaunch() }
}

private final class ReticleView: NSView {
    override func draw(_ dirtyRect: NSRect) {
        NSColor(calibratedRed: 0.72, green: 0.78, blue: 0.84, alpha: 0.95).setStroke()
        let path = NSBezierPath(ovalIn: bounds.insetBy(dx: 2, dy: 2))
        path.lineWidth = 2
        path.stroke()
        NSColor(calibratedRed: 0.85, green: 0.9, blue: 0.95, alpha: 0.95).setFill()
        NSBezierPath(ovalIn: NSRect(x: bounds.midX - 2, y: bounds.midY - 2, width: 4, height: 4)).fill()
        let cross = NSBezierPath()
        cross.move(to: NSPoint(x: bounds.midX, y: bounds.minY + 4))
        cross.line(to: NSPoint(x: bounds.midX, y: bounds.maxY - 4))
        cross.move(to: NSPoint(x: bounds.minX + 4, y: bounds.midY))
        cross.line(to: NSPoint(x: bounds.maxX - 4, y: bounds.midY))
        cross.lineWidth = 1
        cross.stroke()
    }
}
