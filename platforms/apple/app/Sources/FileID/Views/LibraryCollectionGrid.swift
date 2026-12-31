import SwiftUI
import AppKit
import FileIDShared
import FileIDModelInfo

/// Library grid on NSCollectionView: cells are reused as they scroll, so a
/// library of tens of thousands of files costs only the visible tiles.
struct LibraryCollectionGrid: NSViewRepresentable {
    let rows: [FileRow]
    let tagsByFile: [Int64: [String]]
    let selectMode: Bool
    let checkedIDs: Set<Int64>
    let selectedID: Int64?
    let refreshToken: String
    /// Changes whenever `rows` or `tagsByFile` is replaced.
    var contentVersion: Int = 0
    var scrollToTopToken: Int = 0
    var scrollToEndToken: Int = 0
    var textSize: TextSize = .standard
    var offline: OfflineRoots = .none
    var sort: LibrarySort = .standard
    var onSelect: (FileRow) -> Void
    var onOpen: (FileRow) -> Void
    var onToggleCheck: (FileRow) -> Void
    var onFindSimilar: (FileRow) -> Void
    var onNearEnd: () -> Void
    var onJumpToEnd: () -> Void = {}
    var onJumpToStart: () -> Void = {}
    var onClearSelection: () -> Void = {}
    var onRangeCheck: (FileRow) -> Void = { _ in }
    var onCommandCheck: (FileRow) -> Void = { _ in }
    var onAtTopChange: (Bool) -> Void = { _ in }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSScrollView {
        let layout = AdaptiveGridLayout()
        let collection = TileCollectionView()
        collection.collectionViewLayout = layout
        collection.backgroundColors = [.clear]
        collection.isSelectable = false
        collection.register(LibraryTileItem.self, forItemWithIdentifier: LibraryTileItem.identifier)
        collection.dataSource = context.coordinator
        collection.delegate = context.coordinator
        collection.setAccessibilityLabel("Files")

        let scroll = NSScrollView()
        scroll.documentView = collection
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        scroll.automaticallyAdjustsContentInsets = false
        scroll.contentView.drawsBackground = false
        context.coordinator.collection = collection
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(context.coordinator, selector: #selector(Coordinator.scrolled(_:)),
                                               name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        collection.onKey = { [weak coordinator = context.coordinator] key in coordinator?.handle(key) ?? false }
        context.coordinator.apply(self, force: true)
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        context.coordinator.apply(self, force: false)
    }

    @MainActor
    final class Coordinator: NSObject, NSCollectionViewDataSource, NSCollectionViewDelegate {
        weak var collection: NSCollectionView?
        var model: LibraryCollectionGrid?
        private var ids: [Int64] = []
        private var lastToken = ""
        private var lastSelectMode = false
        private var lastChecked: Set<Int64> = []
        private var lastSelected: Int64?
        private var lastTextSize: TextSize = .standard
        private var lastOffline: OfflineRoots = .none
        private var lastSort: LibrarySort = .standard
        private var lastRows: [FileRow] = []
        private var lastContentVersion = Int.min
        private var lastScrollToTopToken = 0
        private var lastScrollToEndToken = 0
        private var atTop = true
        private var lastClickRowID: Int64?
        private var showsChipRow = true

        @objc func scrolled(_ note: Notification) {
            guard let clip = note.object as? NSClipView else { return }
            let nowAtTop = clip.bounds.minY <= 80
            guard nowAtTop != atTop else { return }
            atTop = nowAtTop
            model?.onAtTopChange(nowAtTop)
        }
        /// Keyboard cursor in select mode, where the pane selection is hidden.
        private var cursorID: Int64?

        func apply(_ grid: LibraryCollectionGrid, force: Bool) {
            model = grid
            guard let collection else { return }
            let contentChanged = force || grid.contentVersion != lastContentVersion
            let newIDs = contentChanged ? grid.rows.map(\.id) : ids
            let stateChanged = grid.refreshToken != lastToken || grid.selectMode != lastSelectMode
                || grid.checkedIDs != lastChecked || grid.selectedID != lastSelected || grid.textSize != lastTextSize || grid.offline != lastOffline || grid.sort != lastSort
            if !grid.selectMode { cursorID = nil }
            if contentChanged {
                showsChipRow = grid.rows.contains { !LibraryTileItem.displayTags(grid.tagsByFile[$0.id] ?? [], kind: $0.kind).isEmpty }
            }
            if let layout = collection.collectionViewLayout as? AdaptiveGridLayout {
                if layout.textSize != grid.textSize { layout.textSize = grid.textSize }
                if layout.showsChipRow != showsChipRow { layout.showsChipRow = showsChipRow }
            }
            if force || newIDs != ids {
                let appended = !ids.isEmpty && newIDs.count > ids.count && Array(newIDs.prefix(ids.count)) == ids
                let old = ids.count
                ids = newIDs
                if appended {
                    let paths = Set((old..<newIDs.count).map { IndexPath(item: $0, section: 0) })
                    NSAnimationContext.runAnimationGroup { $0.duration = 0; collection.insertItems(at: paths) }
                    if stateChanged || contentChanged {
                        reconfigureVisible(grid, reloadImages: grid.refreshToken != lastToken, contentChanged: contentChanged)
                    }
                } else {
                    collection.reloadData()
                }
            } else if stateChanged || contentChanged {
                reconfigureVisible(grid, reloadImages: grid.refreshToken != lastToken, contentChanged: contentChanged)
            }
            if let selected = grid.selectedID, selected != lastSelected, let index = newIDs.firstIndex(of: selected) {
                collection.scrollToItems(at: [IndexPath(item: index, section: 0)], scrollPosition: .nearestHorizontalEdge)
            }
            lastToken = grid.refreshToken
            lastSelectMode = grid.selectMode
            lastChecked = grid.checkedIDs
            lastSelected = grid.selectedID
            lastTextSize = grid.textSize
            lastOffline = grid.offline
            lastSort = grid.sort
            lastRows = grid.rows
            lastContentVersion = grid.contentVersion
            if grid.scrollToEndToken != lastScrollToEndToken {
                lastScrollToEndToken = grid.scrollToEndToken
                if !ids.isEmpty { collection.scrollToItems(at: [IndexPath(item: ids.count - 1, section: 0)], scrollPosition: .bottom) }
            }
            if grid.scrollToTopToken != lastScrollToTopToken {
                lastScrollToTopToken = grid.scrollToTopToken
                if let scroll = collection.enclosingScrollView {
                    scroll.contentView.scroll(to: .zero)
                    scroll.reflectScrolledClipView(scroll.contentView)
                }
            }
        }

        private func reconfigureVisible(_ grid: LibraryCollectionGrid, reloadImages: Bool, contentChanged: Bool = false) {
            guard let collection else { return }
            // Paths can only differ when the rows were replaced; a selection or key-press refresh keeps them, so nothing is built for the whole loaded list.
            let comparePaths = contentChanged && !reloadImages
            for item in collection.visibleItems() {
                guard let tile = item as? LibraryTileItem, let path = collection.indexPath(for: item),
                      path.item < grid.rows.count else { continue }
                let row = grid.rows[path.item]
                let moved = comparePaths && row.pathDiffers(at: path.item, from: lastRows)
                configure(tile, row: row, reloadImage: reloadImages || moved)
            }
        }

        func handle(_ key: TileCollectionView.TileKey) -> Bool {
            guard let model, let collection, !model.rows.isEmpty else { return false }
            let focusID = model.selectMode ? cursorID : model.selectedID
            let current = focusID.flatMap { id in model.rows.firstIndex { $0.id == id } }
            if key == .home { model.onJumpToStart(); return true }
            if key == .end { model.onJumpToEnd(); return true }
            if key == .clear {
                guard current != nil else { return false }
                if model.selectMode { moveCursor(to: nil) } else { model.onClearSelection() }
                return true
            }
            if key == .open {
                guard let current else { return false }
                if model.selectMode { model.onToggleCheck(model.rows[current]) } else { model.onOpen(model.rows[current]) }
                return true
            }
            let columns = max(1, (collection.collectionViewLayout as? AdaptiveGridLayout)?.columnCount ?? 1)
            let start = current ?? -1
            let next: Int = switch key {
            case .left: start - 1
            case .right: start + 1
            case .up: start - columns
            case .down: start < 0 ? 0 : start + columns
            default: start
            }
            let target = min(max(next, 0), model.rows.count - 1)
            guard target != current else { return true }
            if model.selectMode { moveCursor(to: model.rows[target].id) } else { model.onSelect(model.rows[target]) }
            collection.scrollToItems(at: [IndexPath(item: target, section: 0)], scrollPosition: .nearestHorizontalEdge)
            if target >= model.rows.count - 24 { model.onNearEnd() }
            return true
        }

        private func moveCursor(to id: Int64?) {
            cursorID = id
            if let model { reconfigureVisible(model, reloadImages: false) }
        }

        func collectionView(_ collectionView: NSCollectionView, numberOfItemsInSection section: Int) -> Int { ids.count }

        func collectionView(_ collectionView: NSCollectionView, itemForRepresentedObjectAt indexPath: IndexPath) -> NSCollectionViewItem {
            let item = collectionView.makeItem(withIdentifier: LibraryTileItem.identifier, for: indexPath)
            if let tile = item as? LibraryTileItem, let model, indexPath.item < model.rows.count {
                configure(tile, row: model.rows[indexPath.item], reloadImage: true)
            }
            return item
        }

        func collectionView(_ collectionView: NSCollectionView, willDisplay item: NSCollectionViewItem, forRepresentedObjectAt indexPath: IndexPath) {
            if let model, indexPath.item >= model.rows.count - 24 { model.onNearEnd() }
        }

        private func configure(_ tile: LibraryTileItem, row: FileRow, reloadImage: Bool) {
            guard let model else { return }
            tile.configure(
                row: row,
                tags: LibraryTileItem.displayTags(model.tagsByFile[row.id] ?? [], kind: row.kind),
                selected: model.selectMode ? cursorID == row.id : model.selectedID == row.id,
                selectMode: model.selectMode,
                checked: model.checkedIDs.contains(row.id),
                offline: model.offline.isOffline(row.pathText),
                textSize: model.textSize,
                sort: model.sort,
                reservesChipRow: showsChipRow,
                reloadImage: reloadImage)
            tile.onClick = { [weak self] count in
                guard let self, let model = self.model else { return }
                // A first click can open the details pane and reflow the grid, so the
                // second click of a double-click may land on a different tile.
                let sameTile = self.lastClickRowID == row.id
                self.lastClickRowID = row.id
                let flags = NSEvent.modifierFlags
                if flags.contains(.shift) { model.onRangeCheck(row) }
                else if model.selectMode { model.onToggleCheck(row) }
                else if flags.contains(.command) { model.onCommandCheck(row) }
                else if count >= 2 && sameTile { model.onOpen(row) }
                else { model.onSelect(row) }
            }
            tile.onFindSimilar = { [weak self] in self?.model?.onFindSimilar(row) }
            tile.onOpenPreview = { [weak self] in self?.model?.onOpen(row) }
            tile.onRevealInFinder = { NSWorkspace.shared.activateFileViewerSelecting([row.url]) }
        }
    }
}

/// Width an always-visible (legacy) scroller takes from the content, so a scrolled grid ends where the pinned toolbar above it does.
enum LegacyScroller {
    static var width: CGFloat {
        NSScroller.preferredScrollerStyle == .legacy ? NSScroller.scrollerWidth(for: .regular, scrollerStyle: .legacy) : 0
    }
}

/// Columns of 160–220 pt with 12 pt gaps and 20 pt insets, like the SwiftUI grid.
final class AdaptiveGridLayout: NSCollectionViewFlowLayout {
    private(set) var columnCount = 1
    var textSize: TextSize = .standard { didSet { if textSize != oldValue { invalidateLayout() } } }
    var showsChipRow = true { didSet { if showsChipRow != oldValue { invalidateLayout() } } }
    override init() {
        super.init()
        minimumInteritemSpacing = 12
        minimumLineSpacing = 16
        sectionInset = NSEdgeInsets(top: 20, left: Theme.Metrics.pageInsetX, bottom: 24, right: Theme.Metrics.pageInsetX)
    }
    required init?(coder: NSCoder) { fatalError() }

