import AppKit
import AVFoundation
import Darwin
import Speech

struct RuntimeFile: Decodable {
    var host: String = "127.0.0.1"
    var port: Int = 8765
    var token: String = ""
    var mode: String = "dry_run"
    var pushToTalk: String = "ctrl+space"
    var wake: String = "hey aegis"
    var wakeEnabled: Bool = true

    enum CodingKeys: String, CodingKey {
        case host, port, token, mode, wake
        case pushToTalk = "push_to_talk"
        case wakeEnabled = "wake_enabled"
    }

    init() {}

    init(from decoder: Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        host = try values.decodeIfPresent(String.self, forKey: .host) ?? "127.0.0.1"
        port = try values.decodeIfPresent(Int.self, forKey: .port) ?? 8765
        token = try values.decodeIfPresent(String.self, forKey: .token) ?? ""
        mode = try values.decodeIfPresent(String.self, forKey: .mode) ?? "dry_run"
        pushToTalk = try values.decodeIfPresent(String.self, forKey: .pushToTalk) ?? "ctrl+space"
        wake = try values.decodeIfPresent(String.self, forKey: .wake) ?? "hey aegis"
        wakeEnabled = try values.decodeIfPresent(Bool.self, forKey: .wakeEnabled) ?? true
    }
}

@MainActor
final class AppModel {
    private(set) var runtime = RuntimeFile()
    private(set) var mode = "dry_run"
    private(set) var speak = true
    private(set) var stateLabel = "Starting"
    /// One-line description of the action the brain is considering. Empty when idle.
    private var liveAction = ""
    private(set) var brainConnected = false
    var onChange: () -> Void = {}

    private let client = BrainClient()
    private let overlay = OverlayPanel()
    private let talk = PushToTalk()
    private let voice = TalkBack()
    private let wake = WakeListener()
    private(set) var wakeArmed = false
    private(set) var captureAnnounced = false
    private var inputAnnounced = false
    private var wakeTask: Task<Void, Never>?
    private var brainProcess: Process?
    private var permissionTimer: Timer?
    private var permissionObserver: NSObjectProtocol?
    private var frontObserver: NSObjectProtocol?
    private var lastFront = ""
    private var lastScale: CGFloat = 2
    /// The user opened a Privacy pane from this app during this launch.
    private var privacyPaneOpened = false
    private var voicePaneOpened = false
    private var talkEpoch = 0
    private var lastVoiceGranted = false
    private var lastOverlayNote = ""
    private var stopped = false
    private var brainRetry: Timer?
    private var booting = false
    private var brainAttempts = 0
    private(set) var brainBusy = false

    func start() {
        Access.logLaunchGrants()
        Access.logRunningApp()
        runtime = loadRuntime()
        mode = runtime.mode
        overlay.setAppPath(Access.runningAppPath())
        announce(forceConnect: false)
        overlay.orderFront()
        showChrome("Starting")
        client.onEvent = { [weak self] event in self?.handle(event) }
        client.onDisconnect = { [weak self] in
            guard let self else { return }
            self.brainConnected = false
            self.stateLabel = "Offline"
            self.showChrome("Offline")
            self.onChange()
            self.scheduleBrainRetry()
        }
        talk.onFinal = { [weak self] text in
            guard let self, !text.isEmpty else { return }
            self.client.send(["type": "utterance", "text": text])
        }
        talk.onDenied = { [weak self] reason in
            guard let self else { return }
            self.wakeTask?.cancel()
            self.stateLabel = "Idle"
            self.noteVoiceBlocked(reason)
        }
        wake.onPhrase = { [weak self] in self?.heardWake() }
        wake.onNeedsPermission = { [weak self] reason in
            self?.noteVoiceBlocked(reason)
        }
        if runtime.wakeEnabled {
            setWake(true)
        }
        overlay.onOpenAccessibility = { [weak self] in self?.openAccessibilitySettings() }
        overlay.onOpenScreenRecording = { [weak self] in self?.openScreenRecordingSettings() }
        overlay.onRevealApp = { [weak self] in self?.revealRunningApp() }
        overlay.onOpenMicrophone = { [weak self] in self?.openMicrophoneSettings() }
        overlay.onRelaunch = { [weak self] in self?.relaunch() }
        watchPermissions()
        Task { await boot() }
    }

