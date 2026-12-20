import SwiftUI

struct ContentView: View {
    @StateObject private var session = CompanionSession()
    @State private var host = UserDefaults.standard.string(forKey: "aegis.host") ?? ""
    @State private var port = UserDefaults.standard.string(forKey: "aegis.port") ?? "8765"
    @State private var token = UserDefaults.standard.string(forKey: "aegis.token") ?? ""
    @State private var holding = false

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 16) {
                status
                connection
                transcript
                confirm
                talk
            }
            .padding(20)
            .navigationTitle("A.E.G.I.S.")
        }
    }

    private var status: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Circle()
                    .fill(session.connected ? Color(white: 0.75) : Color(white: 0.35))
                    .frame(width: 8, height: 8)
                Text(session.status)
                    .font(.subheadline.weight(.medium))
                Spacer()
                Text(session.mode.replacingOccurrences(of: "_", with: " "))
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
            Text(session.macCaptures ? "Mac capture on" : "Mac capture off")
                .font(.caption)
                .foregroundStyle(.secondary)
            Text(session.frontApp.isEmpty ? "Front app appears when the Mac menu bar is connected." : "Front · \(session.frontApp)")
                .font(.caption)
                .foregroundStyle(.secondary)
            Text("Clicks stay on the Mac. This phone does not turn capture on.")
                .font(.caption2)
                .foregroundStyle(.tertiary)
        }
    }

    private var connection: some View {
        VStack(alignment: .leading, spacing: 8) {
            TextField("Mac address or Tailscale IP", text: $host)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .textFieldStyle(.roundedBorder)
            HStack {
                TextField("Port", text: $port)
                    .keyboardType(.numberPad)
                    .textFieldStyle(.roundedBorder)
                SecureField("Pairing token", text: $token)
                    .textFieldStyle(.roundedBorder)
            }
            Button(session.connected ? "Disconnect" : "Connect") {
                save()
                if session.connected {
                    session.disconnect()
                } else {
                    session.connect(host: host, port: Int(port) ?? 8765, token: token)
                }
            }
            .buttonStyle(.borderedProminent)
            .tint(Color(white: 0.15))
        }
    }

    private var transcript: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(session.lines) { line in
                    Text(line.text)
                        .frame(maxWidth: .infinity, alignment: line.role == "user" ? .trailing : .leading)
                        .font(.body)
                }
            }
        }
        .frame(maxHeight: .infinity)
    }

    @ViewBuilder private var confirm: some View {
        if let pending = session.pendingConfirm {
            VStack(alignment: .leading, spacing: 8) {
                Text(pending.summary)
                    .font(.subheadline)
                HStack {
                    Button("Allow") { session.decide(true) }
                        .buttonStyle(.borderedProminent)
                    Button("Cancel") { session.decide(false) }
                        .buttonStyle(.bordered)
                }
            }
            .padding(12)
            .background(Color(white: 0.94))
            .clipShape(RoundedRectangle(cornerRadius: 8))
        }
    }

    private var talk: some View {
        Text(holding ? "Listening" : "Hold to talk")
            .frame(maxWidth: .infinity)
            .padding(.vertical, 16)
            .background(holding ? Color(white: 0.2) : Color(white: 0.9))
            .foregroundStyle(holding ? Color.white : Color.primary)
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { _ in
                        if !holding {
                            holding = true
                            session.beginTalk()
                        }
                    }
                    .onEnded { _ in
                        holding = false
                        session.endTalk()
                    }
            )
    }

    private func save() {
        UserDefaults.standard.set(host, forKey: "aegis.host")
        UserDefaults.standard.set(port, forKey: "aegis.port")
        UserDefaults.standard.set(token, forKey: "aegis.token")
    }
}

struct TranscriptLine: Identifiable {
    let id = UUID()
    let role: String
    let text: String
}

struct ConfirmRequest {
    let id: String
    let summary: String
}