    override func prepare() {
        sectionInset.right = Theme.Metrics.pageInsetX - LegacyScroller.width
        if let width = collectionView?.enclosingScrollView?.contentView.bounds.width, width > 0 {
            let usable = width - sectionInset.left - sectionInset.right
            let columns = max(1, Int((usable + minimumInteritemSpacing) / (160 + minimumInteritemSpacing)))
            columnCount = columns
            let itemWidth = floor((usable - CGFloat(columns - 1) * minimumInteritemSpacing) / CGFloat(columns))
            itemSize = NSSize(width: itemWidth, height: (itemWidth * 3 / 4).rounded() + TileTextMetrics(textSize).captionHeight(includingChips: showsChipRow))
        }
        super.prepare()
    }

    override func shouldInvalidateLayout(forBoundsChange newBounds: NSRect) -> Bool {
        newBounds.width != (collectionView?.bounds.width ?? 0)
    }
}

/// One tracking area for the whole grid; per-tile areas made AppKit rebuild
/// window regions for every cell scrolled into view.
final class TileCollectionView: NSCollectionView {
    /// Arrow keys move the selection, Return/Space open it, Escape clears.
    var onKey: ((TileKey) -> Bool)?
    override var acceptsFirstResponder: Bool { true }
    override var focusRingMaskBounds: NSRect { .zero }

