import AppKit
import AVFoundation
import Speech

@MainActor
final class TalkBack: NSObject, AVSpeechSynthesizerDelegate {
    private let synth = AVSpeechSynthesizer()

    override init() {
        super.init()
        synth.delegate = self
    }

    func speak(_ text: String) {
        let utterance = AVSpeechUtterance(string: text)
        utterance.voice = preferredVoice()
        utterance.rate = AVSpeechUtteranceDefaultSpeechRate * 0.92
        synth.speak(utterance)
    }

    func stop() {
        synth.stopSpeaking(at: .immediate)
    }

    private func preferredVoice() -> AVSpeechSynthesisVoice? {
        let voices = AVSpeechSynthesisVoice.speechVoices()
        if let premium = voices.first(where: { $0.name == "Samantha" && $0.quality == .premium }) {
            return premium
        }
        if let samantha = voices.first(where: { $0.name == "Samantha" }) {
            return samantha
        }
        return AVSpeechSynthesisVoice(language: "en-US")
    }
}

/// Microphone and on-device speech. Network recognition stays off.
enum AudioPermit {
    static func microphoneGranted() -> Bool {
        AVCaptureDevice.authorizationStatus(for: .audio) == .authorized
    }

    static func speechGranted() -> Bool {
        SFSpeechRecognizer.authorizationStatus() == .authorized
    }

    static func voiceGranted() -> Bool {
        microphoneGranted() && speechGranted()
    }

    static func prepare() async -> (Bool, String) {
        let microphone = await microphoneAllowed()
        guard microphone else {
            return (false, "Microphone is off for this Aegis.app. Add it to the Microphone list and turn the switch on. Then click Quit and reopen.")
        }
        let speech = await speechAllowed()
        guard speech else {
            return (false, "Speech Recognition is off for this Aegis.app. Turn the switch on, then click Quit and reopen.")
        }
        return (true, "")
    }

    private static func microphoneAllowed() async -> Bool {
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized:
            return true
        case .notDetermined:
            await MainActor.run { NSApp.activate(ignoringOtherApps: true) }
            return await withCheckedContinuation { continuation in
                AVCaptureDevice.requestAccess(for: .audio) { continuation.resume(returning: $0) }
            }
        default:
            return false
        }
    }

    private static func speechAllowed() async -> Bool {
        switch SFSpeechRecognizer.authorizationStatus() {
        case .authorized:
            return true
        case .notDetermined:
            await MainActor.run { NSApp.activate(ignoringOtherApps: true) }
            return await withCheckedContinuation { continuation in
                SFSpeechRecognizer.requestAuthorization { status in
                    continuation.resume(returning: status == .authorized)
                }
            }
        default:
            return false
        }
    }
}

func normalizeWake(_ text: String) -> String {
    let folded = text.lowercased().map { character -> Character in
        character.isLetter || character.isNumber ? character : " "
    }
    return String(folded).split(whereSeparator: \.isWhitespace).joined(separator: " ")
}

func hearsWake(_ text: String, phrase: String) -> Bool {
    let heard = normalizeWake(text)
    let wanted = normalizeWake(phrase)
    guard !heard.isEmpty, !wanted.isEmpty else { return false }
    if heard.contains(wanted) { return true }
    // On-device recognition often spells the name this way.
    let aliases = ["hey aegis", "hey aegiss", "hey aegas", "hey aegus"]
    return aliases.contains { heard.contains($0) }
}

@MainActor
final class PushToTalk {
    var onFinal: (String) -> Void = { _ in }
    var onDenied: (String) -> Void = { _ in }

    private let recognizer = SFSpeechRecognizer(locale: Locale(identifier: "en-US"))
    private let engine = AVAudioEngine()
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?
    private var latest = ""
    private var tapInstalled = false

    func start() {
        latest = ""
        Task { @MainActor in
            let (ready, reason) = await AudioPermit.prepare()
            guard ready else {
                self.onDenied(reason)
                return
            }
            self.begin()
        }
    }

    func stop() {
        releaseEngine()
        let text = latest.trimmingCharacters(in: .whitespacesAndNewlines)
        latest = ""
        if !text.isEmpty {
            onFinal(text)
        }
    }

