import Foundation

/// Resolves which local app bundle or command-line executable a user can drag
/// into macOS System Settings to grant a permission, along with standard
/// `public.file-url` drag payload creation and jargon-free copy.
public struct PermissionDragTarget: Equatable, Sendable {
    public enum Kind: Equatable, Hashable, Sendable {
        case accessibility
        case fullDiskAccess
        case filesAndFolders
        case automation
    }

    public enum Availability: Equatable, Sendable {
        case draggable(URL)
        case unavailable
        case unsupported
    }

    public var kind: Kind
    public var availability: Availability
    /// True when the resolved drag target is a macOS `.app` bundle (so visible
    /// copy names it `cc-moss`); false when it is a standalone executable
    /// (`cc-moss in Terminal` / `终端里的 cc-moss`).
    public var isAppBundleTarget: Bool

    public init(kind: Kind, availability: Availability, isAppBundleTarget: Bool) {
        self.kind = kind
        self.availability = availability
        self.isAppBundleTarget = isAppBundleTarget
    }

    public var url: URL? {
        if case let .draggable(url) = availability { return url }
        return nil
    }

    public var isDraggable: Bool {
        url != nil
    }

    /// Resolves the canonical file URL to drag into System Settings for `kind`.
    /// - Accessibility: requires an existing `.app` bundle (`bundleURL`).
    /// - Full Disk Access: resolves `cliPath` through symlinks; normalizes to
    ///   `bundleURL` when the resolved binary lives inside that `.app` bundle
    ///   (strict path-component prefix check so sibling paths never collide).
    /// - Files & Folders / Automation: unsupported in macOS System Settings.
    public static func resolve(
        for kind: Kind,
        bundleURL: URL?,
        cliPath: String?,
        fileManager: FileManager = .default
    ) -> PermissionDragTarget {
        switch kind {
        case .filesAndFolders, .automation:
            return PermissionDragTarget(kind: kind, availability: .unsupported, isAppBundleTarget: false)

        case .accessibility:
            guard let resolvedBundle = canonicalAppBundle(bundleURL, fileManager: fileManager) else {
                return PermissionDragTarget(kind: .accessibility, availability: .unavailable, isAppBundleTarget: true)
            }
            return PermissionDragTarget(
                kind: .accessibility,
                availability: .draggable(resolvedBundle),
                isAppBundleTarget: true
            )

        case .fullDiskAccess:
            guard let trimmed = cliPath?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
                return PermissionDragTarget(kind: .fullDiskAccess, availability: .unavailable, isAppBundleTarget: false)
            }
            let resolvedCLI = URL(fileURLWithPath: trimmed).resolvingSymlinksInPath().standardizedFileURL
            var isDir: ObjCBool = false
            guard fileManager.fileExists(atPath: resolvedCLI.path, isDirectory: &isDir),
                  !isDir.boolValue,
                  fileManager.isExecutableFile(atPath: resolvedCLI.path)
            else {
                return PermissionDragTarget(kind: .fullDiskAccess, availability: .unavailable, isAppBundleTarget: false)
            }
            if let resolvedBundle = canonicalAppBundle(bundleURL, fileManager: fileManager),
               isContained(resolvedCLI, within: resolvedBundle)
            {
                return PermissionDragTarget(
                    kind: .fullDiskAccess,
                    availability: .draggable(resolvedBundle),
                    isAppBundleTarget: true
                )
            }
            if let enclosingBundle = enclosingAppBundle(forExecutable: resolvedCLI, fileManager: fileManager) {
                return PermissionDragTarget(
                    kind: .fullDiskAccess,
                    availability: .draggable(enclosingBundle),
                    isAppBundleTarget: true
                )
            }
            return PermissionDragTarget(
                kind: .fullDiskAccess,
                availability: .draggable(resolvedCLI),
                isAppBundleTarget: false
            )
        }
    }

    /// Standard `public.file-url` item provider accepted by macOS System Settings.
    public func makeItemProvider() -> NSItemProvider? {
        guard let url else { return nil }
        let provider = NSItemProvider(object: url as NSURL)
        provider.suggestedName = url.lastPathComponent
        return provider
    }

    public func displayName(lang: Lang = L.lang) -> String {
        if isAppBundleTarget { return "cc-moss" }
        return lang == .zh ? "终端里的 cc-moss" : "cc-moss in Terminal"
    }

    public func dragInstruction(compact: Bool, lang: Lang = L.lang) -> String {
        if compact {
            return lang == .zh ? "拖进系统设置列表" : "Drag into System Settings"
        }
        return lang == .zh ? "拖进系统设置列表即可允许。" : "Drag into System Settings to allow."
    }

    public func fallbackInstruction(lang: Lang = L.lang) -> String {
        lang == .zh ? "打开系统设置即可允许。" : "Open System Settings to allow."
    }

    public func accessibilityHint(lang: Lang = L.lang) -> String {
        lang == .zh
            ? "把这个图标拖进系统设置，或点打开系统设置。"
            : "Drag this icon into System Settings, or open Settings."
    }

    private static func canonicalAppBundle(_ bundleURL: URL?, fileManager: FileManager) -> URL? {
        guard let bundleURL, bundleURL.isFileURL else { return nil }
        let resolved = bundleURL.resolvingSymlinksInPath().standardizedFileURL
        var isDir: ObjCBool = false
        guard fileManager.fileExists(atPath: resolved.path, isDirectory: &isDir) else { return nil }
        guard isDir.boolValue, resolved.pathExtension.lowercased() == "app" else { return nil }
        return resolved
    }

    private static func enclosingAppBundle(forExecutable url: URL, fileManager: FileManager) -> URL? {
        let macOSDir = url.deletingLastPathComponent()
        guard macOSDir.lastPathComponent == "MacOS" else { return nil }
        let contentsDir = macOSDir.deletingLastPathComponent()
        guard contentsDir.lastPathComponent == "Contents" else { return nil }
        let appDir = contentsDir.deletingLastPathComponent()
        return canonicalAppBundle(appDir, fileManager: fileManager)
    }

    private static func normalizedComponents(of url: URL) -> [String] {
        var parts = url.pathComponents
        while parts.count > 1, parts.last == "/" {
            parts.removeLast()
        }
        return parts
    }

    private static func isContained(_ child: URL, within parent: URL) -> Bool {
        let childParts = normalizedComponents(of: child)
        let parentParts = normalizedComponents(of: parent)
        guard !parentParts.isEmpty, childParts.count >= parentParts.count else { return false }
        return childParts.starts(with: parentParts)
    }
}