    override func becomeFirstResponder() -> Bool {
        let accepted = super.becomeFirstResponder()
        if accepted { showKeyboardFocus(true) }
        return accepted
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        if resigned { showKeyboardFocus(false) }
        return resigned
    }

    /// The grid draws its own 2 pt gold ring on the enclosing scroll view; the system ring stays off.
    private func showKeyboardFocus(_ on: Bool) {
        guard let scrollView = enclosingScrollView else { return }
        scrollView.wantsLayer = true
        CATransaction.begin(); CATransaction.setDisableActions(true)
        scrollView.layer?.borderWidth = on ? 2 : 0
        scrollView.layer?.borderColor = Theme.nsGold.withAlphaComponent(0.9).cgColor
        scrollView.layer?.cornerRadius = 10
        CATransaction.commit()
    }

    enum TileKey { case left, right, up, down, open, clear, home, end }

    override func keyDown(with event: NSEvent) {
        let command = event.modifierFlags.contains(.command)
        let key: TileKey? = switch event.keyCode {
        case 123: .left
        case 124: .right
        case 125: command ? .end : .down
        case 126: command ? .home : .up
        case 115: .home
        case 119: .end
        case 36, 76, 49: .open
        case 53: .clear
        default: nil
        }
        if let key, onKey?(key) == true { return }
        super.keyDown(with: event)
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        super.mouseDown(with: event)
    }
    private var hoverArea: NSTrackingArea?
    private weak var hovered: LibraryTileItem?

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let hoverArea { removeTrackingArea(hoverArea) }
        let area = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area)
        hoverArea = area
    }

    override func mouseMoved(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        let item = indexPathForItem(at: point).flatMap { self.item(at: $0) as? LibraryTileItem }
        guard item !== hovered else { return }
        hovered?.setHover(false)
        item?.setHover(true)
        hovered = item
    }

    override func mouseExited(with event: NSEvent) {
        hovered?.setHover(false)
        hovered = nil
    }
}

