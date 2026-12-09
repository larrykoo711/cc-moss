import Foundation
import Testing
@testable import MossKit

@Suite struct MossUsageTests {
    let usage = MossUsage.parse(usageScreen)

    @Test func readsTheLimits() throws {
        let limits = try #require(usage).limits
        #expect(limits.map(\.label) == ["Current session", "Current week (all models)", "Current week (Sonnet)"])
        #expect(limits.map(\.percent) == [13, 52, 0])
        #expect(limits.map(\.resets) == ["1:49pm", "Oct 23 at 12:59am", "Oct 23 at 1am"], "the time zone is dropped")
    }

    @Test func limitLabelsAndLevels() throws {
        let limits = try #require(usage).limits
        #expect(limits[0].title(.zh) == "本次会话（5 小时）")
        #expect(limits[1].title(.zh) == "本周（全部模型）")
        #expect(limits[2].title(.zh) == "本周（Sonnet）")
        #expect(limits[1].title(.en) == "This week (all models)")
        #expect(MossUsage.Limit(label: "Something else", percent: 1).title(.zh) == "Something else")
        #expect(limits.map(\.level) == [.calm, .warm, .calm])
        #expect(MossUsage.Limit(label: "x", percent: 80).level == .hot)
        #expect(MossUsage.Limit(label: "x", percent: 79).level == .warm)
    }

    @Test func readsTheSession() throws {
        let s = try #require(usage?.session)
        #expect(s.cost == "$1.2400")
        #expect(s.wallDuration == "41m 5s" && s.apiDuration == "3m 12s")
        #expect(s.added == 120 && s.removed == 8)
        #expect(s.input == "18.2k" && s.output == "4.1k")
        #expect(!s.isEmpty)
    }

