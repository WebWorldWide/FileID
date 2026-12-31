// Library: DB-backed thumbnail grid. FTS5 search (OCR + filename) +
// kind filter; re-queries on each batchSummary event for live fill-in.
import SwiftUI
import AVKit
import AppKit
import PDFKit
import FileIDShared

struct LibraryView: View {
    let engine: EngineClient
    let store: ReadStore
    var pickedURL: URL? = nil
    var onSwitchTab: (MainWindow.Tab) -> Void = { _ in }
    var pickFolder: () -> Void = {}

    /// The title bar's "Find … in the library" writes the query here; observed
    /// so it applies even while Library is already on screen.
    static let queryHandoffKey = "libraryQueryHandoff"
    @AppStorage(LibraryView.queryHandoffKey) private var queryHandoff: String = ""

    @State private var rows: [FileRow] = []
    /// Top vision tags per visible file, batched in one SQL query
    /// per reload so tiles don't re-fire 1000× when 1000 are onscreen.
    @State private var tagsByFile: [Int64: [String]] = [:]
    @State private var searchText: String = ""
    @FocusState private var searchFocused: Bool
    @Environment(\.pageActive) private var pageActive
    /// What changed while another page covered this one; applied on return.
    @State private var missedWhileHidden: Set<HiddenChange> = []
    private enum HiddenChange { case batch, listing, scope, terminal }
    /// The tile token last shown, held while hidden so tiles don't reload unseen.
    @State private var shownTileToken = ""
    /// Debounce against per-keystroke reloads while CLIP semantic
    /// search is active (~50ms per query).
    @State private var searchDebounce: Task<Void, Never>?
    /// In-flight off-main reload. Cancelled before each new reload so a
    /// slow query can't land its rows after a newer one (latest-wins).
    @State private var reloadTask: Task<Void, Never>?
    /// Tile-refresh epoch. Frozen during a scan (Finder xattrs can't change while the engine only writes DB rows) so tiles don't re-read tags every tick; the terminal reload bumps `store.version` to refresh them.
    @State private var frozenTileVersion: Int = 0
    /// Edit-only epoch, bumped by in-app tag writes. Not frozen during a scan, so an edit mid-scan still refreshes the affected dots.
    @State private var editEpoch: Int = 0
    /// When set, the grid shows photos most-similar to this seed
    /// (CLIP image-embedding cosine).
    @State private var similarSeed: FileRow? = nil
    @State private var visualSearchPending = false
    @State private var visualSummary: String?
    @State private var hiddenWeaker = 0
    @State private var showWeaker = false
    @State private var shownQuery = ""
    @State private var searchProblem: SearchProblem?
    @State private var clipModelOnDisk = false
    /// Bumped whenever `rows` or `tagsByFile` is replaced, so the grid can tell
    /// "same content" without comparing thousands of rows.
    @State private var rowsEpoch = 0
    @State private var gridAtTop = true
    /// A live scan added files the grid hasn't loaded, because the user had
    /// scrolled away from the top.
    @State private var newFilesWaiting = false
    /// Persisted across launches. Empty string means "no filter" since
    /// AppStorage doesn't support optional bindings cleanly.
    @AppStorage("library.kindFilter") private var kindFilterRaw: String = ""
    private var kindFilter: String? {
        get { kindFilterRaw.isEmpty ? nil : kindFilterRaw }
    }
    @AppStorage(LibrarySort.keyStorage) private var sortKeyRaw: String = LibrarySort.standard.key.rawValue
    @AppStorage(LibrarySort.ascendingStorage) private var sortAscending: Bool = LibrarySort.standard.ascending
    @AppStorage(LibrarySort.layoutStorage) private var layoutRaw: String = LibraryLayout.grid.rawValue
    private var sort: LibrarySort { LibrarySort(storedKey: sortKeyRaw, ascending: sortAscending) }
    private var layout: LibraryLayout { LibraryLayout(rawValue: layoutRaw) ?? .grid }
    @State private var lastSeenBatchIndex: Int = -1
    @State private var lastReloadAt: Date = .distantPast
    @State private var lastCounterRefreshAt: Date = .distantPast
    @State private var scrollToTopToken = 0
    /// Drives the preview sheet: which file is shown is keyed on its id
    /// (not a raw `FileRow`) so navigation mutates the displayed file in
    /// place — the sheet keeps identity instead of dismissing+re-presenting.
    @State private var previewSelectedID: Int64? = nil
    @State private var paneSelectedID: Int64? = nil
    /// Keyword and plain listings page in from the database as the grid
    /// nears its end; similarity and semantic results are one ranked list.
    @State private var canLoadMore = false
    @State private var pageCursor: LibraryCursor?
    @State private var loadingMore = false
    @State private var loadMoreTask: Task<Void, Never>?
    @State private var scrollToEndToken = 0
    /// Query and kind of the rows on screen; a refresh with the same pair keeps
    /// every loaded page instead of dropping back to the first.
    @State private var listedQuery: (String, String?, LibrarySort)? = nil
    private static let pageSize = LibraryPageSizes.first
    private static let tagChunk = LibraryPageSizes.tagChunk
    private static let liveReloadInterval: TimeInterval = 5
    private var paneRow: FileRow? { selectMode ? nil : rows.first { $0.id == paneSelectedID } }
    /// Siblings frozen at preview-open time so live-scan updates to
    /// `rows` don't yank the file the user is looking at out of the
    /// nav context. Later pages are appended as the grid loads them.
    @State private var previewSiblings: [FileRow] = []
    @State private var previewIndex: [Int64: Int] = [:]
    @State private var lastBatchAvailable: Bool = false
    @State private var lastTagBatchAvailable: Bool = false
    @State private var undoStatus: String?

    @State private var selectMode: Bool = false
    // id→FileRow (not a Set) so a selected file survives a `rows` reload
    // (live-scan throttle / filter change re-fetches only the top-200 window);
    // bulk-tag then targets every checked file, not just those still on screen.
    @State private var checkedFiles: [Int64: FileRow] = [:]
    @State private var checkAnchor: Int64?
    @State private var bulkTagSheetOpen: Bool = false

    private var offlineRoots: OfflineRoots { OfflineRoots(engine.libraryRoots) }

    private var scanActive: Bool {
        guard let p = engine.lastProgress else { return false }
        return p.phase == .discovering || p.phase == .tagging || p.phase == .postScan
    }

    /// The composite id each tile's `.task` keys on: the counter epoch (frozen mid-scan) plus the edit epoch.
    private var tileRefreshToken: String {
        "\(scanActive ? frozenTileVersion : store.version)·\(editEpoch)"
    }

    var body: some View {
        lifecycle(content)
            .onChange(of: searchText) { _, _ in
                similarSeed = nil   // typing exits similarity mode
                // Debounced: each reload costs a DB query plus an optional CLIP encode.
                searchDebounce?.cancel()
                searchDebounce = Task { @MainActor in
                    try? await Task.sleep(nanoseconds: 200_000_000)
                    guard !Task.isCancelled else { return }
                    reloadWhenShown()
                }
            }
            .onChange(of: kindFilterRaw) { _, _ in reloadWhenShown() }
            .onChange(of: sort) { _, _ in
                scrollToTopToken += 1
                gridAtTop = true
                reloadWhenShown()
            }
            .onChange(of: store.readerEpoch) { _, _ in reloadWhenShown() }
            .onChange(of: similarSeed?.id) { _, _ in reloadWhenShown() }
            .modifier(LibraryChatHooks(checked: checkedFiles.keys.sorted(), searchText: $searchText, similarSeed: $similarSeed))
            // Keep the tile-refresh epoch tracking store.version while idle so a
            // tag edit / undo refreshes the dots, but leave it frozen during a
            // scan (the per-second counter bump must not re-task every tile).
            .onChange(of: store.version) { _, v in
                if !scanActive { frozenTileVersion = v }
            }
            // The engine's text model takes seconds to load after launch /
            // install; without this the first search silently stays keyword-only.
            .onChange(of: CLIPModelInstaller.shared.textEncoderReady) { _, ready in
                if ready { reloadWhenShown() }
            }
            .onChange(of: tileRefreshToken, initial: true) { _, token in
                if pageActive { shownTileToken = token }
            }
        // Surface the undo outcome, including partial and total failures, so they aren't silent.
            .alert("Undo", isPresented: Binding(
                get: { undoStatus != nil },
                set: { if !$0 { undoStatus = nil } }
            )) {
                Button("OK", role: .cancel) { undoStatus = nil }
            } message: {
                Text(undoStatus ?? "")
            }
    }

    /// Scan, mount and location hooks, split from `body` so the type checker
    /// does not time out on one long modifier chain.
    private func lifecycle<V: View>(_ view: V) -> some View {
        view
            .onAppear {
                store.openIfPossible()
                refreshClipModelOnDisk()
                if queryHandoff.isEmpty { reload() } else { consumeQueryHandoff() }
                refreshBulkState()
                engine.refreshLibraryRoots()
            }
            .onChange(of: queryHandoff) { _, _ in consumeQueryHandoff() }
            #if DEBUG
            .onReceive(NotificationCenter.default.publisher(for: .selfShotOpenPreview)) { note in
                guard let name = note.object as? String else { return }
                if let row = rows.first(where: { $0.url.lastPathComponent == name }) { openPreview(row); return }
                searchText = name
                Task { @MainActor in
                    for _ in 0..<40 {
                        try? await Task.sleep(for: .milliseconds(250))
                        if let row = rows.first(where: { $0.url.lastPathComponent == name }) { openPreview(row); return }
                    }
                }
            }
            .onReceive(NotificationCenter.default.publisher(for: .selfShotClosePreview)) { _ in previewSelectedID = nil }
            .onReceive(NotificationCenter.default.publisher(for: .selfShotAction)) { note in
                guard pageActive, let action = note.object as? String else { return }
                let parts = action.split(separator: ":", maxSplits: 1).map(String.init)
                switch parts.first {
                case "select": if parts.count == 2, let row = rows.first(where: { $0.url.lastPathComponent == parts[1] }) { paneSelectedID = row.id }
                case "checks": selectMode = true; for row in rows.prefix(Int(parts.last ?? "") ?? 3) { checkedFiles[row.id] = row }
                case "close": paneSelectedID = nil; selectMode = false; checkedFiles = [:]
                case "end": jumpToEnd()
                case "reload": SelfShot.jumpFinished = false; reload()
            case "reset": paneSelectedID = nil; selectMode = false; checkedFiles = [:]; similarSeed = nil; if !searchText.isEmpty { searchText = "" }
                default: break
                }
            }
            #endif
            .onReceive(NSWorkspace.shared.notificationCenter.publisher(for: NSWorkspace.didMountNotification)) { _ in engine.refreshLibraryRoots() }
            .onReceive(NSWorkspace.shared.notificationCenter.publisher(for: NSWorkspace.didUnmountNotification)) { _ in engine.refreshLibraryRoots() }
            .onChange(of: engine.lastBatch?.batchIndex ?? -1) { _, _ in
                if pageActive { scanBatchArrived() } else { missedWhileHidden.insert(.batch) }
            }
            .onChange(of: engine.deepAnalyzeComplete?.processed ?? -1) { _, _ in
                if pageActive { refreshBulkState() }
            }
            .onChange(of: store.scopeEpoch) { _, _ in
                guard pageActive else { missedWhileHidden.insert(.scope); return }
                listedQuery = nil
                reload()
            }
            // The 1 s batch throttle can swallow the final scan batch, so any terminal event reloads.
            .onChange(of: engine.lastTerminalEventAt) { _, _ in
                if pageActive { scanEnded() } else { missedWhileHidden.insert(.terminal) }
            }
            .onPageVisibility(shown: pageShown, hidden: { searchFocused = false })
    }

    private func reloadWhenShown() {
        if pageActive { reload() } else { missedWhileHidden.insert(.listing) }
    }

    private func scanBatchArrived() {
        let new = engine.lastBatch?.batchIndex ?? -1
        guard new != lastSeenBatchIndex else { return }
        lastSeenBatchIndex = new
        let now = Date()
        if now.timeIntervalSince(lastCounterRefreshAt) >= 1.0 {
            lastCounterRefreshAt = now
            store.notifyChanged()
        }
        // New files are prepended, which reloads the whole grid.
        // An empty grid fills right away; otherwise it refreshes
        // only while the user sits at the top, and at a slow beat.
        let wait = rows.isEmpty ? 1.0 : Self.liveReloadInterval
        guard Date().timeIntervalSince(lastReloadAt) >= wait else { return }
        if rows.isEmpty || (gridAtTop && !selectMode && previewSelectedID == nil) {
            lastReloadAt = Date()
            reload(firstPageOnly: true)
        } else {
            newFilesWaiting = true
        }
    }

