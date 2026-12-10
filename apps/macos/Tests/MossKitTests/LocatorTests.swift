import Foundation
import Testing
@testable import MossKit

@Suite struct LocatorTests {
    @Test func searchOrder() {
        let l = Locator(home: "/home/u", override: "/opt/x/cc-moss", isExecutable: { _ in false })
        #expect(l.candidates == [
            "/opt/x/cc-moss", "/opt/homebrew/bin/cc-moss", "/usr/local/bin/cc-moss",
            "/home/u/.cargo/bin/cc-moss", "/home/u/.local/bin/cc-moss",
        ])
        #expect(l.locate() == nil)
    }

    @Test func firstExecutableWins() {
        let l = Locator(home: "/home/u", isExecutable: { $0.hasPrefix("/usr/local") || $0.contains(".cargo") })
        #expect(l.locate() == "/usr/local/bin/cc-moss")
    }

    @Test func overrideBeatsBundledCli() {
        let app = URL(fileURLWithPath: "/Applications/cc-moss.app", isDirectory: true)
        let l = Locator(
            home: "/home/u",
            bundleURL: app,
            override: "/custom/bin/cc-moss",
            isExecutable: { $0 == "/custom/bin/cc-moss" || $0.contains("cc-moss-cli") }
        )
        #expect(l.candidates.prefix(3) == [
            "/custom/bin/cc-moss",
            "/Applications/cc-moss.app/Contents/MacOS/cc-moss-cli",
            "/opt/homebrew/bin/cc-moss",
        ])
        #expect(l.locate() == "/custom/bin/cc-moss")
    }

    @Test func bundledCliBeatsHomebrewAndLocalBin() {
        let app = URL(fileURLWithPath: "/Applications/cc-moss.APP", isDirectory: true)
        let expected = "/Applications/cc-moss.APP/Contents/MacOS/cc-moss-cli"
        let l = Locator(
            home: "/home/u",
            bundleURL: app,
            isExecutable: { path in
                path == expected || path == "/opt/homebrew/bin/cc-moss" || path == "/home/u/.local/bin/cc-moss"
            }
        )
        #expect(l.candidates[0] == expected)
        #expect(l.locate() == expected)
    }

    @Test func ignoresNonAppBundleURL() {
        let devBuild = URL(fileURLWithPath: "/tmp/apps/macos/.build/debug", isDirectory: true)
        let remoteApp = URL(string: "https://example.com/cc-moss.app")!
        for url in [devBuild, remoteApp] {
            let l = Locator(home: "/home/u", bundleURL: url, isExecutable: { _ in false })
            #expect(l.candidates == [
                "/opt/homebrew/bin/cc-moss",
                "/usr/local/bin/cc-moss",
                "/home/u/.cargo/bin/cc-moss",
                "/home/u/.local/bin/cc-moss",
            ])
        }
    }

    @Test func fallsBackWhenBundledCliIsAbsent() {
        let app = URL(fileURLWithPath: "/Applications/cc-moss.app", isDirectory: true)
        let l = Locator(
            home: "/home/u",
            bundleURL: app,
            isExecutable: { $0 == "/home/u/.local/bin/cc-moss" }
        )
        #expect(l.locate() == "/home/u/.local/bin/cc-moss")
    }
}
