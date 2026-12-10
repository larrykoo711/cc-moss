import Foundation
import Testing
import UniformTypeIdentifiers
@testable import MossKit

@Suite struct PermissionDragTargetTests {
    private func makeSandbox() throws -> URL {
        let fm = FileManager.default
        let dir = fm.temporaryDirectory
            .appendingPathComponent("cc-moss-drag-\(UUID().uuidString)", isDirectory: true)
        try fm.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    private func makeFakeApp(at url: URL) throws {
        let fm = FileManager.default
        let macOSDir = url.appendingPathComponent("Contents/MacOS", isDirectory: true)
        try fm.createDirectory(at: macOSDir, withIntermediateDirectories: true)
    }

    private func makeExecutable(at url: URL) throws {
        let fm = FileManager.default
        try fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("#!/bin/sh\n".utf8).write(to: url)
        try fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: url.path)
    }

    @Test func resolvesAccessibilityToCanonicalAppBundle() throws {
        let fm = FileManager.default
        let root = try makeSandbox()
        defer { try? fm.removeItem(at: root) }

        let realApp = root.appendingPathComponent("Applications/cc-moss.app", isDirectory: true)
        try makeFakeApp(at: realApp)
        let linkedApp = root.appendingPathComponent("cc-moss-link.app", isDirectory: false)
        try fm.createSymbolicLink(at: linkedApp, withDestinationURL: realApp)

        let expected = realApp.resolvingSymlinksInPath().standardizedFileURL

        let direct = PermissionDragTarget.resolve(for: .accessibility, bundleURL: realApp, cliPath: nil, fileManager: fm)
        #expect(direct.availability == .draggable(expected))
        #expect(direct.isAppBundleTarget)
        #expect(direct.url == expected)

        let viaSymlink = PermissionDragTarget.resolve(for: .accessibility, bundleURL: linkedApp, cliPath: nil, fileManager: fm)
        #expect(viaSymlink.availability == .draggable(expected))
        #expect(viaSymlink.isAppBundleTarget)
    }

    @Test func rejectsNonAppDirectoryForAccessibility() throws {
        let fm = FileManager.default
        let root = try makeSandbox()
        defer { try? fm.removeItem(at: root) }

        let plainDir = root.appendingPathComponent(".build/debug", isDirectory: true)
        try fm.createDirectory(at: plainDir, withIntermediateDirectories: true)
        let missingApp = root.appendingPathComponent("Missing.app", isDirectory: true)
        let regularFileNamedApp = root.appendingPathComponent("Fake.app", isDirectory: false)
        try makeExecutable(at: regularFileNamedApp)

        for candidate in [plainDir, missingApp, regularFileNamedApp, nil] as [URL?] {
            let target = PermissionDragTarget.resolve(for: .accessibility, bundleURL: candidate, cliPath: nil, fileManager: fm)
            #expect(target.availability == .unavailable)
            #expect(target.makeItemProvider() == nil)
        }
    }

    @Test func resolvesSymlinkedCliToCanonicalPath() throws {
        let fm = FileManager.default
        let root = try makeSandbox()
        defer { try? fm.removeItem(at: root) }

        let realCli = root.appendingPathComponent("Cellar/cc-moss/0.4.0/bin/cc-moss")
        try makeExecutable(at: realCli)
        let binDir = root.appendingPathComponent("bin", isDirectory: true)
        try fm.createDirectory(at: binDir, withIntermediateDirectories: true)
        let symlinkCli = binDir.appendingPathComponent("cc-moss")
        try fm.createSymbolicLink(at: symlinkCli, withDestinationURL: realCli)

        let target = PermissionDragTarget.resolve(
            for: .fullDiskAccess,
            bundleURL: nil,
            cliPath: symlinkCli.path,
            fileManager: fm
        )
        let expected = realCli.resolvingSymlinksInPath().standardizedFileURL
        #expect(target.availability == .draggable(expected))
        #expect(!target.isAppBundleTarget)
        #expect(target.url == expected)
    }

