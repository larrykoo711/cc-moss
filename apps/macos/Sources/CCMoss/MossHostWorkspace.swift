import AppKit
import Darwin
import ImageIO
import MossKit
import SwiftUI

/// Visual `moss-kube` Host Mode dashboard with a bottom-pinned full-width
/// terminal guide bar.
///
/// Uses a scrollable telemetry stack (Hero identity + icon KPIs & live session
/// gauge, 24-hour activity rhythm bar chart, and a 2×2 icon subsystem grid)
/// above a permanently docked Terminal tips row so the canvas feels balanced
/// across both compact (540pt) and tall (850pt+) panels.
struct MossHostWorkspace: View {
    @Bindable var model: AppModel
    let status: MossStatus
    let settings: () -> Void
    var onIntrinsicHeightChange: ((CGFloat) -> Void)? = nil
    @State private var heightBox = HostHeightBox()
    @Environment(\.colorScheme) private var scheme
    @Environment(\.closePanel) private var closePanel
    @Environment(\.hasPanelLayoutSpace) private var hasPanelLayoutSpace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private final class HostHeightBox {
        var topChrome: CGFloat = 51
        var bottomChrome: CGFloat = 85
        var bodyHeight: CGFloat = 0
    }

    private func publishIntrinsicHeight() {
        guard heightBox.bodyHeight > 0 else { return }
        let chrome = heightBox.topChrome + heightBox.bottomChrome
        model.reportMossHostMetrics(chromeHeight: chrome, bodyHeight: heightBox.bodyHeight)
        onIntrinsicHeightChange?(chrome + heightBox.bodyHeight)
    }

    private var card: MossHostCard {
        let counts = MossHostCard.sessionCounts(from: model.sessions)
        // Reference `interactionFreezeReason` so the Host card re-evaluates right when
        // the 5-second post-recovery settle cooldown expires.
        _ = model.interactionFreezeReason
        return MossHostCard.make(
            status: status,
            liveSessions: counts.live,
            busySessions: counts.working + counts.waiting,
            waitingSessions: counts.waiting,
            networkStatus: model.networkStatus
        )
    }

    var body: some View {
        let modelCard = card
        VStack(spacing: 0) {
            ScrollView {
                VStack(spacing: 12) {
                    if let reply = model.hostPendingReply {
                        HostMossReplyCard(model: model, reply: reply, inline: true)
                            .transition(reduceMotion ? .opacity : .opacity.combined(with: .move(edge: .top)))
                    } else if model.hostReplyBusy {
                        HStack(spacing: 8) {
                            ProgressView().controlSize(.small).scaleEffect(0.75)
                            Text(L.t("Moss is checking…", "Moss 正在分析处理…"))
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(.secondary)
                            Spacer(minLength: 0)
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 9)
                        .background(
                            RoundedRectangle(cornerRadius: 10, style: .continuous)
                                .fill(scheme == .dark ? Color.white.opacity(0.045) : Theme.raised(scheme))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 10, style: .continuous)
                                .strokeBorder(Theme.hairline(scheme), lineWidth: 1)
                        )
                        .transition(.opacity)
                    }
                    MossKubeHeroCard(card: modelCard, stateDir: model.stateDir)
                    if let rhythm = modelCard.rhythm {
                        MossRhythmChartCard(rhythm: rhythm)
                    }
                    MossSubsystemGrid(signals: modelCard.signals) { signal in
                        guard signal.id == "slack", signal.tone != .ok else { return }
                        SlackSetupWindow.show(model: model) {
                            Task { await model.refreshMossStatus() }
                        }
                    }
                }
                .padding(.horizontal, 16)
                .padding(.top, 14)
                .padding(.bottom, 14)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height in
                    heightBox.bodyHeight = height
                    publishIntrinsicHeight()
                }
            }
            .scrollIndicators(.automatic)
            .scrollBounceBehavior(.basedOnSize)
            .clipped()
            .frame(maxWidth: .infinity, maxHeight: .infinity)

            VStack(spacing: 0) {
                if let notice = model.notice {
                    Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)
                    HStack(spacing: 6) {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(Theme.brand)
                        Text(notice)
                            .font(.system(size: Theme.FontSize.caption, weight: .medium))
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 7)
                    .background(Theme.brand.opacity(scheme == .dark ? 0.10 : 0.06))
                    .transition(.opacity)
                }

                Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)
                MossTerminalGuideRow(
                    guide: modelCard.guide,
                    terminalName: model.terminals.current?.terminal.displayName ?? L.t("Terminal", "终端")
                ) {
                    performGuideAction(modelCard.guide.action)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
            }
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height in
                heightBox.bottomChrome = height
                publishIntrinsicHeight()
            }
        }
        .onGeometryChange(for: CGFloat.self) { proxy in
            hasPanelLayoutSpace ? proxy.frame(in: .named(PanelLayoutSpace.page)).minY : 51
        } action: { topOffset in
            if hasPanelLayoutSpace, topOffset >= 40, topOffset <= 260 {
                heightBox.topChrome = topOffset
                publishIntrinsicHeight()
            }
        }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: model.notice)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func performGuideAction(_ action: MossHostCard.GuideAction) {
        switch action {
        case .openTerminal:
            let onOpened: @MainActor (Bool) -> Void = { opened in
                if opened { closePanel() }
            }
            if model.canOpenMoss {
                model.openMoss(done: onOpened)
            } else {
                model.openMossWindow(done: onOpened)
            }
        case .openSettings:
            settings()
        }
    }
}

