import Foundation

/// WebSocket client for the Rust brain. Capture is announced only by the caller.
@MainActor
final class BrainClient {
    var onEvent: ([String: Any]) -> Void = { _ in }
    var onDisconnect: () -> Void = {}

    private var task: URLSessionWebSocketTask?
    private var runtime = RuntimeFile()
    private var reconnecting = false
    private var captures = false
    private var inputs = false
    private let session: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.waitsForConnectivity = false
        return URLSession(configuration: config)
    }()

    func connect(runtime: RuntimeFile, captures: Bool, inputs: Bool) {
        self.runtime = runtime
        self.captures = captures
        self.inputs = inputs
        task?.cancel(with: .goingAway, reason: nil)
        task = nil
        var components = URLComponents()
        components.scheme = "ws"
        components.host = runtime.host == "0.0.0.0" ? "127.0.0.1" : runtime.host
        components.port = runtime.port
        components.path = "/v1/ws"
        guard let url = components.url, !runtime.token.isEmpty else { return }
        let socket = session.webSocketTask(with: url)
        task = socket
        socket.resume()
        sendHello()
        listen(socket)
    }

    /// Refresh flags on the open socket. A missing permission forces captures off.
    func updateAccess(captures: Bool, inputs: Bool) {
        self.captures = captures
        self.inputs = inputs
        guard task != nil, !runtime.token.isEmpty else { return }
        sendHello()
    }

    func send(_ object: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: object),
              let text = String(data: data, encoding: .utf8) else { return }
        task?.send(.string(text)) { _ in }
    }

    private func sendHello() {
        send([
            "type": "hello",
            "client": "macos",
            "token": runtime.token,
            "speaks": true,
            "captures": captures,
            "inputs": inputs,
        ])
    }

    private func listen(_ socket: URLSessionWebSocketTask) {
        socket.receive { [weak self, weak socket] result in
            Task { @MainActor in
                guard let self, let socket, self.task === socket else { return }
                switch result {
                case .success(let message):
                    self.consume(message)
                    self.listen(socket)
                case .failure:
                    self.task = nil
                    self.onDisconnect()
                    self.scheduleReconnect()
                }
            }
        }
    }

    private func consume(_ message: URLSessionWebSocketTask.Message) {
        let text: String?
        switch message {
        case .string(let value):
            text = value
        case .data(let data):
            text = String(data: data, encoding: .utf8)
        @unknown default:
            text = nil
        }
        guard let text, let data = text.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
        onEvent(object)
    }

    private func scheduleReconnect() {
        guard !reconnecting else { return }
        reconnecting = true
        Task { @MainActor in
            try? await Task.sleep(nanoseconds: 1_500_000_000)
            self.reconnecting = false
            guard self.task == nil else { return }
            self.connect(runtime: self.runtime, captures: self.captures, inputs: self.inputs)
        }
    }
}