    @Test func normalizesBundledCliWithoutPrefixCollision() throws {
        let fm = FileManager.default
        let root = try makeSandbox()
        defer { try? fm.removeItem(at: root) }

        let appBundle = root.appendingPathComponent("cc-moss.app", isDirectory: true)
        try makeFakeApp(at: appBundle)
        let bundledCli = appBundle.appendingPathComponent("Contents/MacOS/cc-moss")
        try makeExecutable(at: bundledCli)
        let externalLinkToBundled = root.appendingPathComponent("bin/cc-moss")
        try fm.createDirectory(at: externalLinkToBundled.deletingLastPathComponent(), withIntermediateDirectories: true)
        try fm.createSymbolicLink(at: externalLinkToBundled, withDestinationURL: bundledCli)

        let expectedBundle = appBundle.resolvingSymlinksInPath().standardizedFileURL

        // Direct bundled CLI normalizes to the enclosing .app bundle.
        let directBundled = PermissionDragTarget.resolve(
            for: .fullDiskAccess,
            bundleURL: appBundle,
            cliPath: bundledCli.path,
            fileManager: fm
        )
        #expect(directBundled.availability == .draggable(expectedBundle))
        #expect(directBundled.isAppBundleTarget)

        // External symlink pointing inside the .app bundle also normalizes to the .app bundle.
        let linkedBundled = PermissionDragTarget.resolve(
            for: .fullDiskAccess,
            bundleURL: appBundle,
            cliPath: externalLinkToBundled.path,
            fileManager: fm
        )
        #expect(linkedBundled.availability == .draggable(expectedBundle))
        #expect(linkedBundled.isAppBundleTarget)

        // Sibling directory sharing a string prefix must NOT be misclassified as inside cc-moss.app.
        let siblingCli = root.appendingPathComponent("cc-moss.app-other/cc-moss")
        try makeExecutable(at: siblingCli)
        let expectedSibling = siblingCli.resolvingSymlinksInPath().standardizedFileURL

        let sibling = PermissionDragTarget.resolve(
            for: .fullDiskAccess,
            bundleURL: appBundle,
            cliPath: siblingCli.path,
            fileManager: fm
        )
        #expect(sibling.availability == .draggable(expectedSibling))
        #expect(!sibling.isAppBundleTarget)
    }

    @Test func normalizesEmbeddedCcMossCliAndLocalBinSymlinkToAppBundle() throws {
        let fm = FileManager.default
        let root = try makeSandbox()
        defer { try? fm.removeItem(at: root) }

        let appBundle = root.appendingPathComponent("Applications/cc-moss.app", isDirectory: true)
        try makeFakeApp(at: appBundle)
        let embeddedCli = appBundle.appendingPathComponent("Contents/MacOS/cc-moss-cli")
        try makeExecutable(at: embeddedCli)

        let localBinLink = root.appendingPathComponent(".local/bin/cc-moss")
        try fm.createDirectory(at: localBinLink.deletingLastPathComponent(), withIntermediateDirectories: true)
        try fm.createSymbolicLink(at: localBinLink, withDestinationURL: embeddedCli)

        let expectedBundle = appBundle.resolvingSymlinksInPath().standardizedFileURL

        // Direct embedded `cc-moss.app/Contents/MacOS/cc-moss-cli` resolves to `cc-moss.app`.
        for bundle in [appBundle, nil] as [URL?] {
            let direct = PermissionDragTarget.resolve(
                for: .fullDiskAccess,
                bundleURL: bundle,
                cliPath: embeddedCli.path,
                fileManager: fm
            )
            #expect(direct.availability == .draggable(expectedBundle))
            #expect(direct.isAppBundleTarget)

            // `~/.local/bin/cc-moss` symlink -> `cc-moss.app/Contents/MacOS/cc-moss-cli` resolves to `cc-moss.app`.
            let viaLocalBin = PermissionDragTarget.resolve(
                for: .fullDiskAccess,
                bundleURL: bundle,
                cliPath: localBinLink.path,
                fileManager: fm
            )
            #expect(viaLocalBin.availability == .draggable(expectedBundle))
            #expect(viaLocalBin.isAppBundleTarget)
        }
    }