    func startBrain() {
        brainAttempts = 0
        brainRetry?.invalidate()
        brainRetry = nil
        Task { await self.bringUpBrain() }
    }

    private func boot() async {
        await bringUpBrain()
    }

    private func bringUpBrain() async {
        guard !booting else { return }
        if brainConnected && !runtime.token.isEmpty { return }
        booting = true
        brainBusy = true
        defer {
            booting = false
            brainBusy = false
        }
        stateLabel = "Starting"
        showChrome("Starting")
        onChange()
        let launched = ensureBrain()
        let port = runtime.port == 0 ? 8765 : runtime.port
        for _ in 0..<40 {
            runtime = loadRuntime()
            if !runtime.token.isEmpty && socketProbe(port) { break }
            if launched, let process = brainProcess, !process.isRunning { break }
            try? await Task.sleep(nanoseconds: 100_000_000)
        }
        mode = runtime.mode
        if runtime.token.isEmpty {
            brainConnected = false
            brainAttempts += 1
            stateLabel = socketProbe(port) ? "Port busy" : "No brain"
            showChrome(stateLabel)
            onChange()
            if brainAttempts < 6 {
                scheduleBrainRetry()
            }
            return
        }
        brainAttempts = 0
        brainRetry?.invalidate()
        brainRetry = nil
        announce(forceConnect: true)
        watchPermissions()
        watchFrontApp()
        onChange()
    }