// MARK: - Block 1: Hero Identity & Core KPIs

private struct MossKubeHeroCard: View {
    let card: MossHostCard
    let stateDir: String?
    @Environment(\.colorScheme) private var scheme

    private var cardFill: Color {
        scheme == .dark ? Color.white.opacity(0.045) : Theme.raised(scheme)
    }

    private var cardBorder: Color {
        scheme == .dark ? Color.white.opacity(0.09) : Theme.hairline(scheme)
    }

    private var headerTint: Color {
        if card.networkBanner?.phase == .recovering {
            return Color.blue.opacity(scheme == .dark ? 0.10 : 0.05)
        }
        switch card.tone {
        case .warn: return Theme.amber.opacity(scheme == .dark ? 0.08 : 0.06)
        case .error: return Theme.red.opacity(scheme == .dark ? 0.09 : 0.06)
        default: return .clear
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            if let banner = card.networkBanner {
                Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)
                MossNetworkStatusStrip(banner: banner)
            }
            Rectangle().fill(Theme.hairline(scheme)).frame(height: 1)
            metricsStrip
        }
        .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(cardFill))
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(cardBorder, lineWidth: 1)
        )
        .shadow(color: .black.opacity(scheme == .dark ? 0.0 : 0.04), radius: 8, y: 2)
        .shadow(color: .black.opacity(scheme == .dark ? 0.0 : 0.02), radius: 1, y: 0.5)
        .accessibilityElement(children: .contain)
    }

    private var header: some View {
        HStack(alignment: .center, spacing: 12) {
            HostBotAvatar(path: card.botAvatarPath, stateDir: stateDir, tone: card.tone, breathing: card.breathing)
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .center, spacing: 6) {
                    Text(card.headline)
                        .font(.system(size: Theme.FontSize.title, weight: .semibold))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                    Text(card.title)
                        .font(.system(size: Theme.FontSize.caption, weight: .medium))
                        .foregroundStyle(MossModeTone.hostInk(scheme))
                        .lineLimit(1)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(
                            RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                                .fill(MossModeTone.hostFill(scheme))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                                .strokeBorder(MossModeTone.hostBorder(scheme), lineWidth: 0.5)
                        )
                }
                Text(card.detail)
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if let uptime = card.uptime {
                HStack(spacing: 4) {
                    Image(systemName: "clock")
                        .font(.system(size: 10, weight: .medium))
                    Text(uptime)
                        .font(.system(size: Theme.FontSize.caption, weight: .medium))
                        .monospacedDigit()
                }
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .padding(.horizontal, 8)
                .padding(.vertical, 3.5)
                .background(
                    Capsule().fill(Color.primary.opacity(scheme == .dark ? 0.07 : 0.045))
                )
                .fixedSize()
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 13)
        .background(headerTint)
    }

    private var metricsStrip: some View {
        HStack(alignment: .top, spacing: 0) {
            ForEach(Array(card.metrics.enumerated()), id: \.element.id) { idx, metric in
                if idx > 0 {
                    Rectangle()
                        .fill(Theme.hairline(scheme))
                        .frame(width: 1)
                        .padding(.vertical, 10)
                }
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 5) {
                        ZStack {
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .fill(metricIconFill(metric.tone))
                            Image(systemName: metric.icon)
                                .font(.system(size: 9.5, weight: .semibold))
                                .foregroundStyle(metricIconColor(metric.tone))
                        }
                        .frame(width: 18, height: 18)
                        .accessibilityHidden(true)
                        Text(metric.label)
                            .font(.system(size: Theme.FontSize.caption, weight: .medium))
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                    Text(metric.value)
                        .font(.system(size: 20, weight: .semibold))
                        .monospacedDigit()
                        .foregroundStyle(metricValueColor(metric.tone))
                        .lineLimit(1)
                        .padding(.top, 2)
                    if metric.id == "sessions" && card.sessionGauge.total > 0 {
                        SessionSegmentedBar(gauge: card.sessionGauge)
                            .padding(.top, 2)
                    }
                    Text(metric.detail)
                        .font(.system(size: Theme.FontSize.caption))
                        .foregroundStyle(Theme.caption)
                        .lineLimit(1)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private func metricIconColor(_ tone: MossHostCard.Tone) -> Color {
        switch tone {
        case .busy: Theme.brand
        case .warn: Theme.amberText(scheme)
        case .error: Theme.red
        case .ok, .off: .secondary
        }
    }

    private func metricIconFill(_ tone: MossHostCard.Tone) -> Color {
        switch tone {
        case .busy: Theme.brand.opacity(scheme == .dark ? 0.20 : 0.11)
        case .warn: Theme.amber.opacity(scheme == .dark ? 0.20 : 0.13)
        case .error: Theme.red.opacity(scheme == .dark ? 0.20 : 0.11)
        case .ok, .off: Color.primary.opacity(scheme == .dark ? 0.08 : 0.055)
        }
    }

    private func metricValueColor(_ tone: MossHostCard.Tone) -> Color {
        switch tone {
        case .warn: Theme.amberText(scheme)
        case .error: Theme.red
        case .busy: Theme.brand
        case .ok, .off: .primary
        }
    }
}

/// Subtle, HIG-native status row rendered inside `MossKubeHeroCard` (and reused in
/// `MossPage` for Steward mode) whenever the daemon is offline-hibernating or recovering.
struct MossNetworkStatusStrip: View {
    let banner: MossHostCard.NetworkBanner
    var rounded = false
    @Environment(\.colorScheme) private var scheme

    private var accentInk: Color {
        switch banner.phase {
        case .recovering:
            return scheme == .dark ? Color(red: 0.45, green: 0.72, blue: 1.0) : Color(red: 0.09, green: 0.38, blue: 0.78)
        case .offlineHibernating, .online:
            return Theme.amberText(scheme)
        }
    }

    private var stripFill: Color {
        switch banner.phase {
        case .recovering:
            return Color.blue.opacity(scheme == .dark ? 0.14 : 0.07)
        case .offlineHibernating, .online:
            return Theme.amber.opacity(scheme == .dark ? 0.14 : 0.09)
        }
    }

    private var stripBorder: Color {
        switch banner.phase {
        case .recovering:
            return Color.blue.opacity(scheme == .dark ? 0.28 : 0.20)
        case .offlineHibernating, .online:
            return Theme.amber.opacity(scheme == .dark ? 0.28 : 0.24)
        }
    }

    var body: some View {
        HStack(spacing: 7) {
            Image(systemName: banner.icon)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(accentInk)
                .accessibilityHidden(true)
            Text(banner.message)
                .font(.system(size: Theme.FontSize.caption, weight: .medium))
                .foregroundStyle(accentInk)
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, rounded ? 11 : 14)
        .padding(.vertical, rounded ? 7.5 : 8)
        .background {
            if rounded {
                RoundedRectangle(cornerRadius: 9, style: .continuous).fill(stripFill)
            } else {
                stripFill
            }
        }
        .overlay {
            if rounded {
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .strokeBorder(stripBorder, lineWidth: 1)
            }
        }
        .accessibilityElement(children: .combine)
    }
}

/// Compact, HIG-native status capsule shown in panel headers while offline-hibernating,
/// recovering, or completing the 5-second post-recovery settle window.
struct NetworkStatusCapsule: View {
    let reason: NetworkFreezeReason
    @Environment(\.colorScheme) private var scheme

    private var accentInk: Color {
        switch reason {
        case .offlineHibernating:
            return Theme.amberText(scheme)
        case .recovering, .postRecoveryCooldown:
            return scheme == .dark ? Color(red: 0.45, green: 0.72, blue: 1.0) : Color(red: 0.09, green: 0.38, blue: 0.78)
        }
    }

    private var capsuleFill: Color {
        switch reason {
        case .offlineHibernating:
            return Theme.amber.opacity(scheme == .dark ? 0.16 : 0.11)
        case .recovering, .postRecoveryCooldown:
            return Color.blue.opacity(scheme == .dark ? 0.16 : 0.09)
        }
    }

    private var capsuleBorder: Color {
        switch reason {
        case .offlineHibernating:
            return Theme.amber.opacity(scheme == .dark ? 0.30 : 0.25)
        case .recovering, .postRecoveryCooldown:
            return Color.blue.opacity(scheme == .dark ? 0.30 : 0.22)
        }
    }

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: reason.icon)
                .font(.system(size: 9.5, weight: .semibold))
                .accessibilityHidden(true)
            Text(reason.capsuleLabel())
                .font(.system(size: Theme.FontSize.caption, weight: .medium))
                .lineLimit(1)
        }
        .foregroundStyle(accentInk)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .background(Capsule().fill(capsuleFill))
        .overlay(Capsule().strokeBorder(capsuleBorder, lineWidth: 0.75))
        .fixedSize()
        .tip(reason.hint())
        .accessibilityElement(children: .combine)
        .accessibilityLabel(reason.hint())
    }
}