/// Single-line text drawn by Core Animation: no Auto Layout, no view redraw.
final class TextLayer: CATextLayer {
    private var textFont: NSFont
    private let baseSize: CGFloat
    private let weight: NSFont.Weight
    var text: String = "" { didSet { if text != oldValue { string = text } } }
    var textWidth: CGFloat { ceil((text as NSString).size(withAttributes: [.font: textFont]).width) }

    let color: NSColor

    init(size: CGFloat, weight: NSFont.Weight, color: NSColor, align: CATextLayerAlignmentMode = .left,
         truncation: CATextLayerTruncationMode = .end) {
        textFont = LibraryTileItem.brandFont(size: size, weight: weight)
        baseSize = size
        self.weight = weight
        self.color = color
        super.init()
        font = textFont
        fontSize = size
        foregroundColor = color.cgColor
        alignmentMode = align
        truncationMode = truncation
        isWrapped = false
        contentsScale = NSScreen.main?.backingScaleFactor ?? 2
        actions = ["contents": NSNull(), "bounds": NSNull(), "position": NSNull(), "hidden": NSNull()]
    }
    override init(layer: Any) {
        let source = layer as? TextLayer
        textFont = source?.textFont ?? .systemFont(ofSize: 11)
        baseSize = source?.baseSize ?? 11
        weight = source?.weight ?? .regular
        color = source?.color ?? .white
        super.init(layer: layer)
    }
    required init?(coder: NSCoder) { fatalError() }

    func apply(_ textSize: TextSize) {
        let size = textSize.scaled(baseSize)
        guard size != fontSize else { return }
        textFont = LibraryTileItem.brandFont(size: size, weight: weight)
        font = textFont
        fontSize = size
        setNeedsDisplay()
    }

    /// Vertically centres the single line in the layer's frame.
    override func draw(in ctx: CGContext) {
        let lineHeight = textFont.ascender - textFont.descender
        let offset = max(0, (bounds.height - lineHeight) / 2)
        ctx.saveGState()
        ctx.translateBy(x: 0, y: -offset)
        super.draw(in: ctx)
        ctx.restoreGState()
    }
}