    private func scanEnded() {
        store.notifyChanged()
        refreshOpenPreview()
        reload()
        refreshBulkState()
        engine.refreshLibraryRoots()
    }

    /// Back on screen after another page: apply only what was missed, so the
    /// grid keeps its rows and scroll position when nothing changed.
    private func pageShown() {
        shownTileToken = tileRefreshToken
        refreshClipModelOnDisk()
        refreshBulkState()
        let missed = missedWhileHidden
        missedWhileHidden = []
        if missed.contains(.scope) { listedQuery = nil }
        if missed.contains(.terminal) {
            scanEnded()
        } else if missed.contains(.scope) || missed.contains(.listing) {
            reload()
        } else if missed.contains(.batch) {
            scanBatchArrived()
        }
    }

    private var content: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            Hairline()
            if let p = engine.lastProgress,
               p.phase == .discovering || p.phase == .tagging || p.phase == .postScan {
                inFlightHeadline(p)
            }
            // Post-scan stage banner — visible while the user
            // continues browsing what's already loaded.
            if engine.faceClusteringInFlight {
                postScanBanner(
                    icon: "person.2.crop.square.stack",
                    title: "Grouping faces…",
                    detail: "Finding the same person across photos. They will appear on the People page."
                )
            }
            if engine.deepAnalyzeInFlight {
                deepAnalyzeHeadline()
            }
            if let seed = similarSeed {
                similaritySeedBanner(seed)
            }
            if let hint = clipSearchHint {
                clipHintBanner(hint)
            }
            if let problem = searchProblem {
                searchProblemBanner(problem)
            }
            if rows.isEmpty {
                empty
            } else {
                HStack(spacing: 0) {
                    grid.frame(maxWidth: .infinity, maxHeight: .infinity)
                    if let row = paneRow {
                        VHairline()
                        LibrarySelectedPane(row: row, store: store, engine: engine,
                                            offline: offlineRoots.isOffline(row.pathText),
                                            onOpen: { openPreview(row) },
                                            onFindSimilar: { similarSeed = row },
                                            onClose: { paneSelectedID = nil })
                            .frame(width: 300)
                            .transition(.move(edge: .trailing).combined(with: .opacity))
                    }
                }
                .animation(Theme.springStandard, value: paneRow == nil)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .onReceive(NotificationCenter.default.publisher(for: .fileIDFindInPage)) { _ in
            if FindRouting.accepts(pageActive: pageActive) { searchFocused = true }
        }
    }

