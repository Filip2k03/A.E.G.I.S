import AppKit

/// Reads a version document. The app does not download or replace itself.
struct ReleaseNotice: Equatable {
    var version: String
    var page: URL
    var message: String
}

enum ReleaseChannel {
    /// Host this JSON later. Shape: { "version", "url", "message" }.
    /// See apps/macos/status.example.json.
    static var statusURL: URL {
        let fallback = URL(string: "https://ai.thuyakyaw.com/aegis/status.json")!
        guard let raw = ProcessInfo.processInfo.environment["AEGIS_STATUS_URL"],
              let url = URL(string: raw),
              let scheme = url.scheme?.lowercased(),
              let host = url.host?.lowercased() else { return fallback }
        if scheme == "https" { return url }
        if scheme == "http", host == "127.0.0.1" || host == "localhost" { return url }
        return fallback
    }

    static func isNewer(_ remote: String, than local: String) -> Bool {
        let left = numeric(remote)
        let right = numeric(local)
        let count = max(left.count, right.count)
        for index in 0..<count {
            let remotePart = index < left.count ? left[index] : 0
            let localPart = index < right.count ? right[index] : 0
            if remotePart != localPart { return remotePart > localPart }
        }
        return false
    }

    private static func numeric(_ version: String) -> [Int] {
        var body = version.trimmingCharacters(in: .whitespacesAndNewlines)
        if body.lowercased().hasPrefix("v") { body.removeFirst() }
        let head = body.split(separator: "-", maxSplits: 1).first.map(String.init) ?? body
        return head.split(separator: ".").map { part in
            Int(part.filter(\.isNumber)) ?? 0
        }
    }
}

@MainActor
final class UpdateCheck {
    private(set) var notice: ReleaseNotice?
    var onChange: () -> Void = {}

    func refresh(reportIfCurrent: Bool) {
        let local = Brand.version
        var request = URLRequest(url: ReleaseChannel.statusURL, timeoutInterval: 8)
        request.setValue("AEGIS-MenuBar/\(local)", forHTTPHeaderField: "User-Agent")
        URLSession.shared.dataTask(with: request) { data, response, _ in
            let parsed = Self.notice(from: data, response: response, local: local)
            Task { @MainActor in
                self.notice = parsed
                self.onChange()
                guard reportIfCurrent, parsed == nil else { return }
                self.reportCurrent(local: local, reached: data != nil && (response as? HTTPURLResponse)?.statusCode == 200)
            }
        }.resume()
    }

    private func reportCurrent(local: String, reached: Bool) {
        let alert = NSAlert()
        alert.messageText = reached ? "A.E.G.I.S. is current" : "Could not check for updates"
        alert.informativeText = reached
            ? "Version \(local) matches \(ReleaseChannel.statusURL.host ?? "the status page")."
            : "No answer from \(ReleaseChannel.statusURL.absoluteString)."
        alert.alertStyle = reached ? .informational : .warning
        alert.runModal()
    }

    nonisolated private static func notice(from data: Data?, response: URLResponse?, local: String) -> ReleaseNotice? {
        guard let http = response as? HTTPURLResponse, http.statusCode == 200, let data,
              let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let version = json["version"] as? String,
              ReleaseChannel.isNewer(version, than: local) else { return nil }
        let pageString = json["url"] as? String ?? "https://ai.thuyakyaw.com/aegis"
        guard let page = URL(string: pageString), page.scheme?.lowercased() == "https" else { return nil }
        let message = (json["message"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
        let text = (message?.isEmpty == false) ? message! : "Version \(version) is available."
        return ReleaseNotice(version: version, page: page, message: text)
    }
}
