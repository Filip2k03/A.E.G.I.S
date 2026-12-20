import AppIntents

struct AskAegisIntent: AppIntent {
    static var title: LocalizedStringResource = "Ask A.E.G.I.S."
    static var description = IntentDescription("Send a request to the Mac running A.E.G.I.S. The Mac still applies its safety checks.")

    @Parameter(title: "Request")
    var request: String

    func perform() async throws -> some IntentResult & ReturnsValue<String> {
        let reply = try await CompanionStore.ask(request)
        return .result(value: reply)
    }
}

struct AegisShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: AskAegisIntent(),
            phrases: ["Ask \(.applicationName)"],
            shortTitle: "Ask A.E.G.I.S.",
            systemImageName: "shield.lefthalf.filled"
        )
    }
}