/// Real cached bot avatar (when available) with a live status dot cutout,
/// falling back gracefully to `MossAvatar`.
private struct HostBotAvatar: View {
    private struct LoadKey: Equatable {
        let path: String?
        let stateDir: String?
    }

    let path: String?
    let stateDir: String?
    let tone: MossHostCard.Tone
    let breathing: Bool
    @State private var avatar: NSImage?
    @State private var rejectedPath: String?
    @Environment(\.colorScheme) private var scheme

    private var dotColor: Color {
        switch tone {
        case .ok: .green
        case .busy: Theme.brand
        case .warn: Theme.amber
        case .error: Theme.red
        case .off: Color.secondary.opacity(0.6)
        }
    }

    var body: some View {
        let shownImage = avatar ?? (rejectedPath == path ? nil : path.flatMap { HostAvatarMemory.image(for: $0) })
        ZStack(alignment: .bottomTrailing) {
            Group {
                if let img = shownImage {
                    Image(nsImage: img)
                        .resizable()
                        .aspectRatio(contentMode: .fill)
                        .frame(width: 40, height: 40)
                        .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 11, style: .continuous)
                                .strokeBorder(
                                    scheme == .dark ? Color.white.opacity(0.12) : Color.black.opacity(0.10),
                                    lineWidth: 1
                                )
                        )
                } else {
                    MossAvatar(size: 40, muted: tone == .off)
                }
            }
            MossDot(color: dotColor, breathing: breathing, size: 8)
                .padding(2.5)
                .background(Circle().fill(scheme == .dark ? Color(red: 0.16, green: 0.16, blue: 0.18) : .white))
                .offset(x: 3, y: 3)
        }
        .frame(width: 40, height: 40)
        .accessibilityHidden(true)
        .task(id: LoadKey(path: path, stateDir: stateDir)) {
            guard let path else {
                avatar = nil
                rejectedPath = nil
                return
            }
            let cgImage = await HostAvatarCache.shared.load(path: path, stateDir: stateDir)
            guard !Task.isCancelled else { return }
            if let cgImage {
                let image = NSImage(cgImage: cgImage, size: NSSize(width: cgImage.width, height: cgImage.height))
                HostAvatarMemory.store(image, for: path)
                rejectedPath = nil
                avatar = image
            } else {
                HostAvatarMemory.clear(ifPath: path)
                rejectedPath = path
                avatar = nil
            }
        }
    }
}