    /// Inline post-scan banner used for "Grouping faces…" and
    /// "Writing captions…" while the engine chains stages.
    @ViewBuilder
    private func postScanBanner(icon: String, title: String, detail: String) -> some View {
        HStack(spacing: 10) {
            Image(systemName: icon)
                .foregroundStyle(Theme.ai)
                .font(Theme.Font.body(13.5))
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(Theme.Font.body(13.5, .semibold))
                Text(detail).font(Theme.Font.body(11.5)).foregroundStyle(Theme.text3)
            }
            Spacer()
            ProgressView().controlSize(.small).tint(Theme.ai)
        }
        .padding(10)
        .dsBannerSurface(fill: Theme.ai.opacity(0.08), stroke: Theme.ai.opacity(0.30))
        .padding(.horizontal, Theme.Metrics.pageInsetX)
        .padding(.top, 8)
    }

    private enum CLIPSearchHint { case install, preparing }

    /// Non-nil when the user has typed a non-trivial query but semantic
    /// search is degraded to keyword search: either the CLIP text encoder
    /// was never installed (point at Settings), or its files exist and
    /// an install is still finishing (the grid re-runs the search
    /// automatically once it's ready).
    private var clipSearchHint: CLIPSearchHint? {
        if visualSearchPending { return .preparing }
        let trimmed = searchText.trimmingCharacters(in: .whitespaces)
        guard trimmed.count >= 3, similarSeed == nil,
              !CLIPModelInstaller.shared.textEncoderReady else { return nil }
        return clipModelOnDisk ? .preparing : .install
    }

    private func refreshClipModelOnDisk() {
        clipModelOnDisk = FileManager.default.fileExists(atPath: CLIPEmbeddingSpace.textModelURL.path)
    }

    private func consumeQueryHandoff() {
        guard !queryHandoff.isEmpty else { return }
        let query = queryHandoff
        queryHandoff = ""
        similarSeed = nil
        if searchText == query { reloadWhenShown() } else { searchText = query }
    }

    struct SearchProblem: Equatable {
        let title: String
        let detail: String
        var needsModel = false
        var canResume = false
    }

    static let pausedSearchTitle = "Visual search is paused"

    static func pausedSearchProblem(_ message: String?) -> SearchProblem? {
        guard let message, message.contains(pausedSearchTitle) else { return nil }
        return SearchProblem(title: pausedSearchTitle, detail: "Resume it to search by what’s in a picture. Names and text still match.", canResume: true)
    }

    /// Why a visual search gave nothing, in plain words.
    static func searchProblem(_ response: CatalogResponse?, similar: Bool) -> SearchProblem {
        let title = similar ? "Couldn’t find similar files" : "Showing matches by name and text only"
        if let paused = pausedSearchProblem(response?.message) { return paused }
        var installed = false
        if case .installed = CLIPModelInstaller.shared.status { installed = true }
        if !installed {
            return SearchProblem(title: title, detail: "Searching by what’s in a picture needs the Search by description model. You can download it in Settings.", needsModel: true)
        }
        guard let response else {
            return SearchProblem(title: title, detail: "FileID’s helper didn’t answer in time. Try again in a moment.")
        }
        if let message = response.message, !Sidebar.looksTechnical(message) {
            return SearchProblem(title: title, detail: message)
        }
        return SearchProblem(title: title, detail: similar
            ? "FileID hasn’t finished reading this file yet. Scan the folder again, then try once more."
            : "Searching by what’s in a picture isn’t ready yet. Try again after the scan finishes.")
    }

    @ViewBuilder
    private func searchProblemBanner(_ problem: SearchProblem) -> some View {
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.triangle").foregroundStyle(Theme.warning)
            VStack(alignment: .leading, spacing: 1) {
                Text(problem.title).font(Theme.Font.body(13.5, .semibold))
                Text(problem.detail).font(Theme.Font.body(11.5)).foregroundStyle(Theme.text3)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer()
            if problem.needsModel {
                Button("Open Settings") { onSwitchTab(.settings) }.buttonStyle(.dsSecondary)
            }
            if problem.canResume {
                Button("Resume") { resumeVisualSearch() }.buttonStyle(.dsSecondary)
            }
            DSIconButton("Dismiss", systemImage: "xmark", tint: Theme.text3) { searchProblem = nil }
        }
        .padding(10)
        .dsBannerSurface(fill: Theme.warning.opacity(0.08), stroke: Theme.warning.opacity(0.30))
        .padding(.horizontal, Theme.Metrics.pageInsetX)
        .padding(.top, 8)
    }

    /// One-line keyword-fallback banner: missing → a button to Settings,
    /// compiling → spinner while the encoder finishes loading.
    @ViewBuilder
    private func clipHintBanner(_ hint: CLIPSearchHint) -> some View {
        HStack(spacing: 10) {
            Image(systemName: "sparkle.magnifyingglass")
                .foregroundStyle(Theme.ai)
            VStack(alignment: .leading, spacing: 1) {
                Text(similarSeed == nil ? "Showing keyword matches." : "Finding similar files.")
                    .font(Theme.Font.body(13.5, .semibold))
                Text(hint == .preparing
                     ? "Getting search by description ready… results update on their own."
                     : "To search by what’s in a photo (“sunset at the beach”, “red car”), download the Search by description model in Settings.")
                    .font(Theme.Font.body(11.5))
                    .foregroundStyle(Theme.text3)
            }
            Spacer()
            if hint == .preparing {
                ProgressView().controlSize(.small).tint(Theme.ai)
            } else {
                Button("Open Settings") { onSwitchTab(.settings) }.buttonStyle(.dsSecondary)
            }
        }
        .padding(10)
        .dsBannerSurface(fill: Theme.ai.opacity(0.08), stroke: Theme.ai.opacity(0.30))
        .padding(.horizontal, Theme.Metrics.pageInsetX)
        .padding(.top, 8)
    }

    /// Banner shown when the user enters similarity-search mode.
    @ViewBuilder
    private func similaritySeedBanner(_ seed: FileRow) -> some View {
        HStack(spacing: 10) {
            Image(systemName: "sparkle.magnifyingglass")
                .foregroundStyle(Theme.ai)
            VStack(alignment: .leading, spacing: 1) {
                Text("Photos similar to \(seed.url.lastPathComponent)")
                    .font(Theme.Font.body(13.5, .semibold))
                Text("Most similar first. Clear to see every file again.")
                    .font(Theme.Font.body(11.5))
                    .foregroundStyle(Theme.text3)
            }
            Spacer()
            Button("Clear") { similarSeed = nil }
                .buttonStyle(.dsSecondary)
        }
        .padding(10)
        .dsBannerSurface(fill: Theme.ai.opacity(0.10), stroke: Theme.ai.opacity(0.4))
        .padding(.horizontal, Theme.Metrics.pageInsetX)
        .padding(.top, 8)
    }

    // MARK: - Live progress headline

    @ViewBuilder
    private func inFlightHeadline(_ p: ScanProgress) -> some View {
        let dateCheck = p.phase == .postScan ? p.captureDateCheck : nil
        let work = p.phase == .postScan ? (p.postScanWork ?? dateCheck) : nil
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                Image(systemName: "doc.text.magnifyingglass")
                    .foregroundStyle(Theme.gold)
                    .font(Theme.Font.body(16, .semibold))
                VStack(alignment: .leading, spacing: 1) {
                    Text(p.phase == .discovering ? "Finding files…"
                         : p.phase == .tagging ? "Reading files…" : dateCheck != nil ? "Checking capture dates…" : work != nil ? "Adding tags and reading text…" : "Finishing up…")
                        .font(Theme.Font.body(14, .semibold))
                    Text(dateCheck != nil ? "A one-time check of when each photo and video was taken. You can browse while this runs."
                         : "Tagging photos and finding faces. You can browse while this runs.")
                        .font(Theme.Font.body(11.5))
                        .foregroundStyle(Theme.text3)
                }
                Spacer()
                Text(work.map { "\($0.done.formatted()) of \(Plural.noun($0.owed, dateCheck != nil ? "photo or video" : "file", dateCheck != nil ? "photos and videos" : "files"))" }
                     ?? (p.total > 0
                         ? "\(p.processed.formatted()) of \(Plural.noun(p.total, "file", "files"))"
                         : "\(p.discovered.formatted()) found so far"))
                    .font(Theme.Font.body(13.5).monospacedDigit())
                    .foregroundStyle(Theme.text3)
            }
            if let work {
                ProgressView(value: Double(work.done), total: Double(max(work.owed, 1)))
                    .tint(Theme.gold)
            } else if p.total > 0 {
                ProgressView(value: Double(p.processed),
                             total: Double(max(p.total, 1)))
                    .tint(Theme.gold)
            } else if p.phase == .discovering {
                ProgressView()
                    .tint(Theme.gold)
            }
            if p.filesPerSecond >= 0.5 || (p.etaSeconds ?? 0) > 0 || p.failed > 0 {
            HStack(spacing: 16) {
                if p.filesPerSecond >= 0.5 {
                    let rate = Int(p.filesPerSecond.rounded())
                    Text("\(rate.formatted()) \(rate == 1 ? "file" : "files") per second")
                        .foregroundStyle(Theme.gold)
                }
                if let eta = p.etaSeconds, eta > 0 {
                    Text("about \(DurationText.short(eta)) left")
                        .foregroundStyle(Theme.text3)
                }
                Spacer()
                if p.failed > 0 {
                    Text("\(p.failed.formatted()) couldn’t be read").foregroundStyle(Theme.danger)
                }
            }
            .font(Theme.Font.body(12).monospacedDigit())
            .help("Memory and resource details are in Settings → Advanced.")
            }
        }
        .padding(16)
        .dsBannerSurface(fill: Theme.panel, stroke: Theme.gold.opacity(0.4))
        .padding(.horizontal, Theme.Metrics.pageInsetX)
        .padding(.top, 16)
    }

    // MARK: - Deep Analyze live headline

    @ViewBuilder
    private func deepAnalyzeHeadline() -> some View {
        let p = engine.deepAnalyzeProgress
        let last = engine.deepAnalyzeLast
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                Image(systemName: "wand.and.rays")
                    .foregroundStyle(Theme.ai)
                    .font(Theme.Font.body(16, .semibold))
                VStack(alignment: .leading, spacing: 1) {
                    Text("Describing files…")
                        .font(Theme.Font.body(14, .semibold))
                    Text("Writing a description and a suggested name for each file. Nothing is renamed until you approve it.")
                        .font(Theme.Font.body(11.5))
                        .foregroundStyle(Theme.text3)
                }
                Spacer()
                if let p {
                    Text("\(p.processed.formatted()) of \(Plural.noun(p.total, "file", "files"))")
                        .font(Theme.Font.body(13.5).monospacedDigit())
                        .foregroundStyle(Theme.text3)
                }
            }
            if let p, p.total > 0 {
                ProgressView(value: Double(p.processed),
                             total: Double(max(p.total, 1)))
                    .tint(Theme.gold)
            } else {
                ProgressView()
                    .tint(Theme.gold)
            }
            if let p {
                HStack(spacing: 16) {
                    if let eta = p.etaSeconds, eta > 0 {
                        Text("about \(DurationText.short(eta)) left")
                    }
                    if let cur = p.currentPath {
                        Text("Now: \((cur as NSString).lastPathComponent)")
                            .lineLimit(1).truncationMode(.middle)
                    }
                    Spacer()
                }
                .font(Theme.Font.body(12).monospacedDigit())
                .foregroundStyle(Theme.text3)
            }
            if let last {
                Hairline(color: Theme.hairlineSoft)
                HStack(alignment: .top, spacing: 10) {
                    Image(systemName: "wand.and.rays")
                        .foregroundStyle(Theme.gold)
                        .font(Theme.Font.body(13.5))
                    VStack(alignment: .leading, spacing: 4) {
                        if let n = last.proposedName {
                            Text(n)
                                .font(Theme.Font.mono(12.5, .semibold))
                                .foregroundStyle(Theme.gold)
                        }
                        Text(last.description)
                            .font(Theme.Font.body(12))
                            .foregroundStyle(Theme.text3)
                            .lineLimit(3)
                    }
                    Spacer()
                }
            }
        }
        .padding(16)
        .dsBannerSurface(fill: Theme.panel, stroke: Theme.gold.opacity(0.4))
        .padding(.horizontal, Theme.Metrics.pageInsetX)
        .padding(.top, 16)
    }

    // MARK: - Header

    @ViewBuilder
    private var header: some View {
        VStack(alignment: .leading, spacing: 12) {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .center, spacing: 10) {
                    filterControls
                    summaryControls(wrapped: false)
                    Spacer(minLength: 8)
                    viewControls
                    modeControls
                }
                VStack(alignment: .leading, spacing: 8) {
                    HStack(alignment: .center, spacing: 10) {
                        filterControls
                        Spacer(minLength: 8)
                        modeControls
                    }
                    HStack(alignment: .center, spacing: 10) {
                        summaryControls(wrapped: true)
                        Spacer(minLength: 8)
                        viewControls
                    }
                }
                VStack(alignment: .leading, spacing: 8) {
                    HStack(alignment: .center, spacing: 10) {
                        filterControls
                        Spacer(minLength: 8)
                        if !selectMode { modeControls }
                    }
                    if selectMode {
                        HStack(alignment: .center, spacing: 10) {
                            Spacer(minLength: 8)
                            modeControls
                        }
                    }
                    HStack(alignment: .center, spacing: 10) {
                        summaryControls(wrapped: true)
                        Spacer(minLength: 8)
                        viewControls
                    }
                }
                VStack(alignment: .leading, spacing: 8) {
                    HStack(alignment: .center, spacing: 10) {
                        filterField
                        Spacer(minLength: 8)
                        if !selectMode { modeControls }
                    }
                    if selectMode {
                        HStack(alignment: .center, spacing: 10) {
                            Spacer(minLength: 8)
                            modeControls
                        }
                    }
                    ViewThatFits(in: .horizontal) {
                        kindPicker
                        ScrollView(.horizontal, showsIndicators: false) { kindPicker }
                    }
                    HStack(alignment: .center, spacing: 10) {
                        summaryControls(wrapped: true)
                        Spacer(minLength: 8)
                        viewControls
                    }
                }
            }
        }
        .environment(\.fixedTextSize, true)
        .padding(.horizontal, Theme.Metrics.pageInsetX).padding(.top, Theme.Metrics.pageInsetY).padding(.bottom, 12)
        .sheet(isPresented: $bulkTagSheetOpen, onDismiss: refreshBulkState) {
            BulkTagSheet(
                files: Array(checkedFiles.values),
                store: store,
                onComplete: {
                    selectMode = false
                    checkedFiles.removeAll()
                    editEpoch += 1   // refresh tile dots even mid-scan
                }
            )
            .environment(\.fixedTextSize, false)
        }
    }

    @ViewBuilder
    private var filterControls: some View {
        filterField
        kindPicker
    }

    private var filterField: some View {
        HStack(spacing: 8) {
            Image(systemName: "line.3.horizontal.decrease").font(.system(size: 12, weight: .semibold)).foregroundStyle(Theme.text3)
            TextField("Filter files", text: $searchText)
                .textFieldStyle(.plain)
                .help("Filter by name, tag, description or person")
                .accessibilityLabel("Filter by name, tag, description or person")
                .font(Theme.Font.body(13.5, fixed: true))
                .focused($searchFocused)
            if !searchText.isEmpty {
                Button { searchText = "" } label: { Image(systemName: "xmark").font(.system(size: 10, weight: .bold)).foregroundStyle(Theme.text3) }
                    .buttonStyle(DSBareButtonStyle(radius: Theme.Radius.s))
                    .help("Clear search")
                    .accessibilityLabel("Clear search")
            }
        }
        .padding(.horizontal, 10)
        .frame(height: Theme.Metrics.controlLarge)
        .frame(minWidth: 140, maxWidth: 320)
        .layoutPriority(1)
        .background(Theme.well, ignoresSafeAreaEdges: [])
        .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.s, style: .continuous)).overlay(RoundedRectangle(cornerRadius: Theme.Radius.s, style: .continuous).stroke(Theme.hairlineStrong.opacity(1.15), lineWidth: 1))
    }

    private var orderIsRanked: Bool { similarSeed != nil || visualSummary != nil }

    @ViewBuilder
    private var viewControls: some View {
        HStack(spacing: 8) {
            sortMenu
            layoutToggle
        }
        .fixedSize()
    }

    private var sortMenu: some View {
        Menu {
            ForEach(LibrarySortKey.allCases) { key in
                Button { sortKeyRaw = sort.selecting(key).key.rawValue; sortAscending = sort.selecting(key).ascending } label: {
                    if key == sort.key { Label(key.title, systemImage: "checkmark") } else { Text(key.title) }
                }
            }
            Divider()
            Button { sortAscending = true } label: {
                if sort.ascending { Label("Ascending", systemImage: "checkmark") } else { Text("Ascending") }
            }
            Button { sortAscending = false } label: {
                if !sort.ascending { Label("Descending", systemImage: "checkmark") } else { Text("Descending") }
            }
        } label: {
            HStack(spacing: 6) {
                Image(systemName: "arrow.up.arrow.down").font(.system(size: 11, weight: .semibold)).foregroundStyle(Theme.text3)
                Text(sort.summary).font(Theme.Font.body(12.5, .medium, fixed: true)).foregroundStyle(Theme.text2).lineLimit(1)
            }
            .padding(.horizontal, 10)
            .frame(height: Theme.Metrics.control)
            .background(Theme.well, ignoresSafeAreaEdges: [])
            .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.s, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Theme.Radius.s, style: .continuous).stroke(Theme.hairlineStrong, lineWidth: 1))
            .contentShape(Rectangle())
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize()
        .disabled(orderIsRanked)
        .opacity(orderIsRanked ? Theme.disabledOpacity : 1)
        .help(orderIsRanked ? "Results are ordered by best match" : "Sort files")
        .accessibilityLabel("Sort files")
        .accessibilityValue(sort.summary)
    }

    private var layoutToggle: some View {
        HStack(spacing: 0) {
            ForEach([(LibraryLayout.grid, "square.grid.2x2", "Grid"), (LibraryLayout.list, "list.bullet", "List")], id: \.1) { item in
                let active = layout == item.0
                Button { withAnimation(Theme.spring) { layoutRaw = item.0.rawValue } } label: {
                    Image(systemName: item.1)
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(active ? Theme.onGold : Theme.text2)
                        .frame(width: 34, height: Theme.Metrics.control)
                        .background(active ? Theme.gold : Color.clear, ignoresSafeAreaEdges: [])
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Show files as a \(item.2.lowercased())")
                .accessibilityLabel(item.2)
                .accessibilityAddTraits(active ? .isSelected : [])
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.s, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.Radius.s, style: .continuous).stroke(Theme.hairlineStrong, lineWidth: 1))
    }

    @ViewBuilder
    private func summaryControls(wrapped: Bool) -> some View {
        if !(rows.isEmpty && shownTotal == 0) {
            if let visualSummary {
                MetaText(visualSummary.hasSuffix(".") ? String(visualSummary.dropLast()) : visualSummary, size: 11).fixedSize(horizontal: !wrapped, vertical: true)
            } else {
                MetaText(Self.shownSummary(rows: rows.count, total: listingTotal, moreToLoad: canLoadMore), size: 11).fixedSize(horizontal: !wrapped, vertical: true)
            }
        }

        if hiddenWeaker > 0, !rows.isEmpty {
            Button("Show \(hiddenWeaker) weaker matches") { showWeaker = true; reload() }
                .buttonStyle(DSBareButtonStyle(radius: Theme.Radius.s))
                .font(Theme.Font.body(11.5, .semibold))
                .foregroundStyle(Theme.gold)
                .fixedSize()
        }
    }

    /// Multi-select toggle. Tiles render with check-boxes; the selection actions and "Done"
    /// appear in place of the normal action set.
    @ViewBuilder
    private var modeControls: some View {
        if selectMode {
            MetaText("\(checkedFiles.count) selected", size: 11).fixedSize()
            selectionActions
            Button {
                if !checkedFiles.isEmpty { bulkTagSheetOpen = true }
            } label: { Label("Tag selected", systemImage: "tag.fill").fixedSize() }
            .buttonStyle(DSPrimaryButtonStyle(height: 28))
            .fixedSize()
            .disabled(checkedFiles.isEmpty)
            .help(checkedFiles.isEmpty ? "Click files to choose them first" : "Add tags to the chosen files")
            .readOnlyGated(engine.readOnlyGate.reasonIfAll(checkedFiles.values.map(\.url)))
            Button("Done") {
                selectMode = false
                checkedFiles.removeAll()
            }
            .buttonStyle(DSSecondaryButtonStyle(height: 28))
            .fixedSize()
            .keyboardShortcut(pageActive ? KeyboardShortcut(.escape, modifiers: []) : nil)
        } else {
            Button { selectMode = true } label: { Label("Select", systemImage: "checkmark.square").fixedSize() }
            .buttonStyle(DSSecondaryButtonStyle(height: 28))
            .fixedSize()
            .help("Choose several files, then tag them all at once")
        }

        // Bulk rename starts from the Deep Analyze tab; only "Undo last rename" lives here.
        if lastBatchAvailable {
            Button(action: undoLastBatch) { Label("Undo last rename", systemImage: "arrow.uturn.backward") }
            .buttonStyle(DSAccentOutlineButtonStyle(height: 28))
            .help("Reverse the most recent rename batch")
        }

        if lastTagBatchAvailable {
            Button(action: undoLastTagBatch) { Label("Undo last tags", systemImage: "arrow.uturn.backward") }
            .buttonStyle(DSAccentOutlineButtonStyle(height: 28))
            .help("Remove only the tags FileID added in the most recent bulk tag batch")
        }
    }

    /// Select all / Clear and the hand-off to Chat for the checked files.
    @ViewBuilder
    private var selectionActions: some View {
        let allShown = !rows.isEmpty && rows.allSatisfy { checkedFiles[$0.id] != nil }
        Button(allShown ? "Clear" : "Select all") {
            if allShown { checkedFiles.removeAll() } else { for row in rows { checkedFiles[row.id] = row } }
        }
        .buttonStyle(.dsGhost)
        .fixedSize()
        .help(allShown ? "Unselect every file" : "Select every file shown (⇧-click selects a range, ⌘-click adds one)")
        .accessibilityLabel(allShown ? "Clear the selection" : "Select every file shown")
        Button { askAboutChecked() } label: { Label("Ask about \(checkedFiles.count)", systemImage: "bubble.left.and.text.bubble.right").fixedSize() }
            .buttonStyle(DSSecondaryButtonStyle(height: 28))
            .fixedSize()
            .disabled(checkedFiles.isEmpty)
            .help(checkedFiles.isEmpty ? "Select files first" : "Open Chat with only these files attached")
            .accessibilityLabel("Ask Chat about the \(Plural.noun(checkedFiles.count, "selected file", "selected files"))")
    }

    private func toggleCheck(_ row: FileRow) {
        if checkedFiles[row.id] != nil { checkedFiles[row.id] = nil } else { checkedFiles[row.id] = row }
        checkAnchor = row.id
    }

    /// ⇧-click: every file between the last one clicked and this one.
    private func checkRange(_ row: FileRow) {
        let anchor = checkAnchor ?? paneSelectedID ?? row.id
        guard let from = rows.firstIndex(where: { $0.id == anchor }), let to = rows.firstIndex(where: { $0.id == row.id }) else { return toggleCheck(row) }
        selectMode = true
        for item in rows[min(from, to)...max(from, to)] { checkedFiles[item.id] = item }
        checkAnchor = row.id
    }

    private func askAboutChecked() {
        let ordered = rows.filter { checkedFiles[$0.id] != nil } + checkedFiles.values.filter { row in !rows.contains { $0.id == row.id } }
        ChatHandoff.shared.askAbout(ordered.map(\.id), kinds: ordered.map(\.kind))
    }

    private func refreshBulkState() {
        lastBatchAvailable = (BulkRenameSheet.loadLastBatch()?.isEmpty == false)
        lastTagBatchAvailable = (BulkTagSheet.loadLastBatch()?.isEmpty == false)
    }

    private func undoLastBatch() {
        guard let batch = BulkRenameSheet.loadLastBatch(), !batch.isEmpty else { return }
        Task {
            let result = await CatalogWrites.undoRenames(batch, engine: engine, store: store)
            if result.failed == 0 && result.skipped == 0 {
                BulkRenameSheet.clearLastBatch()
            }
            undoStatus = "Put back \(result.undone) original name\(result.undone == 1 ? "" : "s")"
                + (result.skipped > 0 ? " · \(result.skipped) skipped because the file moved or changed" : "")
                + (result.failed > 0 ? " · \(result.failed.formatted()) couldn’t be renamed back" : "")
            editEpoch += 1   // refresh tiles (renamed files) even mid-scan
            refreshBulkState()
            reload()
        }
    }

    private func undoLastTagBatch() {
        guard let batch = BulkTagSheet.loadLastBatch(), !batch.isEmpty else { return }
        let storeRef = store
        Task.detached(priority: .userInitiated) {
            let result = TagWriter.undoBulkAdd(batch)
            await MainActor.run {
                if result.failed == 0 && result.skipped == 0 {
                    BulkTagSheet.clearLastBatch()
                }
                undoStatus = "Removed tags from \(result.undone) file\(result.undone == 1 ? "" : "s")"
                    + (result.skipped > 0 ? " · \(result.skipped) skipped because the file moved or changed" : "")
                    + (result.failed > 0 ? " · \(result.failed.formatted()) couldn’t be changed" : "")
                    + (result.firstError.map { " — \($0)" } ?? "")
                editEpoch += 1   // refresh tile dots even mid-scan
                refreshBulkState()
                storeRef.notifyChanged()
                reload()
            }
        }
    }

    /// The listing can load a moment before the store's file count catches up after a scan;
    /// the total never reads lower than the rows already drawn. A search or kind filter has no cheap total, so it says how many are loaded, with "+" while more pages wait.
    static func shownSummary(rows: Int, total: Int?, moreToLoad: Bool = false, short: Bool = false) -> String {
        guard let known = total else {
            let loaded = rows.formatted() + (moreToLoad ? "+" : "")
            return short ? loaded : "\(loaded) shown"
        }
        let shownOf = max(known, rows)
        return short ? "\(rows.formatted())/\(shownOf.formatted())" : "\(rows.formatted()) of \(shownOf.formatted()) shown"
    }

    /// The scroll bar only spans the rows loaded so far; this says how many more wait below and offers the jump to the last file.
    static func moreBelowNote(loaded: Int, total: Int?) -> String? {
        guard let total, total > loaded else { return total == nil ? "More files below · Load all" : nil }
        return "\(loaded.formatted()) of \(total.formatted()) loaded · Load all"
    }

    /// "3 of 472" once the listing's size is known; "3 of 300+" while more pages remain unloaded and the size isn't.
    static func previewPosition(index: Int, loaded: Int, moreToLoad: Bool, knownTotal: Int?) -> String {
        let position = (index + 1).formatted()
        guard moreToLoad else { return "\(position) of \(loaded.formatted())" }
        if let knownTotal { return "\(position) of \(max(knownTotal, loaded).formatted())" }
        return "\(position) of \(loaded.formatted())+"
    }

    /// The whole listing's size when it is the plain kind listing: a search, similarity seed or narrowed kind has no cheap total.
    private var listingTotal: Int? {
        guard similarSeed == nil, searchText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              kindFilter == nil || kindFilter == ReadStore.unreadableFilter else { return nil }
        return shownTotal
    }

    /// Files the current listing draws from: unreadable files appear only under their own filter.
    private var shownTotal: Int {
        kindFilter == ReadStore.unreadableFilter ? store.scopedUnreadableFiles : max(0, store.scopedTotalFiles - store.scopedUnreadableFiles)
    }

    private var unreadableKind: [(label: String, value: String?)] {
        guard store.scopedUnreadableFiles > 0 || kindFilter == ReadStore.unreadableFilter else { return [] }
        return [(label: "Unreadable \(store.scopedUnreadableFiles.formatted())", value: ReadStore.unreadableFilter)]
    }

    private var kindFilterLabel: String? {
        switch kindFilter {
        case "image": "Images"
        case "video": "Videos"
        case "doc": "Docs"
        case "pdf": "PDFs"
        case "audio": "Audio"
        case "model": "3D Models"
        case "other": "Other"
        default: nil
        }
    }

    @ViewBuilder
    private var kindPicker: some View {
        let kinds: [(label: String, value: String?)] = [
            ("All",      nil),
            ("Images",   "image"),
            ("Videos",   "video"),
            ("Docs",     "doc"),
            ("PDFs",     "pdf"),
            ("Audio",    "audio"),
            ("3D Models", "model")
        ] + (store.scopedOtherFiles > 0 || kindFilter == "other" ? [(label: "Other", value: "other")] : []) + unreadableKind
        HStack(spacing: 0) {
            ForEach(Array(kinds.enumerated()), id: \.offset) { _, k in
                let active = kindFilter == k.value
                Button {
                    withAnimation(Theme.spring) {
                        kindFilterRaw = k.value ?? ""
                    }
                } label: {
                    Text(k.label)
                        .font(Theme.Font.body(12.5, active ? .semibold : .medium, fixed: true))
                        .foregroundStyle(active ? Theme.onGold : Theme.text2)
                        .lineLimit(1).fixedSize()
                        .padding(.horizontal, 12)
                        .frame(height: Theme.Metrics.control)
                        .background(active ? Theme.gold : Color.clear, ignoresSafeAreaEdges: [])
                        .contentShape(Rectangle())
                }
                .buttonStyle(DSBareButtonStyle(radius: Theme.Radius.s))
                .accessibilityAddTraits(active ? .isSelected : [])
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.s, style: .continuous)).overlay(RoundedRectangle(cornerRadius: Theme.Radius.s, style: .continuous).stroke(Theme.hairlineStrong, lineWidth: 1))
    }

    // MARK: - Grid

    @ViewBuilder
    private var listing: some View {
        if layout == .list {
            LibraryListTable(
                rows: rows,
                tagsByFile: tagsByFile,
                selectMode: selectMode,
                checkedIDs: Set(checkedFiles.keys),
                selectedID: previewSelectedID ?? paneSelectedID,
                refreshToken: pageActive ? tileRefreshToken : shownTileToken,
                contentVersion: rowsEpoch,
                scrollToTopToken: scrollToTopToken,
                scrollToEndToken: scrollToEndToken,
                textSize: ContentTextScale.shared.size,
                offline: offlineRoots,
                sort: sort,
                onSort: { key in
                    let next = sort.choosing(key)
                    sortKeyRaw = next.key.rawValue
                    sortAscending = next.ascending
                },
                onSelect: { paneSelectedID = $0.id },
                onOpen: { openPreview($0) },
                onToggleCheck: toggleCheck,
                onFindSimilar: { similarSeed = $0 },
                onNearEnd: { loadMore() },
                onJumpToEnd: { jumpToEnd() },
                onJumpToStart: { scrollToTopToken += 1 },
                onClearSelection: { paneSelectedID = nil },
                onRangeCheck: checkRange,
                onCommandCheck: { row in selectMode = true; toggleCheck(row) },
                onAtTopChange: { atTop in if gridAtTop != atTop { gridAtTop = atTop } })
        } else {
            LibraryCollectionGrid(
                rows: rows,
                tagsByFile: tagsByFile,
                selectMode: selectMode,
                checkedIDs: Set(checkedFiles.keys),
                selectedID: previewSelectedID ?? paneSelectedID,
                refreshToken: pageActive ? tileRefreshToken : shownTileToken,
                contentVersion: rowsEpoch,
                scrollToTopToken: scrollToTopToken,
                scrollToEndToken: scrollToEndToken,
                textSize: ContentTextScale.shared.size,
                offline: offlineRoots,
                sort: sort,
                onSelect: { paneSelectedID = $0.id },
                onOpen: { openPreview($0) },
                onToggleCheck: toggleCheck,
                onFindSimilar: { similarSeed = $0 },
                onNearEnd: { loadMore() },
                onJumpToEnd: { jumpToEnd() },
                onJumpToStart: { scrollToTopToken += 1 },
                onClearSelection: { paneSelectedID = nil },
                onRangeCheck: checkRange,
                onCommandCheck: { row in selectMode = true; toggleCheck(row) },
                onAtTopChange: { atTop in if gridAtTop != atTop { gridAtTop = atTop } })
        }
    }

    @ViewBuilder
    private var grid: some View {
        listing
        .overlay(alignment: .bottom) {
            if loadingMore {
                ProgressView().controlSize(.small).padding(.bottom, 12)
            } else if canLoadMore, similarSeed == nil, let note = Self.moreBelowNote(loaded: rows.count, total: listingTotal) {
                Button { jumpToEnd() } label: { Text(note) }
                    .buttonStyle(DSSecondaryButtonStyle(height: 26))
                    .background(Theme.surfaceBase, in: RoundedRectangle(cornerRadius: Theme.Radius.s))
                    .shadow(color: .black.opacity(0.35), radius: 8, y: 3)
                    .padding(.bottom, 10)
                    .help("Load the rest of the listing and scroll to its last file (End).")
            }
        }
        .overlay(alignment: .top) {
            if newFilesWaiting {
                Button { scrollToTopToken += 1; gridAtTop = true; reload(firstPageOnly: true) } label: { Label("New files · Show", systemImage: "arrow.up") }
                    .buttonStyle(DSPrimaryButtonStyle(height: 28))
                    .shadow(color: .black.opacity(0.35), radius: 8, y: 3)
                    .padding(.top, 10)
                    .help("The scan found more files. Show them at the top of the list.")
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .animation(Theme.springStandard, value: newFilesWaiting)
        // One stable sheet. `isPresented` stays true across navigation so the
        // sheet keeps identity; the displayed file is driven by selectedID.
        .sheet(isPresented: Binding(
            get: { previewSelectedID != nil },
            set: {
                if !$0 {
                    if paneSelectedID != nil { paneSelectedID = previewSelectedID }
                    previewSelectedID = nil
                    refreshBulkState()
                }
            }
        )) {
            FilePreviewSheet(siblings: previewSiblings,
                              indexByID: previewIndex,
                              selectedID: $previewSelectedID,
                              moreToLoad: canLoadMore, knownTotal: listingTotal,
                              store: store, engine: engine,
                              onEdit: { editEpoch += 1; refreshBulkState() },
                              onNearEnd: { loadMore() })
        }
    }

    @ViewBuilder
    private var empty: some View {
        if store.scopedTotalFiles == 0 {
            if !store.countersAvailable {
                EmptyStateView(icon: "hourglass", title: "Opening your library",
                               message: "FileID is counting the files it has already read.")
            } else if scanActive {
                EmptyStateView(icon: "hourglass", title: "Reading your files",
                               message: "Files appear here as the scan reads them.")
            } else if store.totalFiles > 0 {
                EmptyStateView(icon: "folder", title: "No files in this location yet",
                               message: "Choose All locations in the folder menu at the top, or scan this location again.")
            } else if let url = pickedURL {
                EmptyStateView(icon: "folder.badge.plus", title: "No files yet",
                               message: "Press Scan in the sidebar to read \(url.lastPathComponent) and see its files here. Nothing is moved or changed.")
            } else {
                EmptyStateView(icon: "folder.badge.plus", title: "No files yet",
                               message: "Choose a folder for FileID to read. Nothing is moved or changed.",
                               primaryAction: (label: "Choose a folder", run: pickFolder))
            }
        } else {
            if hiddenWeaker > 0 {
                EmptyStateView(
                    icon: "magnifyingglass",
                    title: "No matches for \u{201C}\(shownQuery)\u{201D}",
                    message: "Nothing has that in its name, tags or text, and no picture matches it well. \(hiddenWeaker) weaker look-alikes were set aside.",
                    primaryAction: (label: "Show \(hiddenWeaker) weaker matches", run: { showWeaker = true; reload() })
                )
            } else if !shownQuery.isEmpty, visualSummary == "No matches" {
                EmptyStateView(
                    icon: "magnifyingglass",
                    title: "No matches for \u{201C}\(shownQuery)\u{201D}",
                    message: kindFilterLabel.map { "Nothing in \($0) has that in its name, tags or text, and no picture matches it. Try other words, or choose All." }
                        ?? "Nothing has that in its name, tags or text, and no picture matches it. Try other words."
                )
            } else {
                EmptyStateView(
                    icon: "magnifyingglass",
                    title: "No matches",
                    message: "Nothing matches this filter. Try other words, or choose All to see every file."
                )
            }
        }
    }

    // MARK: - Data

    /// Open the full-screen preview for `row`. Arrow keys walk the rows the
    /// grid has loaded; nearing the end pages more in, exactly as scrolling does.
    private func openPreview(_ row: FileRow) {
        setPreviewSiblings(rows)
        previewSelectedID = row.id
    }

    private func setPreviewSiblings(_ list: [FileRow]) {
        previewSiblings = list
        previewIndex = Dictionary(list.enumerated().map { ($1.id, $0) }, uniquingKeysWith: { first, _ in first })
    }

    private func refreshOpenPreview() {
        guard let id = previewSelectedID,
              let index = previewIndex[id], previewSiblings.indices.contains(index),
              let updated = store.files(forFileIDs: [id]).first else { return }
        previewSiblings[index] = updated
    }

    private func reload(firstPageOnly: Bool = false) {
        // Off the MainActor: similarity and semantic search scan clip_embeddings (O(N·512)) and keyword queries join several tables, which is multi-second on a 50k library. Latest-wins: cancel any in-flight reload.
        let seed = similarSeed
        let query = searchText
        if query.trimmingCharacters(in: .whitespacesAndNewlines) != shownQuery { showWeaker = false }
        let kind = kindFilter
        let encoderReady = CLIPModelInstaller.shared.textEncoderReady
        let sort = self.sort
        let sameListing = seed == nil && listedQuery.map { $0 == query && $1 == kind && $2 == sort } == true
        let plan = LibraryReload.plan(loaded: rows.count, sameListing: sameListing, firstPageOnly: firstPageOnly,
                                      searching: !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, complete: !canLoadMore)
        let want = plan.want
        let loadedRows = plan.keepsTail ? rows : []
        let loadedCursor = pageCursor, couldLoadMore = canLoadMore
        newFilesWaiting = false
        reloadTask?.cancel()
        loadMoreTask?.cancel()
        loadingMore = false
        visualSearchPending = false
        #if DEBUG
        let reloadBegan = ContinuousClock.now
        #endif
        reloadTask = Task { @MainActor in
            defer { if !Task.isCancelled { visualSearchPending = false } }
            var newRows: [FileRow]
            var newCursor: LibraryCursor?
            var pageable = false
            var summary: String?
            var keptTail = false
            var headCursor: LibraryCursor?
            var hidden = 0
            var problem: SearchProblem?
            if let seed {
                visualSearchPending = true
                let response = await catalogSearch(seedID: seed.id)
                guard !Task.isCancelled else { return }
                if let response, response.status == "ok" {
                    newRows = await store.catalogFilesAsync(ids: response.hits.map(\.fileID), kindFilter: kind)
                } else {
                    newRows = []
                    problem = Self.searchProblem(response, similar: true)
                }
            } else {
                #if DEBUG
                let clock = ContinuousClock(), began = clock.now
                #endif
                let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
                let visualTask = trimmed.count >= 3 && encoderReady && kind != ReadStore.unreadableFilter
                    ? Task { @MainActor in await visualHalf(of: trimmed) } : nil
                let first = await store.filesPageAsync(limit: want, search: query, kindFilter: kind, sort: sort)
                newRows = first.rows
                newCursor = first.cursor
                headCursor = first.cursor
                pageable = newRows.count == want
                if plan.keepsTail, pageable, let spliced = LibraryReload.splice(head: newRows, onto: loadedRows) {
                    keptTail = true
                    pageable = couldLoadMore
                    newCursor = loadedCursor
                    newRows = spliced
                }
                if let visualTask {
                    guard !Task.isCancelled else { visualTask.cancel(); return }
                    rows = newRows
                    rowsEpoch &+= 1
                    visualSearchPending = true
                    #if DEBUG
                    let keywordMs = (clock.now - began).milliseconds
                    #endif
                    let half = await withTaskCancellationHandler { await visualTask.value } onCancel: { visualTask.cancel() }
                    if let half, !Task.isCancelled {
                        let response = half.response
                        #if DEBUG
                        if SelfShot.isActive { FileHandle.standardError.write(Data("self-shot: visual search [\(trimmed)] keyword \(keywordMs) ms embed \(half.embedMs) ms engine \(half.engineMs) ms total \((clock.now - began).milliseconds) ms\n".utf8)) }
                        #endif
                        guard !Task.isCancelled else { return }
                        if let response, response.status == "ok" {
                            #if DEBUG
                            if SelfShot.isActive { FileHandle.standardError.write(Data("self-shot: search reply status=\(response.status) hits=\(response.hits.count) message=\(response.message ?? "nil")\n".utf8)) }
                            #endif
                            let keywordRows = newRows
                            let engineRows = await store.catalogFilesAsync(ids: response.hits.map(\.fileID), kindFilter: kind)
                            let message = kind == nil ? response.message
                                : LibrarySearchOutcome.narrowed(message: response.message, hitIDs: response.hits.map(\.fileID),
                                                                keptIDs: Set(engineRows.map(\.id))) ?? response.message
                            let decision = LibrarySearchOutcome.decide(message: message, keywordCount: keywordRows.count, showWeaker: showWeaker)
                            switch decision.source {
                            case .engine:
                                let known = Set(engineRows.map(\.id))
                                newRows = LibrarySearchOutcome.promotingNameMatches(engineRows + (decision.addKeywordRows ? keywordRows.filter { !known.contains($0.id) } : []), query: trimmed)
                            case .keyword:
                                newRows = keywordRows
                            }
                            pageable = false
                            summary = decision.label
                            hidden = decision.hiddenWeaker
                            problem = Self.pausedSearchProblem(response.message)
                        } else {
                            problem = Self.searchProblem(response, similar: false)
                        }
                    }
                }
            }
            guard !Task.isCancelled else { return }
            // One chip-tag query for every visible tile, off-main.
            let headCount = keptTail ? want : newRows.count
            let ids = Array(newRows.prefix(Self.tagChunk).map { $0.id })
            let laterIDs = newRows[min(Self.tagChunk, headCount)..<headCount].map { $0.id }
            let tags = await Task.detached(priority: .userInitiated) { [store] in
                store.topVisionTagsBulk(forFileIDs: ids, limit: 4)
            }.value
            guard !Task.isCancelled else { return }
            if rows.isEmpty { gridAtTop = true }
            rows = newRows
            // The file counts lag the listing mid-scan: ask for them again so the page header agrees with the grid.
            if LibraryCounters.needsRefresh(isSimilaritySeed: seed != nil, kind: kind, query: query, listedRows: newRows.count, scopedTotalFiles: store.scopedTotalFiles) { store.refreshCounters() }
            if keptTail { tagsByFile.merge(tags) { _, new in new } } else { tagsByFile = tags }
            rowsEpoch &+= 1
            canLoadMore = pageable
            pageCursor = newCursor
            visualSummary = summary
            hiddenWeaker = hidden
            shownQuery = query.trimmingCharacters(in: .whitespacesAndNewlines)
            searchProblem = problem
            listedQuery = seed == nil ? (query, kind, sort) : nil
            #if DEBUG
            if SelfShot.isActive { FileHandle.standardError.write(Data("self-shot: reload showed \(rows.count) rows in \((ContinuousClock.now - reloadBegan).milliseconds) ms\n".utf8)) }
            #endif
            if !laterIDs.isEmpty { await fillTags(for: laterIDs, query: query, kind: kind, sort: sort) }
            if keptTail { await recheckTail(after: headCount, head: Array(newRows.prefix(headCount)), headCursor: headCursor, query: query, kind: kind, sort: sort) }
            #if DEBUG
            if SelfShot.isActive { FileHandle.standardError.write(Data("self-shot: reload settled with \(rows.count) rows after \((ContinuousClock.now - reloadBegan).milliseconds) ms\n".utf8)); SelfShot.jumpFinished = true }
            #endif
        }
    }

    /// The rows past a refreshed head were loaded before the refresh: check them against the catalog by id in the background, then swap the fresh copies in with one update. A listing whose size no longer matches took in rows somewhere in that tail, so it falls back to the head and pages on from there.
    private func recheckTail(after headCount: Int, head: [FileRow], headCursor: LibraryCursor?, query: String, kind: String?, sort: LibrarySort) async {
        let tail = Array(rows.dropFirst(headCount))
        var fresh: [Int64: FileRow] = [:]
        var start = 0
        while start < tail.count {
            let chunk = tail[start..<min(start + LibraryReload.recheckChunk, tail.count)].map(\.id)
            start += chunk.count
            fresh.merge(await store.listedRowsAsync(ids: chunk, kindFilter: kind)) { first, _ in first }
            guard !Task.isCancelled, query == searchText, kind == kindFilter, sort == self.sort else { return }
        }
        guard let size = await store.listingCountAsync(kindFilter: kind), !Task.isCancelled,
              query == searchText, kind == kindFilter, sort == self.sort else { return }
        #if DEBUG
        if SelfShot.isActive { FileHandle.standardError.write(Data("self-shot: reload tail re-check of \(tail.count) rows done, listing \(size)\n".utf8)) }
        #endif
        let updated = LibraryReload.applying(fresh, checked: Set(tail.map(\.id)), to: rows)
        if updated.count != size, !canLoadMore {
            rows = head
            canLoadMore = true
            pageCursor = headCursor
            rowsEpoch &+= 1
        } else if updated != rows {
            rows = updated
            rowsEpoch &+= 1
        }
    }

    private func resumeVisualSearch() {
        Task { @MainActor in
            let listing = await TakeRequests.send(engine, CatalogRequest(requestID: UUID().uuidString, action: "jobs"), timeout: 10)
            guard let job = listing?.jobs.first(where: { $0.kind == "catalogIndex" && $0.state == "paused" }) else { return }
            let resumed = await TakeRequests.send(engine, CatalogRequest(requestID: UUID().uuidString, action: "resumeJob", jobID: job.id), timeout: 10)
            guard resumed?.status == "ok" else { return }
            searchProblem = nil
            reload()
        }
    }

    /// The engine's visual search, kept to the chosen location before its cut.
    private func catalogSearch(query: String? = nil, vector: [Float]? = nil, seedID: Int64? = nil) async -> CatalogResponse? {
        guard let rootID = store.scope?.root.id else { return await engine.searchCatalog(query: query, vector: vector, seedID: seedID) }
        for _ in 0..<120 {
            let request = CatalogRequest(requestID: UUID().uuidString, action: "search", query: query, fileID: seedID,
                                         searchMode: seedID == nil ? "hybrid" : "semantic", queryVector: vector,
                                         embeddingModel: vector == nil ? nil : CLIPEmbeddingSpace.modelID, limit: LibrarySearchOutcome.resultLimit, rootID: rootID, resultScope: "files")
            guard let response = await TakeRequests.send(engine, request, timeout: 10) else { return nil }
            if response.status != "indexing" { return response }
            do { try await Task.sleep(for: .seconds(1)) } catch { return nil }
        }
        return nil
    }

    /// The picture half of a search: the query's CLIP vector, then the engine's visual search. It starts beside the keyword listing so the two run together.
    private func visualHalf(of text: String) async -> (response: CatalogResponse?, embedMs: Int, engineMs: Int)? {
        let clock = ContinuousClock(), began = clock.now
        guard let vector = await engine.embedTextQuery(text), !Task.isCancelled else { return nil }
        let embedded = clock.now
        let response = await catalogSearch(query: text, vector: vector)
        return (response, (embedded - began).milliseconds, (clock.now - embedded).milliseconds)
    }

    private func loadMore() { loadPages(untilEnd: false) }

    /// End and Command-Down: the rest of the listing loads in big pages, tags afterwards, and the view lands on the last row.
    private func jumpToEnd() {
        guard canLoadMore, similarSeed == nil else {
            scrollToEndToken &+= 1
            #if DEBUG
            SelfShot.jumpFinished = true
            #endif
            return
        }
        loadMoreTask?.cancel()
        loadingMore = false
        loadPages(untilEnd: true)
    }

    private func loadPages(untilEnd: Bool) {
        guard canLoadMore, !loadingMore, similarSeed == nil else { return }
        loadingMore = true
        let query = searchText, kind = kindFilter, sort = self.sort
        loadMoreTask = Task { @MainActor in
            defer { if !Task.isCancelled { loadingMore = false } }
            #if DEBUG
            let clock = ContinuousClock(), began = clock.now, startRows = rows.count
            #endif
            var untagged: [Int64] = []
            repeat {
                let offset = rows.count, cursor = pageCursor
                let limit = untilEnd ? LibraryPageSizes.jump : LibraryPageSizes.scroll(loaded: offset)
                #if DEBUG
                let pageStart = clock.now
                #endif
                let loaded = await store.filesPageAsync(offset: cursor == nil ? offset : 0, limit: limit, after: cursor, search: query, kindFilter: kind, sort: sort)
                let page = loaded.rows
                #if DEBUG
                let queried = clock.now
                #endif
                guard !Task.isCancelled, query == searchText, kind == kindFilter, sort == self.sort, offset == rows.count else { return }
                pageCursor = loaded.cursor ?? cursor
                var tags: [Int64: [String]] = [:]
                if untilEnd {
                    untagged += page.map(\.id)
                } else {
                    let ids = page.map(\.id)
                    tags = await Task.detached(priority: .userInitiated) { [store] in
                        store.topVisionTagsBulk(forFileIDs: ids, limit: 4)
                    }.value
                    guard !Task.isCancelled, offset == rows.count else { return }
                }
                let known = Set(rows.map(\.id))
                let fresh = page.filter { !known.contains($0.id) }
                rows.append(contentsOf: fresh)
                tagsByFile.merge(tags) { _, new in new }
                rowsEpoch &+= 1
                if previewSelectedID != nil {
                    setPreviewSiblings(previewSiblings + fresh.filter { previewIndex[$0.id] == nil })
                }
                canLoadMore = page.count == limit
                #if DEBUG
                if SelfShot.isActive, untilEnd { FileHandle.standardError.write(Data("self-shot: page of \(page.count) at \(offset): query \((queried - pageStart).milliseconds) ms, append \((clock.now - queried).milliseconds) ms\n".utf8)) }
                #endif
            } while untilEnd && canLoadMore
            if untilEnd {
                scrollToEndToken &+= 1
                #if DEBUG
                SelfShot.jumpFinished = true
                if SelfShot.isActive { FileHandle.standardError.write(Data("self-shot: jump to end loaded \(rows.count - startRows) more rows, \(rows.count) in all, in \((clock.now - began).milliseconds) ms\n".utf8)) }
                #endif
                await fillTags(for: untagged, query: query, kind: kind, sort: sort)
            }
        }
    }

    /// Chips for rows that arrived without their tags, from the bottom of the list up so the rows on screen fill first.
    private func fillTags(for ids: [Int64], query: String, kind: String?, sort: LibrarySort) async {
        var end = ids.count
        while end > 0 {
            let start = max(0, end - Self.tagChunk)
            let chunk = Array(ids[start..<end])
            end = start
            let tags = await Task.detached(priority: .utility) { [store] in
                store.topVisionTagsBulk(forFileIDs: chunk, limit: 4)
            }.value
            guard !Task.isCancelled, query == searchText, kind == kindFilter, sort == self.sort else { return }
            tagsByFile.merge(tags) { _, new in new }
            rowsEpoch &+= 1
        }
    }
}

// MARK: - Preview sheet
//
// Full-bleed preview + metadata panel + tags. Reveal-in-Finder.
struct FilePreviewSheet: View {
    /// The sheet must fit inside the smallest window; the 340-pt info panel still leaves the picture room.
    static let minimumWidth = WindowSizes.minimum.width - 60
    let siblings: [FileRow]              // for prev/next arrow nav
    /// Position of each sibling, built once when the list changes.
    let indexByID: [Int64: Int]
    @Binding var selectedID: Int64?
    /// True while the grid has more pages than the siblings loaded so far.
    let moreToLoad: Bool
    /// The listing's real size when the library already knows it.
    let knownTotal: Int?
    let store: ReadStore
    let engine: EngineClient
    private var offlineRoots: OfflineRoots { OfflineRoots(engine.libraryRoots) }
    /// Bump the parent's edit epoch so a Finder-tag edit / smart-name apply
    /// made in this sheet refreshes the underlying grid tile even mid-scan.
    var onEdit: () -> Void = {}
    var onNearEnd: () -> Void = {}
    @Environment(\.dismiss) var dismiss
    @State private var preview: NSImage?
    @State private var previewFailed = false
    @State private var tags: [String] = []
    @State private var people: [String] = []
    @State private var renaming = false
    @State private var pendingRename: PendingPreviewRename?
    @AppStorage("preview.showInfo") private var showInfo = true
    /// Holds key focus so the arrow-key handlers fire; the tag field's
    /// focus is tracked separately to suppress nav while the user types.
    @FocusState private var keyFocus: Bool
    @FocusState private var tagFieldFocused: Bool

    /// Displayed file + its position, derived from selectedID so navigation
    /// mutates the shown file in place without swapping the sheet's identity.
    private var siblingIndex: Int? {
        guard let id = selectedID, let index = indexByID[id],
              siblings.indices.contains(index), siblings[index].id == id else { return nil }
        return index
    }
    private var file: FileRow? { siblingIndex.map { siblings[$0] } }

    private func step(_ delta: Int) {
        guard let idx = siblingIndex else { return }
        let t = idx + delta
        if t >= siblings.count - 8 { onNearEnd() }
        guard siblings.indices.contains(t) else { return }
        selectedID = siblings[t].id
    }

    var body: some View {
        Group {
            if let file {
                content(for: file)
            } else {
                Color.clear.onAppear { dismiss() }
            }
        }
        .confirmationDialog("Rename this file?", isPresented: Binding(
            get: { pendingRename != nil },
            set: { if !$0 { pendingRename = nil } }
        ), titleVisibility: .visible, presenting: pendingRename) { pending in
            Button("Rename") { applyRename(pending) }
            Button("Cancel", role: .cancel) {}
        } message: { pending in
            Text(pending.summary)
        }
    }

    /// Asks for the name in the saved Name style, the same way the suggested-names sheet does.
    private func prepareRename(_ file: FileRow) {
        guard !renaming else { return }
        renaming = true
        Task {
            defer { renaming = false }
            let naming = StyledNames.savedNaming()
            switch await StyledNames.rows(engine: engine, fileIDs: [file.id], naming: naming) {
            case .failed(let why):
                ToastCenter.shared.show(why)
            case .rows(let rows):
                let renames = NameStyle.renames(rows)
                guard let own = renames.first(where: { $0.fileID == file.id }) else {
                    ToastCenter.shared.show(rows.contains { $0.fileID == file.id && $0.canCheck }
                        ? "This file already has that name."
                        : "FileID has no name to suggest for this file yet.")
                    return
                }
                guard selectedID == file.id else { return }
                pendingRename = PendingPreviewRename(fileID: file.id, oldName: file.url.lastPathComponent, newName: own.newName,
                                                     renames: renames, rows: rows, naming: naming)
            }
        }
    }

    private func applyRename(_ pending: PendingPreviewRename) {
        guard !renaming else { return }
        renaming = true
        Task {
            let result = await CatalogWrites.applyNames(pending.renames, engine: engine, store: store)
            // Same journal slot as the bulk-rename sheet, so
            // Library's "Undo last rename" can revert it.
            BulkRenameSheet.saveLastBatch(result.renamed)
            await StyledNames.learn(engine: engine, shown: pending.rows, renamed: result.renamed, naming: pending.naming)
            renaming = false
            if result.renamed.isEmpty {
                ToastCenter.shared.show(result.firstError.map { "The file wasn’t renamed: \($0)" } ?? "The file wasn’t renamed. Try again in a moment.")
            } else {
                onEdit()
                dismiss()
            }
        }
    }

    @ViewBuilder
    private func content(for file: FileRow) -> some View {
        VStack(spacing: 0) {
            header(file)
            HStack(spacing: 0) {
                canvas(file)
                if showInfo {
                    VHairline()
                    infoPanel(file)
                        .frame(width: 340)
                        .transition(.move(edge: .trailing).combined(with: .opacity))
                }
            }
            .animation(Theme.springStandard, value: showInfo)
        }
        .frame(minWidth: FilePreviewSheet.minimumWidth, idealWidth: 1280, minHeight: 680, idealHeight: 820)
        .background(Theme.canvas, ignoresSafeAreaEdges: [])
        .preferredColorScheme(.dark)
        .focusable()
        .focusEffectDisabled()
        .focused($keyFocus)
        // Takes key focus so the arrow handlers fire without a click, and reclaims it when the
        // tag field lets go. The short delay lets the sheet join the responder chain first.
        .task {
            try? await Task.sleep(for: .milliseconds(50))
            keyFocus = true
        }
        .onChange(of: tagFieldFocused) { _, focused in
            if !focused { keyFocus = true }
        }
        // Sheet-level key handler — beats Button.keyboardShortcut for arrows
        // because focus lives on the sheet, not the nav buttons. Suppressed
        // while the tag field is focused so typing doesn't navigate.
        .onKeyPress(.leftArrow) {
            if tagFieldFocused { return .ignored }
            step(-1); return .handled
        }
        .onKeyPress(.rightArrow) {
            if tagFieldFocused { return .ignored }
            step(1); return .handled
        }
        .task(id: "\(file.id):\(file.vlmAnalyzedAt?.timeIntervalSince1970 ?? 0)") {
            // Larger preview, regenerated on navigation and after Deep Analyze updates the
            // row. Cleared first so the previous file's image never shows.
            preview = nil
            previewFailed = false
            tags = []
            people = []
            // A detached read doesn't inherit `.task` cancellation, so it is re-checked below.
            let fileID = file.id
            let loadedTags = await Task.detached { [store] in
                store.tags(forFileID: fileID)
            }.value
            guard !Task.isCancelled else { return }
            tags = loadedTags
            let loadedPeople = await Task.detached { [store] in store.personNames(forFileID: fileID) }.value
            guard !Task.isCancelled else { return }
            people = loadedPeople
            let offline = offlineRoots.isOffline(file.pathText)
            var image = file.kind == "image" && !offline ? await ThumbnailService.previewImage(for: file.url, maxPixelSize: 2400) : nil
            if image == nil { image = await ThumbnailService.shared.thumbnail(for: file.url, size: 1600) }
            if image == nil, offline { image = await ThumbnailService.shared.thumbnail(for: file.url, size: 256) }
            // ThumbnailService ignores cancellation; drop a slow load for a file the user already left.
            guard !Task.isCancelled else { return }
            preview = image
            previewFailed = image == nil
        }
    }

    private func header(_ file: FileRow) -> some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(file.url.lastPathComponent)
                    .font(Theme.Font.body(15, .semibold)).foregroundStyle(Theme.text1)
                    .lineLimit(1).truncationMode(.middle)
                PathLabel(path: file.url.deletingLastPathComponent().path, font: Theme.Font.mono(11), color: Theme.text3)
            }
            Spacer(minLength: 12)
            if siblings.count > 1, let index = siblingIndex {
                HStack(spacing: 2) {
                    iconButton("chevron.left", "Previous file (←)") { step(-1) }.disabled(index <= 0)
                    Text(LibraryView.previewPosition(index: index, loaded: siblings.count, moreToLoad: moreToLoad, knownTotal: knownTotal))
                        .font(Theme.Font.body(12.5)).monospacedDigit().foregroundStyle(Theme.text2)
                        .frame(minWidth: 70)
                    iconButton("chevron.right", "Next file (→)") { step(1) }.disabled(index >= siblings.count - 1)
                }
            }
            let offline = offlineRoots.isOffline(file.pathText)
            if file.kind == "image" { DeepAnalyzeButton(engine: engine, file: file).disabled(offline) }
            Button { NSWorkspace.shared.activateFileViewerSelecting([file.url]) } label: { Label("Finder", systemImage: "folder") }
                .buttonStyle(DSSecondaryButtonStyle(height: 28)).disabled(offline)
                .help(offline ? "Reconnect the drive to show this file in Finder" : "Show in Finder")
            Button { NSWorkspace.shared.open(file.url) } label: { Label("Open", systemImage: "arrow.up.right.square") }
                .buttonStyle(DSSecondaryButtonStyle(height: 28)).disabled(offline)
                .help(offline ? "Reconnect the drive to open this file" : "Open in the default app")
            iconButton("sidebar.right", showInfo ? "Hide info (⌘I)" : "Show info (⌘I)") { showInfo.toggle() }
                .keyboardShortcut("i", modifiers: .command)
            iconButton("xmark", "Close preview (Esc)") { dismiss() }
                .keyboardShortcut(.escape, modifiers: [])
        }
        .padding(.horizontal, 16)
        .frame(height: 56)
        .background(Theme.bg1, ignoresSafeAreaEdges: [])
        .overlay(alignment: .bottom) { Hairline() }
    }

    private func iconButton(_ symbol: String, _ help: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol).font(.system(size: 12, weight: .semibold)).foregroundStyle(Theme.text2)
                .frame(width: 28, height: 28)
        }
        .buttonStyle(.dsRow)
        .help(help)
        .accessibilityLabel(help.replacingOccurrences(of: #" \([^)]*\)$"#, with: "", options: .regularExpression))
    }

    @ViewBuilder
    private func canvas(_ file: FileRow) -> some View {
        Group {
            if offlineRoots.isOffline(file.pathText) {
                VStack(spacing: 14) {
                    if let preview {
                        Image(nsImage: preview).resizable().interpolation(.high).aspectRatio(contentMode: .fit)
                            .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.m, style: .continuous)).padding(.horizontal, 28).opacity(0.7)
                    }
                    Label("This file is offline", systemImage: "externaldrive.badge.xmark").font(Theme.Font.body(13, .medium)).foregroundStyle(Theme.text2)
                    MetaText("Reconnect the drive to see the full preview. Its tags, faces and descriptions are kept.")
                        .multilineTextAlignment(.center).padding(.horizontal, 28)
                }
            } else {
            switch file.kind {
            case "video": VideoPreview(url: file.url)
            case "audio": AudioPreview(url: file.url)
            case "pdf": PDFPreview(url: file.url)
            case "image":
                ZStack {
                    if let preview {
                        Image(nsImage: preview)
                            .resizable().interpolation(.high)
                            .aspectRatio(contentMode: .fit)
                            .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.m, style: .continuous))
                            .shadow(color: .black.opacity(0.5), radius: 20, y: 10)
                            .padding(28)
                            .transition(.opacity)
                    } else if previewFailed {
                        Image(systemName: "photo").font(.system(size: 28, weight: .light)).foregroundStyle(Theme.text3)
                    } else {
                        ProgressView().controlSize(.small)
                    }
                }
                .animation(Theme.quick, value: preview == nil)
            default: UniversalPreview(url: file.url)
            }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color.black.opacity(0.4), ignoresSafeAreaEdges: [])
    }

    private func infoPanel(_ file: FileRow) -> some View {
        ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 20) {
                infoSection("Details") {
                    FileDetailRows(file: file, people: people)
                }
                if let caption = file.vlmDescription, !caption.isEmpty {
                    infoSection("Description") {
                        Text(caption).font(Theme.Font.body(13)).foregroundStyle(Theme.text1)
                            .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                        if let model = file.vlmModel {
                            MetaText("Description written by AI on this Mac", size: 11)
                                .help(AIModelKind(rawValue: model)?.displayName ?? model)
                        }
                        if file.vlmInheritedFrom != nil {
                            MetaText("Same as a similar photo", size: 11)
                        }
                        if let proposed = file.vlmProposedName, !proposed.isEmpty {
                            HStack(spacing: 10) {
                                Image(systemName: "wand.and.rays").foregroundStyle(Theme.gold)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(StyledNames.suggestionLabel()).font(Theme.Font.body(11.5)).foregroundStyle(Theme.text3)
                                    Text("\(proposed).\(file.extension)").font(Theme.Font.mono(11.5)).foregroundStyle(Theme.gold)
                                        .lineLimit(2).textSelection(.enabled)
                                }
                                Spacer(minLength: 6)
                                Button("Rename…") { prepareRename(file) }
                                .buttonStyle(.dsSecondary)
                                .disabled(renaming)
                                .help("Renames the file using your Name style, after you confirm. Undo last rename at the top of Library puts the old name back.")
                                .readOnlyGated(engine.readOnlyGate.reasonIfAll([file.url]))
                            }
                            .padding(10)
                            .background(Theme.gold.opacity(0.06), in: RoundedRectangle(cornerRadius: Theme.Radius.m, style: .continuous))
                        }
                    }
                }
                if !tags.isEmpty {
                    infoSection("Tags") {
                        FlowLayout(spacing: 6) {
                            ForEach(TagLabel.unique(tags), id: \.self) { tag in
                                Text(tag).font(Theme.Font.body(11.5, .medium)).foregroundStyle(Theme.text2).lineLimit(1)
                                    .padding(.horizontal, 8).frame(height: 22)
                                    .background(Color.white.opacity(0.06), in: RoundedRectangle(cornerRadius: Theme.Radius.s, style: .continuous))
                            }
                        }
                    }
                }
                FinderTagsEditor(file: file, store: store, readOnlyReason: engine.readOnlyGate.reasonIfAll([file.url]), isFocused: $tagFieldFocused, onEdit: onEdit)
                DisclosureGroup {
                    VStack(spacing: 0) {
                        DetailRow("Path", file.pathText)
                        if file.hasText { DetailRow("Text", "Found in this file") }
                        if let phash = file.phash { DetailRow("Fingerprint", String(phash, radix: 16)) }
                        if let aesthetic = file.aesthetic { DetailRow("Quality", String(format: "%.2f", aesthetic)) }
                    }
                    .padding(.top, 6)
                } label: {
                    SectionLabel("Details for support")
                }
            }
            .padding(16)
        }
        .background(Theme.bg1.opacity(0.7), ignoresSafeAreaEdges: [])
    }

    private func infoSection<Content: View>(_ title: String, @ViewBuilder _ content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            SectionLabel(title)
            VStack(alignment: .leading, spacing: 8) { content() }
        }
    }

}