    @Test func permissionWindowLayoutRightDocksAcrossDisplays() {
        // Standard 1440×900 display (visibleFrame excludes 25pt menu bar + 40pt Dock).
        let standardFrame = CGRect(x: 0, y: 40, width: 1440, height: 835)
        let standardOrigin = PermissionWindowLayout.rightDockedOrigin(
            windowSize: CGSize(width: 820, height: 560),
            visibleFrame: standardFrame
        )
        #expect(standardOrigin.x == 592)
        #expect(standardOrigin.y == standardFrame.midY - 280 + 12)
        #expect(standardOrigin.x >= standardFrame.minX + 16)
        #expect(standardOrigin.y >= standardFrame.minY + 16)
        #expect(standardOrigin.y + 560 <= standardFrame.maxY - 16)

        // Small 1280×800 MacBook display: right-docked cleanly with zero overflow.
        let smallFrame = CGRect(x: 0, y: 36, width: 1280, height: 739)
        let smallOrigin = PermissionWindowLayout.rightDockedOrigin(
            windowSize: CGSize(width: 820, height: 560),
            visibleFrame: smallFrame
        )
        #expect(smallOrigin.x == 432)
        #expect(smallOrigin.y >= smallFrame.minY + 16)
        #expect(smallOrigin.y + 560 <= smallFrame.maxY - 16)

        // Multi-display negative-origin left monitor (-1920..0).
        let leftMonitor = CGRect(x: -1920, y: 0, width: 1920, height: 1055)
        let leftOrigin = PermissionWindowLayout.rightDockedOrigin(
            windowSize: CGSize(width: 540, height: 580),
            visibleFrame: leftMonitor
        )
        #expect(leftOrigin.x == -568)
        #expect(leftOrigin.y == leftMonitor.midY - 290 + 12)

        // Narrow screen clamps x to minX + 16 so the left edge never goes off-screen.
        let narrowFrame = CGRect(x: 100, y: 50, width: 500, height: 600)
        let narrowOrigin = PermissionWindowLayout.rightDockedOrigin(
            windowSize: CGSize(width: 540, height: 580),
            visibleFrame: narrowFrame
        )
        #expect(narrowOrigin.x == 116)
        #expect(narrowOrigin.y == 66)
    }

    @Test func adjacentPlacementSnapsBesideSystemSettingsAcrossDisplays() {
        // Quartz -> AppKit coordinate conversion on primary (height 982) and negative-origin secondary monitor.
        let primaryConverted = PermissionWindowLayout.appKitRect(
            fromQuartz: CGRect(x: 29, y: 62, width: 715, height: 780),
            primaryScreenHeight: 982
        )
        #expect(primaryConverted == CGRect(x: 29, y: 140, width: 715, height: 780))

        let secondaryConverted = PermissionWindowLayout.appKitRect(
            fromQuartz: CGRect(x: -1706, y: -428, width: 715, height: 800),
            primaryScreenHeight: 982
        )
        #expect(secondaryConverted == CGRect(x: -1706, y: 610, width: 715, height: 800))

        // Wide 2560×1410 display: System Settings on far left (x=20..735) -> our 480×560 window
        // snaps 16 pt right beside it at x=751 (NOT stranded at x=2052!) and top-aligns cleanly.
        let wideFrame = CGRect(x: 0, y: 0, width: 2560, height: 1410)
        let settingsLeft = CGRect(x: 20, y: 400, width: 715, height: 820) // maxX=735, maxY=1220
        let besideRight = PermissionWindowLayout.adjacentToAnchor(
            windowSize: CGSize(width: 480, height: 560),
            anchorFrame: settingsLeft,
            visibleFrame: wideFrame
        )
        #expect(besideRight.side == .rightOfAnchor)
        #expect(besideRight.origin.x == 751) // 735 + 16
        #expect(besideRight.origin.y == 660) // 1220 - 560 (top aligned)

        // When System Settings sits on the far right edge, snap 16 pt to its LEFT and flip arrow right.
        let settingsRight = CGRect(x: 1800, y: 400, width: 715, height: 820)
        let besideLeft = PermissionWindowLayout.adjacentToAnchor(
            windowSize: CGSize(width: 480, height: 560),
            anchorFrame: settingsRight,
            visibleFrame: wideFrame
        )
        #expect(besideLeft.side == .leftOfAnchor)
        #expect(besideLeft.origin.x == 1304) // 1800 - 16 - 480
        #expect(besideLeft.origin.y == 660)

        // Compact 1280×800 MacBook Air: 715 + 16 + 480 = 1211 fits cleanly side-by-side!
        let airFrame = CGRect(x: 0, y: 36, width: 1280, height: 739)
        let settingsAir = CGRect(x: 20, y: 60, width: 715, height: 690)
        let besideAir = PermissionWindowLayout.adjacentToAnchor(
            windowSize: CGSize(width: 480, height: 560),
            anchorFrame: settingsAir,
            visibleFrame: airFrame
        )
        #expect(besideAir.side == .rightOfAnchor)
        #expect(besideAir.origin.x == 751)
        #expect(besideAir.origin.x + 480 <= airFrame.maxX - 14)

        // Centered single-window morph keeps the midpoint intact and never jumps to an edge.
        let welcomeFrame = CGRect(x: 900, y: 425, width: 760, height: 560) // mid=(1280, 705)
        let hostMorphed = PermissionWindowLayout.centeredResizeFrame(
            currentFrame: welcomeFrame,
            targetSize: CGSize(width: 500, height: 620),
            visibleFrame: wideFrame
        )
        #expect(hostMorphed.midX == welcomeFrame.midX)
        #expect(hostMorphed.midY == welcomeFrame.midY)
        #expect(hostMorphed.size == CGSize(width: 500, height: 620))

        // Morphing near a screen edge clamps cleanly inside visibleFrame.
        let nearEdge = CGRect(x: 20, y: 50, width: 480, height: 620)
        let expanded = PermissionWindowLayout.centeredResizeFrame(
            currentFrame: nearEdge,
            targetSize: CGSize(width: 760, height: 560),
            visibleFrame: wideFrame
        )
        #expect(expanded.minX >= wideFrame.minX + 16)
        #expect(expanded.maxX <= wideFrame.maxX - 16)
        #expect(expanded.minY >= wideFrame.minY + 16)
        #expect(expanded.maxY <= wideFrame.maxY - 16)
    }

