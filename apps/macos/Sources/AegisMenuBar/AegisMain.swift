import AppKit

@main
enum AegisMain {
    @MainActor
    static func main() {
        let app = NSApplication.shared
        let delegate = AppDelegate()
        app.delegate = delegate
        app.setActivationPolicy(.accessory)
        withExtendedLifetime(delegate) { app.run() }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private let statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
    private let model = AppModel()
    private let updates = UpdateCheck()
    private var hotkeys: HotkeyMonitor?

    func applicationDidFinishLaunching(_ notification: Notification) {
        model.onChange = { [weak self] in self?.rebuildMenu() }
        updates.onChange = { [weak self] in self?.rebuildMenu() }
        model.start()
        hotkeys = HotkeyMonitor(
            spec: model.runtime.pushToTalk,
            onTalkDown: { [weak self] in self?.model.beginTalk() },
            onTalkUp: { [weak self] in self?.model.endTalk() },
            onEscape: { [weak self] in self?.model.emergencyStop() }
        )
        hotkeys?.start()
        rebuildMenu()
        updates.refresh(reportIfCurrent: false)
    }

    private func rebuildMenu() {
        refreshStatusItem()
        let menu = NSMenu()
        for line in [model.brainLine(), model.captureLine(), model.modeLine(), model.stateLine(), model.frontLine()] {
            let row = NSMenuItem(title: line, action: nil, keyEquivalent: "")
            row.isEnabled = false
            menu.addItem(row)
        }
        menu.addItem(.separator())

        let modes = NSMenu()
        for mode in ["dry_run", "guide", "background", "drive"] {
            let item = NSMenuItem(title: modeTitle(mode), action: #selector(setMode(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = mode
            item.state = model.mode == mode ? .on : .off
            modes.addItem(item)
        }
        let modeItem = NSMenuItem(title: "Mode", action: nil, keyEquivalent: "")
        modeItem.submenu = modes
        menu.addItem(modeItem)

        let talk = NSMenuItem(title: "Speak replies", action: #selector(toggleSpeech), keyEquivalent: "")
        talk.target = self
        talk.state = model.speak ? .on : .off
        menu.addItem(talk)

        let wake = NSMenuItem(title: "Wake phrase", action: #selector(toggleWake), keyEquivalent: "")
        wake.target = self
        wake.state = model.wakeArmed ? .on : .off
        menu.addItem(wake)

        menu.addItem(.separator())
        menu.addItem(item("Emergency stop", #selector(stop), "\u{1b}"))
        menu.addItem(item("Resume", #selector(resume), ""))
        menu.addItem(.separator())
        if !model.brainConnected {
            let start = item("Start brain", #selector(startBrain), "")
            start.isEnabled = !model.brainBusy
            menu.addItem(start)
        }
        let permissions = NSMenuItem(title: model.permissionSummary(), action: nil, keyEquivalent: "")
        permissions.isEnabled = false
        menu.addItem(permissions)
        let appPath = NSMenuItem(title: "App · \(model.runningAppPath())", action: nil, keyEquivalent: "")
        appPath.isEnabled = false
        appPath.toolTip = model.runningAppPath()
        menu.addItem(appPath)
        menu.addItem(item("Reveal Aegis.app in Finder", #selector(revealApp), ""))
        menu.addItem(item("Request Accessibility…", #selector(requestAccessibility), ""))
        menu.addItem(item("Request Screen Recording…", #selector(requestScreenRecording), ""))
        if !model.captureAnnounced {
            menu.addItem(item("Open System Settings", #selector(openSystemSettings), ""))
        }
        menu.addItem(item("Open Accessibility settings", #selector(openAccessibility), ""))
        menu.addItem(item("Open Screen Recording settings", #selector(openCapture), ""))
        if !model.captureAnnounced {
            menu.addItem(item(model.relaunchTitle(), #selector(relaunchApp), ""))
        }
        menu.addItem(item("Microphone settings…", #selector(openMicrophone), ""))
        menu.addItem(item("Status window…", #selector(openPanel), ""))
        menu.addItem(item("Open config", #selector(openConfig), ""))
        menu.addItem(.separator())
        if let notice = updates.notice {
            let available = item("Update available — \(notice.version)", #selector(openUpdate), "")
            available.toolTip = notice.message
            menu.addItem(available)
        }
        menu.addItem(item("Check for updates…", #selector(checkUpdates), ""))
        menu.addItem(item("About A.E.G.I.S.", #selector(showAbout), ""))
        menu.addItem(.separator())
        menu.addItem(item("Quit A.E.G.I.S.", #selector(quit), "q"))
        statusItem.menu = menu
    }

    private func refreshStatusItem() {
        guard let button = statusItem.button else { return }
        let image = Brand.menuBarImage()
        button.image = image
        button.imagePosition = .imageLeading
        button.title = " \(model.menuBarTitle())"
        button.font = .systemFont(ofSize: 13, weight: .medium)
        button.toolTip = "A.E.G.I.S. · \(model.brainLine()) · \(model.captureLine()) · \(model.modeLine()) · \(model.stateLine()) · \(model.runningAppPath())"
        if model.stateLabel == "Stopped" {
            button.contentTintColor = .systemRed
        } else if !model.brainConnected {
            button.contentTintColor = model.stateLabel == "Starting" ? .secondaryLabelColor : .systemOrange
        } else if !model.captureAnnounced {
            button.contentTintColor = .secondaryLabelColor
        } else {
            button.contentTintColor = nil
        }
    }

    private func item(_ title: String, _ action: Selector, _ key: String) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: key)
        item.target = self
        return item
    }

    @objc private func setMode(_ sender: NSMenuItem) {
        guard let mode = sender.representedObject as? String else { return }
        model.setMode(mode)
    }

    @objc private func toggleSpeech() { model.setSpeak(!model.speak) }
    @objc private func toggleWake() { model.setWake(!model.wakeArmed) }
    @objc private func relaunchApp() { model.relaunch() }
    @objc private func stop() { model.emergencyStop() }
    @objc private func resume() { model.resume() }
    @objc private func openConfig() { model.openConfig() }
    @objc private func openPanel() { model.openPanel() }
    @objc private func showAbout() {
        let note = updates.notice.map { "\($0.message) \($0.page.absoluteString)" }
        AboutWindow.show(update: note)
    }
    @objc private func checkUpdates() { updates.refresh(reportIfCurrent: true) }
    @objc private func openUpdate() {
        guard let page = updates.notice?.page else { return }
        NSWorkspace.shared.open(page)
    }
    @objc private func quit() { NSApp.terminate(nil) }

    @objc private func startBrain() { model.startBrain() }
    @objc private func requestAccessibility() { model.requestAccessibility() }
    @objc private func requestScreenRecording() { model.requestScreenRecording() }
    @objc private func openSystemSettings() { model.openSystemSettings() }
    @objc private func openAccessibility() { model.openAccessibilitySettings() }
    @objc private func revealApp() { model.revealRunningApp() }

    @objc private func openCapture() { model.openScreenRecordingSettings() }

    @objc private func openMicrophone() {
        open(url: "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Microphone")
    }

    private func open(url: String) {
        guard let destination = URL(string: url) else { return }
        NSWorkspace.shared.open(destination)
    }
}

private func modeTitle(_ mode: String) -> String {
    switch mode {
    case "dry_run": return "Dry run"
    case "guide": return "Guide"
    case "background": return "Background"
    case "drive": return "Drive"
    default: return mode
    }
}