private struct DetailRow: View {
    let key: String
    let value: String
    var stacked = false
    init(_ key: String, _ value: String, stacked: Bool = false) { self.key = key; self.value = value; self.stacked = stacked }
    var body: some View {
        Group {
            if stacked {
                VStack(alignment: .leading, spacing: 2) {
                    Text(key).font(Theme.Font.body(12)).foregroundStyle(Theme.text3)
                    Text(value).font(Theme.Font.body(12.5)).foregroundStyle(Theme.text1).lineLimit(3).textSelection(.enabled)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            } else {
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Text(key).font(Theme.Font.body(12)).foregroundStyle(Theme.text3).frame(width: Theme.Font.scaled(70), alignment: .leading)
                    Text(value).font(Theme.Font.body(12.5)).foregroundStyle(Theme.text1).lineLimit(3).textSelection(.enabled)
                    Spacer(minLength: 0)
                }
            }
        }
        .padding(.vertical, 5)
        .overlay(alignment: .bottom) { Hairline(color: Theme.hairlineSoft) }
    }
}

private struct FileDetailRows: View {
    let file: FileRow
    let people: [String]
    var body: some View {
        DetailRow("Kind", FileKindLabel.detail(kind: file.kind, fileExtension: file.extension))
        if file.failed {
                    DetailRow("Status", ReadStore.isTimedOut(errorMessage: file.errorMessage)
                        ? "FileID ran out of time reading this file, so it has no tags, faces or text yet. It isn’t damaged."
                        : "Couldn’t be read, so it has no tags, faces or text. It may be damaged.")
                }
        if let date = file.displayDate { DetailRow("Captured", date.formatted(date: .abbreviated, time: .shortened)) }
        DetailRow("Size", ByteCountFormatter.string(fromByteCount: file.sizeBytes, countStyle: .file))
        if let camera = file.cameraModel, !camera.isEmpty { DetailRow("Camera", camera) }
        if !people.isEmpty { DetailRow("People", people.joined(separator: ", ")) }
        if let lat = file.locationLat, let lon = file.locationLon { DetailRow("Where it was taken", String(format: "%.4f, %.4f", lat, lon), stacked: true) }
    }
}