/// Main-actor in-memory cache of the most recently verified avatar image so
/// waking from panel hibernation avoids a 1-frame fallback flash without
/// touching the filesystem on `@MainActor`.
@MainActor
private enum HostAvatarMemory {
    private static var path: String?
    private static var image: NSImage?

    static func image(for path: String) -> NSImage? {
        self.path == path ? image : nil
    }

    static func store(_ image: NSImage, for path: String) {
        self.path = path
        self.image = image
    }

    static func clear(ifPath path: String) {
        if self.path == path {
            self.path = nil
            self.image = nil
        }
    }
}

/// Hardened off-main-actor loader and cache for `<stateDir>/daemon/bot-avatar.*`.
/// Validates path containment and filename allowlist, refuses symlinks on the
/// state dir, daemon dir, and avatar file (`O_NOFOLLOW | O_NONBLOCK`), enforces
/// regular file + 2 MiB size cap via `fstat`, keys cache on `(path, ino, size, mtime)`,
/// verifies raster UTI allowlist, and downsamples to 128px via ImageIO.
private actor HostAvatarCache {
    static let shared = HostAvatarCache()

    private struct Stamp: Equatable {
        let path: String
        let inode: UInt64
        let size: Int64
        let mtimeSec: Int
        let mtimeNsec: Int
    }

    private static let allowedFilenames: Set<String> = [
        "bot-avatar.png",
        "bot-avatar.jpg",
        "bot-avatar.jpeg",
        "bot-avatar.webp",
    ]
    private static let allowedUTIs: Set<String> = [
        "public.png",
        "public.jpeg",
        "org.webmproject.webp",
    ]
    private static let maxBytes = 2 * 1024 * 1024
    private static let maxPixelSize = 128

    private var cachedStamp: Stamp?
    private var cachedImage: CGImage?

    func load(path: String, stateDir: String?) -> CGImage? {
        guard let validated = Self.validate(path: path, stateDir: stateDir) else {
            clearCacheIfMatching(path)
            return nil
        }

        let stateFD = Darwin.open(validated.stateDir, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_NONBLOCK)
        guard stateFD >= 0 else {
            clearCacheIfMatching(path)
            return nil
        }
        defer { _ = Darwin.close(stateFD) }

        let daemonFD = Darwin.openat(stateFD, "daemon", O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_NONBLOCK)
        guard daemonFD >= 0 else {
            clearCacheIfMatching(path)
            return nil
        }
        defer { _ = Darwin.close(daemonFD) }

        let fd = Darwin.openat(daemonFD, validated.fileName, O_RDONLY | O_NOFOLLOW | O_NONBLOCK)
        guard fd >= 0 else {
            clearCacheIfMatching(path)
            return nil
        }
        defer { _ = Darwin.close(fd) }

        var st: Darwin.stat = .init()
        guard Darwin.fstat(fd, &st) == 0,
              (mode_t(st.st_mode) & mode_t(S_IFMT)) == mode_t(S_IFREG),
              st.st_size > 0,
              st.st_size <= Int64(Self.maxBytes) else {
            clearCacheIfMatching(path)
            return nil
        }

        let stamp = Stamp(
            path: path,
            inode: UInt64(st.st_ino),
            size: Int64(st.st_size),
            mtimeSec: Int(st.st_mtimespec.tv_sec),
            mtimeNsec: Int(st.st_mtimespec.tv_nsec)
        )
        if cachedStamp == stamp, let cachedImage {
            return cachedImage
        }

        guard let data = Self.readAll(fd: fd, expectedSize: Int(st.st_size), maxBytes: Self.maxBytes),
              let cgImage = Self.decodeThumbnail(from: data) else {
            clearCacheIfMatching(path)
            return nil
        }

        cachedStamp = stamp
        cachedImage = cgImage
        return cgImage
    }

    private func clearCacheIfMatching(_ path: String) {
        if cachedStamp?.path == path {
            cachedStamp = nil
            cachedImage = nil
        }
    }

    private static func validate(path: String, stateDir: String?) -> (stateDir: String, fileName: String)? {
        guard let stateDir, !stateDir.isEmpty,
              path.hasPrefix("/"), stateDir.hasPrefix("/") else { return nil }
        let rawComponents = (path as NSString).pathComponents
        guard !rawComponents.contains("..") else { return nil }
        let fileURL = URL(fileURLWithPath: path).standardizedFileURL
        let fileName = fileURL.lastPathComponent
        guard allowedFilenames.contains(fileName) else { return nil }
        let daemonURL = fileURL.deletingLastPathComponent()
        guard daemonURL.lastPathComponent == "daemon" else { return nil }
        let parentStateURL = daemonURL.deletingLastPathComponent()
        let expectedStateURL = URL(fileURLWithPath: stateDir).standardizedFileURL
        if parentStateURL.path != expectedStateURL.path {
            guard let parentReal = realPath(parentStateURL.path),
                  let expectedReal = realPath(expectedStateURL.path),
                  parentReal == expectedReal else {
                return nil
            }
        }
        return (expectedStateURL.path, fileName)
    }

    private static func realPath(_ path: String) -> String? {
        guard let resolved = Darwin.realpath(path, nil) else { return nil }
        defer { Darwin.free(resolved) }
        return String(cString: resolved)
    }

    private static func readAll(fd: Int32, expectedSize: Int, maxBytes: Int) -> Data? {
        var data = Data()
        data.reserveCapacity(min(expectedSize, maxBytes))
        var chunk = [UInt8](repeating: 0, count: 16 * 1024)
        while data.count <= maxBytes {
            let remainingCap = maxBytes - data.count + 1
            let n = chunk.withUnsafeMutableBytes { buf -> Int in
                guard let base = buf.baseAddress else { return -1 }
                return Darwin.read(fd, base, min(buf.count, remainingCap))
            }
            if n > 0 {
                data.append(contentsOf: chunk[0..<n])
                if data.count > maxBytes { return nil }
            } else if n == 0 {
                break
            } else if Darwin.errno == EINTR {
                continue
            } else {
                return nil
            }
        }
        return data.isEmpty ? nil : data
    }

    private static func decodeThumbnail(from data: Data) -> CGImage? {
        let sourceOptions: [CFString: Any] = [kCGImageSourceShouldCache: false]
        guard let source = CGImageSourceCreateWithData(data as CFData, sourceOptions as CFDictionary),
              let uti = CGImageSourceGetType(source) as String?,
              allowedUTIs.contains(uti) else {
            return nil
        }
        let thumbOptions: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: maxPixelSize,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, thumbOptions as CFDictionary)
    }
}

