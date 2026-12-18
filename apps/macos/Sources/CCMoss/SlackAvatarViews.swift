import AppKit
import ImageIO
import MossKit
import Observation
import SwiftUI

/// Main-actor observable avatar image cache that moves all disk `stat` and image
/// decoding onto detached background tasks so SwiftUI view bodies never block the main thread.
@MainActor @Observable
final class SlackAvatarCache {
    static let shared = SlackAvatarCache()

    private struct Entry {
        let image: NSImage
        let mtime: TimeInterval
    }

    private enum LoadResult: Sendable {
        case unchanged
        case loaded(CGImage, TimeInterval)
        case missing
    }

    private var entries: [String: Entry] = [:]
    @ObservationIgnored private var lastCheckedAt: [String: TimeInterval] = [:]
    @ObservationIgnored private var inflight: Set<String> = []
    @ObservationIgnored private let maxEntries = 256
    @ObservationIgnored private let maxBytes: UInt64 = 5 * 1024 * 1024
    @ObservationIgnored private let recheckInterval: TimeInterval = 5

    private init() {}

    /// Pure in-memory lookup safe to call from `View.body` with zero disk I/O.
    func cachedImage(for rawPath: String?) -> NSImage? {
        guard let path = normalizedPath(rawPath) else { return nil }
        return entries[path]?.image
    }

    /// Triggers an asynchronous background `stat` + file read if the path has not
    /// been checked recently, updating `@Observable` state once decoded.
    func loadIfNeeded(for rawPath: String?) {
        guard let path = normalizedPath(rawPath) else { return }
        let now = ProcessInfo.processInfo.systemUptime
        if let checked = lastCheckedAt[path], now - checked < recheckInterval, entries[path] != nil {
            return
        }
        guard !inflight.contains(path) else { return }
        inflight.insert(path)
        let knownMtime = entries[path]?.mtime
        let byteLimit = maxBytes

        Task.detached(priority: .utility) {
            let outcome = Self.readFromDisk(path: path, knownMtime: knownMtime, maxBytes: byteLimit)
            await MainActor.run {
                self.finishLoad(path: path, outcome: outcome)
            }
        }
    }

    private func finishLoad(path: String, outcome: LoadResult) {
        inflight.remove(path)
        lastCheckedAt[path] = ProcessInfo.processInfo.systemUptime
        switch outcome {
        case .unchanged:
            break
        case .missing:
            entries.removeValue(forKey: path)
        case .loaded(let cgImage, let mtime):
            guard cgImage.width > 0, cgImage.height > 0 else {
                entries.removeValue(forKey: path)
                return
            }
            let image = NSImage(
                cgImage: cgImage,
                size: NSSize(width: cgImage.width, height: cgImage.height)
            )
            if entries.count >= maxEntries {
                entries.removeAll(keepingCapacity: true)
                lastCheckedAt.removeAll(keepingCapacity: true)
            }
            entries[path] = Entry(image: image, mtime: mtime)
        }
    }

    private func normalizedPath(_ rawPath: String?) -> String? {
        guard let rawPath else { return nil }
        let path = rawPath.trimmingCharacters(in: .whitespacesAndNewlines)
        return path.isEmpty ? nil : path
    }

    private nonisolated static func readFromDisk(
        path: String,
        knownMtime: TimeInterval?,
        maxBytes: UInt64
    ) -> LoadResult {
        guard let attrs = try? FileManager.default.attributesOfItem(atPath: path),
              let type = attrs[.type] as? FileAttributeType,
              type == .typeRegular
        else {
            return .missing
        }
        if let size = (attrs[.size] as? NSNumber)?.uint64Value, size == 0 || size > maxBytes {
            return .missing
        }
        let mtime = (attrs[.modificationDate] as? Date)?.timeIntervalSinceReferenceDate ?? 0
        if let knownMtime, knownMtime == mtime {
            return .unchanged
        }
        guard let data = try? Data(contentsOf: URL(fileURLWithPath: path), options: .mappedIfSafe),
              !data.isEmpty,
              let source = CGImageSourceCreateWithData(data as CFData, nil),
              let cgImage = CGImageSourceCreateImageAtIndex(source, 0, nil),
              cgImage.width > 0,
              cgImage.height > 0
        else {
            return .missing
        }
        return .loaded(cgImage, mtime)
    }
}

/// Circular Slack avatar with cached image loading, crisp hairline border,
/// deterministic tinted monogram fallback, and an optional Slack corner badge.
struct SlackAvatarImage: View {
    let path: String?
    let name: String
    var size: CGFloat = 24
    var showSlackBadge: Bool = false

    @Environment(\.colorScheme) private var scheme

    init(path: String?, name: String, size: CGFloat = 24, showSlackBadge: Bool = false) {
        self.path = path
        self.name = name
        self.size = size
        self.showSlackBadge = showSlackBadge
    }

    private static let palette: [(Color, Color)] = [
        (Color(red: 0.36, green: 0.56, blue: 0.96), Color(red: 0.22, green: 0.42, blue: 0.85)), // blue
        (Color(red: 0.48, green: 0.42, blue: 0.94), Color(red: 0.35, green: 0.29, blue: 0.80)), // indigo
        (Color(red: 0.22, green: 0.68, blue: 0.66), Color(red: 0.12, green: 0.54, blue: 0.54)), // teal
        (Color(red: 0.26, green: 0.68, blue: 0.44), Color(red: 0.16, green: 0.54, blue: 0.32)), // emerald
        (Color(red: 0.90, green: 0.54, blue: 0.26), Color(red: 0.78, green: 0.40, blue: 0.14)), // amber-orange
        (Color(red: 0.90, green: 0.40, blue: 0.36), Color(red: 0.76, green: 0.26, blue: 0.24)), // coral
        (Color(red: 0.66, green: 0.38, blue: 0.84), Color(red: 0.52, green: 0.24, blue: 0.70)), // purple
        (Color(red: 0.84, green: 0.38, blue: 0.58), Color(red: 0.70, green: 0.24, blue: 0.44)), // rose
    ]

