import Foundation
import Testing
@testable import MossKit

@Suite struct MessageTests {
    let list = sessions([
        sessionJSON(id: "A", name: "job-a", status: "running", busy: false),
        sessionJSON(id: "B", name: "job-b", status: "running", busy: true),
        sessionJSON(id: "C", name: "old", status: "closed"),
        sessionJSON(id: "D", name: "far", status: "running", tmux: false),
    ])

    @Test func textIsOneArgumentAfterDoubleDash() {
        #expect(Message.arguments(target: "job-a", text: "line one\nline 'two'") == ["send", "job-a", "--", "line one\nline 'two'"])
    }

    @Test func onlyRunningSessionsInTmux() {
        #expect(Message.allowed(list[0]) && Message.allowed(list[1]))
        #expect(!Message.allowed(list[2]))
        #expect(!Message.allowed(list[3]))
    }

    @Test func needsYouSessionInTmuxAllowsMessage() {
        let needs = sessions([
            sessionJSON(id: "P", name: "perm", status: "running", busy: true, tmux: true, attention: "permission"),
            sessionJSON(id: "I", name: "inp", status: "running", busy: false, tmux: true, attention: "input"),
            sessionJSON(id: "O", name: "out", status: "running", busy: true, tmux: false, attention: "permission"),
        ])
        #expect(needs[0].state == .needsYou && Message.allowed(needs[0]))
        #expect(needs[1].state == .needsYou && Message.allowed(needs[1]))
        #expect(needs[2].state == .needsYou && !Message.allowed(needs[2]))
    }

    @Test func renameIsClaudesOwnCommand() {
        #expect(Message.renameText("  login-page ") == "/rename login-page")
    }

    @Test func renameChecks() {
        #expect(Message.checkRename("", of: list[0], among: list) == .empty)
        #expect(Message.checkRename("job-a", of: list[0], among: list) == .unchanged)
        #expect(Message.checkRename("job-b", of: list[0], among: list) == .taken("job-b"))
        #expect(Message.checkRename("old", of: list[0], among: list) == .ok, "a closed session's name is free")
        #expect(Message.checkRename("a\u{3}b", of: list[0], among: list) == .badCharacters)
        #expect(Message.checkRename("new-name", of: list[0], among: list) == .ok)
    }

    @Test func suggestsTheFolderFirst() {
        let list = sessions([sessionJSON(id: "A", name: nil, cwd: "/Users/demo/code/acme-web")])
        #expect(Message.renameSuggestions(for: list[0], among: list).first == "acme-web")
    }

    @Test func takenSuggestionsGetANumber() {
        let list = sessions([
            sessionJSON(id: "A", name: nil, cwd: "/Users/demo/code/acme-web"),
            sessionJSON(id: "B", name: "acme-web", cwd: "/Users/demo/code/acme-web"),
        ])
        #expect(Message.renameSuggestions(for: list[0], among: list).first == "acme-web-2")
    }

    @Test func wordsFromTheLastPrompt() {
        let list = sessions([sessionJSON(id: "A", name: nil, cwd: "/Users/demo/code/acme-web",
                                         lastPrompt: "Fix the login form validation please")])
        #expect(Message.renameSuggestions(for: list[0], among: list).contains("fix-login-form"))
    }

    @Test func neverTheCurrentNameNorTwice() {
        let list = sessions([sessionJSON(id: "A", name: "acme-web", cwd: "/Users/demo/code/acme-web",
                                         lastPrompt: "acme web")])
        let s = Message.renameSuggestions(for: list[0], among: list)
        #expect(!s.contains("acme-web"))
        #expect(Set(s).count == s.count)
        #expect(s.count <= 3)
        #expect(s.allSatisfy { Message.checkRename($0, of: list[0], among: list) == .ok })
    }
}