/// Proportional 3-state micro-bar under the Sessions KPI (working / waiting / standby).
private struct SessionSegmentedBar: View {
    let gauge: MossHostCard.SessionGauge
    @Environment(\.colorScheme) private var scheme

    private static let spacing: CGFloat = 1.5
    private static let minSegmentWidth: CGFloat = 4

    private var segments: [(count: Int, color: Color)] {
        var out: [(Int, Color)] = []
        if gauge.working > 0 { out.append((gauge.working, Theme.brand)) }
        if gauge.waiting > 0 { out.append((gauge.waiting, Theme.amber)) }
        if gauge.standby > 0 {
            out.append((gauge.standby, Color.green.opacity(scheme == .dark ? 0.55 : 0.45)))
        }
        return out
    }

    private func widths(for segments: [(count: Int, color: Color)], in totalWidth: CGFloat) -> [CGFloat] {
        guard !segments.isEmpty, totalWidth > 0 else { return [] }
        let gapTotal = CGFloat(max(0, segments.count - 1)) * Self.spacing
        let available = max(0, totalWidth - gapTotal)
        guard available > 0 else { return Array(repeating: 0, count: segments.count) }
        let floor = min(Self.minSegmentWidth, available / CGFloat(segments.count))
        let remainder = max(0, available - floor * CGFloat(segments.count))
        let countTotal = CGFloat(max(1, segments.reduce(0) { $0 + $1.count }))
        return segments.map { floor + remainder * CGFloat($0.count) / countTotal }
    }

    var body: some View {
        let active = segments
        GeometryReader { geo in
            let segWidths = widths(for: active, in: geo.size.width)
            HStack(spacing: Self.spacing) {
                ForEach(Array(active.enumerated()), id: \.offset) { idx, seg in
                    Capsule()
                        .fill(seg.color)
                        .frame(width: segWidths[idx])
                }
            }
        }
        .frame(height: 4.5)
        .accessibilityHidden(true)
    }
}

