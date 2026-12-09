import Foundation
import Testing
@testable import MossKit

@Suite struct InstallPlanTests {
    private let legacyJson = """
    {"schema":1,"parts":[
      {"part":"app","state":"ready"},
      {"part":"hooks","state":"changes","summary":"add 5 hooks"},
      {"part":"tmux","state":"ready"},
      {"part":"starship","state":"skipped","summary":"not installed"},
      {"part":"shell","state":"ready"},
      {"part":"aliases","state":"skipped"}
    ]}
    """

    @Test func decodesAndOrdersWhatTheWelcomeShows() throws {
        let plan = try InstallPlan.decode(Data(legacyJson.utf8))
        #expect(plan.visible.map(\.part) == ["hooks", "tmux", "starship", "shell"])
        #expect(plan.visible.first?.summary == "add 5 hooks")
        #expect(!plan.isReady)
        #expect(plan.agents == nil)
        #expect(plan.missingTools == nil)
        #expect(!plan.hasClaude)
        #expect(!plan.hasAgy)
        #expect(!plan.hasAnyAgent)
        #expect(!plan.missingTmux)
        #expect(plan.preferredAgent == .claude)
    }

    @Test func readyWhenNothingChanges() throws {
        let ready = legacyJson.replacingOccurrences(of: "\"changes\"", with: "\"ready\"")
        #expect(try InstallPlan.decode(Data(ready.utf8)).isReady)
    }

    @Test func newerSchemaIsRefused() {
        #expect(throws: SnapshotError.newerSchema(2)) {
            _ = try InstallPlan.decode(Data(#"{"schema":2,"parts":[]}"#.utf8))
        }
    }

    @Test func decodesAgentsAndMissingTools() throws {
        let json = """
        {
          "schema": 1,
          "parts": [
            {"part": "hooks", "state": "ready"},
            {"part": "tmux", "state": "changes", "summary": "tmux not found"},
            {"part": "starship", "state": "ready"},
            {"part": "shell", "state": "ready"}
          ],
          "agents": [
            {"id": "claude", "installed": false, "path": null},
            {"id": "agy", "installed": true, "path": "/opt/homebrew/bin/agy"}
          ],
          "missing_tools": ["tmux"]
        }
        """
        let plan = try InstallPlan.decode(Data(json.utf8))
        #expect(plan.agents?.count == 2)
        #expect(!plan.hasClaude)
        #expect(plan.hasAgy)
        #expect(plan.hasAnyAgent)
        #expect(plan.missingTmux)
        #expect(plan.preferredAgent == .agy)
    }

    @Test func detectsWhenNoAgentsAreInstalled() throws {
        let json = """
        {
          "schema": 1,
          "parts": [
            {"part": "hooks", "state": "ready"},
            {"part": "tmux", "state": "ready"},
            {"part": "starship", "state": "ready"},
            {"part": "shell", "state": "ready"}
          ],
          "agents": [
            {"id": "claude", "installed": false},
            {"id": "agy", "installed": false}
          ],
          "missing_tools": []
        }
        """
        let plan = try InstallPlan.decode(Data(json.utf8))
        #expect(plan.isReady)
        #expect(!plan.hasClaude)
        #expect(!plan.hasAgy)
        #expect(!plan.hasAnyAgent)
        #expect(!plan.missingTmux)
        #expect(plan.preferredAgent == .claude)
    }
}
