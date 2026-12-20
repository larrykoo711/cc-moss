import MossKit
import SwiftUI

/// Compact, single-row P2P Mesh status strip anchored above the Sessions action bar.
/// Rendered only when `mesh/runtime-status.json` reports at least one peer; single-Mac
/// setups never mount this view (zero height, zero clutter).
struct MeshStatusStrip: View {
    let summary: MeshSummary
    let webAvailability: WebConsoleAvailability
    let onOpen: () -> Void

    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var interactive: Bool { webAvailability.enabled }

    private var dotColor: Color {
        switch summary.tone {
        case .ok: .green
        case .warn: Theme.amber
        case .neutral: Color.secondary.opacity(0.6)
        }
    }

    private var labelColor: Color {
        switch summary.tone {
        case .warn:
            return Theme.amberText(scheme)
        case .ok, .neutral:
            return interactive && hovering ? .primary : .secondary
        }
    }

    private var rowFill: Color {
        switch summary.tone {
        case .warn:
            if interactive && hovering {
                return Theme.amber.opacity(scheme == .dark ? 0.20 : 0.14)
            }
            return Theme.amber.opacity(scheme == .dark ? 0.13 : 0.09)
        case .ok, .neutral:
            if interactive && hovering {
                return Color.primary.opacity(scheme == .dark ? 0.095 : 0.068)
            }
            return Color.primary.opacity(scheme == .dark ? 0.045 : 0.032)
        }
    }

    private var rowBorder: Color {
        switch summary.tone {
        case .warn:
            return Theme.amber.opacity(scheme == .dark ? 0.28 : 0.24)
        case .ok, .neutral:
            return interactive && hovering ? Theme.hairline(scheme) : .clear
        }
    }

    private var tooltipText: String {
        if !interactive, let reason = webAvailability.reason, !reason.isEmpty {
            return "\(summary.tooltip)\n\(reason)"
        }
        return summary.tooltip
    }

    private var accessibilityText: String {
        if !interactive, let reason = webAvailability.reason, !reason.isEmpty {
            return L.t("\(summary.accessibilityLabel). \(reason)", "\(summary.accessibilityLabel)。\(reason)")
        }
        return summary.accessibilityLabel
    }

    var body: some View {
        Group {
            if interactive {
                Button(action: onOpen) {
                    rowContent
                }
                .buttonStyle(RowPressStyle())
                .focusable(false)
                .delayedHover { inside in
                    if reduceMotion {
                        hovering = inside
                    } else {
                        withAnimation(.easeOut(duration: 0.12)) { hovering = inside }
                    }
                }
            } else {
                rowContent
            }
        }
        .tip(tooltipText)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilityText)
        .accessibilityAddTraits(interactive ? [.isButton] : [])
        .onChange(of: interactive) { _, isInteractive in
            if !isInteractive { hovering = false }
        }
    }

    private var rowContent: some View {
        HStack(spacing: 7) {
            Circle()
                .fill(dotColor)
                .frame(width: 6.5, height: 6.5)
                .accessibilityHidden(true)

            Text(summary.label)
                .font(.system(size: Theme.FontSize.caption, weight: .medium))
                .monospacedDigit()
                .foregroundStyle(labelColor)
                .lineLimit(1)
                .truncationMode(.tail)

            Spacer(minLength: 8)

            if interactive {
                Image(systemName: "arrow.up.right")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(
                        summary.tone == .warn
                            ? AnyShapeStyle(Theme.amberText(scheme).opacity(hovering ? 1 : 0.78))
                            : AnyShapeStyle(hovering ? .secondary : .tertiary)
                    )
                    .offset(x: !reduceMotion && hovering ? 1 : 0, y: !reduceMotion && hovering ? -1 : 0)
                    .accessibilityHidden(true)
            }
        }
        .padding(.horizontal, 10)
        .frame(height: 28)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous)
                .fill(rowFill)
        )
        .overlay(
            RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous)
                .strokeBorder(rowBorder, lineWidth: 0.75)
        )
        .contentShape(RoundedRectangle(cornerRadius: Theme.Radius.md, style: .continuous))
    }
}