// MARK: - Block 2: 24-Hour Activity Rhythm Bar Chart

private struct MossRhythmChartCard: View {
    let rhythm: MossHostCard.Rhythm
    @State private var hoveredHour: Int?
    @Environment(\.colorScheme) private var scheme

    private var cardFill: Color {
        scheme == .dark ? Color.white.opacity(0.045) : Theme.raised(scheme)
    }

    private var cardBorder: Color {
        scheme == .dark ? Color.white.opacity(0.09) : Theme.hairline(scheme)
    }

    private var headerRightText: String {
        if let h = hoveredHour, h < rhythm.hours.count {
            let count = rhythm.hours[h]
            let label = String(format: "%02d:00", h)
            return L.t("\(label) · \(count) \(count == 1 ? "event" : "events")", "\(label) · \(count) 次活跃")
        }
        return rhythm.summary
    }

    var body: some View {
        let maxVal = max(1, rhythm.peakEvents)
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .center, spacing: 6) {
                Image(systemName: "chart.bar.fill")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(Theme.brand)
                    .accessibilityHidden(true)
                Text(L.t("24h Activity Rhythm", "24h 运行节律"))
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(.primary)
                Spacer(minLength: 6)
                Text(headerRightText)
                    .font(.system(size: Theme.FontSize.caption, weight: hoveredHour != nil ? .medium : .regular))
                    .monospacedDigit()
                    .foregroundStyle(hoveredHour != nil ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(.secondary))
                    .lineLimit(1)
            }

            // 24 local-hour bars with subtle midpoint reference guide.
            ZStack(alignment: .bottom) {
                VStack(spacing: 0) {
                    Spacer()
                    Rectangle()
                        .fill(Theme.hairline(scheme).opacity(0.6))
                        .frame(height: 0.5)
                    Spacer()
                    Rectangle()
                        .fill(Theme.hairline(scheme))
                        .frame(height: 0.5)
                }
                .allowsHitTesting(false)

                HStack(alignment: .bottom, spacing: 4) {
                    ForEach(0..<24, id: \.self) { hour in
                        let value = hour < rhythm.hours.count ? rhythm.hours[hour] : 0
                        let ratio = Double(value) / Double(maxVal)
                        let isCurrent = hour == rhythm.currentHour
                        let isHovered = hoveredHour == hour
                        VStack(spacing: 0) {
                            Spacer(minLength: 0)
                            RoundedRectangle(cornerRadius: 2.5, style: .continuous)
                                .fill(barStyle(value: value, ratio: ratio, current: isCurrent, hovered: isHovered))
                                .frame(height: value == 0 ? 3 : max(6, CGFloat(ratio) * 58))
                        }
                        .frame(maxWidth: .infinity)
                        .contentShape(Rectangle())
                        .onHover { inside in
                            if inside {
                                hoveredHour = hour
                            } else if hoveredHour == hour {
                                hoveredHour = nil
                            }
                        }
                    }
                }
                .padding(.bottom, 1)
            }
            .frame(height: 62)

            HStack {
                ForEach(["00:00", "06:00", "12:00", "18:00", "23:00"], id: \.self) { tick in
                    if tick != "00:00" { Spacer() }
                    Text(tick)
                        .font(.system(size: Theme.FontSize.caption))
                        .monospacedDigit()
                        .foregroundStyle(Theme.caption)
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .background(RoundedRectangle(cornerRadius: Theme.Radius.xl, style: .continuous).fill(cardFill))
        .overlay(
            RoundedRectangle(cornerRadius: Theme.Radius.xl, style: .continuous)
                .strokeBorder(cardBorder, lineWidth: 1)
        )
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(L.t("24 hour activity rhythm: \(rhythm.summary)", "24 小时运行节律：\(rhythm.summary)"))
    }

    private func barStyle(value: Int, ratio: Double, current: Bool, hovered: Bool) -> AnyShapeStyle {
        if current {
            return AnyShapeStyle(
                LinearGradient(
                    colors: [Color(red: 1.0, green: 0.48, blue: 0.35), Theme.brand],
                    startPoint: .top, endPoint: .bottom
                )
            )
        }
        if hovered {
            return AnyShapeStyle(Theme.brand.opacity(0.85))
        }
        if value == 0 {
            return AnyShapeStyle(Color.primary.opacity(scheme == .dark ? 0.09 : 0.07))
        }
        let alpha = scheme == .dark ? (0.30 + 0.45 * ratio) : (0.24 + 0.46 * ratio)
        return AnyShapeStyle(Theme.brand.opacity(alpha))
    }
}

// MARK: - Block 3: 2×2 Subsystem Icon Tile Grid

private struct MossSubsystemGrid: View {
    let signals: [MossHostCard.Signal]
    var onSelectSignal: (MossHostCard.Signal) -> Void = { _ in }
    @Environment(\.colorScheme) private var scheme

    private var rows: [[MossHostCard.Signal]] {
        stride(from: 0, to: signals.count, by: 2).map { start in
            Array(signals[start..<min(start + 2, signals.count)])
        }
    }

    private var containerFill: Color {
        scheme == .dark ? Color.white.opacity(0.045) : Theme.raised(scheme)
    }