// MARK: - Finder tags editor

/// Inline tag editor: reads and writes the file's Finder tags via TagWriter, so changes show everywhere macOS exposes them.
private struct FinderTagsEditor: View {
    let file: FileRow
    let store: ReadStore
    var readOnlyReason: String?
    /// Bound to the preview sheet's tag-field focus so it can suppress
    /// arrow-key navigation while the user is typing a tag.
    var isFocused: FocusState<Bool>.Binding
    /// Notify the parent grid that this file's tags changed so its tile
    /// re-reads the Finder-tag dots — needed for refresh during a live scan.
    var onEdit: () -> Void = {}
    @State private var tags: [String] = []
    @State private var draft: String = ""
    @State private var error: String?
    // Serial chain for off-main tag edits: addTags/removeTags are a non-atomic xattr
    // read-modify-write, so each edit awaits the previous one.
    @State private var tagEditChain: Task<Void, Never>?
    // The file on screen now. `file` is captured by value in the edit closure, so a write
    // finishing after the user moved on checks this instead.
    @State private var displayedFileID: Int64?

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    SectionLabel("Finder tags")
                    Spacer()
                    MetaText("Shown in Finder and Spotlight", size: 11)
                }
                if tags.isEmpty {
                    Text("No Finder tags yet.")
                        .font(Theme.Font.body(12))
                        .foregroundStyle(Theme.text3)
                } else {
                    FlowLayout(spacing: 6) {
                        ForEach(tags, id: \.self) { tag in
                            tagPill(tag)
                        }
                    }
                }
                HStack(spacing: 6) {
                    TextField("Add tag…", text: $draft)
                        .textFieldStyle(.plain).font(Theme.Font.body(13.5)).padding(.horizontal, 10).frame(height: 30).background(Theme.well, in: RoundedRectangle(cornerRadius: Theme.Radius.s, style: .continuous)).overlay(RoundedRectangle(cornerRadius: Theme.Radius.s, style: .continuous).stroke(Theme.hairlineStrong, lineWidth: 1))
                        .font(Theme.Font.body(12))
                        .focused(isFocused)
                    Button("Add", action: addDraft)
                        .buttonStyle(DSSecondaryButtonStyle(height: 30))
                        .keyboardShortcut(.defaultAction)
                    .disabled(draft.trimmingCharacters(in: .whitespaces).isEmpty)
                        .readOnlyGated(readOnlyReason)
                }
                if let readOnlyReason { MetaText(readOnlyReason, size: 11) }
                if let e = error {
                    Text(e).font(Theme.Font.body(11.5)).foregroundStyle(Theme.warning)
                }
            }
        
        .task(id: file.id) {
            // Lets an in-flight tag write for the previous file see the user moved on (see runTagEdit).
            displayedFileID = file.id
            // Off the main thread: an xattr read on a network volume can stall the sheet.
            let url = file.url
            let result = await Task.detached { TagWriter.readTags(at: url) }.value
            // A detached read ignores `.task` cancellation; drop a stale result so it cannot overwrite a newer file's tags.
            guard !Task.isCancelled else { return }
            tags = result
            error = nil
        }
    }

    private func addDraft() {
        let trimmed = draft.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty else { return }
        // Clear the field SYNCHRONOUSLY (the value is captured in
        // `trimmed`) so a slow off-main write can't wipe the user's next-typed tag.
        draft = ""
        runTagEdit { try TagWriter.addTags([trimmed], at: $0) }
    }

    private func remove(_ tag: String) {
        runTagEdit { try TagWriter.removeTags([tag], at: $0) }
    }

    /// Runs the non-atomic xattr read-modify-write off the main thread, serialised through `tagEditChain` so two quick taps can't lose an edit.
    private func runTagEdit(_ write: @escaping @Sendable (URL) throws -> [String]) {
        let url = file.url
        let targetID = file.id
        let previous = tagEditChain
        tagEditChain = Task { @MainActor in
            _ = await previous?.value   // serialize: the prior edit's write has landed
            do {
                let updated = try await Task.detached { try write(url) }.value
                // The write (to `url`) always persists; only apply the result to the
                // editor's @State if it's still showing the file we edited — else the
                // user navigated away and this would clobber the new file's tags.
                if displayedFileID == targetID {
                    tags = updated
                    error = nil
                }
                store.notifyChanged()   // refresh Library tile tag-count
                onEdit()
            } catch {
                if displayedFileID == targetID {
                    self.error = error.localizedDescription
                }
            }
        }
    }

    @ViewBuilder
    private func tagPill(_ tag: String) -> some View {
        HStack(spacing: 4) {
            Image(systemName: "tag.fill")
                .font(.system(size: 9))
            Text(tag).font(Theme.Font.body(12))
            Button {
                remove(tag)
            } label: {
                Image(systemName: "xmark.circle.fill")
                    .font(.system(size: 11))
                    .foregroundStyle(Theme.text3)
            }
            .buttonStyle(DSBareButtonStyle(radius: Theme.Radius.s))
            .help("Remove this tag")
            .accessibilityLabel("Remove this tag")
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .dsBannerSurface(fill: Theme.gold.opacity(0.15), stroke: Theme.gold.opacity(0.3))
        .foregroundStyle(Theme.gold)
    }
}

