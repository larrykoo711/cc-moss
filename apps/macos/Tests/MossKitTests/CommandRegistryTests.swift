import Foundation
import Testing
@testable import MossKit

@Suite struct CommandRegistryTests {
    // MARK: - PanelKeyRouter

    @Test func commandShiftPOpensPaletteWhileCommandPPins() {
        let onSessions = PanelKeyContext(
            imeComposing: false,
            textInputFocused: true,
            textHasSelection: false,
            paletteOpen: false,
            modalFormOpen: false,
            onSessionsPage: true,
            phaseReady: true
        )
        #expect(
            PanelKeyRouter.route(
                charactersIgnoringModifiers: "p",
                keyCode: 35,
                modifiers: [.command, .shift],
                context: onSessions
            ) == .openGlobalPalette
        )
        #expect(
            PanelKeyRouter.route(
                charactersIgnoringModifiers: "P",
                keyCode: 35,
                modifiers: [.command, .shift],
                context: onSessions
            ) == .openGlobalPalette
        )
        #expect(
            PanelKeyRouter.route(
                charactersIgnoringModifiers: "p",
                keyCode: 35,
                modifiers: [.command],
                context: onSessions
            ) == .togglePin
        )

        // Off the Sessions page, ⌘P must not pin, while ⌘⇧P still opens the global palette.
        let onQueue = PanelKeyContext(
            imeComposing: false,
            textInputFocused: false,
            textHasSelection: false,
            paletteOpen: false,
            modalFormOpen: false,
            onSessionsPage: false,
            phaseReady: true
        )
        #expect(
            PanelKeyRouter.route(
                charactersIgnoringModifiers: "p",
                keyCode: 35,
                modifiers: [.command],
                context: onQueue
            ) == nil
        )
        #expect(
            PanelKeyRouter.route(
                charactersIgnoringModifiers: "p",
                keyCode: 35,
                modifiers: [.command, .shift],
                context: onQueue
            ) == .openGlobalPalette
        )
    }

    @Test func imeComposingBlocksAllPanelShortcuts() {
        let composing = PanelKeyContext(
            imeComposing: true,
            textInputFocused: true,
            textHasSelection: false,
            paletteOpen: false,
            modalFormOpen: false,
            onSessionsPage: true,
            phaseReady: true
        )
        let shortcuts: [(String, UInt16, ShortcutModifiers)] = [
            ("k", 40, [.command]),
            ("p", 35, [.command, .shift]),
            ("p", 35, [.command]),
            ("n", 45, [.command]),
            ("r", 15, [.command]),
            (",", 43, [.command]),
            ("o", 31, [.command]),
            ("e", 14, [.command]),
            ("c", 8, [.command, .shift]),
            ("1", 18, [.command]),
            ("2", 19, [.command]),
            ("3", 20, [.command]),
            ("q", 12, [.command]),
        ]
        for (char, code, mods) in shortcuts {
            #expect(
                PanelKeyRouter.route(
                    charactersIgnoringModifiers: char,
                    keyCode: code,
                    modifiers: mods,
                    context: composing
                ) == nil
            )
        }
    }

    @Test func textEditingKeysPassThroughWhenTextFieldFocused() {
        for hasSelection in [false, true] {
            let ctx = PanelKeyContext(
                imeComposing: false,
                textInputFocused: true,
                textHasSelection: hasSelection,
                paletteOpen: false,
                modalFormOpen: false,
                onSessionsPage: true,
                phaseReady: true
            )
            // Plain typing, space, and arrow keys must pass through.
            for (char, code) in [("a", UInt16(0)), ("p", 35), ("k", 40), (" ", 49), ("", 125), ("", 126)] {
                #expect(
                    PanelKeyRouter.route(
                        charactersIgnoringModifiers: char,
                        keyCode: code,
                        modifiers: [],
                        context: ctx
                    ) == nil
                )
            }
            // Standard text-editing shortcuts must pass through untouched.
            let editing: [(String, UInt16, ShortcutModifiers)] = [
                ("c", 8, [.command]),
                ("v", 9, [.command]),
                ("x", 7, [.command]),
                ("a", 0, [.command]),
                ("z", 6, [.command]),
                ("z", 6, [.command, .shift]),
            ]
            for (char, code, mods) in editing {
                #expect(
                    PanelKeyRouter.route(
                        charactersIgnoringModifiers: char,
                        keyCode: code,
                        modifiers: mods,
                        context: ctx
                    ) == nil
                )
            }
            // Panel-level command shortcuts still route while a text field is focused.
            #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "k", keyCode: 40, modifiers: [.command], context: ctx) == .openContextPalette)
            #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "p", keyCode: 35, modifiers: [.command, .shift], context: ctx) == .openGlobalPalette)
            #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "n", keyCode: 45, modifiers: [.command], context: ctx) == .newSession)
            #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "r", keyCode: 15, modifiers: [.command], context: ctx) == .refresh)
            #expect(PanelKeyRouter.route(charactersIgnoringModifiers: ",", keyCode: 43, modifiers: [.command], context: ctx) == .openSettings)
            #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "o", keyCode: 31, modifiers: [.command], context: ctx) == .openWebConsole)
        }
    }

    @Test func modalFormAndPaletteStatesGuardLeakyShortcuts() {
        let modal = PanelKeyContext(
            imeComposing: false,
            textInputFocused: true,
            textHasSelection: false,
            paletteOpen: false,
            modalFormOpen: true,
            onSessionsPage: true,
            phaseReady: true
        )
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "k", keyCode: 40, modifiers: [.command], context: modal) == nil)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "p", keyCode: 35, modifiers: [.command, .shift], context: modal) == nil)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "n", keyCode: 45, modifiers: [.command], context: modal) == nil)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "p", keyCode: 35, modifiers: [.command], context: modal) == nil)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "e", keyCode: 14, modifiers: [.command], context: modal) == nil)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "r", keyCode: 15, modifiers: [.command], context: modal) == nil)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: ",", keyCode: 43, modifiers: [.command], context: modal) == .openSettings)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "q", keyCode: 12, modifiers: [.command], context: modal) == .quit)

        let palette = PanelKeyContext(
            imeComposing: false,
            textInputFocused: true,
            textHasSelection: false,
            paletteOpen: true,
            modalFormOpen: false,
            onSessionsPage: true,
            phaseReady: true
        )
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "k", keyCode: 40, modifiers: [.command], context: palette) == .openContextPalette)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "p", keyCode: 35, modifiers: [.command, .shift], context: palette) == .openGlobalPalette)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "n", keyCode: 45, modifiers: [.command], context: palette) == nil)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "p", keyCode: 35, modifiers: [.command], context: palette) == nil)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "e", keyCode: 14, modifiers: [.command], context: palette) == nil)
    }

    @Test func navRailShortcutsAreSuppressedUnderImePaletteAndModalForm() {
        let navRailKeys: [(String, UInt16)] = [
            ("1", 18),
            ("2", 19),
            ("3", 20),
            ("o", 31),
        ]
        let guardedContexts: [PanelKeyContext] = [
            PanelKeyContext(imeComposing: true, textInputFocused: true, paletteOpen: false, modalFormOpen: false),
            PanelKeyContext(imeComposing: false, textInputFocused: true, paletteOpen: true, modalFormOpen: false),
            PanelKeyContext(imeComposing: false, textInputFocused: true, paletteOpen: false, modalFormOpen: true),
        ]

        // ⌘1 / ⌘2 / ⌘3 / ⌘O must be explicitly suppressed (consumed at KeyPanel root)
        // so `super.performKeyEquivalent` cannot leak them into SwiftUI NavRail `.keyboardShortcut`.
        for ctx in guardedContexts {
            for (char, code) in navRailKeys {
                #expect(
                    PanelKeyRouter.route(
                        charactersIgnoringModifiers: char,
                        keyCode: code,
                        modifiers: [.command],
                        context: ctx
                    ) == nil
                )
                #expect(
                    PanelKeyRouter.decide(
                        charactersIgnoringModifiers: char,
                        keyCode: code,
                        modifiers: [.command],
                        context: ctx
                    ) == .suppress
                )
            }
        }

        // ⌘, is also suppressed during IME composition, while staying active in palette/modal states.
        #expect(
            PanelKeyRouter.decide(
                charactersIgnoringModifiers: ",",
                keyCode: 43,
                modifiers: [.command],
                context: guardedContexts[0]
            ) == .suppress
        )
        #expect(
            PanelKeyRouter.decide(
                charactersIgnoringModifiers: ",",
                keyCode: 43,
                modifiers: [.command],
                context: guardedContexts[1]
            ) == .perform(.openSettings)
        )
        #expect(
            PanelKeyRouter.decide(
                charactersIgnoringModifiers: ",",
                keyCode: 43,
                modifiers: [.command],
                context: guardedContexts[2]
            ) == .perform(.openSettings)
        )

        // Standard editing shortcuts still pass through to NSTextView inside modal forms and palette.
        let editing: [(String, UInt16, ShortcutModifiers)] = [
            ("c", 8, [.command]),
            ("v", 9, [.command]),
            ("x", 7, [.command]),
            ("a", 0, [.command]),
            ("z", 6, [.command]),
            ("z", 6, [.command, .shift]),
        ]
        for ctx in [guardedContexts[1], guardedContexts[2]] {
            for (char, code, mods) in editing {
                #expect(
                    PanelKeyRouter.decide(
                        charactersIgnoringModifiers: char,
                        keyCode: code,
                        modifiers: mods,
                        context: ctx
                    ) == .passThrough
                )
            }
        }
    }

    @Test func globalShortcutsRouteAcrossQueueAndHostMossPages() {
        let nonSessions = PanelKeyContext(
            imeComposing: false,
            textInputFocused: false,
            textHasSelection: false,
            paletteOpen: false,
            modalFormOpen: false,
            onSessionsPage: false,
            phaseReady: true
        )
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "k", keyCode: 40, modifiers: [.command], context: nonSessions) == .openContextPalette)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "p", keyCode: 35, modifiers: [.command, .shift], context: nonSessions) == .openGlobalPalette)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "n", keyCode: 45, modifiers: [.command], context: nonSessions) == .newSession)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "r", keyCode: 15, modifiers: [.command], context: nonSessions) == .refresh)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: ",", keyCode: 43, modifiers: [.command], context: nonSessions) == .openSettings)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "o", keyCode: 31, modifiers: [.command], context: nonSessions) == .openWebConsole)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "1", keyCode: 18, modifiers: [.command], context: nonSessions) == .selectPage(0))
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "2", keyCode: 19, modifiers: [.command], context: nonSessions) == .selectPage(1))
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "3", keyCode: 20, modifiers: [.command], context: nonSessions) == .selectPage(2))
        // Session-only shortcuts stay inactive off Sessions page.
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "e", keyCode: 14, modifiers: [.command], context: nonSessions) == nil)
        #expect(PanelKeyRouter.route(charactersIgnoringModifiers: "c", keyCode: 8, modifiers: [.command, .shift], context: nonSessions) == nil)
    }

    // MARK: - CommandRegistry Catalog & Search

    @Test func globalCatalogReflectsHostModeWebConsoleNeedsYouAndRestoreStates() {
        let hostCtx = CommandCatalogContext(
            phaseReady: true,
            cliAvailable: true,
            needsYouCount: 2,
            restorableCount: 1,
            restoreInFlight: false,
            endArchivableSessionTitle: "fix-invoice",
            webConsoleEnabled: true,
            webConsoleReason: nil,
            isHostMode: true,
            canOpenMoss: false,
            currentDefaultAgent: .claude,
            queueCount: 3,
            currentPage: 2
        )
        let hostItems = CommandRegistry.globalCommands(context: hostCtx, lang: .zh)
        let openMoss = hostItems.first { $0.id == .openMossTerminal }
        let openWeb = hostItems.first { $0.id == .openWebConsole }
        let nextNeeds = hostItems.first { $0.id == .nextNeedsYou }
        let restoreAll = hostItems.first { $0.id == .restoreAll }
        let endArchive = hostItems.first { $0.id == .endAndArchive }
        let switchAgent = hostItems.first { $0.id == .switchDefaultAgent }
        let syncSkills = hostItems.first { $0.id == .syncSkills }

        #expect(openMoss != nil && openMoss?.blocksInteraction == false)
        #expect(openWeb != nil && openWeb?.blocksInteraction == false && openWeb?.shortcut == "⌘O")
        #expect(nextNeeds != nil && nextNeeds?.blocksInteraction == false)
        #expect(restoreAll != nil && restoreAll?.blocksInteraction == false)
        #expect(endArchive != nil && endArchive?.blocksInteraction == false && endArchive?.subtitle == "fix-invoice")
        #expect(switchAgent != nil && switchAgent?.subtitle?.contains("Antigravity") == true)
        #expect(syncSkills != nil && syncSkills?.blocksInteraction == false)

        let stewardQuiet = CommandCatalogContext(
            phaseReady: true,
            cliAvailable: true,
            needsYouCount: 0,
            restorableCount: 0,
            restoreInFlight: false,
            endArchivableSessionTitle: nil,
            webConsoleEnabled: false,
            webConsoleReason: "仅在开启主人模式后可用。",
            isHostMode: false,
            canOpenMoss: false,
            currentDefaultAgent: .agy,
            queueCount: 0,
            currentPage: 0
        )
        let stewardItems = CommandRegistry.globalCommands(context: stewardQuiet, lang: .zh)
        let webOff = stewardItems.first { $0.id == .openWebConsole }
        let needsNone = stewardItems.first { $0.id == .nextNeedsYou }
        let restoreNone = stewardItems.first { $0.id == .restoreAll }
        let archiveNone = stewardItems.first { $0.id == .endAndArchive }
        let mossOff = stewardItems.first { $0.id == .openMossTerminal }
        let switchToClaude = stewardItems.first { $0.id == .switchDefaultAgent }

        #expect(webOff?.blocksInteraction == true && webOff?.help == "仅在开启主人模式后可用。")
        #expect(needsNone?.blocksInteraction == true)
        #expect(restoreNone?.blocksInteraction == true)
        #expect(archiveNone?.blocksInteraction == true)
        #expect(mossOff?.blocksInteraction == true)
        #expect(switchToClaude?.subtitle?.contains("Claude Code") == true)
    }

    @Test func fuzzySearchRanksExactPrefixOverSubstringAndMatchesPinyinInitials() {
        let ctx = CommandCatalogContext(
            phaseReady: true,
            cliAvailable: true,
            needsYouCount: 1,
            restorableCount: 1,
            restoreInFlight: false,
            endArchivableSessionTitle: "api-cleanup",
            webConsoleEnabled: true,
            webConsoleReason: nil,
            isHostMode: true,
            canOpenMoss: true,
            currentDefaultAgent: .claude,
            queueCount: 1,
            currentPage: 0
        )
        let zhCommands = CommandRegistry.globalCommands(context: ctx, lang: .zh)
        let enCommands = CommandRegistry.globalCommands(context: ctx, lang: .en)

        // Empty query preserves full catalog order.
        #expect(CommandRegistry.search("   ", in: zhCommands) == zhCommands)

        // Pinyin initials match Chinese commands cleanly.
        #expect(CommandRegistry.search("kzt", in: zhCommands).first?.id == .openWebConsole)
        #expect(CommandRegistry.search("sz", in: zhCommands).first?.id == .openSettings)
        #expect(CommandRegistry.search("jn", in: zhCommands).first?.id == .syncSkills)
        #expect(CommandRegistry.search("kongzhi", in: zhCommands).first?.id == .openWebConsole)

        // Exact prefix ranks above word-start and substring.
        let prefixItem = CommandDescriptor(id: .openSettings, group: .app, title: "Open Settings", icon: "gearshape")
        let wordItem = CommandDescriptor(id: .refresh, group: .actions, title: "Quick Open", icon: "arrow.clockwise")
        let subItem = CommandDescriptor(id: .newSession, group: .actions, title: "Reopen Session", icon: "plus")
        let ranked = CommandRegistry.search("open", in: [subItem, wordItem, prefixItem])
        #expect(ranked.map(\.id) == [.openSettings, .refresh, .newSession])

        // Multi-word AND filtering and fuzzy subsequence.
        #expect(CommandRegistry.search("open console", in: enCommands).first?.id == .openWebConsole)
        #expect(CommandRegistry.search("owc", in: enCommands).first?.id == .openWebConsole)
        #expect(CommandRegistry.search("opst", in: enCommands).contains { $0.id == .openSettings })

        // Unmatched query yields empty list.
        #expect(CommandRegistry.search("zzzznonexistent", in: zhCommands).isEmpty)
        #expect(CommandRegistry.search("zzzznonexistent", in: enCommands).isEmpty)
    }

    @Test func unavailableCommandsStayNonInteractive() {
        let blocked = CommandDescriptor(
            id: .openWebConsole,
            group: .moss,
            title: "Open Web Console",
            icon: "globe",
            disabled: true,
            blocksInteraction: true,
            help: "Available in Host mode."
        )
        let active = CommandDescriptor(
            id: .openSettings,
            group: .app,
            title: "Open Settings",
            icon: "gearshape",
            disabled: false,
            blocksInteraction: false
        )
        // Same rank (both prefix "open"): available command must rank before blocked command.
        let results = CommandRegistry.search("open", in: [blocked, active])
        #expect(results.map(\.id) == [.openSettings, .openWebConsole])
        #expect(CommandRegistry.firstInteractiveIndex(in: results) == 0)

        // When only blocked items remain, no default interactive target exists.
        let onlyBlocked = CommandRegistry.search("console", in: [blocked])
        #expect(onlyBlocked.count == 1)
        #expect(CommandRegistry.firstInteractiveIndex(in: onlyBlocked) == nil)
        #expect(CommandRegistry.nextInteractiveIndex(from: nil, step: 1, in: onlyBlocked) == nil)
    }

    @Test func allCommandCopyObeysDesignVoiceRules() {
        let banned = [
            "CLI", "tmux", "hook", "SKILL.md", "subagent", "cron",
            "PID", "进程", "daemon", "JSON", "config", "请", "您", "!", "！",
        ]
        let states: [CommandCatalogContext] = [
            CommandCatalogContext(
                phaseReady: true, cliAvailable: true, needsYouCount: 2, restorableCount: 1,
                restoreInFlight: false, endArchivableSessionTitle: "fix-invoice",
                webConsoleEnabled: true, webConsoleReason: nil,
                isHostMode: true, canOpenMoss: true, currentDefaultAgent: .claude,
                queueCount: 2, currentPage: 0
            ),
            CommandCatalogContext(
                phaseReady: false, cliAvailable: false, needsYouCount: 0, restorableCount: 0,
                restoreInFlight: true, endArchivableSessionTitle: nil,
                webConsoleEnabled: false, webConsoleReason: nil,
                isHostMode: false, canOpenMoss: false, currentDefaultAgent: .agy,
                switchingDefaultAgent: true, syncingToolkitSkills: true,
                queueCount: 0, currentPage: 2
            ),
            CommandCatalogContext(
                phaseReady: true, cliAvailable: true, needsYouCount: 0, restorableCount: 0,
                restoreInFlight: false, endArchivableSessionTitle: nil,
                webConsoleEnabled: false, webConsoleReason: nil,
                isHostMode: false, canOpenMoss: false, currentDefaultAgent: .claude,
                switchingDefaultAgent: true, syncingToolkitSkills: true,
                queueCount: 0, currentPage: 1
            ),
        ]

        for lang in [Lang.zh, Lang.en] {
            for ctx in states {
                let items = CommandRegistry.globalCommands(context: ctx, lang: lang)
                #expect(!items.isEmpty)
                for item in items {
                    if lang == .zh {
                        // Chinese labels: 2–6 Chinese characters (plus optional short "Moss").
                        let zhChars = item.title.unicodeScalars.filter { (0x4E00...0x9FFF).contains($0.value) }.count
                        #expect(zhChars >= 2 && zhChars <= 6, "Chinese title out of range: \(item.title)")
                        if let help = item.help {
                            #expect(help.count <= 22, "Chinese help too long (\(help.count)): \(help)")
                        }
                    } else {
                        let words = item.title.split(whereSeparator: \.isWhitespace)
                        #expect(words.count >= 1 && words.count <= 4, "English title too long: \(item.title)")
                        if let help = item.help {
                            #expect(help.count <= 60, "English help too long (\(help.count)): \(help)")
                        }
                    }
                    let visibleTexts = [item.title, item.subtitle, item.help].compactMap { $0 }
                    for text in visibleTexts {
                        #expect(
                            !text.contains("小莫"),
                            "Global command copy should refer to Moss consistently, not '小莫': '\(text)'"
                        )
                        for word in banned {
                            #expect(
                                !text.localizedCaseInsensitiveContains(word),
                                "Banned word '\(word)' found in '\(text)'"
                            )
                        }
                    }
                }
            }
            for group in CommandGroup.allCases {
                let title = group.title(lang: lang)
                #expect(!title.isEmpty)
                for word in banned {
                    #expect(!title.localizedCaseInsensitiveContains(word))
                }
            }
        }
    }

    @Test func inFlightAssistantActionsShowBusyAndBlockInteraction() {
        let busyCtx = CommandCatalogContext(
            phaseReady: true,
            cliAvailable: true,
            currentDefaultAgent: .claude,
            switchingDefaultAgent: true,
            syncingToolkitSkills: true
        )
        let zhItems = CommandRegistry.globalCommands(context: busyCtx, lang: .zh)
        let zhSwitch = zhItems.first { $0.id == .switchDefaultAgent }
        let zhSync = zhItems.first { $0.id == .syncSkills }
        #expect(zhSwitch?.disabled == true && zhSwitch?.blocksInteraction == true && zhSwitch?.subtitle == "切换中…")
        #expect(zhSync?.disabled == true && zhSync?.blocksInteraction == true && zhSync?.subtitle == "同步中…")

        let enItems = CommandRegistry.globalCommands(context: busyCtx, lang: .en)
        let enSwitch = enItems.first { $0.id == .switchDefaultAgent }
        let enSync = enItems.first { $0.id == .syncSkills }
        #expect(enSwitch?.disabled == true && enSwitch?.blocksInteraction == true && enSwitch?.subtitle == "Switching…")
        #expect(enSync?.disabled == true && enSync?.blocksInteraction == true && enSync?.subtitle == "Syncing…")
    }

    @Test func plainWebConsoleReasonCoversEveryUnavailableStateWithoutJargon() {
        let banned = [
            "CLI", "tmux", "hook", "SKILL.md", "subagent", "cron",
            "PID", "进程", "daemon", "JSON", "config", "请", "您", "!", "！",
        ]
        let cases: [(MossStatus?, Bool, Bool)] = [
            (nil, false, true),
            (nil, true, true),
            (MossStatus(enabled: false, running: false, daemonRunning: true, mode: .steward, webEnabled: true), true, false),
            (MossStatus(enabled: true, running: true, daemonRunning: true, mode: .steward, webEnabled: true), true, false),
            (MossStatus(enabled: true, running: false, daemonRunning: false, mode: .host, webEnabled: true), true, true),
            (MossStatus(enabled: true, running: true, daemonRunning: true, mode: .host, webEnabled: false), true, true),
            (MossStatus(enabled: true, running: true, daemonRunning: true, mode: .host, webEnabled: true), true, false),
        ]

        for lang in [Lang.zh, Lang.en] {
            for (status, cliAvailable, expectReason) in cases {
                let reason = CommandRegistry.plainWebConsoleReason(
                    status: status,
                    cliAvailable: cliAvailable,
                    lang: lang
                )
                if expectReason {
                    #expect(reason != nil && !(reason?.isEmpty ?? true))
                    if let reason {
                        if lang == .zh {
                            #expect(reason.count <= 22, "Chinese reason too long (\(reason.count)): \(reason)")
                        } else {
                            #expect(reason.count <= 60, "English reason too long (\(reason.count)): \(reason)")
                        }
                        for word in banned {
                            #expect(
                                !reason.localizedCaseInsensitiveContains(word),
                                "Banned word '\(word)' found in '\(reason)'"
                            )
                        }
                    }
                } else {
                    #expect(reason == nil)
                }
            }
        }
    }
}