    private func begin() {
        guard let recognizer, recognizer.isAvailable, recognizer.supportsOnDeviceRecognition else {
            onDenied("On-device speech recognition is not available. Download English dictation, then click Quit and reopen.")
            return
        }
        releaseEngine()
        let request = SFSpeechAudioBufferRecognitionRequest()
        request.shouldReportPartialResults = true
        request.requiresOnDeviceRecognition = true
        self.request = request
        do {
            try installTap(request)
        } catch {
            onDenied("The microphone did not start. Turn Microphone on for this Aegis.app, then click Quit and reopen.")
            return
        }
        task = recognizer.recognitionTask(with: request) { [weak self] result, _ in
            guard let result else { return }
            Task { @MainActor in
                self?.latest = result.bestTranscription.formattedString
            }
        }
    }

    private func installTap(_ request: SFSpeechAudioBufferRecognitionRequest) throws {
        let node = engine.inputNode
        let format = node.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else {
            throw MicStartError()
        }
        node.installTap(onBus: 0, bufferSize: 2048, format: format) { buffer, _ in
            request.append(buffer)
        }
        tapInstalled = true
        engine.prepare()
        try engine.start()
    }

    private func releaseEngine() {
        if engine.isRunning { engine.stop() }
        if tapInstalled {
            engine.inputNode.removeTap(onBus: 0)
            tapInstalled = false
        }
        request?.endAudio()
        task?.cancel()
        request = nil
        task = nil
        engine.reset()
    }
}

private struct MicStartError: Error {}

@MainActor
final class HotkeyMonitor {
    private let spec: String
    private let onTalkDown: () -> Void
    private let onTalkUp: () -> Void
    private let onEscape: () -> Void
    private var monitors: [Any] = []
    private var talking = false
    private var escapeMarks: [TimeInterval] = []

    init(spec: String, onTalkDown: @escaping () -> Void, onTalkUp: @escaping () -> Void, onEscape: @escaping () -> Void) {
        self.spec = spec
        self.onTalkDown = onTalkDown
        self.onTalkUp = onTalkUp
        self.onEscape = onEscape
    }

    func start() {
        let mask: NSEvent.EventTypeMask = [.keyDown, .keyUp, .flagsChanged]
        if let global = NSEvent.addGlobalMonitorForEvents(matching: mask, handler: { [weak self] event in
            Task { @MainActor in self?.handle(event) }
        }) {
            monitors.append(global)
        }
        if let local = NSEvent.addLocalMonitorForEvents(matching: mask, handler: { [weak self] event in
            Task { @MainActor in self?.handle(event) }
            return event
        }) {
            monitors.append(local)
        }
    }

    private func handle(_ event: NSEvent) {
        if event.type == .keyDown, event.keyCode == 53, !event.isARepeat {
            let now = ProcessInfo.processInfo.systemUptime
            escapeMarks.append(now)
            escapeMarks.removeAll { now - $0 > 0.6 }
            if escapeMarks.count >= 2 {
                escapeMarks.removeAll()
                onEscape()
            }
        }
        guard isPushToTalk(event) else {
            if talking, event.type == .flagsChanged, !event.modifierFlags.contains(requiredFlags()) {
                talking = false
                onTalkUp()
            }
            return
        }
        if event.type == .keyDown, !event.isARepeat, !talking {
            talking = true
            onTalkDown()
        } else if event.type == .keyUp, talking {
            talking = false
            onTalkUp()
        }
    }

    private func isPushToTalk(_ event: NSEvent) -> Bool {
        event.keyCode == 49 && event.modifierFlags.contains(requiredFlags()) && !event.modifierFlags.contains(.command)
    }

    private func requiredFlags() -> NSEvent.ModifierFlags {
        var flags = NSEvent.ModifierFlags()
        let parts = spec.lowercased().split(separator: "+").map(String.init)
        if parts.contains("ctrl") || parts.contains("control") { flags.insert(.control) }
        if parts.contains("alt") || parts.contains("option") { flags.insert(.option) }
        if parts.contains("shift") { flags.insert(.shift) }
        if parts.contains("cmd") || parts.contains("command") { flags.insert(.command) }
        if flags.isEmpty { flags.insert(.control) }
        return flags
    }
}

@MainActor
final class WakeListener {
    var onPhrase: () -> Void = {}
    var onNeedsPermission: (String) -> Void = { _ in }
    private(set) var isListening = false
    private(set) var isPaused = false

