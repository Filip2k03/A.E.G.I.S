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

@MainActor
final class PushToTalk {
    var onFinal: (String) -> Void = { _ in }

    private let recognizer = SFSpeechRecognizer(locale: Locale(identifier: "en-US"))
    private let engine = AVAudioEngine()
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?
    private var latest = ""

    func start() {
        latest = ""
        SFSpeechRecognizer.requestAuthorization { [weak self] status in
            Task { @MainActor in
                guard let self else { return }
                guard status == .authorized else { return }
                self.begin()
            }
        }
    }

    func stop() {
        engine.stop()
        engine.inputNode.removeTap(onBus: 0)
        request?.endAudio()
        task?.cancel()
        let text = latest.trimmingCharacters(in: .whitespacesAndNewlines)
        latest = ""
        request = nil
        task = nil
        if !text.isEmpty {
            onFinal(text)
        }
    }

    private func begin() {
        guard let recognizer, recognizer.isAvailable else { return }
        let request = SFSpeechAudioBufferRecognitionRequest()
        request.shouldReportPartialResults = true
        self.request = request
        let node = engine.inputNode
        let format = node.outputFormat(forBus: 0)
        node.removeTap(onBus: 0)
        node.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in
            request.append(buffer)
        }
        engine.prepare()
        try? engine.start()
        task = recognizer.recognitionTask(with: request) { [weak self] result, _ in
            guard let result else { return }
            Task { @MainActor in
                self?.latest = result.bestTranscription.formattedString
            }
        }
    }
}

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
final class WakeListener: NSObject, NSSpeechRecognizerDelegate {
    var onPhrase: () -> Void = {}
    private var recognizer: NSSpeechRecognizer?

    func start(phrase: String) {
        stop()
        let trimmed = phrase.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        let recognizer = NSSpeechRecognizer()
        recognizer?.commands = [trimmed]
        recognizer?.listensInForegroundOnly = false
        recognizer?.blocksOtherRecognizers = false
        recognizer?.delegate = self
        recognizer?.startListening()
        self.recognizer = recognizer
    }

    func stop() {
        recognizer?.stopListening()
        recognizer = nil
    }

    func speechRecognizer(_ sender: NSSpeechRecognizer, didRecognizeCommand command: String) {
        onPhrase()
    }
}