    @Test func degradesGracefullyWhenPathMissingOrBrokenSymlink() throws {
        let fm = FileManager.default
        let root = try makeSandbox()
        defer { try? fm.removeItem(at: root) }

        let missingPath = root.appendingPathComponent("nope/cc-moss").path
        let brokenLink = root.appendingPathComponent("broken-cc-moss")
        try fm.createSymbolicLink(
            at: brokenLink,
            withDestinationURL: root.appendingPathComponent("ghost-target")
        )
        let directory = root.appendingPathComponent("some-dir", isDirectory: true)
        try fm.createDirectory(at: directory, withIntermediateDirectories: true)

        let badInputs: [String?] = [nil, "", "   \n\t  ", missingPath, brokenLink.path, directory.path]
        for input in badInputs {
            let target = PermissionDragTarget.resolve(
                for: .fullDiskAccess,
                bundleURL: nil,
                cliPath: input,
                fileManager: fm
            )
            #expect(target.availability == .unavailable)
            #expect(target.makeItemProvider() == nil)
        }
    }

    @Test func rejectsNonExecutableRegularFileForFullDiskAccess() throws {
        let fm = FileManager.default
        let root = try makeSandbox()
        defer { try? fm.removeItem(at: root) }

        let plainFile = root.appendingPathComponent("bin/cc-moss-notes.txt")
        try fm.createDirectory(at: plainFile.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data("not executable\n".utf8).write(to: plainFile)
        try fm.setAttributes([.posixPermissions: 0o644], ofItemAtPath: plainFile.path)

        let target = PermissionDragTarget.resolve(
            for: .fullDiskAccess,
            bundleURL: nil,
            cliPath: plainFile.path,
            fileManager: fm
        )
        #expect(target.availability == .unavailable)
        #expect(target.makeItemProvider() == nil)
    }

    @Test func rejectsDragForFilesAndFoldersAndAutomation() throws {
        let fm = FileManager.default
        let root = try makeSandbox()
        defer { try? fm.removeItem(at: root) }

        let appBundle = root.appendingPathComponent("cc-moss.app", isDirectory: true)
        try makeFakeApp(at: appBundle)
        let cli = root.appendingPathComponent("bin/cc-moss")
        try makeExecutable(at: cli)

        for kind in [PermissionDragTarget.Kind.filesAndFolders, .automation] {
            let target = PermissionDragTarget.resolve(
                for: kind,
                bundleURL: appBundle,
                cliPath: cli.path,
                fileManager: fm
            )
            #expect(target.availability == .unsupported)
            #expect(target.makeItemProvider() == nil)
        }
    }

    @Test func itemProviderExportsStandardFileURL() async throws {
        let fm = FileManager.default
        let root = try makeSandbox()
        defer { try? fm.removeItem(at: root) }

        let cli = root.appendingPathComponent("Cellar/cc-moss/0.4.0/bin/cc-moss")
        try makeExecutable(at: cli)
        let target = PermissionDragTarget.resolve(
            for: .fullDiskAccess,
            bundleURL: nil,
            cliPath: cli.path,
            fileManager: fm
        )
        let expectedURL = try #require(target.url)
        let provider = try #require(target.makeItemProvider())

        #expect(provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier))
        #expect(provider.suggestedName == "cc-moss")

        let loadedURL: URL? = try await withCheckedThrowingContinuation { continuation in
            provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier, options: nil) { item, error in
                if let error {
                    continuation.resume(throwing: error)
                    return
                }
                if let url = item as? URL {
                    continuation.resume(returning: url)
                } else if let nsurl = item as? NSURL {
                    continuation.resume(returning: nsurl as URL)
                } else if let data = item as? Data {
                    continuation.resume(returning: URL(dataRepresentation: data, relativeTo: nil))
                } else {
                    continuation.resume(returning: nil)
                }
            }
        }
        #expect(loadedURL?.standardizedFileURL == expectedURL)
    }