/// Video preview: poster frame + Play button (hands off to the default
/// app). AVKit's NSViewRepresentable crashes on macOS 26 in SwiftUI's
/// eager sheet-branch metadata init.
private struct VideoPreview: View {
    let url: URL
    var body: some View { InlineMediaPlayer(url: url, isAudio: false) }
}

/// Audio plays in the sheet with the same native transport controls.
private struct AudioPreview: View {
    let url: URL
    var body: some View {
        VStack(spacing: 20) {
            Image(systemName: "waveform.circle.fill")
                .font(.system(size: 88, weight: .light))
                .foregroundStyle(Theme.gold)
            Text(url.lastPathComponent)
                .font(Theme.Font.body(14, .semibold)).foregroundStyle(Theme.text1)
                .lineLimit(1).truncationMode(.middle)
            InlineMediaPlayer(url: url, isAudio: true)
                .frame(maxWidth: 520, maxHeight: 64)
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Plays a file inside FileID with AVKit: starts paused on the first frame
/// and stops when the sheet moves on.
private struct InlineMediaPlayer: View {
    let url: URL
    let isAudio: Bool
    @State private var player: AVPlayer?
    @State private var failed = false

    var body: some View {
        ZStack {
            if let player {
                NativeVideoPlayer(player: player)
                    .clipShape(RoundedRectangle(cornerRadius: isAudio ? Theme.Radius.m : 0, style: .continuous))
            } else if failed {
                VStack(spacing: 8) {
                    Image(systemName: "exclamationmark.triangle").font(.system(size: 28)).foregroundStyle(Theme.warning)
                    Text(isAudio ? "This file can’t be played on this Mac." : "This video can’t be played on this Mac, so FileID has no preview of it.")
                        .font(Theme.Font.body(13)).foregroundStyle(Theme.text2)
                        .multilineTextAlignment(.center)
                }
            } else {
                ProgressView().controlSize(.small)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .task(id: url) {
            player?.pause()
            player = nil
            failed = false
            let asset = await MediaPlayback.playableAsset(url)
            guard !Task.isCancelled else { return }
            if let asset { player = AVPlayer(playerItem: AVPlayerItem(asset: asset)) } else { failed = true }
        }
        .onDisappear { player?.pause() }
    }
}

/// PDF preview: render the first page via PDFKit and show it as an
/// NSImage. PDFView wrapped in NSViewRepresentable crashes during
/// SwiftUI's eager switch-branch metadata init on macOS 26. The toolbar
/// hands the file to Preview.app for multi-page browsing.
private struct PDFPreview: View {
    let url: URL
    @State private var pageImage: NSImage?

    var body: some View {
        ZStack {
            Theme.well
            if let pageImage {
                Image(nsImage: pageImage)
                    .resizable()
                    .aspectRatio(contentMode: .fit)
                    .padding(20)
            } else {
                VStack(spacing: 8) {
                    Image(systemName: "doc.richtext")
                        .font(.system(size: 64))
                        .foregroundStyle(Theme.text3)
                    Text("Loading PDF…")
                        .font(Theme.Font.body(12))
                        .foregroundStyle(Theme.text3)
                }
            }
        }
        .task(id: url) {
            // Off the main thread — PDFDocument open + page render can
            // cost real time on a big PDF.
            if let data = await Task.detached(priority: .userInitiated, operation: { () -> Data? in
                guard let doc = PDFDocument(url: url),
                      let page = doc.page(at: 0) else { return nil }
                let bounds = page.bounds(for: .mediaBox)
                // Cap rendered size at 1600 px so giant scans don't OOM.
                let scale = min(1600 / max(bounds.width, bounds.height), 2.0)
                let img = page.thumbnail(of: CGSize(
                    width: bounds.width * scale,
                    height: bounds.height * scale
                ), for: .mediaBox)
                return img.tiffRepresentation
            }).value {
                pageImage = NSImage(data: data)
            }
        }
    }
}

/// Generic fallback: renders a 1024 px Quick Look thumbnail as NSImage.
/// Toolbar's "Open with default app" covers full-fidelity preview.
private struct UniversalPreview: View {
    let url: URL

    var body: some View {
        ZStack {
            Theme.well
            AsyncThumbnail(url: url, size: 1024, contentMode: .fit) {
                VStack(spacing: 10) {
                    Image(systemName: FileTypes.symbolName(forExtension: url.pathExtension))
                        .font(.system(size: 96, weight: .light))
                        .foregroundStyle(Theme.text3)
                    Text(url.lastPathComponent)
                        .font(Theme.Font.body(13.5))
                        .lineLimit(1).truncationMode(.middle)
                    Text("Open in default app for full preview")
                        .font(Theme.Font.body(11.5))
                        .foregroundStyle(Theme.text3)
                }
            }
            .padding(20)
        }
    }
}

// Tiny FlowLayout for tag pills (SwiftUI doesn't ship one).
struct FlowLayout: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxWidth = proposal.width ?? .infinity
        var width: CGFloat = 0; var height: CGFloat = 0; var rowHeight: CGFloat = 0
        for sv in subviews {
            let s = sv.sizeThatFits(.unspecified)
            if width + s.width > maxWidth {
                height += rowHeight + spacing
                width = 0; rowHeight = 0
            }
            width += s.width + spacing
            rowHeight = max(rowHeight, s.height)
        }
        height += rowHeight
        return CGSize(width: proposal.width ?? max(0, width - spacing), height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX; var y = bounds.minY; var rowHeight: CGFloat = 0
        for sv in subviews {
            let s = sv.sizeThatFits(.unspecified)
            if x + s.width > bounds.maxX {
                x = bounds.minX
                y += rowHeight + spacing
                rowHeight = 0
            }
            sv.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(s))
            x += s.width + spacing
            rowHeight = max(rowHeight, s.height)
        }
    }
}

// MARK: - Selected pane

/// Right-hand details for the clicked tile; double-click opens the full preview.
private struct LibrarySelectedPane: View {
    let row: FileRow
    let store: ReadStore
    let engine: EngineClient
    var offline = false
    let onOpen: () -> Void
    let onFindSimilar: () -> Void
    let onClose: () -> Void
    @Environment(\.pageActive) private var pageActive
    @State private var thumbnail: NSImage?
    @State private var tags: [String] = []
    @State private var people: [String] = []

    var body: some View {
        ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 14) {
                HStack {
                    SectionLabel("Selected")
                    Spacer()
                    Button(action: onClose) {
                        Image(systemName: "xmark").font(.system(size: 10, weight: .semibold)).foregroundStyle(Theme.text3)
                            .frame(width: Theme.Metrics.hitTarget, height: Theme.Metrics.hitTarget)
                    }
                    .buttonStyle(.dsRow)
                    .keyboardShortcut(pageActive ? .cancelAction : nil)
                    .help("Close details")
                    .accessibilityLabel("Close details")
                }
                ZStack {
                    Color.black.opacity(0.35)
                    if let thumbnail {
                        Image(nsImage: thumbnail).resizable().aspectRatio(contentMode: .fit)
                    } else {
                        Image(systemName: FileKind.symbolName(forKind: row.kind)).font(.system(size: 28, weight: .light)).foregroundStyle(Theme.text3)
                    }
                }
                .aspectRatio(16.0 / 10.0, contentMode: .fit)
                .clipShape(RoundedRectangle(cornerRadius: Theme.Radius.m, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: Theme.Radius.m, style: .continuous).stroke(Theme.hairline, lineWidth: 1))
                .onTapGesture(count: 2, perform: onOpen)
                .help("Double-click to open the full preview")
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("Preview of \(row.url.lastPathComponent)")
                .accessibilityAddTraits(.isButton)
                .accessibilityAction(named: "Open full preview", onOpen)
                .accessibilityAction(.default, onOpen)

                VStack(alignment: .leading, spacing: 3) {
                    Text(row.url.lastPathComponent)
                        .font(Theme.Font.body(14, .semibold)).foregroundStyle(Theme.text1)
                        .lineLimit(2).truncationMode(.middle).textSelection(.enabled)
                    PathLabel(path: row.url.deletingLastPathComponent().path, font: Theme.Font.mono(11), color: Theme.text3)
                }

                if offline {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        StatusPill(text: "OFFLINE", color: Theme.warning)
                        MetaText("Its drive or folder isn’t connected. Tags and descriptions are kept.", size: 11.5)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel("Offline. Its drive or folder isn’t connected. Tags and descriptions are kept.")
                    .transition(.opacity)
                }

                VStack(spacing: 0) {
                    FileDetailRows(file: row, people: people)
                }

                if let caption = row.vlmDescription, !caption.isEmpty {
                    Text(caption).font(Theme.Font.body(12.5)).foregroundStyle(Theme.text2)
                        .fixedSize(horizontal: false, vertical: true)
                    if row.vlmInheritedFrom != nil {
                        MetaText("Same as a similar photo", size: 11)
                    }
                }

                if let proposed = row.vlmProposedName?.trimmingCharacters(in: .whitespacesAndNewlines), !proposed.isEmpty {
                    VStack(alignment: .leading, spacing: 2) {
                        MetaText(StyledNames.suggestionLabel(), size: 11)
                        Text(row.extension.isEmpty ? proposed : "\(proposed).\(row.extension)")
                            .font(Theme.Font.body(12.5, .medium)).foregroundStyle(Theme.gold)
                            .lineLimit(2).truncationMode(.middle).textSelection(.enabled)
                    }
                    .help("Open the preview to rename the file to this name.")
                }

                if !tags.isEmpty {
                    FlowLayout(spacing: 6) {
                        ForEach(TagLabel.unique(tags).prefix(12), id: \.self) { tag in
                            Text(tag)
                                .font(Theme.Font.body(11.5, .medium)).foregroundStyle(Theme.text2)
                                .lineLimit(1).truncationMode(.tail)
                                .padding(.horizontal, 8).frame(height: 22)
                                .frame(maxWidth: 260, alignment: .leading).fixedSize()
                                .background(Color.white.opacity(0.06), in: RoundedRectangle(cornerRadius: Theme.Radius.s, style: .continuous))
                                .help(tag)
                        }
                    }
                }

                VStack(spacing: 6) {
                    Button(action: onOpen) { Label("Open preview", systemImage: "eye").frame(maxWidth: .infinity) }
                        .buttonStyle(DSPrimaryButtonStyle(height: 30))
                        .help("Full preview with tags, the suggested name and Describe Files (or double-click the tile)")
                    HStack(spacing: 6) {
                        if row.kind == "image" || row.kind == "video" {
                            Button(action: onFindSimilar) { Text("Find similar").lineLimit(1).frame(maxWidth: .infinity) }
                                .buttonStyle(DSSecondaryButtonStyle(height: 28))
                                .help("Find visually similar files")
                        }
                        Button { NSWorkspace.shared.activateFileViewerSelecting([row.url]) } label: { Text("Finder").lineLimit(1).frame(maxWidth: .infinity) }
                            .buttonStyle(DSSecondaryButtonStyle(height: 28))
                            .disabled(offline)
                            .help(offline ? "Reconnect the drive to show this file in Finder" : "Show in Finder")
                        Button { NSWorkspace.shared.open(row.url) } label: { Text("Open").lineLimit(1).frame(maxWidth: .infinity) }
                            .buttonStyle(DSSecondaryButtonStyle(height: 28))
                            .disabled(offline)
                            .help(offline ? "Reconnect the drive to open this file" : "Open in the default app")
                    }
                }
            }
            .padding(16)
            .animation(Theme.spring, value: offline)
        }
        .background(Theme.bg1.opacity(0.35), ignoresSafeAreaEdges: [])
        .task(id: row.id) {
            thumbnail = nil
            let id = row.id
            let loaded = await Task.detached { [store] in (store.tags(forFileID: id), store.personNames(forFileID: id)) }.value
            guard !Task.isCancelled else { return }
            tags = loaded.0
            people = loaded.1
            let image = row.kind == "image"
                ? await ThumbnailService.previewImage(for: row.url, maxPixelSize: 1024)
                : await ThumbnailService.shared.thumbnail(for: row.url, size: 480)
            guard !Task.isCancelled else { return }
            thumbnail = image
        }
    }
}

private struct PendingPreviewRename {
    let fileID: Int64
    let oldName: String
    let newName: String
    let renames: [CatalogWrites.NamedRename]
    let rows: [NameStyle.Row]
    let naming: CatalogNaming

    var summary: String {
        let others = renames.count - 1
        return "\(oldName) → \(newName)"
            + (others > 0 ? "\n\(others.formatted()) matching file\(others == 1 ? "" : "s") shot with it \(others == 1 ? "is" : "are") renamed to match." : "")
    }
}

extension Duration {
    var milliseconds: Int { Int((Double(components.seconds) * 1000 + Double(components.attoseconds) / 1e15).rounded()) }
}