    private var monogram: String {
        let trimmed = name
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .drop { $0 == "@" || $0 == "#" || $0.isWhitespace }
        guard let first = trimmed.first else { return "S" }
        return String(first).uppercased()
    }

    private var gradientColors: [Color] {
        let seed = name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        var hash: UInt64 = 5381
        for byte in seed.utf8 {
            hash = ((hash &<< 5) &+ hash) &+ UInt64(byte)
        }
        let pair = Self.palette[Int(hash % UInt64(Self.palette.count))]
        return [pair.0, pair.1]
    }

    var body: some View {
        let cached = SlackAvatarCache.shared.cachedImage(for: path)
        let badgeSize = max(12, round(size * 0.44))

        ZStack(alignment: .bottomTrailing) {
            Group {
                if let cached {
                    Image(nsImage: cached)
                        .resizable()
                        .aspectRatio(contentMode: .fill)
                } else {
                    ZStack {
                        Circle()
                            .fill(LinearGradient(colors: gradientColors, startPoint: .top, endPoint: .bottom))
                        Text(monogram)
                            .font(.system(size: max(8.5, size * 0.44), weight: .semibold, design: .rounded))
                            .foregroundStyle(.white)
                    }
                }
            }
            .frame(width: size, height: size)
            .clipShape(Circle())
            .overlay(
                Circle()
                    .strokeBorder(Color.primary.opacity(scheme == .dark ? 0.16 : 0.10), lineWidth: 0.75)
            )

            if showSlackBadge {
                ZStack {
                    Circle()
                        .fill(
                            LinearGradient(
                                colors: [
                                    Color(red: 0x6B / 255.0, green: 0x2A / 255.0, blue: 0x75 / 255.0),
                                    Color(red: 0x4A / 255.0, green: 0x15 / 255.0, blue: 0x4B / 255.0),
                                ],
                                startPoint: .top,
                                endPoint: .bottom
                            )
                        )
                    BrandGlyphMark(glyph: .slack, size: badgeSize * 0.60)
                        .foregroundStyle(.white)
                }
                .frame(width: badgeSize, height: badgeSize)
                .overlay(
                    Circle()
                        .strokeBorder(Theme.surface(scheme), lineWidth: 1.5)
                )
                .offset(x: 2, y: 2)
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
        .task(id: path) {
            SlackAvatarCache.shared.loadIfNeeded(for: path)
        }
    }
}

/// Compact rounded identity pill showing circular avatar + friendly display name
/// (+ optional muted `@handle`) with a hover tooltip revealing full identity details.
struct SlackMemberChip: View {
    let name: String
    var username: String? = nil
    var userId: String? = nil
    var avatarPath: String? = nil
    var avatarSize: CGFloat = 18
    var showHandle: Bool = false
    var muted: Bool = false

    @Environment(\.colorScheme) private var scheme

    private var cleanHandle: String? {
        guard let raw = username?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else {
            return nil
        }
        let stripped = raw.hasPrefix("@") ? String(raw.dropFirst()) : raw
        return stripped.isEmpty ? nil : stripped
    }

    private var shouldShowHandle: Bool {
        guard showHandle, let handle = cleanHandle else { return false }
        return handle.caseInsensitiveCompare(name) != .orderedSame
    }

    private var tooltipText: String {
        var parts: [String] = []
        let cleanName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if !cleanName.isEmpty { parts.append(cleanName) }
        if let handle = cleanHandle, handle.caseInsensitiveCompare(cleanName) != .orderedSame {
            parts.append("@\(handle)")
        }
        if let uid = userId?.trimmingCharacters(in: .whitespacesAndNewlines), !uid.isEmpty, uid != cleanName {
            parts.append(uid)
        }
        return parts.joined(separator: " · ")
    }

    var body: some View {
        HStack(spacing: 6) {
            if muted && avatarPath == nil && userId == nil {
                Image(systemName: "person.crop.circle")
                    .font(.system(size: avatarSize * 0.72, weight: .medium))
                    .foregroundStyle(.tertiary)
            } else {
                SlackAvatarImage(path: avatarPath, name: name, size: avatarSize)
            }
            Text(name)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(muted ? AnyShapeStyle(.tertiary) : AnyShapeStyle(.primary))
                .lineLimit(1)
                .truncationMode(.tail)
            if shouldShowHandle, let handle = cleanHandle {
                Text("@\(handle)")
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
        }
        .padding(.leading, 5)
        .padding(.trailing, 9)
        .padding(.vertical, 3.5)
        .background(
            Capsule()
                .fill(scheme == .dark ? Color.white.opacity(0.065) : Color.black.opacity(0.045))
        )
        .overlay(
            Capsule()
                .strokeBorder(Color.primary.opacity(scheme == .dark ? 0.09 : 0.07), lineWidth: 0.5)
        )
        .frame(maxWidth: 220, alignment: .trailing)
        .tip(tooltipText)
    }
}

/// One resolved member entry for `SlackAvatarStack`.
struct SlackAvatarStackItem: Identifiable, Equatable {
    let id: String
    let name: String
    let username: String?
    let avatarPath: String?
}

/// Apple-style overlapping circular avatar stack for multi-member allowlists.
struct SlackAvatarStack: View {
    let items: [SlackAvatarStackItem]
    var avatarSize: CGFloat = 22
    var maxVisible: Int = 4

    @Environment(\.colorScheme) private var scheme

    private var ringColor: Color {
        scheme == .dark
            ? Color(red: 0.145, green: 0.145, blue: 0.16)
            : Color(red: 0.96, green: 0.96, blue: 0.97)
    }

    private var tooltipText: String {
        items.map(\.name).joined(separator: ", ")
    }

    var body: some View {
        let visible = Array(items.prefix(maxVisible))
        let overflow = max(0, items.count - visible.count)

        HStack(spacing: 6) {
            HStack(spacing: -7) {
                ForEach(Array(visible.enumerated()), id: \.element.id) { idx, item in
                    SlackAvatarImage(path: item.avatarPath, name: item.name, size: avatarSize)
                        .padding(1.5)
                        .background(Circle().fill(ringColor))
                        .zIndex(Double(visible.count - idx))
                }
                if overflow > 0 {
                    Text("+\(overflow)")
                        .font(.system(size: Theme.FontSize.badge, weight: .semibold))
                        .monospacedDigit()
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 6)
                        .frame(minWidth: avatarSize, minHeight: avatarSize)
                        .background(
                            Capsule()
                                .fill(scheme == .dark ? Color.white.opacity(0.11) : Color.black.opacity(0.07))
                        )
                        .overlay(
                            Capsule()
                                .strokeBorder(ringColor, lineWidth: 1.5)
                        )
                        .zIndex(0)
                }
            }
            Text(L.t("\(items.count) members", "\(items.count) 人"))
                .font(.system(size: Theme.FontSize.caption, weight: .medium))
                .foregroundStyle(.secondary)
                .monospacedDigit()
                .lineLimit(1)
                .fixedSize()
        }
        .tip(tooltipText)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(tooltipText)
    }
}

/// Compact rounded pill for a resolved Slack channel (`#name` + public/private symbol).
struct SlackChannelChip: View {
    let channelId: String
    let name: String?
    var isPrivate: Bool = false

    @Environment(\.colorScheme) private var scheme

    private var displayName: String {
        if let name, !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return name
        }
        return channelId
    }

    private var tooltipText: String {
        if let name, !name.isEmpty, name != channelId {
            return "#\(name) · \(channelId)"
        }
        return channelId
    }

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: isPrivate ? "lock.fill" : "number")
                .font(.system(size: 9.5, weight: .semibold))
                .foregroundStyle(.secondary)
            Text(displayName)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(.primary)
                .lineLimit(1)
                .truncationMode(.tail)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(
            Capsule()
                .fill(scheme == .dark ? Color.white.opacity(0.065) : Color.black.opacity(0.045))
        )
        .overlay(
            Capsule()
                .strokeBorder(Color.primary.opacity(scheme == .dark ? 0.09 : 0.07), lineWidth: 0.5)
        )
        .frame(maxWidth: 185, alignment: .trailing)
        .tip(tooltipText)
    }
}