    private func scheduleBrainRetry() {
        brainRetry?.invalidate()
        let timer = Timer(timeInterval: 2.5, repeats: false) { [weak self] _ in
            Task { @MainActor in
                await self?.bringUpBrain()
            }
        }
        brainRetry = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    private func announce(forceConnect: Bool) {
        let inputs = Access.trusted()
        let captures = Access.canCapture()
        captureAnnounced = captures
        inputAnnounced = inputs
        if forceConnect {
            client.connect(runtime: runtime, captures: captures, inputs: inputs)
        } else {
            client.updateAccess(captures: captures, inputs: inputs)
        }
        showChrome(stateLabel)
        onChange()
    }

    private func watchPermissions() {
        permissionTimer?.invalidate()
        let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.refreshAccess() }
        }
        permissionTimer = timer
        RunLoop.main.add(timer, forMode: .common)
        guard permissionObserver == nil else { return }
        permissionObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.refreshAccess()
                self?.updatePermissionCard()
            }
        }
    }

    /// Re-read Accessibility and Screen Recording as soon as the user leaves System Settings.
    private func refreshAccess() {
        let inputs = Access.trusted()
        let captures = Access.canCapture()
        let voice = Access.voiceGranted()
        let voiceChanged = voice != lastVoiceGranted
        lastVoiceGranted = voice
        if captures != captureAnnounced || inputs != inputAnnounced {
            announce(forceConnect: false)
        } else if voiceChanged {
            showChrome(stateLabel)
            onChange()
        } else {
            let note = permissionNote()
            if note != lastOverlayNote {
                showChrome(stateLabel)
                onChange()
            }
        }
        if voiceChanged && voice && wakeArmed && !wake.isPaused {
            wake.start(phrase: runtime.wake.isEmpty ? "hey aegis" : runtime.wake)
        }
    }

    private func showChrome(_ state: String) {
        let title = "\(modeTitle(mode)) · \(state)"
        overlay.setStatus(captureAnnounced ? "\(title) · Capture on" : "\(title) · Capture off")
        let note = permissionNote()
        lastOverlayNote = note
        overlay.setPermissionNote(note)
        overlay.setRelaunchTitle(relaunchTitle())
        updatePermissionCard()
        if let hint = permissionHint() {
            overlay.setHint(hint)
        } else if !liveAction.isEmpty {
            overlay.setHint(liveAction)
        } else {
            overlay.setHint(nil)
        }
    }

    private func updatePermissionCard() {
        let voiceOff = !Access.voiceGranted()
        let title = captureAnnounced && voiceOff
            ? "A.E.G.I.S. Permissions · Voice off"
            : "A.E.G.I.S. Permissions · Capture off"
        overlay.setPermissionTitle(title)
        overlay.setPermissionPrompt(!captureAnnounced || voiceOff)
    }

    func permissionHint() -> String? {
        if stateLabel == "Port busy" {
            let port = runtime.port == 0 ? 8765 : runtime.port
            return "Port \(port) is already taken, so this app has no pairing token. Quit the other aegis process, then Quit and reopen."
        }
        if stateLabel == "No brain" {
            return brainFailureHint()
        }
        guard !captureAnnounced else {
            if !Access.microphoneGranted() {
                return "Microphone is off for this Aegis.app. Turn it on in Microphone, then click Quit and reopen."
            }
            if !Access.speechGranted() {
                return "Speech Recognition is off for this Aegis.app. Turn it on, then click Quit and reopen."
            }
            return nil
        }
        if grantIsReady() {
            return "Granted. Now click Quit and reopen for capture to turn on."
        }
        if Access.systemAudioOnly() {
            return "Aegis has System Audio Recording Only. Add it to the main Screen Recording list and turn the switch on."
        }
        if Access.trusted() && !Access.screenGranted() {
            return "Full Screen Recording is not granted to this Aegis.app. Add it to the main Screen Recording list, not System Audio Recording Only."
        }
        if privacyPaneOpened {
            return "Settings is open. Turn the Aegis switch on, then click Quit and reopen."
        }
        return "The Aegis switch in \(Access.privacyListName()) is off. Turn it on, then click Quit and reopen."
    }

    func relaunchTitle() -> String {
        if !captureAnnounced && grantIsReady() { return "Relaunch now" }
        return "Quit and reopen"
    }

    /// True only when this process can see the grant. Opening Settings is not a grant.
    private func grantIsReady() -> Bool {
        if captureAnnounced { return true }
        return Access.trusted() && Access.screenGranted()
    }

    private func permissionNote() -> String {
        let path = Access.runningAppPath()
        if captureAnnounced && !Access.microphoneGranted() {
            return "Capture is on. Microphone is off for \(path). Click Reveal Aegis.app in Finder, then turn on Aegis in the Microphone list. Then click Quit and reopen."
        }
        if captureAnnounced && !Access.speechGranted() {
            return "Capture is on. Speech Recognition is off for \(path). Turn on Aegis in Speech Recognition, then click Quit and reopen. Hey Aegis stays on this Mac and is not uploaded."
        }
        if captureAnnounced {
            return "Capture on. Say Hey Aegis, then speak. The reply is spoken back."
        }
        if grantIsReady() {
            return "Granted. Now click Quit and reopen for capture to turn on."
        }
        let access = Access.trusted()
        let screen = Access.screenGranted()
        if Access.systemAudioOnly() {
            return "Aegis has System Audio Recording Only. Add it to the main Screen Recording list and turn the switch on. Click Reveal Aegis.app in Finder, then drag the app into the main Screen Recording list (not the audio-only section) and turn the switch on. Then click Quit and reopen."
        }
        if access && !screen {
            return "Full Screen Recording is not granted to \(path). Click Reveal Aegis.app in Finder, then drag the app into the main Screen Recording list (not the audio-only section) and turn the switch on. Then click Quit and reopen."
        }
        var names: [String] = []
        if !access { names.append("Accessibility") }
        if !screen { names.append("Screen Recording") }
        let list = names.joined(separator: " and ")
        let verb = names.count == 1 ? "is" : "are"
        var text = "Turn on Aegis in Privacy & Security → \(Access.privacyListName()). The switch is off, so \(list) \(verb) not granted to \(path)."
        text += " If a dialog says Aegis would like to control this Mac, click Open System Settings, turn the switch on, and do not click Deny. Then click Quit and reopen."
        return text
    }

    func runningAppPath() -> String {
        Access.runningAppPath()
    }

    func revealRunningApp() {
        Access.revealRunningApp()
    }

    func frontLine() -> String {
        let name = NSWorkspace.shared.frontmostApplication?.localizedName ?? ""
        return name.isEmpty ? "Front · —" : "Front · \(name)"
    }

    func openSystemSettings() {
        if Access.trusted() {
            openScreenRecordingSettings()
        } else {
            openAccessibilitySettings()
        }
    }

    func openAccessibilitySettings() {
        privacyPaneOpened = true
        Access.requestPrompt()
        openPrivacy("Privacy_Accessibility")
        showChrome(stateLabel)
    }

    func openScreenRecordingSettings() {
        privacyPaneOpened = true
        // Open the main Screen & System Audio Recording pane. Do not call
        // CGRequestScreenCaptureAccess here: on this Mac that prompt files the app
        // under System Audio Recording Only.
        NSLog("AEGIS open screen pane \(Access.screenRecordingPaneName()) path=\(Access.runningAppPath())")
        openPrivacy("Privacy_ScreenCapture")
        showChrome(stateLabel)
    }

    func openMicrophoneSettings() {
        voicePaneOpened = true
        NSLog("AEGIS open microphone path=\(Access.runningAppPath()) granted=\(Access.microphoneGranted())")
        openPrivacy("Privacy_Microphone")
        showChrome(stateLabel)
    }

    func openSpeechSettings() {
        voicePaneOpened = true
        NSLog("AEGIS open speech recognition path=\(Access.runningAppPath()) granted=\(Access.speechGranted())")
        openPrivacy("Privacy_SpeechRecognition")
        showChrome(stateLabel)
    }

    private func noteVoiceBlocked(_ reason: String) {
        showChrome(stateLabel)
        overlay.setHint(String(reason.prefix(180)))
        onChange()
        NSApp.activate(ignoringOtherApps: true)
        guard !voicePaneOpened else { return }
        if !Access.microphoneGranted() {
            openMicrophoneSettings()
        } else if !Access.speechGranted() {
            openSpeechSettings()
        }
    }

    /// Opens Privacy & Security → Accessibility, or Screen & System Audio Recording.
    private func openPrivacy(_ anchor: String) {
        let modern = "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?\(anchor)"
        let legacy = "x-apple.systempreferences:com.apple.preference.security?\(anchor)"
        NSLog("AEGIS open \(modern) for \(Access.runningAppPath())")
        let config = NSWorkspace.OpenConfiguration()
        config.activates = true
        guard let destination = URL(string: modern) else { return }
        NSWorkspace.shared.open(destination, configuration: config) { _, error in
            guard error != nil, let fallback = URL(string: legacy) else { return }
            let again = NSWorkspace.OpenConfiguration()
            again.activates = true
            NSWorkspace.shared.open(fallback, configuration: again, completionHandler: nil)
        }
        NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.systempreferences").first?
            .activate(options: [.activateAllWindows])
    }

    func relaunch() {
        let path = Access.runningAppPath()
        let pid = String(ProcessInfo.processInfo.processIdentifier)
        // A new session survives the app exiting. A child of this process would get SIGHUP and never reopen.
        let script = "while kill -0 \"$1\" 2>/dev/null; do /bin/sleep 0.1; done; exec /usr/bin/open \"$2\""
        guard spawnDetached(script: script, arguments: [pid, path]) else {
            overlay.setHint("Quit A.E.G.I.S. and open the app shown in the permission dialog.")
            return
        }
        NSApp.terminate(nil)
    }

    private func spawnDetached(script: String, arguments: [String]) -> Bool {
        var attr: posix_spawnattr_t?
        guard posix_spawnattr_init(&attr) == 0 else { return false }
        defer { posix_spawnattr_destroy(&attr) }
        guard posix_spawnattr_setflags(&attr, Int16(POSIX_SPAWN_SETSID)) == 0 else { return false }
        let parts = ["/bin/sh", "-c", script, "aegis-relaunch"] + arguments
        var argv: [UnsafeMutablePointer<CChar>?] = parts.map { strdup($0) }
        defer { argv.forEach { free($0) } }
        argv.append(nil)
        var child: pid_t = 0
        let rc = posix_spawn(&child, "/bin/sh", nil, &attr, &argv, environ)
        NSLog("AEGIS relaunch spawn rc=\(rc) child=\(child) path=\(arguments.last ?? "")")
        return rc == 0 && child > 0
    }

    private func watchFrontApp() {
        guard frontObserver == nil else {
            publishFrontApp()
            return
        }
        frontObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in self?.publishFrontApp() }
        }
        publishFrontApp()
    }

    private func publishFrontApp(force: Bool = false) {
        let name = NSWorkspace.shared.frontmostApplication?.localizedName ?? ""
        guard force || name != lastFront else { return }
        lastFront = name
        client.send(["type": "front_app", "name": name])
        onChange()
    }

    private func brainFailureHint() -> String {
        let url = StateDir.url.appendingPathComponent("brain.log")
        let text = (try? String(contentsOf: url, encoding: .utf8)) ?? ""
        let line = text.split(whereSeparator: \.isNewline).last.map { String($0.prefix(160)) } ?? ""
        if line.isEmpty {
            return "The brain did not start. Check that Aegis.app contains Contents/Helpers/aegis."
        }
        return "The brain did not start. \(line)"
    }

    func setWake(_ armed: Bool) {
        wakeArmed = armed
        wakeTask?.cancel()
        if armed {
            wake.start(phrase: runtime.wake.isEmpty ? "hey aegis" : runtime.wake)
        } else {
            wake.stop()
        }
        onChange()
    }

    func heardWake() {
        beginTalk()
        if speak { voice.speak("Yes?") }
        wakeTask?.cancel()
        wakeTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 8_000_000_000)
            guard let self, self.stateLabel == "Listening" else { return }
            self.endTalk()
        }
    }

    func menuBarTitle() -> String {
        if stateLabel == "Stopped" { return "Stopped" }
        if stateLabel == "Port busy" { return "Port busy" }
        if stateLabel == "No brain" { return "No brain" }
        if !brainConnected {
            return stateLabel == "Starting" ? "Starting" : "Offline"
        }
        let name = modeTitle(mode)
        let capture = captureAnnounced ? "Capture on" : "Capture off"
        return "\(name) · \(capture)\(voiceMark())"
    }

    func voiceLine() -> String {
        if !Access.microphoneGranted() { return "Voice · Microphone off" }
        if !Access.speechGranted() { return "Voice · Speech Recognition off" }
        return wakeArmed ? "Voice · Wake on" : "Voice · Wake off"
    }

    private func voiceMark() -> String {
        if !Access.microphoneGranted() || !Access.speechGranted() { return " · Voice off" }
        return wakeArmed ? " · Voice on" : ""
    }

    func brainLine() -> String {
        if !brainConnected && stateLabel == "Starting" { return "Brain · Starting" }
        if !brainConnected && stateLabel == "No brain" { return "Brain · Not running" }
        return brainConnected ? "Brain · Connected" : "Brain · Offline"
    }

    func captureLine() -> String {
        captureAnnounced ? "Capture on" : "Capture off"
    }

    func modeLine() -> String {
        "Mode · \(modeTitle(mode))"
    }

    func stateLine() -> String {
        liveAction.isEmpty ? "State · \(stateLabel)" : "State · \(stateLabel) · \(liveAction)"
    }

    func permissionSummary() -> String {
        let access = Access.trusted() ? "on" : "off"
        if Access.systemAudioOnly() {
            return "Accessibility \(access)  ·  System Audio Recording Only"
        }
        let screen = Access.screenGranted() ? "on" : "off"
        return "Accessibility \(access)  ·  Screen Recording \(screen)"
    }

    func requestAccessibility() {
        openAccessibilitySettings()
        refreshAccess()
    }

    func requestScreenRecording() {
        openScreenRecordingSettings()
        refreshAccess()
    }

    func beginTalk() {
        talkEpoch += 1
        wake.suspend()
        stateLabel = "Listening"
        showChrome("Listening")
        voice.stop()
        client.send(["type": "interrupt_local"])
        talk.start()
        onChange()
    }

    func endTalk() {
        talk.stop()
        stateLabel = "Thinking"
        showChrome("Thinking")
        onChange()
        let epoch = talkEpoch
        guard wakeArmed else { return }
        Task { [weak self] in
            try? await Task.sleep(nanoseconds: 300_000_000)
            guard let self, epoch == self.talkEpoch, self.wakeArmed else { return }
            self.wake.resume()
        }
    }

    func setMode(_ value: String) {
        mode = value
        client.send(["type": "set_mode", "mode": value])
        showChrome(stateLabel)
        onChange()
    }

    func setSpeak(_ value: Bool) {
        speak = value
        client.send(["type": "set_speak", "enabled": value])
        if !value { voice.stop() }
        onChange()
    }

    func emergencyStop() {
        stopped = true
        if NSApp.modalWindow != nil { NSApp.abortModal() }
        voice.stop()
        talk.stop()
        client.send(["type": "emergency_stop"])
        stateLabel = "Stopped"
        showChrome("Stopped")
        overlay.clearTarget()
        onChange()
    }

    func resume() {
        client.send(["type": "resume"])
    }

    func openConfig() {
        let url = StateDir.url.appendingPathComponent("config.toml")
        NSWorkspace.shared.open(url)
    }

    func openPanel() {
        let files = FileManager.default
        let bundled = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/aegis-panel").path
        let installed = StateDir.url.appendingPathComponent("bin/aegis-panel").path
        let binary = [bundled, installed].first { files.isExecutableFile(atPath: $0) }
        guard let binary else {
            overlay.setHint("The status window is not in this app yet. Rebuild with scripts/build-macos.sh.")
            return
        }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: binary)
        var environment = ProcessInfo.processInfo.environment
        environment["AEGIS_HOME"] = StateDir.url.path
        process.environment = environment
        try? process.run()
    }

    private func handle(_ event: [String: Any]) {
        let type = event["type"] as? String ?? ""
        switch type {
        case "hello":
            if let value = event["mode"] as? String { mode = value }
            if let value = event["speak"] as? Bool { speak = value }
            brainConnected = true
            refreshAccess()
            applyBrainStatus(event)
            publishFrontApp(force: true)
        case "status":
            applyBrainStatus(event)
        case "mode":
            if let value = event["mode"] as? String { mode = value }
        case "settings":
            if let value = event["speak"] as? Bool { speak = value }
            if let wake = event["wake"] as? String, !wake.isEmpty, wake != runtime.wake {
                runtime.wake = wake
                if wakeArmed { setWake(true) }
            }
        case "speak":
            if let value = event["enabled"] as? Bool { speak = value }
        case "speech":
            if speak, let text = event["text"] as? String, !text.isEmpty {
                voice.speak(text)
                overlay.setHint(String(text.prefix(180)))
            }
        case "speech_stop":
            voice.stop()
        case "action_preview":
            showTarget(event)
        case "confirm_request":
            if stopped {
                client.send(["type": "confirm", "id": event["id"] as? String ?? "", "approved": false])
            } else {
                confirm(event)
            }
        case "capture_request":
            let id = event["id"] as? String ?? ""
            guard !stopped, captureAnnounced, Access.canCapture() else {
                client.send([
                    "type": "capture_result",
                    "id": id,
                    "error": stopped ? "Stopped." : "Capture off. Grant access to this Aegis.app and reopen it.",
                ])
                break
            }
            let scope = event["scope"] as? String ?? "full"
            Task { await self.capture(id: id, scope: scope) }
        case "query_focus":
            let id = event["id"] as? String ?? ""
            var body: [String: Any] = ["type": "focus_result", "id": id]
            if let secure = FocusProbe.isSecure() {
                body["secure"] = secure
            }
            client.send(body)
        case "perform_action":
            perform(event)
        case "ax_query":
            let id = event["id"] as? String ?? ""
            var body = Access.query(event)
            body["type"] = "ax_result"
            body["id"] = id
            client.send(body)
        case "restore_pointer":
            let allowed = !stopped && captureAnnounced && Access.canCapture() && mode == "drive"
            if allowed { Pointer.restore() }
            client.send(["type": "pointer_result", "id": event["id"] as? String ?? "", "ok": allowed])
        case "error":
            let message = (event["message"] as? String ?? "Error")
            stateLabel = "Error"
            showChrome("Error")
            overlay.setHint(String(message.prefix(180)))
        default:
            break
        }
        onChange()
    }

    private func applyBrainStatus(_ event: [String: Any]) {
        if event["stopped"] as? Bool == true { stopped = true }
        if event["type"] as? String == "status", event["stopped"] as? Bool == false { stopped = false }
        let state = event["state"] as? String ?? "idle"
        if stopped || state == "idle" { liveAction = "" }
        stateLabel = stopped ? "Stopped" : state.replacingOccurrences(of: "_", with: " ").capitalized
        showChrome(stateLabel)
    }

    private func showTarget(_ event: [String: Any]) {
        let summary = (event["summary"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if !summary.isEmpty {
            liveAction = String(summary.prefix(160))
            showChrome(stateLabel)
        }
        guard let x = event["x"] as? Double, let y = event["y"] as? Double else {
            overlay.clearTarget()
            return
        }
        let scale = lastScale == 0 ? 1 : lastScale
        overlay.setTarget(x: x / Double(scale), y: y / Double(scale))
        if mode == "dry_run" || mode == "guide" {
            let label = mode == "guide" ? "Guide" : "Dry run"
            let line = liveAction.isEmpty ? "\(label). The pointer would land here. Nothing is injected." : "\(label). Nothing is injected. \(liveAction)"
            overlay.setHint(String(line.prefix(180)))
        }
    }

    private func confirm(_ event: [String: Any]) {
        let summary = event["summary"] as? String ?? "Allow this action?"
        let id = event["id"] as? String ?? ""
        showChrome("Confirm")
        let alert = NSAlert()
        alert.messageText = "Confirm action"
        alert.informativeText = summary
        alert.alertStyle = .warning
        alert.addButton(withTitle: "Allow")
        alert.addButton(withTitle: "Cancel")
        NSApp.activate(ignoringOtherApps: true)
        let approved = alert.runModal() == .alertFirstButtonReturn && !stopped
        client.send(["type": "confirm", "id": id, "approved": approved])
    }

    private func capture(id: String, scope: String) async {
        do {
            let shot = try await ScreenGrab.capture(scope: scope)
            lastScale = shot.scale
            client.send([
                "type": "capture_result",
                "id": id,
                "png_b64": shot.png.base64EncodedString(),
                "width": shot.width,
                "height": shot.height,
                "scale": Double(shot.scale),
            ])
        } catch {
            client.send(["type": "capture_result", "id": id, "error": error.localizedDescription])
        }
    }

    private func perform(_ event: [String: Any]) {
        let id = event["id"] as? String ?? ""
        let requested = (event["mode"] as? String ?? mode).lowercased()
        guard requested == mode && (requested == "background" || requested == "drive") else {
            client.send([
                "type": "action_result",
                "id": id,
                "ok": true,
                "executed": false,
                "detail": "Dry-run and guide do not inject.",
            ])
            return
        }
        guard !stopped else {
            client.send([
                "type": "action_result",
                "id": id,
                "ok": false,
                "executed": false,
                "detail": "Stopped before the action.",
            ])
            return
        }
        guard captureAnnounced, Access.canCapture() else {
            client.send([
                "type": "action_result",
                "id": id,
                "ok": false,
                "executed": false,
                "detail": "Capture off. Grant access to this Aegis.app and reopen it.",
            ])
            return
        }
        let restore = event["restore_pointer"] as? Bool ?? false
        let action = event["action"] as? [String: Any] ?? [:]
        let scale = lastScale == 0 ? 1 : lastScale
        let kind = (action["kind"] as? String ?? "").lowercased()
        let pointer = requested == "drive" && kind != "ax_press" ? (event["pointer"] as? String ?? "hid") : "ax"
        let result = Pointer.perform(action, scale: scale, restore: restore && pointer == "hid", pointer: pointer)
        var payload: [String: Any] = ["type": "action_result", "id": id]
        payload.merge(result) { _, new in new }
        client.send(payload)
    }

    private func loadRuntime() -> RuntimeFile {
        let url = StateDir.url.appendingPathComponent("runtime.json")
        guard let data = try? Data(contentsOf: url),
              let file = try? JSONDecoder().decode(RuntimeFile.self, from: data) else {
            return RuntimeFile()
        }
        return file
    }

    @discardableResult
    private func ensureBrain() -> Bool {
        let port = runtime.port == 0 ? 8765 : runtime.port
        if socketProbe(port) {
            if runtime.token.isEmpty {
                reclaimStaleListener(port)
            }
            if socketProbe(port) { return false }
        }
        guard let bin = brainBinary() else { return false }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: bin)
        process.arguments = ["serve"]
        var environment = ProcessInfo.processInfo.environment
        environment["AEGIS_HOME"] = StateDir.url.path
        process.environment = environment
        let log = brainLogHandle()
        process.standardOutput = log
        process.standardError = log
        do {
            try process.run()
        } catch {
            return false
        }
        brainProcess = process
        return true
    }

    private func brainLogHandle() -> FileHandle {
        let files = FileManager.default
        try? files.createDirectory(at: StateDir.url, withIntermediateDirectories: true)
        let url = StateDir.url.appendingPathComponent("brain.log")
        if !files.fileExists(atPath: url.path) {
            files.createFile(atPath: url.path, contents: nil)
        }
        guard let handle = try? FileHandle(forWritingTo: url) else { return .nullDevice }
        handle.seekToEndOfFile()
        return handle
    }

    private func brainBinary() -> String? {
        let files = FileManager.default
        if let override = ProcessInfo.processInfo.environment["AEGIS_BIN"], files.isExecutableFile(atPath: override) {
            return override
        }
        let bundled = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/aegis").path
        if files.isExecutableFile(atPath: bundled) { return bundled }
        let install = StateDir.url.appendingPathComponent("install.json")
        if let data = try? Data(contentsOf: install),
           let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
           let bin = json["bin"] as? String,
           files.isExecutableFile(atPath: bin) {
            return bin
        }
        let local = StateDir.url.appendingPathComponent("bin/aegis").path
        if files.isExecutableFile(atPath: local) { return local }
        return nil
    }

    /// Free port 8765 only when this app has no pairing token and the listener is the `aegis` binary.
    private func reclaimStaleListener(_ port: Int) {
        guard runtime.token.isEmpty, let pid = listenerPid(port), pid != getpid() else { return }
        guard binaryName(processPath(pid)) == "aegis" else { return }
        kill(pid, SIGTERM)
        for _ in 0..<12 {
            if !socketProbe(port) { return }
            usleep(100_000)
        }
        guard socketProbe(port), binaryName(processPath(pid)) == "aegis" else { return }
        kill(pid, SIGKILL)
        usleep(200_000)
    }

    private func listenerPid(_ port: Int) -> pid_t? {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/sbin/lsof")
        process.arguments = ["-nP", "-iTCP:\(port)", "-sTCP:LISTEN", "-Fp"]
        let pipe = Pipe()
        process.standardOutput = pipe
        process.standardError = FileHandle.nullDevice
        guard (try? process.run()) != nil else { return nil }
        process.waitUntilExit()
        let data = pipe.fileHandleForReading.readDataToEndOfFile()
        guard let text = String(data: data, encoding: .utf8) else { return nil }
        for line in text.split(whereSeparator: \.isNewline) where line.hasPrefix("p") {
            if let pid = Int32(line.dropFirst()) { return pid }
        }
        return nil
    }

    private func processPath(_ pid: pid_t) -> String? {
        var buffer = [CChar](repeating: 0, count: Int(MAXPATHLEN))
        let length = proc_pidpath(pid, &buffer, UInt32(buffer.count))
        guard length > 0 else { return nil }
        let bytes = buffer.prefix(Int(length)).map { UInt8(bitPattern: $0) }
        return String(decoding: bytes, as: UTF8.self)
    }

    private func binaryName(_ path: String?) -> String {
        guard let path, !path.isEmpty else { return "" }
        return (path as NSString).lastPathComponent
    }

    private func socketProbe(_ port: Int) -> Bool {
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        if fd < 0 { return false }
        defer { close(fd) }
        var address = sockaddr_in()
        address.sin_family = sa_family_t(AF_INET)
        address.sin_port = in_port_t(UInt16(port).bigEndian)
        address.sin_addr.s_addr = inet_addr("127.0.0.1")
        let connected = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                connect(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        return connected == 0
    }
}

enum StateDir {
    static var url: URL {
        if let raw = ProcessInfo.processInfo.environment["AEGIS_HOME"], !raw.isEmpty {
            return URL(fileURLWithPath: raw, isDirectory: true)
        }
        return FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".aegis", isDirectory: true)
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