    private var containerBorder: Color {
        scheme == .dark ? Color.white.opacity(0.09) : Theme.hairline(scheme)
    }

    var body: some View {
        // Keep eager Grid so Track A intrinsic height measurement remains synchronous and exact,
        // while flattening the 2x2 tiles into a single bordered container with hairline dividers.
        Grid(alignment: .topLeading, horizontalSpacing: 0, verticalSpacing: 0) {
            ForEach(Array(rows.enumerated()), id: \.offset) { rowIdx, row in
                if rowIdx > 0 {
                    GridRow {
                        Rectangle()
                            .fill(Theme.hairline(scheme))
                            .frame(height: 1)
                            .gridCellColumns(2)
                    }
                }
                GridRow {
                    ForEach(Array(row.enumerated()), id: \.element.id) { colIdx, signal in
                        let tappable = signal.id == "slack" && signal.tone != .ok
                        MossSubsystemTile(
                            signal: signal,
                            onTap: tappable ? { onSelectSignal(signal) } : nil
                        )
                        .overlay(alignment: .leading) {
                            if colIdx > 0 {
                                Rectangle()
                                    .fill(Theme.hairline(scheme))
                                    .frame(width: 1)
                            }
                        }
                    }
                    if row.count == 1 {
                        Color.clear
                            .gridCellUnsizedAxes([.vertical])
                            .overlay(alignment: .leading) {
                                Rectangle()
                                    .fill(Theme.hairline(scheme))
                                    .frame(width: 1)
                            }
                            .accessibilityHidden(true)
                    }
                }
            }
        }
        .background(RoundedRectangle(cornerRadius: Theme.Radius.xl, style: .continuous).fill(containerFill))
        .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.xl, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: Theme.Radius.xl, style: .continuous)
                .strokeBorder(containerBorder, lineWidth: 1)
        )
    }
}

private struct MossSubsystemTile: View {
    let signal: MossHostCard.Signal
    var onTap: (() -> Void)? = nil
    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var tileFill: Color {
        if onTap != nil, hovering {
            return Theme.selection(scheme)
        }
        switch signal.tone {
        case .warn: return Theme.amber.opacity(scheme == .dark ? 0.06 : 0.04)
        case .error: return Theme.red.opacity(scheme == .dark ? 0.07 : 0.045)
        default: return .clear
        }
    }

    private var tooltipText: String {
        if onTap != nil {
            return L.t("\(signal.name) · Click to set up Slack", "\(signal.name) · 点击打开 Slack 连接向导")
        }
        return "\(signal.name) · \(signal.primary) — \(signal.summary)"
    }

    var body: some View {
        if let onTap {
            Button(action: onTap) {
                tileContent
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
            .tip(tooltipText)
            .accessibilityLabel("\(signal.name), \(signal.primary), \(signal.summary), \(signal.trailing)")
        } else {
            tileContent
                .tip(tooltipText)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("\(signal.name), \(signal.primary), \(signal.summary), \(signal.trailing)")
        }
    }

    private var tileContent: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center, spacing: 8) {
                ZStack {
                    RoundedRectangle(cornerRadius: Theme.Radius.sm, style: .continuous)
                        .fill(iconFill)
                    Image(systemName: signal.icon)
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(iconColor)
                }
                .frame(width: 26, height: 26)
                .accessibilityHidden(true)

                Text(signal.name)
                    .font(.system(size: Theme.FontSize.caption, weight: .medium))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)

                Spacer(minLength: 4)