    @Test func readsTheNewerSessionShape() throws {
        let text = """
        ────────────────────────────────────────────────────────────────────────────────────────────────────
          Settings  Status   Config   Usage   Stats

          Session

          Total cost:            $0.4100
          Total duration (API):  21s
          Total duration (wall): 50s
          Total code changes:    4 lines added, 0 lines removed
          Usage by model:
              claude-haiku-9-9:  1.2k input, 353 output, 0 cache read, 0 cache write ($0.0003)
               claude-opus-9-9:  514 input, 877 output, 246.8k cache read, 22.7k cache write ($0.4097)
          Prompt cache (main):   4 requests · 89% of input tokens from cache · no misses · warm (1h TTL,
          last activity 28s ago)


          Plugin skill-listing footprint
          What each plugin's skill descriptions add to the system prompt.

          example-plugin              1 skill · ~30 tok/turn

          Current session
          ███████                                            14% used
          Resets 1:49pm (Europe/Berlin)
        """
        let u = try #require(MossUsage.parse(text))
        let s = try #require(u.session)
        #expect(s.cost == "$0.4100" && s.added == 4 && s.removed == 0)
        #expect(s.input == nil && s.output == nil)
        #expect(s.models == [
            MossUsage.ModelUsage(model: "claude-haiku-9-9", input: "1.2k", output: "353", cost: "$0.0003"),
            MossUsage.ModelUsage(model: "claude-opus-9-9", input: "514", output: "877", cost: "$0.4097"),
        ])
        #expect(s.cache == "4 requests · 89% of input tokens from cache · no misses · warm (1h TTL, last activity 28s ago)")
        #expect(s.cacheHit == 89)
        #expect(s.cacheDetail == "4 requests · no misses · warm (1h TTL, last activity 28s ago)")
        #expect(!s.isEmpty)
        #expect(u.limits.map(\.percent) == [14], "the footprint section is skipped")
    }

    @Test func anIdleSessionIsEmpty() throws {
        let text = """
          Session
          Total cost:            $0.0000
          Total duration (API):  0s
          Total duration (wall): 2s
          Total code changes:    0 lines added, 0 lines removed
          Usage:                 0 input, 0 output, 0 cache read, 0 cache write
        """
        #expect(try #require(MossUsage.parse(text)?.session).isEmpty)
    }

    @Test func readsTheInsights() throws {
        let u = try #require(usage)
        #expect(u.insights.map(\.percent) == [98, 85, 16, 7])
        #expect(u.insights[0].headline == "came from subagent-heavy sessions")
        #expect(u.insights[0].hint.hasPrefix("Each subagent runs its own requests."))
        #expect(u.insights[0].hint.hasSuffix("simpler subagents."))
        #expect(u.insightsPeriod?.hasPrefix("Last 24h") == true)
    }

    @Test func knownHeadlinesAreTranslated() throws {
        let u = try #require(usage)
        #expect(u.insights[0].title(.zh) == "来自大量用子代理的会话")
        #expect(u.insights[1].title(.zh) == "发生在上下文超过 150k 时")
        #expect(u.insights[2].title(.zh) == "发生在 4 个以上会话同时运行时")
        #expect(u.insights[3].title(.zh) == "came from something new", "unknown phrases stay as written")
        #expect(u.insights[0].title(.en) == "Came from subagent-heavy sessions")
    }

    @Test func readsTheTablesRanked() throws {
        let tables = try #require(usage).tables
        #expect(tables.map(\.title) == ["Skills", "Subagents", "MCP servers"])
        #expect(tables[0].rows.map(\.name) == ["/deploy", "/review"])
        #expect(tables[1].rows.first == MossUsage.Share(name: "general-purpose", percent: 38))
        #expect(tables[2].title(.zh) == "MCP 服务")
    }

    @Test func readsTheLoops() throws {
        let loop = try #require(usage?.loops.first)
        #expect(loop.name == "nightly report check (once a day, rea…")
        #expect(loop.every == "at 10:17" && loop.runs == "1" && loop.tokens == "206.7k" && loop.lastRun == "1h ago")
    }

    @Test func everySectionIsOptional() throws {
        let only = """
          Current session
          ████████████████████████████████████████           83% used
          Resets 5pm
        """
        let u = try #require(MossUsage.parse(only))
        #expect(u.limits.count == 1 && u.limits[0].level == .hot)
        #expect(u.session == nil && u.insights.isEmpty && u.tables.isEmpty && u.loops.isEmpty && u.plan == nil)
    }

    @Test func aThirdPartyOneLinerIsNotAScreen() {
        #expect(MossUsage.parse("/usage is only available for subscription plans.") == nil)
        #expect(MossUsage.parse("That command printed nothing.") == nil)
        #expect(MossUsage.parse("") == nil)
    }

    @Test func thePlanIsReadWhenShown() throws {
        #expect(MossUsage.parse("Opus 5.5 · Claude Max\n" + usageScreen)?.plan == "Claude Max")
        #expect(try #require(usage).plan == nil)
    }

    @Test func theRawViewDropsTheFrame() {
        let raw = MossScreenText.withoutChrome(statusScreen)
        #expect(raw.hasPrefix("Version:"), "the shared margin goes too")
        #expect(!raw.contains("Settings  Status") && !raw.contains("Esc to cancel") && !raw.contains("────"))
        #expect(MossScreenText.withoutChrome("That command printed nothing.") == "That command printed nothing.")
    }

    @Test func aStatusScreenIsNotUsage() {
        #expect(MossUsage.parse(statusScreen) == nil)
    }

    @Test func parsesAntigravityModelsAndQuotaScreen() throws {
        let agyScreen = """
        >
        ────────────────────────────────────────────────────────────────────────────────────────────────────
        └ Models & Quota

          Account: user@example.com

        GEMINI MODELS
          Models within this group: Gemini 4 Neon, Gemini 4 Carbon, Gemini 4 Hydrogen,

          Weekly Limit Remaining
            [█████████████████████████████████████████████░░░░░] 90.77%
            Refreshes in 6d 16h 6m

          Five Hour Limit Remaining
            [██████████████████████████████████████████████░░░░] 92.94%
            Refreshes in 2h 6m


        CLAUDE AND GPT MODELS
          Models within this group: Claude Opus 5.5, Claude Sonnet 5.5

          Weekly Limit Remaining
            [██████████████████████████████████████████████████] 100.00%
            Quota available

          Five Hour Limit Remaining
            [████████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░] 16.00%
            Refreshes in 1h 12m

          ↑/↓ Scroll · pgup/pgdown Page · ctrl+end Bottom · ctrl+home Top · esc Close
         ● \u{E0B0} ↑0 ↓0 \u{E0B0} 5h 93% · 7d 91% \u{E0B0} SBX \u{E0B0}
        """
        let u = try #require(MossUsage.parse(agyScreen))
        #expect(u.plan == "Antigravity")
        #expect(u.account == "user@example.com")
        #expect(u.groupModels["GEMINI MODELS"] == "Gemini 4 Neon, Gemini 4 Carbon, Gemini 4 Hydrogen")
        #expect(u.groupModels["CLAUDE AND GPT MODELS"] == "Claude Opus 5.5, Claude Sonnet 5.5")
        #expect(u.limits.count == 4)
        #expect(u.limits[0].group == "GEMINI MODELS")
        #expect(u.limits[0].remaining)
        #expect(u.limits[0].percent == 91)
        #expect(u.limits[0].percentText == "90.8")
        #expect(u.limits[0].resets == "6d 16h 6m")
        #expect(u.limits[0].level == .calm)
        #expect(u.limits[0].title(.zh) == "本周剩余配额")
        #expect(u.limits[1].title(.zh) == "5 小时剩余配额")
        #expect(u.limits[0].compactTitle(.zh) == "本周")
        #expect(u.limits[1].compactTitle(.zh) == "5 小时")
        #expect(u.limits[1].isShortWindow && !u.limits[0].isShortWindow)
        #expect(u.isRemainingMode)
        #expect(u.compactGroupModels("GEMINI MODELS") == "4 Neon · 4 Carbon · 4 Hydrogen")
        #expect(u.compactGroupModels("CLAUDE AND GPT MODELS") == "Opus 5.5 · Sonnet 5.5")
        #expect(MossUsage.Limit.groupShortTitle("GEMINI MODELS") == "Gemini")
        #expect(MossUsage.Limit.groupShortTitle("CLAUDE AND GPT MODELS") == "Claude & GPT")
        #expect(MossUsage.Limit(label: "Current session", percent: 13).compactTitle(.zh) == "5 小时")
        #expect(MossUsage.Limit(label: "Current week (all models)", percent: 52).compactTitle(.zh) == "本周 · 全部")
        #expect(MossUsage.Limit(label: "Current week (Sonnet)", percent: 0).compactTitle(.zh) == "本周 · Sonnet")
        #expect(u.limits[2].percent == 100 && u.limits[2].percentText == "100" && u.limits[2].resets == nil && u.limits[2].level == .calm)
        #expect(u.limits[3].percent == 16 && u.limits[3].level == .hot)
        #expect(MossUsage.Limit(label: "x", percent: 40, remaining: true).level == .warm)

        let raw = MossScreenText.withoutChrome(agyScreen)
        #expect(!raw.contains("esc Close") && !raw.contains("\u{E0B0}") && !raw.hasPrefix(">"))
    }

    @Test func agyFractionalPercentagesAlwaysUseDotDecimalSeparator() throws {
        let screen = """
        └ Models & Quota
        GEMINI MODELS
          Five Hour Limit Remaining
            [██████████████████████████████████████████████░░░░] 42.36%
            Refreshes in 1h 5m
          Weekly Limit Remaining
            [██████████████████████████████████████████████████] 99.98%
            Quota available
        """
        let u = try #require(MossUsage.parse(screen))
        #expect(u.limits.count == 2)
        #expect(u.limits[0].percentText == "42.4")
        #expect(u.limits[0].percentText?.contains(",") == false)
        #expect(u.limits[1].percentText == "100")
    }
}
