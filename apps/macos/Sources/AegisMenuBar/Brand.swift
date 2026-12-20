import AppKit

enum Brand {
    static func png(_ name: String) -> NSImage? {
        guard let url = Bundle.main.url(forResource: name, withExtension: "png"),
              let image = NSImage(contentsOf: url) else { return nil }
        return image
    }

    static func menuBarImage() -> NSImage {
        if let image = png("MenuBarIcon") {
            image.isTemplate = true
            image.size = NSSize(width: 18, height: 18)
            return image
        }
        let fallback = NSImage(systemSymbolName: "shield.lefthalf.filled", accessibilityDescription: "A.E.G.I.S.")
            ?? NSImage()
        fallback.isTemplate = true
        return fallback
    }

    static var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.1.0"
    }
}

@MainActor
enum AboutWindow {
    private static var panel: NSPanel?

    static func show(update: String?) {
        let panel = self.panel ?? makePanel()
        self.panel = panel
        if let note = panel.contentView?.viewWithTag(7) as? NSTextField {
            note.stringValue = update ?? ""
            note.isHidden = update == nil
        }
        panel.center()
        panel.makeKeyAndOrderFront(nil)
        NSApp.activate()
    }

    private static func makePanel() -> NSPanel {
        let panel = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: 480, height: 240),
            styleMask: [.titled, .closable],
            backing: .buffered,
            defer: false
        )
        panel.title = "About A.E.G.I.S."
        panel.isReleasedWhenClosed = false
        guard let content = panel.contentView else { return panel }

        let icon = NSImageView()
        icon.image = NSApp.applicationIconImage
        icon.imageScaling = .scaleProportionallyUpOrDown
        icon.translatesAutoresizingMaskIntoConstraints = false

        let word = NSImageView()
        word.image = Brand.png("Wordmark")
        word.imageScaling = .scaleProportionallyUpOrDown
        word.translatesAutoresizingMaskIntoConstraints = false

        let version = NSTextField(labelWithString: "Version \(Brand.version)")
        version.font = .systemFont(ofSize: 13, weight: .medium)
        version.textColor = .labelColor
        version.translatesAutoresizingMaskIntoConstraints = false

        let blurb = NSTextField(wrappingLabelWithString: "Advanced Executive Guidance & Intelligence System. Local-first. Dry-run is the default, and Escape twice stops a turn before any click.")
        blurb.font = .systemFont(ofSize: 12)
        blurb.textColor = .secondaryLabelColor
        blurb.translatesAutoresizingMaskIntoConstraints = false

        let update = NSTextField(labelWithString: "")
        update.tag = 7
        update.font = .systemFont(ofSize: 12, weight: .semibold)
        update.textColor = .systemBlue
        update.isHidden = true
        update.translatesAutoresizingMaskIntoConstraints = false

        content.addSubview(icon)
        content.addSubview(word)
        content.addSubview(version)
        content.addSubview(blurb)
        content.addSubview(update)

        NSLayoutConstraint.activate([
            icon.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 28),
            icon.centerYAnchor.constraint(equalTo: content.centerYAnchor),
            icon.widthAnchor.constraint(equalToConstant: 96),
            icon.heightAnchor.constraint(equalToConstant: 96),

            word.leadingAnchor.constraint(equalTo: icon.trailingAnchor, constant: 22),
            word.trailingAnchor.constraint(lessThanOrEqualTo: content.trailingAnchor, constant: -24),
            word.topAnchor.constraint(equalTo: content.topAnchor, constant: 40),
            word.heightAnchor.constraint(equalToConstant: 28),
            word.widthAnchor.constraint(equalToConstant: 220),

            version.leadingAnchor.constraint(equalTo: word.leadingAnchor),
            version.topAnchor.constraint(equalTo: word.bottomAnchor, constant: 14),

            blurb.leadingAnchor.constraint(equalTo: word.leadingAnchor),
            blurb.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -24),
            blurb.topAnchor.constraint(equalTo: version.bottomAnchor, constant: 8),

            update.leadingAnchor.constraint(equalTo: word.leadingAnchor),
            update.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -24),
            update.topAnchor.constraint(equalTo: blurb.bottomAnchor, constant: 10),
        ])
        return panel
    }
}
