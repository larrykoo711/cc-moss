import AppKit
import MossKit
import SwiftUI

/// One executable entry inside `CommandPaletteView`, pairing a pure `CommandDescriptor`
/// with its optional custom icon image (e.g. terminal app icon) and action closure.
struct PaletteEntry: Identifiable {
    let descriptor: CommandDescriptor
    var image: NSImage? = nil
    let perform: () -> Void

    var id: CommandID { descriptor.id }
}

/// Raycast / Ghostty-style searchable command palette overlay for `⌘K` (context actions)
/// and `⌘⇧P` (panel-wide global actions). Reuses `DropdownList`'s frosted surface geometry
/// and `ActionsMenu`'s row/disabled visual language.
struct CommandPaletteView: View {
    let mode: CommandPaletteMode
    let sessionTitle: String?
    let contextEntries: [PaletteEntry]
    let globalEntries: [PaletteEntry]
    let onClose: () -> Void

    @State private var query = ""
    @State private var highlightedID: CommandID?
    @FocusState private var searchFocused: Bool
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let rowHeight: CGFloat = 32
    private static let sectionHeaderHeight: CGFloat = 22
    private static let maxListHeight: CGFloat = 310

    static func width(for mode: CommandPaletteMode) -> CGFloat {
        switch mode {
        case .context: 320
        case .global: 340
        }
    }

    private struct Section: Identifiable {
        let id: String
        let title: String?
        let entries: [PaletteEntry]
    }