// MARK: - Searchable Member Picker Popover

/// Native macOS searchable popover for picking a Slack Owner (single-select)
/// or Allowed Members (multi-select), with refresh and collapsible manual ID entry.
struct SlackMemberPickerPopover: View {
    enum Mode {
        case single(selectedId: String?, onSelect: (String?) -> Void)
        case multiple(selectedIds: [String], onChange: ([String]) -> Void)
    }

    let title: String
    let members: [SlackDirectoryMember]
    let mode: Mode
    var isRefreshing: Bool = false
    var onRefresh: () -> Void
    var onDismiss: () -> Void

    @State private var query = ""
    @State private var draftSelected: [String]
    @State private var dirty = false
    @State private var committed = false
    @State private var showManual = false
    @State private var manualInput = ""
    @State private var manualError: String?
    @State private var hoveredId: String?
    @FocusState private var searchFocused: Bool
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(
        title: String,
        members: [SlackDirectoryMember],
        mode: Mode,
        isRefreshing: Bool = false,
        onRefresh: @escaping () -> Void,
        onDismiss: @escaping () -> Void
    ) {
        self.title = title
        self.members = members
        self.mode = mode
        self.isRefreshing = isRefreshing
        self.onRefresh = onRefresh
        self.onDismiss = onDismiss
        switch mode {
        case .single(let selectedId, _):
            _draftSelected = State(initialValue: selectedId.flatMap { $0.isEmpty ? nil : [$0] } ?? [])
        case .multiple(let selectedIds, _):
            _draftSelected = State(initialValue: selectedIds)
        }
    }

    private var isMulti: Bool {
        if case .multiple = mode { return true }
        return false
    }

    private var selectedSet: Set<String> { Set(draftSelected) }

    /// Combines cached workspace members with synthetic entries for any selected IDs
    /// not yet present in the local directory, excluding bots unless selected or matched by ID.
    private var displayedMembers: [SlackDirectoryMember] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let knownIds = Set(members.map(\.userId))
        let synthetic: [SlackDirectoryMember] = draftSelected
            .filter { !knownIds.contains($0) }
            .map { SlackDirectoryMember(userId: $0, displayName: $0) }

        let all = synthetic + members.filter { member in
            if !member.isBot { return true }
            if selectedSet.contains(member.userId) { return true }
            return !q.isEmpty && member.userId.lowercased() == q
        }

        let filtered: [SlackDirectoryMember]
        if q.isEmpty {
            filtered = all
        } else {
            filtered = all.filter { m in
                m.displayName.lowercased().contains(q)
                    || (m.handle?.lowercased().contains(q) ?? false)
                    || m.userId.lowercased().contains(q)
            }
        }