/// Caption line heights under the thumbnail. Default is the designed
/// 17 / 18 / 15 pt lines in a 68 pt caption; other text sizes scale the lines
/// and keep the gaps.
struct TileTextMetrics: Equatable {
    static let gap: CGFloat = 6
    static let lineGap: CGFloat = 4
    static let bottom: CGFloat = 4
    let badge: CGFloat
    let name: CGFloat
    let chip: CGFloat
    let meta: CGFloat

    init(_ textSize: TextSize) {
        func line(_ height: CGFloat) -> CGFloat { textSize == .standard ? height : (height * textSize.factor).rounded(.up) }
        badge = line(17)
        name = line(17)
        chip = line(18)
        meta = line(15)
    }

    var captionHeight: CGFloat { captionHeight(includingChips: true) }

    /// Without a chip row (no file in the listing has tags) the size and date sit directly under the name.
    func captionHeight(includingChips: Bool) -> CGFloat {
        Self.gap + name + Self.lineGap + (includingChips ? chip + Self.lineGap : 0) + meta + Self.bottom
    }
}

/// One reusable tile: layer-backed thumbnail, kind badge, name, two tag chips,
/// size and date. Thumbnails load off the main thread and are dropped if the
/// cell is reused for another file first.
final class LibraryTileItem: NSCollectionViewItem {
    static let identifier = NSUserInterfaceItemIdentifier("LibraryTile")

    var onClick: ((Int) -> Void)?
    var onFindSimilar: (() -> Void)?
    var onOpenPreview: (() -> Void)?

    private let thumbLayer = CALayer()
    private let ringLayer = CALayer()
    private let badge = TextLayer(size: 10.5, weight: .semibold, color: Theme.nsTextOnPanel, align: .center)
    private let offlineBadge = TextLayer(size: 10.5, weight: .semibold, color: LibraryTileItem.warning, align: .center)
    private let name = TextLayer(size: 13, weight: .medium, color: Theme.nsText1, truncation: .middle)
    private let chips = [TextLayer(size: 11.5, weight: .medium, color: Theme.nsText2, align: .center),
                         TextLayer(size: 11.5, weight: .medium, color: Theme.nsText2, align: .center)]
    private let size = TextLayer(size: 11, weight: .regular, color: Theme.nsText3)
    private let date = TextLayer(size: 11, weight: .regular, color: Theme.nsText3, align: .right)
    private let check = NSImageView()
    private let textGlyph = NSImageView()
    private let unreadableGlyph = NSImageView()
    private let kindGlyph = NSImageView()
    private var findsSimilar = false
    private var reservesChipRow = true
    private var topLeftText = false
    private var rowID: Int64?
    private var thumbTask: Task<Void, Never>?
    private var hovering = false { didSet { updateRing() } }
    private var isChosen = false
    private var checked = false
    private var textSize: TextSize = .standard
    private var tracking: NSTrackingArea?

