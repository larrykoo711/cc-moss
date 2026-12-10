import Foundation
import Testing
@testable import MossKit

@Suite struct SlackSetupWizardTests {
    @Test func draftRequiresBotTokenAppTokenAndOwnerId() {
        var draft = SlackSetupDraft()
        #expect(!draft.isBotTokenValid)
        #expect(!draft.isAppTokenValid)
        #expect(!draft.isOwnerIdValid)
        #expect(!draft.canSubmit)

        // Valid tokens without Owner ID still cannot submit (Owner is mandatory).
        let fakeBot = ["xoxb", "000000000000", "000000"].joined(separator: "-")
        let fakeApp = ["xapp", "0", "000000000000", "000000"].joined(separator: "-")
        draft.botToken = "  \(fakeBot)  "
        draft.appToken = "  \(fakeApp)  "
        #expect(draft.isBotTokenValid)
        #expect(draft.isAppTokenValid)
        #expect(!draft.isOwnerIdValid)
        #expect(!draft.canSubmit)
        #expect(draft.validationError(lang: .en)?.contains("Owner") == true)
        #expect(draft.validationError(lang: .zh)?.contains("Owner") == true)

        // Malformed Owner IDs rejected.
        for bad in ["@alice", "C0123456789", "u0123456789", "U123"] {
            draft.ownerUserId = bad
            #expect(!draft.isOwnerIdValid)
            #expect(!draft.canSubmit)
        }

        // Valid Owner ID unlocks submission.
        draft.ownerUserId = " U0123456789 "
        #expect(draft.isOwnerIdValid)
        #expect(draft.canSubmit)
        #expect(draft.trimmedBotToken == fakeBot)
        #expect(draft.trimmedAppToken == fakeApp)
        #expect(draft.trimmedOwnerUserId == "U0123456789")
        #expect(draft.validationError(lang: .en) == nil)
        #expect(draft.validationError(lang: .zh) == nil)

        // Clearing tokens wipes secrets while preserving Owner ID.
        draft.clearTokens()
        #expect(draft.botToken.isEmpty)
        #expect(draft.appToken.isEmpty)
        #expect(draft.trimmedOwnerUserId == "U0123456789")
        #expect(!draft.canSubmit)
    }

    @Test func verifyChecklistReachesReadyWithFullScopesAndWithNonBlockingWarning() {
        var checklist = SlackVerifyChecklist.initial()
        #expect(!checklist.isReady)
        #expect(!checklist.hasFailure)
        #expect(!checklist.canFinish)

        checklist.beginSavingCredentials()
        #expect(checklist.isRunning)
        #expect(!checklist.isReady)

        checklist.markCredentialsSaved(lang: .zh)
        #expect(checklist.credentialsSaved.isPassed)
        #expect(checklist.slackOnline.isRunning)
        #expect(!checklist.isReady)

        // Connected with fileScopesReady == true -> all 4 passed & Ready.
        let fullStatus = SlackStatus(
            connected: true,
            workspaceName: "demo-workspace",
            botUserId: "U0987654321",
            botName: "moss",
            ownerUserId: "U0123456789",
            ownerUsername: "alice",
            fileScopesReady: true
        )
        checklist.applyStatus(fullStatus, submittedOwnerId: "U0123456789", lang: .zh)
        #expect(checklist.isReady)
        #expect(checklist.canFinish)
        #expect(!checklist.hasFailure)
        #expect(checklist.slackOnline == .passed("demo-workspace · @moss"))
        #expect(checklist.ownerBound == .passed("@alice · U0123456789"))
        #expect(checklist.fileScopes == .passed("已就绪"))

        // Connected with fileScopesReady == false -> non-blocking warning, still Ready!
        var warnChecklist = SlackVerifyChecklist.initial()
        warnChecklist.markCredentialsSaved(lang: .en)
        let noFilesStatus = SlackStatus(
            connected: true,
            workspaceName: "demo-workspace",
            botName: "moss",
            ownerUserId: "U0123456789",
            fileScopesReady: false
        )
        warnChecklist.applyStatus(noFilesStatus, submittedOwnerId: "U0123456789", lang: .en)
        #expect(warnChecklist.isReady)
        #expect(warnChecklist.canFinish)
        #expect(!warnChecklist.hasFailure)
        #expect(warnChecklist.fileScopes.isWarning)
    }