                badge
            }

            VStack(alignment: .leading, spacing: 2) {
                Text(signal.primary)
                    .font(.system(size: 13.5, weight: .semibold))
                    .monospacedDigit()
                    .foregroundStyle(.primary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Text(signal.summary)
                    .font(.system(size: Theme.FontSize.caption))
                    .foregroundStyle(Theme.caption)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }

            if let progress = signal.progress {
                GeometryReader { geo in
                    ZStack(alignment: .leading) {
                        Capsule().fill(Color.primary.opacity(scheme == .dark ? 0.10 : 0.07))
                        Capsule()
                            .fill(signal.tone == .warn ? Theme.amber : Theme.brand)
                            .frame(width: max(4, geo.size.width * CGFloat(progress)))
                    }
                }
                .frame(height: 4)
                .accessibilityHidden(true)
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, minHeight: 92, alignment: .topLeading)
        .background(tileFill)
        .contentShape(Rectangle())
    }

    private var badge: some View {
        HStack(spacing: 4) {
            Circle()
                .fill(dotColor)
                .frame(width: 5.5, height: 5.5)
            Text(signal.trailing)
                .font(.system(size: Theme.FontSize.caption, weight: .medium))
                .monospacedDigit()
                .foregroundStyle(badgeTextColor)
        }
        .lineLimit(1)
        .padding(.horizontal, 7)
        .padding(.vertical, 2)
        .background(Capsule().fill(badgeFill))
        .fixedSize()
    }

    private var iconColor: Color {
        switch signal.tone {
        case .ok: Theme.okText(scheme)
        case .busy: Theme.brand
        case .warn: Theme.amberText(scheme)
        case .error: Theme.red
        case .off: .secondary
        }
    }

    private var iconFill: Color {
        switch signal.tone {
        case .ok: Color.green.opacity(scheme == .dark ? 0.16 : 0.10)
        case .busy: Theme.brand.opacity(scheme == .dark ? 0.20 : 0.11)
        case .warn: Theme.amber.opacity(scheme == .dark ? 0.20 : 0.13)
        case .error: Theme.red.opacity(scheme == .dark ? 0.20 : 0.11)
        case .off: Color.primary.opacity(scheme == .dark ? 0.08 : 0.055)
        }
    }

    private var dotColor: Color {
        switch signal.tone {
        case .ok: .green
        case .busy: Theme.brand
        case .warn: Theme.amber
        case .error: Theme.red
        case .off: Color.secondary.opacity(0.55)
        }
    }

    private var badgeTextColor: Color {
        switch signal.tone {
        case .ok: Theme.okText(scheme)
        case .busy: Theme.brand
        case .warn: Theme.amberText(scheme)
        case .error: Theme.red
        case .off: .secondary
        }
    }

    private var badgeFill: Color {
        switch signal.tone {
        case .ok: Color.green.opacity(scheme == .dark ? 0.14 : 0.09)
        case .busy: Theme.brand.opacity(scheme == .dark ? 0.18 : 0.10)
        case .warn: Theme.amber.opacity(scheme == .dark ? 0.18 : 0.12)
        case .error: Theme.red.opacity(scheme == .dark ? 0.18 : 0.11)
        case .off: Color.primary.opacity(scheme == .dark ? 0.08 : 0.05)
        }
    }
}

// MARK: - Block 4: Pinned Full-Width Terminal Guide Row

private struct MossTerminalGuideRow: View {
    let guide: MossHostCard.Guide
    let terminalName: String
    let action: () -> Void
    @State private var hovering = false
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var isTerminal: Bool { guide.action == .openTerminal }

    private var rowFill: Color {
        if isTerminal {
            if hovering {
                return Theme.brand.opacity(scheme == .dark ? 0.18 : 0.11)
            }
            return MossModeTone.hostFill(scheme)
        }
        return hovering ? Theme.selection(scheme) : (scheme == .dark ? Color.white.opacity(0.045) : Theme.raised(scheme))
    }

    private var rowBorder: Color {
        if isTerminal {
            if hovering {
                return Theme.brand.opacity(scheme == .dark ? 0.40 : 0.30)
            }
            return MossModeTone.hostBorder(scheme)
        }
        return scheme == .dark ? Color.white.opacity(0.10) : Theme.hairline(scheme)
    }

    private var tooltipText: String {
        if isTerminal {
            return L.t("Open Moss's session in \(terminalName)", "在 \(terminalName) 中打开 Moss 终端会话")
        }
        return L.t("Open Settings › Moss", "打开 设置 › Moss")
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 11) {
                ZStack {
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(isTerminal
                              ? Theme.brand.opacity(scheme == .dark ? 0.24 : 0.14)
                              : Color.primary.opacity(scheme == .dark ? 0.08 : 0.06))
                    Image(systemName: isTerminal ? "terminal.fill" : Icons.settings)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(isTerminal ? AnyShapeStyle(Theme.brand) : AnyShapeStyle(.secondary))
                }
                .frame(width: 32, height: 32)
                .accessibilityHidden(true)

                VStack(alignment: .leading, spacing: 2) {
                    Text(guide.title)
                        .font(.system(size: Theme.FontSize.body, weight: .semibold))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                    Text(guide.subtitle)
                        .font(.system(size: Theme.FontSize.caption))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
                .frame(maxWidth: .infinity, alignment: .leading)

                HStack(spacing: 4) {
                    Text(guide.cta)
                        .font(.system(size: Theme.FontSize.caption, weight: .semibold))
                    Image(systemName: "arrow.up.right")
                        .font(.system(size: 10.5, weight: .semibold))
                        .offset(x: !reduceMotion && hovering ? 1 : 0, y: !reduceMotion && hovering ? -1 : 0)
                }
                .foregroundStyle(isTerminal
                                 ? AnyShapeStyle(hovering ? Theme.brand : MossModeTone.hostInk(scheme))
                                 : AnyShapeStyle(hovering ? .primary : .secondary))
                .padding(.horizontal, 4)
                .fixedSize()
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .frame(maxWidth: .infinity)
            .background(
                RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous)
                    .fill(rowFill)
            )
            .overlay(
                RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous)
                    .strokeBorder(rowBorder, lineWidth: 1)
            )
            .contentShape(RoundedRectangle(cornerRadius: Theme.Radius.lg, style: .continuous))
        }
        .buttonStyle(PressStyle())
        .focusable(false)
        .delayedHover { inside in
            if reduceMotion {
                hovering = inside
            } else {
                withAnimation(.easeOut(duration: 0.12)) { hovering = inside }
            }
        }
        .tip(tooltipText)
        .accessibilityLabel("\(guide.title). \(guide.subtitle)")
    }
}
