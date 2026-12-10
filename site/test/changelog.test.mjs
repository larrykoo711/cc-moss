// The Changelog page is hand-written for everyday users as major/minor milestones (X.Y.0),
// decoupled from patch-level engineering notes in CHANGELOG.md. These checks ensure every X.Y
// series has its milestone, dates stay consistent, both languages are complete, and internal
// engineering jargon never leaks into public C-end copy.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { anchorOf, changelogVersions, loadChangelog, milestoneOf, seriesOf } from "../lib/changelog.mjs";
import { VERSION } from "../lib/site.mjs";

const entries = loadChangelog();
const released = changelogVersions(readFileSync("../CHANGELOG.md", "utf8"));
const datedReleases = released.filter((r) => r.version !== "Unreleased");

const semver = (v) => v.split(".").map(Number);
const newer = (a, b) => {
  const [x, y] = [semver(a), semver(b)];
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] > y[i];
  return false;
};

/** Group dated CHANGELOG.md releases by X.Y series, tracking each series' date span. */
const seriesSpans = new Map();
for (const { version, date } of datedReleases) {
  const series = seriesOf(version);
  const span = seriesSpans.get(series) || { firstDate: date, lastDate: date };
  if (date < span.firstDate) span.firstDate = date;
  if (date > span.lastDate) span.lastDate = date;
  seriesSpans.set(series, span);
}

test("every X.Y series in CHANGELOG.md has an X.Y.0 milestone dated within that series' span", () => {
  for (const [series, { firstDate, lastDate }] of seriesSpans) {
    const milestone = `${series}.0`;
    const entry = entries.find((e) => e.version === milestone);
    assert.ok(entry, `site/src/changelog.json has no milestone entry for ${milestone}`);
    assert.ok(
      entry.date >= firstDate && entry.date <= lastDate,
      `${milestone}: date ${entry.date} must fall within ${series}.x span [${firstDate}, ${lastDate}]`,
    );
  }
});

test("only X.Y.0 milestones are listed, and at most one upcoming series may precede CHANGELOG.md", () => {
  for (const e of entries) {
    assert.match(e.version, /^\d+\.\d+\.0$/, `${e.version}: public changelog only lists X.Y.0 milestones`);
  }
  const ahead = entries.filter((e) => !seriesSpans.has(seriesOf(e.version)));
  assert.ok(ahead.length <= 1, `series not in CHANGELOG.md: ${ahead.map((e) => e.version).join(", ")}`);
  if (ahead.length) {
    assert.equal(ahead[0], entries[0], `${ahead[0].version} isn't in CHANGELOG.md and isn't the newest entry`);
    assert.ok(
      released.some((r) => r.version === "Unreleased"),
      `${ahead[0].version} is listed but CHANGELOG.md has no [Unreleased] section`,
    );
  }
});

test("the current Cargo.toml version's X.Y series has a milestone entry", () => {
  const expected = milestoneOf(VERSION);
  assert.ok(
    entries.some((e) => e.version === expected),
    `Cargo.toml says ${VERSION}; site/src/changelog.json needs milestone ${expected}`,
  );
});

test("newest first, one entry per milestone, dates never go back in time", () => {
  assert.equal(new Set(entries.map((e) => e.version)).size, entries.length);
  for (let i = 1; i < entries.length; i++) {
    assert.ok(newer(entries[i - 1].version, entries[i].version), `${entries[i - 1].version} before ${entries[i].version}`);
    assert.ok(entries[i - 1].date >= entries[i].date, `${entries[i - 1].version} is dated before ${entries[i].version}`);
  }
});

test("each entry has a date, a headline and 3 to 5 highlights, in Chinese and in English", () => {
  for (const e of entries) {
    assert.match(e.date, /^\d{4}-\d{2}-\d{2}$/, e.version);
    assert.match(anchorOf(e.version), /^v\d+-\d+-\d+$/, e.version);
    for (const lang of ["zh", "en"]) {
      assert.ok(e.headline[lang]?.trim(), `${e.version} headline.${lang}`);
      for (const h of e.highlights) assert.ok(h[lang]?.trim(), `${e.version} highlight.${lang}`);
    }
    assert.ok(e.highlights.length >= 3 && e.highlights.length <= 5, `${e.version}: ${e.highlights.length} highlights`);
  }
  // The home page's badge names the newest release.
  assert.ok(entries[0].short?.zh?.trim() && entries[0].short?.en?.trim(), "the newest entry needs a short line for the badge");
});

// C-end copy guard: prevent internal engineering jargon, signing/notarization details, or raw CLI
// flags from leaking into public milestone release notes.
const FORBIDDEN_TECH_TERMS = [
  { label: "Developer ID", pattern: /\bDeveloper ID\b/i },
  { label: "notariz*", pattern: /\bnotariz/i },
  { label: "公证", pattern: /公证/ },
  { label: "签名", pattern: /签名/ },
  { label: "kqueue", pattern: /\bkqueue\b/i },
  { label: "inotify", pattern: /\binotify\b/i },
  { label: "OSC 7501", pattern: /\bOSC\s*7501\b/i },
  { label: "Plane A/B", pattern: /\bPlane\s+[AB]\b/i },
  { label: "0-Token", pattern: /\b0-?Token\b/i },
  { label: "127.0.0.1", pattern: /127\.0\.0\.1/ },
  { label: "HostBackend", pattern: /\bHostBackend\b/i },
  { label: "TmuxBackend / RexBackend", pattern: /\b(?:Tmux|Rex)Backend\b/i },
  { label: "Step-Up", pattern: /\bStep-?Up\b/i },
  { label: "schema N", pattern: /\bschema\s*\d+\b/i },
  { label: "LaunchAgent", pattern: /\bLaunchAgent\b/i },
  { label: "TCC", pattern: /\bTCC\b/i },
  { label: "csreq", pattern: /\bcsreq\b/i },
  { label: "cdhash", pattern: /\bcdhash\b/i },
  { label: "Socket Mode", pattern: /\bSocket Mode\b/i },
  { label: "Block Kit", pattern: /\bBlock Kit\b/i },
  { label: "SQLite / FTS5", pattern: /\b(?:SQLite|FTS5)\b/i },
  { label: "daemon / 守护进程", pattern: /\bdaemon\b|守护进程/i },
  { label: "tmux", pattern: /\btmux\b/i },
  { label: "backtick CLI snippet", pattern: /`/ },
];

test("public changelog copy contains no internal engineering jargon or raw CLI snippets", () => {
  const leaks = [];
  for (const e of entries) {
    const fields = [
      ["short.zh", e.short?.zh],
      ["short.en", e.short?.en],
      ["headline.zh", e.headline?.zh],
      ["headline.en", e.headline?.en],
      ...e.highlights.flatMap((h, idx) => [
        [`highlights[${idx}].zh`, h.zh],
        [`highlights[${idx}].en`, h.en],
      ]),
    ];
    for (const [field, text] of fields) {
      if (!text) continue;
      for (const { label, pattern } of FORBIDDEN_TECH_TERMS) {
        if (pattern.test(text)) leaks.push(`${e.version} ${field} matched forbidden term "${label}": ${text}`);
      }
    }
  }
  assert.deepEqual(leaks, [], `C-end changelog copy leaked internal engineering terms:\n${leaks.join("\n")}`);
});