    @Test func verifyChecklistHandlesFailuresAndRecovery() {
        var checklist = SlackVerifyChecklist.initial()
        checklist.beginSavingCredentials()
        checklist.markCredentialsFailed("Invalid token")
        #expect(checklist.hasFailure)
        #expect(!checklist.isReady)
        #expect(!checklist.canFinish)

        // Retry after saving succeeds, then hits locked Keychain.
        checklist.markCredentialsSaved(lang: .en)
        checklist.applyStatus(
            SlackStatus(connected: false, keychainLocked: true),
            submittedOwnerId: "U0123456789",
            lang: .en
        )
        #expect(checklist.hasFailure)
        #expect(checklist.slackOnline.isFailed)
        #expect(!checklist.isReady)

        // Connection failure recovers cleanly on retry.
        checklist.beginRecheckingConnection()
        #expect(!checklist.hasFailure)
        #expect(checklist.isRunning)

        checklist.applyStatus(
            SlackStatus(connected: true, workspaceName: "demo-ws", ownerUserId: "U0123456789", fileScopesReady: true),
            submittedOwnerId: "U0123456789",
            lang: .en
        )
        #expect(checklist.isReady)
        #expect(!checklist.hasFailure)
    }

    @Test func wizardStringsRespectDesignVoice() {
        let bannedWords = ["CLI", "TCC", "hook", "tmux", "daemon", "launchd", "PID", "config", "JSON", "plist"]
        let bannedSubstrings = ["!", "！", "我们", "请", "您"]
        var texts: [String] = []
        let fakeBot = ["xoxb", "000000000000", "000000"].joined(separator: "-")
        let fakeApp = ["xapp", "0", "000000000000", "000000"].joined(separator: "-")
        for lang in [Lang.zh, .en] {
            for step in SlackSetupStep.allCases {
                texts.append(step.title(lang: lang))
            }
            if let e = SlackSetupDraft().validationError(lang: lang) { texts.append(e) }
            if let e = SlackSetupDraft(botToken: fakeBot).validationError(lang: lang) { texts.append(e) }
            if let e = SlackSetupDraft(botToken: fakeBot, appToken: fakeApp).validationError(lang: lang) {
                texts.append(e)
            }
            let swapped = SlackSetupDraft(botToken: fakeApp, appToken: fakeBot, ownerUserId: "U0123456789")
            if let e = swapped.validationError(lang: lang) { texts.append(e) }
            if let h = swapped.botTokenFieldHint(lang: lang) { texts.append(h) }
            if let h = swapped.appTokenFieldHint(lang: lang) { texts.append(h) }
            let wrong = SlackSetupDraft(botToken: "signing-secret-xyz", appToken: "other-secret", ownerUserId: "bad")
            if let h = wrong.botTokenFieldHint(lang: lang) { texts.append(h) }
            if let h = wrong.appTokenFieldHint(lang: lang) { texts.append(h) }
            if let h = wrong.ownerFieldHint(lang: lang) { texts.append(h) }
            var c = SlackVerifyChecklist.initial()
            c.markCredentialsSaved(lang: lang)
            if let d = c.credentialsSaved.detailText { texts.append(d) }
            c.applyStatus(SlackStatus(connected: false, keychainLocked: true), submittedOwnerId: "U0123456789", lang: lang)
            if let d = c.slackOnline.detailText { texts.append(d) }
            c.applyStatus(SlackStatus(connected: false), submittedOwnerId: "U0123456789", lang: lang)
            if let d = c.slackOnline.detailText { texts.append(d) }
            c.applyStatus(SlackStatus(connected: true, workspaceName: "ws", ownerUserId: "U0123456789", fileScopesReady: false), submittedOwnerId: "U0123456789", lang: lang)
            if let d = c.fileScopes.detailText { texts.append(d) }
        }
        for text in texts {
            for word in bannedWords {
                let pattern = "\\b\(NSRegularExpression.escapedPattern(for: word))\\b"
                let matched = text.range(of: pattern, options: [.regularExpression, .caseInsensitive]) != nil
                #expect(!matched, "Banned word '\(word)' in '\(text)'")
            }
            for sub in bannedSubstrings {
                #expect(!text.contains(sub), "Banned substring '\(sub)' in '\(text)'")
            }
        }
    }

    @Test func detectsSwappedTokensAndRecoversInOneClick() {
        let fakeBot = ["xoxb", "000000000000", "000000"].joined(separator: "-")
        let fakeApp = ["xapp", "0", "000000000000", "000000"].joined(separator: "-")

        var draft = SlackSetupDraft(botToken: fakeApp, appToken: fakeBot, ownerUserId: "U0123456789")
        #expect(draft.isBotTokenActuallyAppToken)
        #expect(draft.isAppTokenActuallyBotToken)
        #expect(draft.areTokensSwapped)
        #expect(!draft.canSubmit)
        #expect(draft.botTokenFieldHint(lang: .zh)?.contains("App Token") == true)
        #expect(draft.appTokenFieldHint(lang: .zh)?.contains("Bot Token") == true)

        draft.swapTokens()
        #expect(!draft.areTokensSwapped)
        #expect(draft.isBotTokenValid)
        #expect(draft.isAppTokenValid)
        #expect(draft.canSubmit)
        #expect(draft.botTokenFieldHint(lang: .en) == nil)
        #expect(draft.appTokenFieldHint(lang: .en) == nil)
    }
}