        return filtered.sorted { lhs, rhs in
            let lSel = selectedSet.contains(lhs.userId)
            let rSel = selectedSet.contains(rhs.userId)
            if lSel != rSel { return lSel }
            if lhs.isOwner != rhs.isOwner { return lhs.isOwner }
            return lhs.displayName.localizedCaseInsensitiveCompare(rhs.displayName) == .orderedAscending
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            searchBar
            Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)
            memberList
            Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)
            manualSection
            Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)
            footer
        }
        .frame(width: 324)
        .background(Theme.surface(scheme))
        .tooltipLayer()
        .onAppear {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) {
                searchFocused = true
            }
        }
        .onDisappear {
            if isMulti, dirty, !committed, case .multiple(_, let onChange) = mode {
                onChange(draftSelected)
            }
        }
    }

    private var header: some View {
        HStack(spacing: 8) {
            Text(title)
                .font(.system(size: 13, weight: .semibold))
            if !members.isEmpty {
                let humanCount = members.filter { !$0.isBot }.count
                Text("\(humanCount)")
                    .font(.system(size: Theme.FontSize.badge, weight: .medium))
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 1.5)
                    .background(Capsule().fill(Color.primary.opacity(0.07)))
            }
            Spacer()
            Button {
                onRefresh()
            } label: {
                Group {
                    if isRefreshing {
                        ProgressView().controlSize(.mini)
                    } else {
                        Image(systemName: Icons.refresh)
                            .font(.system(size: 11.5, weight: .medium))
                    }
                }
                .foregroundStyle(.secondary)
                .frame(width: 24, height: 24)
                .background(RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous).fill(Color.primary.opacity(0.05)))
                .contentShape(Rectangle())
            }
            .buttonStyle(PressStyle())
            .focusable(false)
            .disabled(isRefreshing)
            .tip(L.t("Refresh workspace directory from Slack", "从 Slack 刷新工作区成员列表"))
        }
        .padding(.horizontal, 12)
        .padding(.top, 11)
        .padding(.bottom, 8)
    }

    private var searchBar: some View {
        HStack(spacing: 7) {
            Image(systemName: Icons.search)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(searchFocused ? .primary : .secondary)
            TextField(L.t("Search name, @handle, or ID…", "搜索姓名、@用户名或 ID…"), text: $query)
                .textFieldStyle(.plain)
                .font(.system(size: 12.5))
                .focused($searchFocused)
            if !query.isEmpty {
                Button { query = "" } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 12))
                        .foregroundStyle(.tertiary)
                }
                .buttonStyle(PressStyle())
            }
        }
        .padding(.horizontal, 9)
        .frame(height: 28)
        .background(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .fill(Color.primary.opacity(scheme == .dark ? 0.08 : 0.055))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(searchFocused ? Theme.brand.opacity(0.6) : Theme.hairline(scheme), lineWidth: searchFocused ? 1.2 : 0.75)
        )
        .padding(.horizontal, 12)
        .padding(.bottom, 10)
    }

    private var memberList: some View {
        let rows = displayedMembers
        return Group {
            if rows.isEmpty {
                VStack(spacing: 8) {
                    Image(systemName: members.isEmpty ? "person.2" : "magnifyingglass")
                        .font(.system(size: 18))
                        .foregroundStyle(.tertiary)
                    Text(members.isEmpty
                         ? L.t("No workspace members cached yet", "还没有缓存的工作区成员")
                         : L.t("No matching members", "没有匹配的成员"))
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                    if members.isEmpty {
                        SoftButton(title: L.t("Refresh from Slack", "从 Slack 拉取"), icon: Icons.refresh) {
                            onRefresh()
                        }
                        .disabled(isRefreshing)
                    }
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 28)
            } else {
                ScrollView {
                    LazyVStack(spacing: 2) {
                        ForEach(rows) { member in
                            memberRow(member)
                        }
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 6)
                }
                .frame(maxHeight: 240)
            }
        }
    }

    private func memberRow(_ member: SlackDirectoryMember) -> some View {
        let selected = selectedSet.contains(member.userId)
        let hovered = hoveredId == member.userId

        return Button {
            selectMember(member.userId)
        } label: {
            HStack(spacing: 10) {
                SlackAvatarImage(path: member.avatarPath, name: member.displayName, size: 26)
                VStack(alignment: .leading, spacing: 1.5) {
                    HStack(spacing: 5) {
                        Text(member.displayName)
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(.primary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        if member.isOwner {
                            roleBadge("Owner", accent: Theme.brand)
                        }
                        if member.isBot {
                            roleBadge("Bot", accent: .secondary)
                        }
                    }
                    HStack(spacing: 4) {
                        if let handle = member.handle {
                            Text("@\(handle)")
                                .lineLimit(1)
                                .truncationMode(.tail)
                        }
                        if member.handle != nil {
                            Text("·").opacity(0.5)
                        }
                        Text(member.userId)
                            .font(.system(size: Theme.FontSize.caption, design: .monospaced))
                            .opacity(0.8)
                    }
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(.secondary)
                }
                Spacer(minLength: 8)
                if isMulti {
                    Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                        .font(.system(size: 15, weight: selected ? .semibold : .regular))
                        .foregroundStyle(selected ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(.tertiary))
                } else if selected {
                    Image(systemName: "checkmark")
                        .font(.system(size: 12, weight: .bold))
                        .foregroundStyle(Theme.brand)
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(
                RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous)
                    .fill(selected
                          ? Theme.brand.opacity(scheme == .dark ? 0.14 : 0.08)
                          : (hovered ? Color.primary.opacity(0.05) : .clear))
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(RowPressStyle())
        .delayedHover { inside in
            hoveredId = inside ? member.userId : (hoveredId == member.userId ? nil : hoveredId)
        }
    }

    private func roleBadge(_ text: String, accent: Color) -> some View {
        Text(text)
            .font(.system(size: Theme.FontSize.caption, weight: .semibold))
            .foregroundStyle(accent)
            .padding(.horizontal, 6)
            .padding(.vertical, 1)
            .background(Capsule().fill(accent.opacity(scheme == .dark ? 0.18 : 0.12)))
            .fixedSize()
    }

    private var manualSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                if reduceMotion {
                    showManual.toggle()
                    manualError = nil
                } else {
                    withAnimation(.easeOut(duration: 0.15)) {
                        showManual.toggle()
                        manualError = nil
                    }
                }
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 9.5, weight: .semibold))
                        .rotationEffect(.degrees(showManual ? 90 : 0))
                    Text(L.t("Manual member ID", "手动输入成员 ID"))
                        .font(.system(size: Theme.FontSize.caption, weight: .medium))
                    Spacer()
                }
                .foregroundStyle(.secondary)
                .contentShape(Rectangle())
            }
            .buttonStyle(RowPressStyle())

            if showManual {
                HStack(spacing: 6) {
                    FilledField(
                        placeholder: "U0123456789",
                        text: $manualInput,
                        monospaced: true,
                        tint: manualError != nil ? Theme.amber : nil,
                        onSubmit: applyManualId
                    )
                    SoftButton(
                        title: isMulti ? L.t("Add", "添加") : L.t("Use", "使用"),
                        icon: isMulti ? "plus" : "checkmark",
                        prominent: true
                    ) {
                        applyManualId()
                    }
                }
                if let manualError {
                    Text(manualError)
                        .font(.system(size: Theme.FontSize.caption))
                        .foregroundStyle(Theme.amberText(scheme))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
    }

    private var footer: some View {
        HStack(spacing: 8) {
            if isMulti {
                Button {
                    draftSelected = []
                    dirty = true
                    commitMultipleAndDismiss()
                } label: {
                    Text(L.t("Owner only", "仅 Owner（清空）"))
                        .font(.system(size: Theme.FontSize.caption, weight: .medium))
                        .foregroundStyle(draftSelected.isEmpty ? AnyShapeStyle(.tertiary) : AnyShapeStyle(.secondary))
                }
                .buttonStyle(PressStyle())
                .disabled(draftSelected.isEmpty)
                Spacer()
                SoftButton(title: L.t("Done", "完成"), icon: "checkmark", prominent: true) {
                    commitMultipleAndDismiss()
                }
            } else {
                if !draftSelected.isEmpty {
                    Button {
                        if case .single(_, let onSelect) = mode {
                            onSelect(nil)
                        }
                        onDismiss()
                    } label: {
                        Text(L.t("Clear", "清除"))
                            .font(.system(size: Theme.FontSize.caption, weight: .medium))
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(PressStyle())
                }
                Spacer()
                SoftButton(title: L.t("Cancel", "取消"), icon: "xmark") {
                    onDismiss()
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
    }

    private func selectMember(_ userId: String) {
        switch mode {
        case .single(_, let onSelect):
            onSelect(userId)
            onDismiss()
        case .multiple:
            if let idx = draftSelected.firstIndex(of: userId) {
                draftSelected.remove(at: idx)
            } else {
                draftSelected.append(userId)
            }
            dirty = true
        }
    }

    private func applyManualId() {
        let trimmed = manualInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard SlackPolicyGuard.isValidUserId(trimmed) else {
            manualError = L.t(
                "Start with U or W (8–16 uppercase letters or digits).",
                "需以 U 或 W 开头，共 8–16 位大写字母或数字。"
            )
            return
        }
        manualError = nil
        switch mode {
        case .single(_, let onSelect):
            onSelect(trimmed)
            onDismiss()
        case .multiple:
            if !draftSelected.contains(trimmed) {
                draftSelected.append(trimmed)
                dirty = true
            }
            manualInput = ""
        }
    }

    private func commitMultipleAndDismiss() {
        if case .multiple(_, let onChange) = mode {
            committed = true
            onChange(draftSelected)
        }
        onDismiss()
    }
}

// MARK: - Searchable Channel Picker Popover

/// Native macOS searchable popover for picking Slack channels (multi-select allowlist
/// or single-select Home Channel / Alert Target), with refresh and manual ID fallback.
struct SlackChannelPickerPopover: View {
    enum Mode {
        case single(
            selectedId: String,
            emptyOptionTitle: String,
            emptyOptionSubtitle: String?,
            ownerAvatarPath: String?,
            ownerName: String?,
            allowDMIds: Bool,
            onSelect: (String) -> Void
        )
        case multiple(selectedIds: [String], onChange: ([String]) -> Void)
    }

    let title: String
    let channels: [SlackDirectoryChannel]
    let mode: Mode
    var isRefreshing: Bool = false
    var onRefresh: () -> Void
    var onDismiss: () -> Void

    @State private var query = ""
    @State private var draftSelected: [String]
    @State private var dirty = false
    @State private var committed = false
    @State private var showManual = false
    @State private var manualInput = ""
    @State private var manualError: String?
    @State private var hoveredId: String?
    @FocusState private var searchFocused: Bool
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(
        title: String,
        channels: [SlackDirectoryChannel],
        mode: Mode,
        isRefreshing: Bool = false,
        onRefresh: @escaping () -> Void,
        onDismiss: @escaping () -> Void
    ) {
        self.title = title
        self.channels = channels
        self.mode = mode
        self.isRefreshing = isRefreshing
        self.onRefresh = onRefresh
        self.onDismiss = onDismiss
        switch mode {
        case .single(let selectedId, _, _, _, _, _, _):
            _draftSelected = State(initialValue: selectedId.isEmpty ? [] : [selectedId])
        case .multiple(let selectedIds, _):
            _draftSelected = State(initialValue: selectedIds)
        }
    }

    private var isMulti: Bool {
        if case .multiple = mode { return true }
        return false
    }

    private var selectedSet: Set<String> { Set(draftSelected) }

    private var displayedChannels: [SlackDirectoryChannel] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
            .drop { $0 == "#" }
            .lowercased()
        let knownIds = Set(channels.map(\.channelId))
        let synthetic: [SlackDirectoryChannel] = draftSelected
            .filter { !knownIds.contains($0) }
            .map { SlackDirectoryChannel(channelId: $0, name: $0, isPrivate: $0.hasPrefix("G")) }

        let all = synthetic + channels
        let filtered: [SlackDirectoryChannel]
        if q.isEmpty {
            filtered = all
        } else {
            filtered = all.filter { ch in
                ch.name.lowercased().contains(q) || ch.channelId.lowercased().contains(q)
            }
        }
        return filtered.sorted { lhs, rhs in
            let lSel = selectedSet.contains(lhs.channelId)
            let rSel = selectedSet.contains(rhs.channelId)
            if lSel != rSel { return lSel }
            return lhs.name.localizedCaseInsensitiveCompare(rhs.name) == .orderedAscending
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            searchBar
            Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)
            channelList
            Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)
            manualSection
            Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)
            footer
        }
        .frame(width: 320)
        .background(Theme.surface(scheme))
        .tooltipLayer()
        .onAppear {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) {
                searchFocused = true
            }
        }
        .onDisappear {
            if isMulti, dirty, !committed, case .multiple(_, let onChange) = mode {
                onChange(draftSelected)
            }
        }
    }

    private var header: some View {
        HStack(spacing: 8) {
            Text(title)
                .font(.system(size: 13, weight: .semibold))
            if !channels.isEmpty {
                Text("\(channels.count)")
                    .font(.system(size: Theme.FontSize.badge, weight: .medium))
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 1.5)
                    .background(Capsule().fill(Color.primary.opacity(0.07)))
            }
            Spacer()
            Button {
                onRefresh()
            } label: {
                Group {
                    if isRefreshing {
                        ProgressView().controlSize(.mini)
                    } else {
                        Image(systemName: Icons.refresh)
                            .font(.system(size: 11.5, weight: .medium))
                    }
                }
                .foregroundStyle(.secondary)
                .frame(width: 24, height: 24)
                .background(RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous).fill(Color.primary.opacity(0.05)))
                .contentShape(Rectangle())
            }
            .buttonStyle(PressStyle())
            .focusable(false)
            .disabled(isRefreshing)
            .tip(L.t("Refresh channels from Slack", "从 Slack 刷新频道列表"))
        }
        .padding(.horizontal, 12)
        .padding(.top, 11)
        .padding(.bottom, 8)
    }

    private var searchBar: some View {
        HStack(spacing: 7) {
            Image(systemName: Icons.search)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(searchFocused ? .primary : .secondary)
            TextField(L.t("Search #channel or ID…", "搜索 #频道名或 ID…"), text: $query)
                .textFieldStyle(.plain)
                .font(.system(size: 12.5))
                .focused($searchFocused)
            if !query.isEmpty {
                Button { query = "" } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 12))
                        .foregroundStyle(.tertiary)
                }
                .buttonStyle(PressStyle())
            }
        }
        .padding(.horizontal, 9)
        .frame(height: 28)
        .background(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .fill(Color.primary.opacity(scheme == .dark ? 0.08 : 0.055))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(searchFocused ? Theme.brand.opacity(0.6) : Theme.hairline(scheme), lineWidth: searchFocused ? 1.2 : 0.75)
        )
        .padding(.horizontal, 12)
        .padding(.bottom, 10)
    }

    private var channelList: some View {
        let rows = displayedChannels
        return ScrollView {
            LazyVStack(spacing: 2) {
                if case let .single(selectedId, emptyTitle, emptySub, ownerAvatarPath, ownerName, _, onSelect) = mode,
                   query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    ownerDMRow(
                        title: emptyTitle,
                        subtitle: emptySub,
                        avatarPath: ownerAvatarPath,
                        ownerName: ownerName,
                        selected: selectedId.isEmpty
                    ) {
                        onSelect("")
                        onDismiss()
                    }
                    if !rows.isEmpty {
                        Rectangle()
                            .fill(Color.primary.opacity(0.06))
                            .frame(height: 1)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 4)
                    }
                }
                if rows.isEmpty {
                    VStack(spacing: 8) {
                        Image(systemName: channels.isEmpty ? "number.square" : "magnifyingglass")
                            .font(.system(size: 18))
                            .foregroundStyle(.tertiary)
                        Text(channels.isEmpty
                             ? L.t("No channels cached yet", "还没有缓存的频道")
                             : L.t("No matching channels", "没有匹配的频道"))
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                        if channels.isEmpty {
                            SoftButton(title: L.t("Refresh from Slack", "从 Slack 拉取"), icon: Icons.refresh) {
                                onRefresh()
                            }
                            .disabled(isRefreshing)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 22)
                } else {
                    ForEach(rows) { channel in
                        channelRow(channel)
                    }
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
        }
        .frame(maxHeight: 240)
    }

    private func ownerDMRow(
        title: String,
        subtitle: String?,
        avatarPath: String?,
        ownerName: String?,
        selected: Bool,
        action: @escaping () -> Void
    ) -> some View {
        let hovered = hoveredId == "__owner_dm__"
        return Button(action: action) {
            HStack(spacing: 10) {
                if let ownerName, !ownerName.isEmpty {
                    SlackAvatarImage(path: avatarPath, name: ownerName, size: 24)
                } else {
                    ZStack {
                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .fill(Color.primary.opacity(0.07))
                        Image(systemName: "bubble.left.fill")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(.secondary)
                    }
                    .frame(width: 24, height: 24)
                }
                VStack(alignment: .leading, spacing: 1) {
                    Text(title)
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                    if let subtitle, !subtitle.isEmpty {
                        Text(subtitle)
                            .font(.system(size: Theme.FontSize.caption))
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
                Spacer(minLength: 8)
                if selected {
                    Image(systemName: "checkmark")
                        .font(.system(size: 12, weight: .bold))
                        .foregroundStyle(Theme.brand)
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(
                RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous)
                    .fill(selected
                          ? Theme.brand.opacity(scheme == .dark ? 0.14 : 0.08)
                          : (hovered ? Color.primary.opacity(0.05) : .clear))
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(RowPressStyle())
        .delayedHover { inside in
            hoveredId = inside ? "__owner_dm__" : (hoveredId == "__owner_dm__" ? nil : hoveredId)
        }
    }

    private func channelRow(_ channel: SlackDirectoryChannel) -> some View {
        let selected = selectedSet.contains(channel.channelId)
        let hovered = hoveredId == channel.channelId

        return Button {
            selectChannel(channel.channelId)
        } label: {
            HStack(spacing: 10) {
                ZStack {
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .fill(Color.primary.opacity(scheme == .dark ? 0.08 : 0.055))
                    Image(systemName: channel.isPrivate ? "lock.fill" : "number")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(.secondary)
                }
                .frame(width: 24, height: 24)

                VStack(alignment: .leading, spacing: 1) {
                    Text(channel.name)
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    HStack(spacing: 4) {
                        Text(channel.isPrivate ? L.t("Private", "私密频道") : L.t("Public", "公开频道"))
                        Text("·").opacity(0.5)
                        Text(channel.channelId)
                            .font(.system(size: Theme.FontSize.caption, design: .monospaced))
                            .opacity(0.8)
                    }
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(.secondary)
                }

                Spacer(minLength: 8)
                if isMulti {
                    Image(systemName: selected ? "checkmark.circle.fill" : "circle")
                        .font(.system(size: 15, weight: selected ? .semibold : .regular))
                        .foregroundStyle(selected ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(.tertiary))
                } else if selected {
                    Image(systemName: "checkmark")
                        .font(.system(size: 12, weight: .bold))
                        .foregroundStyle(Theme.brand)
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(
                RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous)
                    .fill(selected
                          ? Theme.brand.opacity(scheme == .dark ? 0.14 : 0.08)
                          : (hovered ? Color.primary.opacity(0.05) : .clear))
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(RowPressStyle())
        .delayedHover { inside in
            hoveredId = inside ? channel.channelId : (hoveredId == channel.channelId ? nil : hoveredId)
        }
    }

    private var manualSection: some View {
        let placeholder: String = {
            if case .single(_, _, _, _, _, let allowDMIds, _) = mode, !allowDMIds {
                return "C0123456789 / G…"
            }
            return "C0123456789"
        }()

        return VStack(alignment: .leading, spacing: 6) {
            Button {
                if reduceMotion {
                    showManual.toggle()
                    manualError = nil
                } else {
                    withAnimation(.easeOut(duration: 0.15)) {
                        showManual.toggle()
                        manualError = nil
                    }
                }
            } label: {
                HStack(spacing: 5) {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 9.5, weight: .semibold))
                        .rotationEffect(.degrees(showManual ? 90 : 0))
                    Text(L.t("Manual channel ID", "手动输入频道 ID"))
                        .font(.system(size: Theme.FontSize.caption, weight: .medium))
                    Spacer()
                }
                .foregroundStyle(.secondary)
                .contentShape(Rectangle())
            }
            .buttonStyle(RowPressStyle())

            if showManual {
                HStack(spacing: 6) {
                    FilledField(
                        placeholder: placeholder,
                        text: $manualInput,
                        monospaced: true,
                        tint: manualError != nil ? Theme.amber : nil,
                        onSubmit: applyManualId
                    )
                    SoftButton(
                        title: isMulti ? L.t("Add", "添加") : L.t("Use", "使用"),
                        icon: isMulti ? "plus" : "checkmark",
                        prominent: true
                    ) {
                        applyManualId()
                    }
                }
                if let manualError {
                    Text(manualError)
                        .font(.system(size: Theme.FontSize.caption))
                        .foregroundStyle(Theme.amberText(scheme))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
    }

    private var footer: some View {
        HStack(spacing: 8) {
            if isMulti {
                Button {
                    draftSelected = []
                    dirty = true
                    commitMultipleAndDismiss()
                } label: {
                    Text(L.t("Clear all", "清空"))
                        .font(.system(size: Theme.FontSize.caption, weight: .medium))
                        .foregroundStyle(draftSelected.isEmpty ? AnyShapeStyle(.tertiary) : AnyShapeStyle(.secondary))
                }
                .buttonStyle(PressStyle())
                .disabled(draftSelected.isEmpty)
                Spacer()
                SoftButton(title: L.t("Done", "完成"), icon: "checkmark", prominent: true) {
                    commitMultipleAndDismiss()
                }
            } else {
                Spacer()
                SoftButton(title: L.t("Cancel", "取消"), icon: "xmark") {
                    onDismiss()
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
    }

    private func selectChannel(_ channelId: String) {
        switch mode {
        case .single(_, _, _, _, _, _, let onSelect):
            onSelect(channelId)
            onDismiss()
        case .multiple:
            if let idx = draftSelected.firstIndex(of: channelId) {
                draftSelected.remove(at: idx)
            } else {
                draftSelected.append(channelId)
            }
            dirty = true
        }
    }

    private func applyManualId() {
        let trimmed = manualInput.trimmingCharacters(in: .whitespacesAndNewlines)
        switch mode {
        case .single(_, _, _, _, _, let allowDMIds, let onSelect):
            let valid = allowDMIds
                ? SlackPolicyGuard.isValidChannelId(trimmed)
                : SlackPolicyGuard.isValidHomeChannelId(trimmed)
            guard valid else {
                manualError = allowDMIds
                    ? L.t("Start with C, D, or G (8–16 uppercase letters or digits).",
                          "需以 C、D 或 G 开头（8–16 位大写字母或数字）。")
                    : L.t("Start with C or G (8–16 uppercase letters or digits).",
                          "需以 C 或 G 开头（8–16 位大写字母或数字）。")
                return
            }
            manualError = nil
            onSelect(trimmed)
            onDismiss()
        case .multiple:
            guard SlackPolicyGuard.isValidChannelId(trimmed) else {
                manualError = L.t(
                    "Start with C, D, or G (8–16 uppercase letters or digits).",
                    "需以 C、D 或 G 开头（8–16 位大写字母或数字）。"
                )
                return
            }
            manualError = nil
            if !draftSelected.contains(trimmed) {
                draftSelected.append(trimmed)
                dirty = true
            }
            manualInput = ""
        }
    }

    private func commitMultipleAndDismiss() {
        if case .multiple(_, let onChange) = mode {
            committed = true
            onChange(draftSelected)
        }
        onDismiss()
    }
}

// MARK: - Structured Quiet Hours Picker Popover

/// Native macOS popover for configuring overnight quiet hours (`HH:MM-HH:MM`)
/// with quick presets and structured hour/minute pickers.
struct SlackQuietHoursPopover: View {
    let currentValue: String
    let onSave: (String) -> Void
    let onDismiss: () -> Void

    @State private var startHour: Int
    @State private var startMinute: Int
    @State private var endHour: Int
    @State private var endMinute: Int
    @Environment(\.colorScheme) private var scheme

    private static let defaultMinutes = [0, 15, 30, 45]

    init(currentValue: String, onSave: @escaping (String) -> Void, onDismiss: @escaping () -> Void) {
        self.currentValue = currentValue
        self.onSave = onSave
        self.onDismiss = onDismiss
        if let parsed = SlackPolicyGuard.parseQuietHours(currentValue) {
            _startHour = State(initialValue: parsed.startMinutes / 60)
            _startMinute = State(initialValue: parsed.startMinutes % 60)
            _endHour = State(initialValue: parsed.endMinutes / 60)
            _endMinute = State(initialValue: parsed.endMinutes % 60)
        } else {
            _startHour = State(initialValue: 23)
            _startMinute = State(initialValue: 0)
            _endHour = State(initialValue: 8)
            _endMinute = State(initialValue: 0)
        }
    }

    private var formattedRange: String {
        String(format: "%02d:%02d-%02d:%02d", startHour, startMinute, endHour, endMinute)
    }

    private var isSameTime: Bool {
        startHour == endHour && startMinute == endMinute
    }

    private func minuteOptions(including value: Int) -> [Int] {
        var set = Set(Self.defaultMinutes)
        set.insert(value)
        return set.sorted()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text(L.t("Quiet hours", "夜间安静时段"))
                    .font(.system(size: 13, weight: .semibold))
                Spacer()
                Text(currentValue.isEmpty ? L.t("Off", "未开启") : Self.displayString(for: currentValue))
                    .font(.system(size: Theme.FontSize.caption, weight: .medium))
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }

            // Quick presets
            HStack(spacing: 6) {
                presetButton(label: "23:00 – 08:00", raw: "23:00-08:00")
                presetButton(label: "22:00 – 07:00", raw: "22:00-07:00")
                presetButton(label: L.t("Off", "关闭"), raw: "")
            }

            Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)

            // Structured start / end pickers
            VStack(spacing: 8) {
                timePickerRow(
                    label: L.t("From", "开始"),
                    hour: $startHour,
                    minute: $startMinute
                )
                timePickerRow(
                    label: L.t("Until", "结束"),
                    hour: $endHour,
                    minute: $endMinute
                )
            }

            if isSameTime {
                Text(L.t("Start and end times must be different.", "开始与结束时间不能相同。"))
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(Theme.amberText(scheme))
            }

            Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)

            HStack(spacing: 8) {
                if !currentValue.isEmpty {
                    Button {
                        onSave("")
                        onDismiss()
                    } label: {
                        Text(L.t("Turn Off", "关闭"))
                            .font(.system(size: Theme.FontSize.caption, weight: .medium))
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(PressStyle())
                }
                Spacer()
                SoftButton(title: L.t("Cancel", "取消"), icon: "xmark") {
                    onDismiss()
                }
                SoftButton(title: L.t("Save", "保存"), icon: "checkmark", prominent: true) {
                    onSave(formattedRange)
                    onDismiss()
                }
                .disabled(isSameTime)
            }
        }
        .padding(12)
        .frame(width: 288)
        .background(Theme.surface(scheme))
    }

    private func presetButton(label: String, raw: String) -> some View {
        let active = currentValue == raw
        return Button {
            onSave(raw)
            onDismiss()
        } label: {
            Text(label)
                .font(.system(size: Theme.FontSize.caption, weight: .medium))
                .monospacedDigit()
                .foregroundStyle(active ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(.primary))
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .frame(maxWidth: .infinity)
                .background(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(active
                              ? Theme.brand.opacity(scheme == .dark ? 0.18 : 0.10)
                              : Color.primary.opacity(scheme == .dark ? 0.07 : 0.045))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .strokeBorder(active ? Theme.brand.opacity(0.45) : Theme.hairline(scheme), lineWidth: 0.75)
                )
                .contentShape(Rectangle())
        }
        .buttonStyle(PressStyle())
        .focusable(false)
    }

    private func timePickerRow(label: String, hour: Binding<Int>, minute: Binding<Int>) -> some View {
        HStack(spacing: 8) {
            Text(label)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(.secondary)
                .frame(width: 44, alignment: .leading)
            Spacer()
            HStack(spacing: 4) {
                Picker("", selection: hour) {
                    ForEach(0..<24, id: \.self) { h in
                        Text(String(format: "%02d", h)).tag(h)
                    }
                }
                .labelsHidden()
                .pickerStyle(.menu)
                .frame(width: 62)

                Text(":")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(.secondary)

                Picker("", selection: minute) {
                    ForEach(minuteOptions(including: minute.wrappedValue), id: \.self) { m in
                        Text(String(format: "%02d", m)).tag(m)
                    }
                }
                .labelsHidden()
                .pickerStyle(.menu)
                .frame(width: 62)
            }
        }
    }

    /// Formats `23:00-08:00` as `23:00 – 08:00` for clean display.
    static func displayString(for raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let parsed = SlackPolicyGuard.parseQuietHours(trimmed) else { return trimmed }
        return String(
            format: "%02d:%02d – %02d:%02d",
            parsed.startMinutes / 60,
            parsed.startMinutes % 60,
            parsed.endMinutes / 60,
            parsed.endMinutes % 60
        )
    }
}