    override func loadView() {
        let root = TileView()
        root.wantsLayer = true
        root.owner = self
        thumbLayer.cornerRadius = 8
        thumbLayer.cornerCurve = .continuous
        thumbLayer.masksToBounds = true
        thumbLayer.contentsGravity = .resizeAspectFill
        thumbLayer.backgroundColor = NSColor.white.withAlphaComponent(0.05).cgColor
        ringLayer.cornerRadius = 8
        ringLayer.cornerCurve = .continuous
        ringLayer.borderWidth = 1
        root.layer?.addSublayer(thumbLayer)
        root.layer?.addSublayer(ringLayer)
        badge.backgroundColor = NSColor.black.withAlphaComponent(0.55).cgColor
        badge.cornerRadius = 4
        offlineBadge.backgroundColor = NSColor.black.withAlphaComponent(0.55).cgColor
        offlineBadge.borderColor = Self.warning.withAlphaComponent(0.6).cgColor
        offlineBadge.borderWidth = 1
        offlineBadge.cornerRadius = 4
        offlineBadge.text = "OFFLINE"
        offlineBadge.isHidden = true
        for chip in chips {
            chip.backgroundColor = NSColor.white.withAlphaComponent(0.07).cgColor
            chip.cornerRadius = 4
        }
        check.imageScaling = .scaleProportionallyUpOrDown
        textGlyph.image = NSImage(systemSymbolName: "text.viewfinder", accessibilityDescription: nil)
        textGlyph.contentTintColor = NSColor.white.withAlphaComponent(0.85)
        textGlyph.wantsLayer = true
        textGlyph.layer?.backgroundColor = NSColor.black.withAlphaComponent(0.55).cgColor
        textGlyph.layer?.cornerRadius = 4
        textGlyph.setAccessibilityElement(false)
        unreadableGlyph.image = NSImage(systemSymbolName: "exclamationmark.triangle", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 26, weight: .regular))
        unreadableGlyph.contentTintColor = Theme.nsText3
        unreadableGlyph.setAccessibilityElement(false)
        kindGlyph.contentTintColor = Theme.nsText3
        kindGlyph.isHidden = true
        kindGlyph.setAccessibilityElement(false)
        for layer in [badge, offlineBadge, name, size, date] + chips { root.layer?.addSublayer(layer) }
        root.addSubview(kindGlyph)
        root.addSubview(check)
        root.addSubview(textGlyph)
        root.addSubview(unreadableGlyph)
        view = root
    }

    override func viewDidLayout() {
        super.viewDidLayout()
        let b = view.bounds
        let thumbHeight = (b.width * 3 / 4).rounded()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        let thumbFrame = CGRect(x: 0, y: b.height - thumbHeight, width: b.width, height: thumbHeight)
        thumbLayer.frame = thumbFrame
        ringLayer.frame = (isChosen || checked) ? thumbFrame.insetBy(dx: -4, dy: -4) : thumbFrame
        CATransaction.commit()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        let metrics = TileTextMetrics(textSize)
        badge.frame = CGRect(x: 6, y: b.height - thumbHeight + 6, width: badge.textWidth + 12, height: metrics.badge)
        offlineBadge.frame = CGRect(x: badge.frame.maxX + 4, y: badge.frame.minY, width: offlineBadge.textWidth + 12, height: metrics.badge)
        check.frame = CGRect(x: b.width - 26, y: b.height - 26, width: 18, height: 18)
        textGlyph.frame = CGRect(x: b.width - 6 - 20, y: b.height - thumbHeight + 6, width: 20, height: 18)
        unreadableGlyph.frame = CGRect(x: thumbFrame.midX - 18, y: thumbFrame.midY - 18, width: 36, height: 36)
        kindGlyph.frame = CGRect(x: thumbFrame.midX - 24, y: thumbFrame.midY - 24, width: 48, height: 48)
        var y = b.height - thumbHeight - TileTextMetrics.gap - metrics.name
        name.frame = CGRect(x: 0, y: y, width: b.width, height: metrics.name)
        if reservesChipRow { y -= TileTextMetrics.lineGap + metrics.chip }
        var x: CGFloat = 0
        var showsSecond = !chips[1].isHidden
        let first = chips[0].textWidth + 14, second = chips[1].textWidth + 14
        let chipGap: CGFloat = 4, minimumChip: CGFloat = 44
        for (index, chip) in chips.enumerated() where !chip.isHidden {
            var w = min(chip.textWidth + 14, b.width - x)
            if index == 0, showsSecond, first + chipGap + second > b.width {
                w = min(first, b.width)
                if b.width - w - chipGap < minimumChip { showsSecond = false }
            }
            if index == 1 {
                guard showsSecond else { chip.frame = .zero; continue }
                w = min(second, b.width - x)
            }
            chip.frame = CGRect(x: x, y: y, width: w, height: metrics.chip)
            x += w + chipGap
        }
        y -= TileTextMetrics.lineGap + metrics.meta
        size.frame = CGRect(x: 0, y: y, width: b.width / 2, height: metrics.meta)
        date.frame = CGRect(x: b.width / 2, y: y, width: b.width / 2, height: metrics.meta)
        CATransaction.commit()
    }

    func configure(row: FileRow, tags: [String], selected: Bool, selectMode: Bool, checked: Bool, offline: Bool, textSize: TextSize, sort: LibrarySort = .standard, reservesChipRow: Bool = true, reloadImage: Bool) {
        let changedFile = rowID != row.id
        if textSize != self.textSize {
            self.textSize = textSize
            CATransaction.begin(); CATransaction.setDisableActions(true)
            for layer in [badge, offlineBadge, name, size, date] + chips { layer.apply(textSize) }
            CATransaction.commit()
        }
        rowID = row.id
        self.reservesChipRow = reservesChipRow
        self.isChosen = selected
        self.checked = checked
        badge.text = row.failed ? "Unreadable" : FileKindLabel.title(kind: row.kind, fileExtension: row.extension)
        let proposed = row.vlmProposedName?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        name.text = row.url.lastPathComponent
        topLeftText = PageThumbnail.showsTopLeft(kind: row.kind, hasText: row.hasText, tags: tags, fileName: row.url.lastPathComponent)
        findsSimilar = !row.failed && (row.kind == "image" || row.kind == "video")
        textGlyph.isHidden = !row.hasText
        unreadableGlyph.isHidden = !row.failed
        offlineBadge.isHidden = !offline
        for (index, chip) in chips.enumerated() {
            chip.isHidden = index >= tags.count
            if index < tags.count { chip.text = tags[index] }
        }
        size.text = row.sizeBytes == 0 ? "0 bytes" : ByteCountFormatter.string(fromByteCount: row.sizeBytes, countStyle: .file)
        let shownDate = sort.shownDate(of: row)
        date.text = shownDate?.formatted(date: .numeric, time: .omitted) ?? ""
        check.isHidden = !selectMode
        check.image = NSImage(systemSymbolName: checked ? "checkmark.circle.fill" : "circle", accessibilityDescription: nil)
        check.contentTintColor = checked ? Theme.nsGold : NSColor.white.withAlphaComponent(0.7)
        updateRing()
        view.needsLayout = true
        view.setAccessibilityElement(true)
        view.setAccessibilityRole(.button)
        view.setAccessibilityLabel([row.url.lastPathComponent, proposed.isEmpty ? nil : "suggested name \(proposed)", row.failed ? "couldn’t be read" : FileKindLabel.detail(kind: row.kind, fileExtension: row.extension),
                                    offline ? "offline" : nil,
                                    shownDate?.formatted(date: .abbreviated, time: .omitted),
                                    row.hasFaces ? "contains faces" : nil, row.hasText ? "contains text" : nil]
            .compactMap { $0 }.joined(separator: ", "))
        applyColors()
        view.setAccessibilitySelected(selected || checked)
        (view as? TileView)?.customActions = [NSAccessibilityCustomAction(name: "Open preview") { [weak self] in self?.onOpenPreview?(); return true }]
        if row.failed { thumbTask?.cancel(); thumbLayer.contents = nil }
        else if changedFile || reloadImage { loadThumbnail(for: row, keepCurrent: !changedFile) }
    }

    #if DEBUG
    var isFinishedLoading: Bool { thumbLayer.contents != nil || !kindGlyph.isHidden || !unreadableGlyph.isHidden }
    #endif

    private func loadThumbnail(for row: FileRow, keepCurrent: Bool) {
        thumbTask?.cancel()
        if !keepCurrent { thumbLayer.contents = nil; thumbLayer.contentsRect = CGRect(x: 0, y: 0, width: 1, height: 1); kindGlyph.isHidden = true }
        let id = row.id
        thumbTask = Task { @MainActor [weak self] in
            func show(_ image: NSImage?) {
                guard let self, !Task.isCancelled, self.rowID == id else { return }
                self.showThumbnail(image, for: row)
            }
            let image = await ThumbnailService.shared.tileThumbnail(for: row.url, size: 224, onMiss: { show(nil) })
            show(image)
        }
    }

    private func showThumbnail(_ image: NSImage?, for row: FileRow) {
        let cgImage = image?.cgImage(forProposedRect: nil, context: nil, hints: nil)
        let isPage = row.kind == "doc" || row.kind == "pdf"
        let crop = isPage ? cgImage.flatMap { PageThumbnail.topCrop(width: $0.width, height: $0.height) }
            : (self.topLeftText ? cgImage.flatMap { PageThumbnail.topLeftCrop(width: $0.width, height: $0.height) } : nil)
        let blank = cgImage == nil || (isPage && cgImage.map { PageThumbnail.isBlank($0, crop: crop) } == true)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        self.thumbLayer.contentsRect = blank ? CGRect(x: 0, y: 0, width: 1, height: 1) : (crop ?? CGRect(x: 0, y: 0, width: 1, height: 1))
        self.thumbLayer.contents = blank ? nil : cgImage
        self.kindGlyph.image = blank ? NSImage(systemSymbolName: FileKind.symbolName(forKind: row.kind), accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 34, weight: .light)) : nil
        self.kindGlyph.isHidden = !blank
        CATransaction.commit()
        view.toolTip = blank && row.kind == "video" ? VideoPreviewNotice.text : nil
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        thumbTask?.cancel()
        thumbTask = nil
        rowID = nil
        thumbLayer.contents = nil
        thumbLayer.contentsRect = CGRect(x: 0, y: 0, width: 1, height: 1)
        kindGlyph.isHidden = true
        view.toolTip = nil
        hovering = false
    }

    private func updateRing() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        if isChosen || checked {
            ringLayer.borderWidth = 2
            ringLayer.borderColor = Theme.nsGold.cgColor
            ringLayer.cornerRadius = 11
        } else {
            ringLayer.borderWidth = 1
            view.effectiveAppearance.performAsCurrentDrawingAppearance {
                ringLayer.borderColor = (hovering ? Theme.nsHairlineHover : Theme.nsHairline).cgColor
            }
            ringLayer.cornerRadius = 8
        }
        CATransaction.commit()
        view.needsLayout = true
    }

    func setHover(_ on: Bool) { if hovering != on { hovering = on } }

    /// Layer colours are CGColors, so dynamic tokens (Increase Contrast) are
    /// resolved here and again whenever the appearance changes.
    fileprivate func applyColors() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        view.effectiveAppearance.performAsCurrentDrawingAppearance {
            for layer in [badge, offlineBadge, size, date] + chips { layer.foregroundColor = layer.color.cgColor }
            name.foregroundColor = name.color.cgColor
        }
        CATransaction.commit()
        updateRing()
    }

    fileprivate func applyBackingScale(_ scale: CGFloat) {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        for layer in [badge, offlineBadge, name, size, date] + chips where layer.contentsScale != scale {
            layer.contentsScale = scale
            layer.setNeedsDisplay()
        }
        CATransaction.commit()
    }

    fileprivate func contextMenu() -> NSMenu {
        let menu = NSMenu()
        menu.addItem(ClosureMenuItem(title: "Open Preview") { [weak self] in self?.onOpenPreview?() })
        if findsSimilar {
            menu.addItem(ClosureMenuItem(title: "Find similar photos and videos") { [weak self] in self?.onFindSimilar?() })
        }
        menu.addItem(.separator())
        menu.addItem(ClosureMenuItem(title: "Show in Finder") { [weak self] in self?.onRevealInFinder?() })
        return menu
    }

    var onRevealInFinder: (() -> Void)?

    static func label(size: CGFloat, weight: NSFont.Weight, color: NSColor) -> NSTextField {
        let field = NSTextField(labelWithString: "")
        field.font = brandFont(size: size, weight: weight)
        field.textColor = color
        field.lineBreakMode = .byTruncatingTail
        field.maximumNumberOfLines = 1
        field.alignment = .left
        return field
    }

    nonisolated static let warning = Theme.nsWarning

    nonisolated static func brandFont(size: CGFloat, weight: NSFont.Weight) -> NSFont {
        let base = NSFont(name: "Archivo", size: size) ?? .systemFont(ofSize: size, weight: weight)
        let descriptor = base.fontDescriptor.addingAttributes([.traits: [NSFontDescriptor.TraitKey.weight: weight]])
        return NSFont(descriptor: descriptor, size: size) ?? base
    }

    /// Chip text: last segment of hierarchical labels, capitalised, de-duplicated, two at most.
    static func displayTags(_ raw: [String], kind: String) -> [String] { TagLabel.tileChips(raw, kind: kind) }
}

private final class TileView: NSView {
    weak var owner: LibraryTileItem?
    var customActions: [NSAccessibilityCustomAction] = []

    override var isFlipped: Bool { false }
    override func mouseDown(with event: NSEvent) {
        if let grid = owner?.collectionView { window?.makeFirstResponder(grid) }
        owner?.onClick?(event.clickCount)
    }
    override func menu(for event: NSEvent) -> NSMenu? { owner?.contextMenu() }
    override func accessibilityPerformPress() -> Bool { owner?.onClick?(1); return true }
    override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? { customActions }
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        owner?.applyColors()
    }
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        owner?.applyBackingScale(window?.backingScaleFactor ?? 2)
    }
}

private final class ClosureMenuItem: NSMenuItem {
    private let handler: () -> Void
    init(title: String, handler: @escaping () -> Void) {
        self.handler = handler
        super.init(title: title, action: #selector(run), keyEquivalent: "")
        target = self
    }
    required init(coder: NSCoder) { fatalError() }
    @objc private func run() { handler() }
}