    private let recognizer = SFSpeechRecognizer(locale: Locale(identifier: "en-US"))
    private let engine = AVAudioEngine()
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?
    private var phrase = "hey aegis"
    private var armed = false
    private var starting = false
    private var tapInstalled = false
    private var generation = 0
    private var failures = 0
    private var lastFire = Date.distantPast
    private var restart: Task<Void, Never>?

    func start(phrase: String) {
        let trimmed = phrase.trimmingCharacters(in: .whitespacesAndNewlines)
        self.phrase = trimmed.isEmpty ? "hey aegis" : trimmed
        armed = true
        isPaused = false
        guard !isListening, !starting else { return }
        starting = true
        Task { @MainActor in
            let (ready, reason) = await AudioPermit.prepare()
            self.starting = false
            guard self.armed, !self.isPaused else { return }
            guard ready else {
                self.onNeedsPermission(reason)
                return
            }
            self.listen()
        }
    }

    /// Release the microphone so push-to-talk can use it.
    func suspend() {
        isPaused = true
        halt()
    }

    func resume() {
        guard armed else { return }
        isPaused = false
        start(phrase: phrase)
    }

    func stop() {
        armed = false
        isPaused = true
        starting = false
        halt()
    }

    private func listen() {
        guard armed, !isPaused else { return }
        guard let recognizer, recognizer.isAvailable, recognizer.supportsOnDeviceRecognition else {
            onNeedsPermission("On-device speech recognition is not available. Download English dictation, then click Quit and reopen.")
            return
        }
        halt()
        armed = true
        isPaused = false
        let token = generation
        let request = SFSpeechAudioBufferRecognitionRequest()
        request.shouldReportPartialResults = true
        request.requiresOnDeviceRecognition = true
        self.request = request
        do {
            let node = engine.inputNode
            let format = node.outputFormat(forBus: 0)
            guard format.sampleRate > 0, format.channelCount > 0 else {
                throw MicStartError()
            }
            node.installTap(onBus: 0, bufferSize: 2048, format: format) { buffer, _ in
                request.append(buffer)
            }
            tapInstalled = true
            engine.prepare()
            try engine.start()
        } catch {
            failures += 1
            releaseEngine()
            if failures > 4 {
                onNeedsPermission("The microphone did not start. Turn Microphone on for this Aegis.app, then click Quit and reopen.")
                return
            }
            scheduleRestart(token: token)
            return
        }
        isListening = true
        failures = 0
        task = recognizer.recognitionTask(with: request) { [weak self] result, error in
            Task { @MainActor in
                guard let self, token == self.generation, self.armed, !self.isPaused else { return }
                if let text = result?.bestTranscription.formattedString {
                    self.consume(text)
                }
                let finished = error != nil || (result?.isFinal ?? false)
                guard finished, token == self.generation, self.armed, !self.isPaused else { return }
                if let error, self.isPermissionError(error) {
                    self.halt()
                    self.onNeedsPermission("Microphone or Speech Recognition is off for this Aegis.app. Turn the switch on, then click Quit and reopen.")
                    return
                }
                // A quiet room ends the recognition task. Start another one.
                self.scheduleRestart(token: token)
            }
        }
    }

    private func consume(_ text: String) {
        guard hearsWake(text, phrase: phrase) else { return }
        guard Date().timeIntervalSince(lastFire) > 4 else { return }
        lastFire = Date()
        suspend()
        onPhrase()
    }

    private func isPermissionError(_ error: Error) -> Bool {
        let text = error.localizedDescription.lowercased()
        return text.contains("authorized") || text.contains("denied") || text.contains("restricted") || text.contains("not permitted")
    }

    private func scheduleRestart(token: Int) {
        restart?.cancel()
        restart = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 400_000_000)
            guard let self, token == self.generation, self.armed, !self.isPaused else { return }
            self.listen()
        }
    }

    private func halt() {
        generation += 1
        restart?.cancel()
        restart = nil
        releaseEngine()
    }

    private func releaseEngine() {
        isListening = false
        if engine.isRunning { engine.stop() }
        if tapInstalled {
            engine.inputNode.removeTap(onBus: 0)
            tapInstalled = false
        }
        request?.endAudio()
        task?.cancel()
        request = nil
        task = nil
        engine.reset()
    }
}
