import Foundation

@MainActor
final class CompanionSession: ObservableObject {
    @Published var connected = false
    @Published var status = "Not connected"
    @Published var mode = "dry_run"
    @Published var macCaptures = false
    @Published var frontApp = ""
    @Published var lines: [TranscriptLine] = []
    @Published var pendingConfirm: ConfirmRequest?

    private var task: URLSessionWebSocketTask?
    private let voice = PhoneVoice()
    private var host = ""
    private var port = 8765
    private var token = ""

    func connect(host: String, port: Int, token: String) {
        self.host = host
        self.port = port
        self.token = token
        CompanionStore.save(host: host, port: port, token: token)
        disconnect()
        var components = URLComponents()
        components.scheme = "ws"
        components.host = host
        components.port = port
        components.path = "/v1/ws"
        guard let url = components.url else {
            status = "Address is not valid"
            return
        }
        let socket = URLSession.shared.webSocketTask(with: url)
        task = socket
        socket.resume()
        send([
            "type": "hello",
            "client": "ios",
            "token": token,
            "speaks": true,
            "captures": false,
            "inputs": false,
        ])
        listen()
        status = "Connecting"
    }

    func disconnect() {
        task?.cancel(with: .goingAway, reason: nil)
        task = nil
        connected = false
        voice.stop()
    }

    func beginTalk() {
        voice.stop()
        send(["type": "interrupt_local"])
        status = "Listening"
        voice.startRecognition()
    }

    func endTalk() {
        voice.stopRecognition { [weak self] text in
            guard let self else { return }
            let cleaned = text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !cleaned.isEmpty else {
                self.status = self.connected ? "Idle" : "Not connected"
                return
            }
            self.lines.append(TranscriptLine(role: "user", text: cleaned))
            self.send(["type": "utterance", "text": cleaned])
            self.status = "Thinking"
        }
    }

    func decide(_ approved: Bool) {
        guard let pending = pendingConfirm else { return }
        send(["type": "confirm", "id": pending.id, "approved": approved])
        pendingConfirm = nil
    }

    private func listen() {
        task?.receive { [weak self] result in
            Task { @MainActor in
                guard let self else { return }
                switch result {
                case .success(let message):
                    self.consume(message)
                    self.listen()
                case .failure:
                    self.connected = false
                    self.status = "Disconnected"
                }
            }
        }
    }

    private func consume(_ message: URLSessionWebSocketTask.Message) {
        let raw: String?
        switch message {
        case .string(let value): raw = value
        case .data(let data): raw = String(data: data, encoding: .utf8)
        @unknown default: raw = nil
        }
        guard let raw, let data = raw.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
        let type = object["type"] as? String ?? ""
        switch type {
        case "hello":
            connected = true
            status = "Idle"
            mode = object["mode"] as? String ?? mode
            macCaptures = object["mac_captures"] as? Bool ?? false
            frontApp = object["front_app"] as? String ?? frontApp
        case "front_app":
            if let name = object["name"] as? String { frontApp = name }
            if let on = object["captures"] as? Bool { macCaptures = on }
        case "status":
            let state = (object["state"] as? String ?? "idle").replacingOccurrences(of: "_", with: " ")
            status = state.capitalized
        case "mode":
            mode = object["mode"] as? String ?? mode
        case "transcript":
            if (object["role"] as? String) == "assistant", let text = object["text"] as? String {
                lines.append(TranscriptLine(role: "assistant", text: text))
            }
        case "speech":
            if let text = object["text"] as? String { voice.speak(text) }
        case "speech_stop":
            voice.stop()
        case "confirm_request":
            pendingConfirm = ConfirmRequest(
                id: object["id"] as? String ?? "",
                summary: object["summary"] as? String ?? "Allow this action?"
            )
            status = "Needs confirmation"
        case "error":
            status = object["message"] as? String ?? "Error"
        default:
            break
        }
    }

    private func send(_ object: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: object),
              let text = String(data: data, encoding: .utf8) else { return }
        task?.send(.string(text)) { _ in }
    }
}

enum CompanionStore {
    static func save(host: String, port: Int, token: String) {
        let defaults = UserDefaults.standard
        defaults.set(host, forKey: "aegis.host")
        defaults.set(String(port), forKey: "aegis.port")
        defaults.set(token, forKey: "aegis.token")
    }

    static func ask(_ text: String) async throws -> String {
        let defaults = UserDefaults.standard
        let host = defaults.string(forKey: "aegis.host") ?? ""
        let port = Int(defaults.string(forKey: "aegis.port") ?? "") ?? 8765
        let token = defaults.string(forKey: "aegis.token") ?? ""
        guard !host.isEmpty, !token.isEmpty else {
            throw CompanionError("Connect the companion once so Shortcuts knows the Mac.")
        }
        var components = URLComponents()
        components.scheme = "http"
        components.host = host
        components.port = port + 1
        components.path = "/v1/utterance"
        guard let url = components.url else { throw CompanionError("Address is not valid.") }
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.httpBody = try JSONSerialization.data(withJSONObject: ["text": text])
        let (data, response) = try await URLSession.shared.data(for: request)
        guard let http = response as? HTTPURLResponse, http.statusCode == 200 else {
            throw CompanionError("The Mac did not accept the request.")
        }
        let body = try JSONSerialization.jsonObject(with: data) as? [String: Any]
        return body?["reply"] as? String ?? ""
    }
}

struct CompanionError: LocalizedError {
    var message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}