    @Test func visibleCopyObeysDesignVoiceRules() {
        let bannedTerms = [
            "CLI", "daemon", "launchd", "二进制", "binary", "symlink",
            "TCC", "JSON", "plist", "PID", "进程", "请", "您", "!", "！",
            "/opt/", "/Users/",
        ]
        let sampleURL = URL(fileURLWithPath: "/Applications/cc-moss.app")
        let targets = [
            PermissionDragTarget(kind: .accessibility, availability: .draggable(sampleURL), isAppBundleTarget: true),
            PermissionDragTarget(kind: .fullDiskAccess, availability: .draggable(sampleURL), isAppBundleTarget: false),
        ]

        for target in targets {
            for lang in [Lang.zh, .en] {
                let name = target.displayName(lang: lang)
                let cardInstruction = target.dragInstruction(compact: false, lang: lang)
                let compactInstruction = target.dragInstruction(compact: true, lang: lang)
                let fallbackInstruction = target.fallbackInstruction(lang: lang)
                let hint = target.accessibilityHint(lang: lang)

                for text in [name, cardInstruction, compactInstruction, fallbackInstruction, hint] {
                    #expect(!text.isEmpty)
                    for banned in bannedTerms {
                        #expect(
                            !text.localizedCaseInsensitiveContains(banned),
                            "Banned term '\(banned)' appeared in '\(text)'"
                        )
                    }
                    #expect(!text.contains("「系统设置」"), "Inconsistent quotation style in '\(text)'")
                }

                if lang == .zh {
                    #expect(cardInstruction.count <= 22, "ZH card instruction too long (\(cardInstruction.count)): \(cardInstruction)")
                    #expect(compactInstruction.count <= 22, "ZH compact instruction too long (\(compactInstruction.count)): \(compactInstruction)")
                    #expect(fallbackInstruction.count <= 22, "ZH fallback instruction too long (\(fallbackInstruction.count)): \(fallbackInstruction)")
                    #expect(hint.count <= 22, "ZH accessibility hint too long (\(hint.count)): \(hint)")
                } else {
                    #expect(cardInstruction.count <= 60, "EN card instruction too long (\(cardInstruction.count)): \(cardInstruction)")
                    #expect(compactInstruction.count <= 60, "EN compact instruction too long (\(compactInstruction.count)): \(compactInstruction)")
                    #expect(fallbackInstruction.count <= 60, "EN fallback instruction too long (\(fallbackInstruction.count)): \(fallbackInstruction)")
                    #expect(hint.count <= 60, "EN accessibility hint too long (\(hint.count)): \(hint)")
                }
            }
        }
    }
}