    private var trimmedQuery: String {
        query.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var sections: [Section] {
        let isContext: Bool
        if case .context = mode, !contextEntries.isEmpty {
            isContext = true
        } else {
            isContext = false
        }

        if trimmedQuery.isEmpty {
            if isContext {
                return [Section(id: "session", title: CommandGroup.session.title(), entries: contextEntries)]
            }
            return CommandGroup.allCases.compactMap { group in
                let items = globalEntries.filter { $0.descriptor.group == group }
                guard !items.isEmpty else { return nil }
                return Section(id: group.rawValue, title: group.title(), entries: items)
            }
        }

        let contextByID = Dictionary(uniqueKeysWithValues: contextEntries.map { ($0.id, $0) })
        let globalByID = Dictionary(uniqueKeysWithValues: globalEntries.map { ($0.id, $0) })

        if isContext {
            let contextHits = CommandRegistry.search(trimmedQuery, in: contextEntries.map(\.descriptor))
                .compactMap { contextByID[$0.id] }
            let hasContextEndArchive = contextHits.contains { $0.id == .sessionAction(.endAndArchive) }
            let globalHits = CommandRegistry.search(trimmedQuery, in: globalEntries.map(\.descriptor))
                .compactMap { globalByID[$0.id] }
                .filter { !(hasContextEndArchive && $0.id == .endAndArchive) }

            var out: [Section] = []
            if !contextHits.isEmpty {
                out.append(Section(id: "context-hits", title: CommandGroup.session.title(), entries: contextHits))
            }
            if !globalHits.isEmpty {
                out.append(Section(id: "more-hits", title: L.t("More Actions", "更多动作"), entries: globalHits))
            }
            return out
        }

        let globalHits = CommandRegistry.search(trimmedQuery, in: globalEntries.map(\.descriptor))
            .compactMap { globalByID[$0.id] }
        guard !globalHits.isEmpty else { return [] }
        return [Section(id: "search-hits", title: nil, entries: globalHits)]
    }

    private var flatEntries: [PaletteEntry] {
        sections.flatMap(\.entries)
    }

    private var placeholder: String {
        if case .context = mode, let sessionTitle, !sessionTitle.isEmpty {
            return L.t("Actions for “\(sessionTitle)”…", "操作「\(sessionTitle)」…")
        }
        return L.t("Search actions…", "搜索操作…")
    }

    private var listHeight: CGFloat {
        let current = sections
        guard !current.isEmpty else { return 112 }
        var total: CGFloat = 12
        for (idx, section) in current.enumerated() {
            if section.title != nil {
                total += Self.sectionHeaderHeight + (idx > 0 ? 4 : 0)
            }
            total += CGFloat(section.entries.count) * (Self.rowHeight + 2)
        }
        return min(total, Self.maxListHeight)
    }

    var body: some View {
        let currentSections = sections
        let currentFlat = currentSections.flatMap(\.entries)

        VStack(spacing: 0) {
            searchHeader(entries: currentFlat)
            Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)
            if currentFlat.isEmpty {
                emptyState
                    .frame(height: 112)
            } else {
                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 2) {
                            ForEach(Array(currentSections.enumerated()), id: \.element.id) { idx, section in
                                if let title = section.title {
                                    Text(title)
                                        .font(.system(size: Theme.FontSize.caption, weight: .semibold))
                                        .foregroundStyle(Theme.caption)
                                        .padding(.horizontal, 10)
                                        .padding(.top, idx == 0 ? 4 : 8)
                                        .padding(.bottom, 2)
                                }
                                ForEach(section.entries) { entry in
                                    row(entry)
                                        .id(entry.id)
                                }
                            }
                        }
                        .padding(.horizontal, 6)
                        .padding(.vertical, 6)
                    }
                    .scrollIndicators(.automatic)
                    .frame(height: listHeight)
                    .onChange(of: highlightedID) { _, id in
                        guard let id else { return }
                        if reduceMotion {
                            proxy.scrollTo(id)
                        } else {
                            withAnimation(.easeOut(duration: 0.1)) {
                                proxy.scrollTo(id)
                            }
                        }
                    }
                }
            }
        }
        .frame(width: Self.width(for: mode))
        .background {
            ZStack {
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .fill(Theme.raised(scheme))
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .fill(Theme.surface(scheme))
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(Theme.hairline(scheme), lineWidth: 1))
        .shadow(color: .black.opacity(0.18), radius: 14, y: 6)
        .focusEffectDisabled()
        .onAppear {
            searchFocused = true
            resetHighlight(in: currentFlat)
        }
        .onChange(of: mode) { _, _ in
            query = ""
            searchFocused = true
            resetHighlight(in: flatEntries)
        }
        .onChange(of: query) { _, _ in
            resetHighlight(in: flatEntries)
        }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L.t("Command Palette", "命令面板"))
    }

    private func searchHeader(entries: [PaletteEntry]) -> some View {
        HStack(spacing: 8) {
            Image(systemName: Icons.search)
                .font(.system(size: 13.5, weight: .medium))
                .foregroundStyle(.tertiary)
                .accessibilityHidden(true)
            TextField(placeholder, text: $query)
                .textFieldStyle(.plain)
                .font(.system(size: 14))
                .focused($searchFocused)
                .onSubmit {
                    guard !imeComposing() else { return }
                    runHighlighted(in: entries)
                }
                .onKeyPress(.downArrow) {
                    guard !imeComposing() else { return .ignored }
                    stepHighlight(1, in: entries)
                    return .handled
                }
                .onKeyPress(.upArrow) {
                    guard !imeComposing() else { return .ignored }
                    stepHighlight(-1, in: entries)
                    return .handled
                }
                .onKeyPress(.escape) {
                    guard !imeComposing() else { return .ignored }
                    if !query.isEmpty {
                        query = ""
                    } else {
                        onClose()
                    }
                    return .handled
                }
            if !query.isEmpty {
                Button {
                    query = ""
                    searchFocused = true
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 13))
                        .foregroundStyle(.tertiary)
                }
                .buttonStyle(PressStyle())
                .focusable(false)
                .accessibilityLabel(L.t("Clear search", "清除搜索"))
            } else {
                Text("Esc")
                    .font(.system(size: Theme.FontSize.badge, weight: .medium))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 6)
                    .frame(height: 20)
                    .background(
                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                            .fill(scheme == .dark ? Color.white.opacity(0.06) : Color.black.opacity(0.035))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                            .strokeBorder(Theme.hairline(scheme), lineWidth: 1)
                    )
                    .accessibilityHidden(true)
            }
        }
        .padding(.horizontal, 14)
        .frame(height: 44)
    }

    private var emptyState: some View {
        VStack(spacing: 4) {
            Text(L.t("No matching actions", "没有对得上的动作"))
                .font(.system(size: Theme.FontSize.body, weight: .medium))
                .foregroundStyle(.secondary)
            Text(L.t("Try another word, or press Esc to clear.", "换个关键词，或按 Esc 清除搜索。"))
                .font(.system(size: Theme.FontSize.caption))
                .foregroundStyle(Theme.caption)
                .multilineTextAlignment(.center)
                .padding(.horizontal, 16)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    @ViewBuilder
    private func row(_ entry: PaletteEntry) -> some View {
        let item = entry.descriptor
        let isHighlighted = !item.blocksInteraction && highlightedID == entry.id

        let content = HStack(spacing: 9) {
            Group {
                if let image = entry.image {
                    Image(nsImage: image)
                        .resizable()
                        .interpolation(.high)
                        .frame(width: 15, height: 15)
                } else {
                    Image(systemName: item.icon)
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(.secondary)
                }
            }
            .frame(width: 16, height: 16)
            .opacity(item.disabled ? 0.4 : 1)
            .accessibilityHidden(true)

            HStack(spacing: 6) {
                Text(item.title)
                    .font(.system(size: 13))
                    .foregroundStyle(item.disabled ? AnyShapeStyle(.tertiary) : AnyShapeStyle(.primary))
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                if let subtitle = item.subtitle, !subtitle.isEmpty {
                    Text(subtitle)
                        .font(.system(size: Theme.FontSize.caption))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
            }

            Spacer(minLength: 8)

            if !item.shortcut.isEmpty {
                KeyCap(text: item.shortcut)
                    .opacity(item.disabled ? 0.45 : 1)
            }
        }
        .padding(.horizontal, 10)
        .frame(height: Self.rowHeight)
        .background(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .fill(isHighlighted ? Theme.selection(scheme) : .clear)
        )
        .contentShape(Rectangle())

        if item.blocksInteraction {
            let blockedRow = content
                .opacity(0.62)
                .onHover { inside in
                    if inside && highlightedID == entry.id { highlightedID = nil }
                }
                .accessibilityElement(children: .combine)
                .accessibilityLabel(L.t("\(item.title), unavailable", "\(item.title)，不可用"))
            if let help = item.help, !help.isEmpty {
                blockedRow.tip(help)
            } else {
                blockedRow
            }
        } else {
            let button = Button {
                onClose()
                entry.perform()
            } label: {
                content
            }
            .buttonStyle(RowPressStyle())
            .focusable(false)
            .onHover { inside in
                if inside { highlightedID = entry.id }
            }
            .accessibilityLabel(item.subtitle.map { "\(item.title), \($0)" } ?? item.title)

            if let help = item.help, !help.isEmpty {
                button.tip(help)
            } else {
                button
            }
        }
    }

    private func resetHighlight(in entries: [PaletteEntry]) {
        let descriptors = entries.map(\.descriptor)
        if let idx = CommandRegistry.firstInteractiveIndex(in: descriptors) {
            highlightedID = entries[idx].id
        } else {
            highlightedID = nil
        }
    }

    private func stepHighlight(_ step: Int, in entries: [PaletteEntry]) {
        let descriptors = entries.map(\.descriptor)
        let currentIndex = highlightedID.flatMap { id in entries.firstIndex { $0.id == id } }
        if let next = CommandRegistry.nextInteractiveIndex(from: currentIndex, step: step, in: descriptors) {
            highlightedID = entries[next].id
        } else {
            highlightedID = nil
        }
    }

    private func runHighlighted(in entries: [PaletteEntry]) {
        let target: PaletteEntry? = if let id = highlightedID,
                                       let entry = entries.first(where: { $0.id == id }),
                                       !entry.descriptor.blocksInteraction {
            entry
        } else if let idx = CommandRegistry.firstInteractiveIndex(in: entries.map(\.descriptor)) {
            entries[idx]
        } else {
            nil
        }
        guard let target else { return }
        onClose()
        target.perform()
    }
}
