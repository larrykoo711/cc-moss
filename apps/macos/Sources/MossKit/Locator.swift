import Foundation

/// Finds the `cc-moss` binary. Apps started from Finder or at login get a
/// bare PATH, so the usual install places are searched by name.
public struct Locator: Sendable {
    public var home: String
    /// The running app bundle (`*.app`); when set, its embedded `Contents/MacOS/cc-moss-cli`
    /// takes precedence over external PATH installs so the app and CLI always stay in lockstep.
    public var bundleURL: URL?
    /// A path the user set in the app's settings; wins when executable.
    public var override: String?
    public var isExecutable: @Sendable (String) -> Bool

    public init(
        home: String = NSHomeDirectory(),
        bundleURL: URL? = nil,
        override: String? = nil,
        isExecutable: @escaping @Sendable (String) -> Bool = { FileManager.default.isExecutableFile(atPath: $0) }
    ) {
        self.home = home
        self.bundleURL = bundleURL
        self.override = override
        self.isExecutable = isExecutable
    }

    /// Where to look, in order.
    public var candidates: [String] {
        var list: [String] = []
        if let override, !override.isEmpty { list.append(override) }
        if let bundleURL, bundleURL.isFileURL, bundleURL.pathExtension.lowercased() == "app" {
            list.append(bundleURL.appendingPathComponent("Contents/MacOS/cc-moss-cli").path)
        }
        list += [
            "/opt/homebrew/bin/cc-moss",
            "/usr/local/bin/cc-moss",
            home + "/.cargo/bin/cc-moss",
            home + "/.local/bin/cc-moss",
        ]
        return list
    }

    public func locate() -> String? {
        candidates.first(where: isExecutable)
    }
}
