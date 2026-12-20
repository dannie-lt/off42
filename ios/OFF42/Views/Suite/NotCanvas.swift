import SwiftUI
import UIKit
import UniformTypeIdentifiers

// MARK: - The wall: an infinite canvas with a dot grid, frames, cards and links

/// One finger on the paper pans (with momentum); two fingers pan and pinch-zoom anywhere on the wall, also over
/// cards; a trackpad or mouse wheel pans and pinches on iPad. Double-tap the paper for a sticky note.
struct NotCanvas: View {
    @EnvironmentObject private var state: NotState

    var body: some View {
        NotStage(viewport: state.viewport)
    }
}

private struct NotStage: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState
    @ObservedObject var viewport: NotViewport
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.colorScheme) private var scheme
    @Environment(\.layoutDirection) private var direction
    @State private var lastDrag: CGSize? = nil
    @State private var dropTargeted = false
    @State private var hintVisible = false

    /// The stage's own width decides the phone layout of the dock and zoom (an iPad in Split View or beside a sidebar).
    @State private var narrow = false
    private var compact: Bool { sizeClass != .regular || narrow }

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .topLeading) {
                Group {
                    paper
                    NotWorld(viewport: viewport, direction: direction)
                        .scaleEffect(viewport.zoom, anchor: .topLeading)
                        .offset(viewport.pan)
                }
                // Wall coordinates run left to right in every language (as on the Mac); cards keep the text direction.
                .environment(\.layoutDirection, .leftToRight)
                .frame(width: geo.size.width, height: geo.size.height, alignment: .topLeading)

                if dropTargeted {
                    RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous)
                        .strokeBorder(Theme.accent, style: StrokeStyle(lineWidth: 2, dash: [8, 6]))
                        .background(Theme.accent.opacity(0.06), in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
                        .padding(16)
                        .allowsHitTesting(false)
                }
                if isEmpty {
                    emptyWall.frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
            .overlay(alignment: .top) { connectHint }
            .overlay(alignment: compact ? .topTrailing : .bottomTrailing) { zoomControl }
            .overlay(alignment: .bottom) {
                if state.editing == nil {
                    NotDock(compact: compact, showsList: sizeClass != .regular)
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                }
            }
            .animation(.easeOut(duration: 0.2), value: state.editing == nil)
            .background(NotGestureBridge(viewport: viewport))
            .clipped()
            .contentShape(Rectangle())
            .onAppear {
                viewport.size = geo.size
                narrow = geo.size.width < 600
                firstVisit()
            }
            .onChange(of: geo.size) { _, s in
                viewport.size = s
                narrow = s.width < 600
                // Until the person moves the wall, it stays fitted to the screen (split view, rotation, first layout).
                if !viewport.userMoved { state.fitted.remove(state.currentWallId); firstVisit() }
            }
            .onChange(of: state.currentWallId) { _, _ in firstVisit() }
            .onChange(of: state.editing) { _, name in if let name { reveal(name) } }
            .onDrop(of: [.item], isTargeted: $dropTargeted) { providers, location in
                drop(providers, at: location)
            }
        }
        .ignoresSafeArea(.keyboard)
        // The paper's colour also runs under the bars and the home indicator.
        .background(Theme.dynamic(0xF6F4EF, 0x15171C).ignoresSafeArea())
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("not-canvas")
    }

    private var isEmpty: Bool {
        store.notes(onWall: state.currentWallId).isEmpty && store.groups(onWall: state.currentWallId).isEmpty && state.search.isEmpty
    }

    // MARK: Paper (dot grid) and its gestures

    private var paper: some View {
        let pan = viewport.pan, zoom = viewport.zoom
        let dark = scheme == .dark
        return Canvas { ctx, size in
            let raw = 24.0 * zoom
            let step = raw < 12 ? raw * 2 : raw
            let dot: CGFloat = zoom < 0.65 ? 1.5 : 2.0
            let color = dark ? Color.white.opacity(0.11) : Color.black.opacity(0.11)
            let ox = pan.width.truncatingRemainder(dividingBy: step), oy = pan.height.truncatingRemainder(dividingBy: step)
            var path = Path()
            var y = oy < 0 ? oy + step : oy
            while y < size.height {
                var x = ox < 0 ? ox + step : ox
                while x < size.width {
                    path.addEllipse(in: CGRect(x: x - dot / 2, y: y - dot / 2, width: dot, height: dot))
                    x += step
                }
                y += step
            }
            ctx.fill(path, with: .color(color))
        }
        .background(Theme.dynamic(0xF6F4EF, 0x15171C))
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 2)
                .onChanged { v in
                    let prev = lastDrag ?? .zero
                    lastDrag = v.translation
                    guard !viewport.multiTouch else { return }
                    viewport.userMoved = true
                    viewport.pan = CGSize(width: viewport.pan.width + v.translation.width - prev.width,
                                          height: viewport.pan.height + v.translation.height - prev.height)
                }
                .onEnded { v in
                    lastDrag = nil
                    guard !viewport.multiTouch else { return }
                    // A flick keeps the wall gliding a little.
                    let dx = max(-500, min(500, (v.predictedEndTranslation.width - v.translation.width) * 0.4))
                    let dy = max(-500, min(500, (v.predictedEndTranslation.height - v.translation.height) * 0.4))
                    if abs(dx) > 4 || abs(dy) > 4 {
                        withAnimation(.easeOut(duration: 0.45)) {
                            viewport.pan = CGSize(width: viewport.pan.width + dx, height: viewport.pan.height + dy)
                        }
                    }
                }
        )
        .onTapGesture(count: 2) { loc in
            let w = viewport.world(loc)
            state.addCard(.sticky, at: NotPoint(x: Double(w.x) - 112, y: Double(w.y) - 40))
        }
        .onTapGesture {
            state.endEditing()
            state.selected = []
            state.connectMode = false
            state.connectSource = nil
        }
        .accessibilityLabel(tr("not_wall"))
        .accessibilityIdentifier("not-paper")
    }

    // MARK: First visit, revealing the edited card

    private func firstVisit() {
        let id = state.currentWallId
        guard !state.fitted.contains(id) else { return }
        state.fitted.insert(id)
        viewport.userMoved = false
        viewport.zoom = 1
        viewport.pan = .zero
        let b = state.contentBounds(wall: id)
        guard !b.isNull else { return }
        // A wall wider or taller than the screen opens fitted (never above 100 %); a small one at 100 %.
        if b.maxX > viewport.size.width - 16 || b.maxY > viewport.size.height - 100 {
            // On a phone a wide wall opens at a readable 55 % from its left edge rather than shrunk to fit.
            viewport.fit(b, animated: false, minZoom: compact ? 0.55 : 0.45, top: compact, inset: UIEdgeInsets(top: 20, left: 16, bottom: 110, right: 16))
        }
    }

    /// Brings the card being edited to the upper part of the screen at a readable size (the keyboard covers the rest).
    private func reveal(_ fileName: String) {
        guard let n = store.note(named: fileName) else { return }
        let f = state.cardFrame(n)
        let z = compact ? max(viewport.zoom, 1) : (viewport.zoom < 0.8 ? 1 : viewport.zoom)
        let screen = CGRect(x: f.minX * z + viewport.pan.width, y: f.minY * z + viewport.pan.height, width: f.width * z, height: f.height * z)
        let visible = CGRect(x: 8, y: 8, width: viewport.size.width - 16, height: viewport.size.height * (compact ? 0.42 : 0.6))
        guard z != viewport.zoom || !visible.contains(CGRect(origin: screen.origin, size: CGSize(width: screen.width, height: min(screen.height, 80)))) else { return }
        let x = f.width * z < viewport.size.width - 32 ? (viewport.size.width - f.width * z) / 2 : 16
        withAnimation(.spring(duration: 0.35)) {
            viewport.zoom = z
            viewport.pan = CGSize(width: x - f.minX * z, height: 20 - f.minY * z)
        }
    }

    // MARK: Drops (iPad: files from Files, Photos and other apps)

    private func drop(_ providers: [NSItemProvider], at location: CGPoint) -> Bool {
        let w = viewport.world(location)
        let start = NotPoint(x: Double(w.x) - 120, y: Double(w.y) - 60)
        var collected: [URL] = []
        let group = DispatchGroup()
        for provider in providers {
            guard let type = provider.registeredTypeIdentifiers.first else { continue }
            group.enter()
            provider.loadFileRepresentation(forTypeIdentifier: type) { url, _ in
                defer { group.leave() }
                guard let url else { return }
                // The provider's file goes away when this returns: keep a copy until the card has it.
                let dir = FileManager.default.temporaryDirectory.appendingPathComponent("not42-drop-\(UUID().uuidString.prefix(6))")
                try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                let name = provider.suggestedName.map { $0 + (url.pathExtension.isEmpty ? "" : ".\(url.pathExtension)") } ?? url.lastPathComponent
                let copy = dir.appendingPathComponent(name.isEmpty ? url.lastPathComponent : name)
                if (try? FileManager.default.copyItem(at: url, to: copy)) != nil {
                    DispatchQueue.main.async { collected.append(copy) }
                }
            }
        }
        group.notify(queue: .main) {
            DispatchQueue.main.async {
                // Markdown, text and Evernote files come in as notes (their own text); anything else as a file card.
                let notes = collected.filter { NotStore.textExtensions.contains($0.pathExtension.lowercased()) || $0.pathExtension.lowercased() == "enex" }
                let files = collected.filter { !notes.contains($0) }
                if !notes.isEmpty { state.importNotes(notes, at: start) }
                if !files.isEmpty { state.attach(files, at: notes.isEmpty ? start : NotPoint(x: start.x, y: start.y + 240)) }
            }
        }
        return true
    }

    // MARK: Overlays

    @ViewBuilder
    private var connectHint: some View {
        if state.connectMode {
            Text(state.connectSource == nil ? tr("not_connect_hint_first") : tr("not_connect_hint_second"))
                .font(.subheadline)
                .padding(.horizontal, 14).padding(.vertical, 10)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
                .shadow(color: .black.opacity(0.12), radius: 10, y: 3)
                .padding(.top, 10).padding(.horizontal, compact ? 70 : 16)
                .accessibilityIdentifier("not-connect-hint")
        }
    }

    @ViewBuilder
    private var zoomControl: some View {
        let percent = Text(verbatim: "\(Int((viewport.zoom * 100).rounded())) %").font(.footnote.weight(.medium).monospacedDigit())
        if compact {
            Menu {
                Button { state.zoom(1.25) } label: { Label(tr("not_zoom_in"), suite: "plus") }
                Button { state.zoom(0.8) } label: { Label(tr("not_zoom_out"), suite: "minus") }
                Button { state.actualSize() } label: { Label(tr("not_actual_size"), suite: "zoomIn") }
                Button { state.fitAll() } label: { Label(tr("not_fit_all"), suite: "fullscreen") }
            } label: {
                percent.foregroundStyle(Theme.text)
                    .padding(.horizontal, 10).frame(minWidth: 56, minHeight: 32)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
            }
            .padding(.top, 10).padding(.trailing, 12)
            .accessibilityLabel(tr("not_zoom"))
            .accessibilityValue(Text(verbatim: "\(Int((viewport.zoom * 100).rounded())) %"))
            .accessibilityIdentifier("not-zoom")
        } else {
            HStack(spacing: 0) {
                Button { state.zoom(0.85) } label: { KitIcon(name: "minus", side: 16).frame(width: 36, height: 36).contentShape(Rectangle()) }
                    .accessibilityLabel(tr("not_zoom_out"))
                    .accessibilityIdentifier("not-zoom-out")
                Menu {
                    Button(tr("not_actual_size")) { state.actualSize() }
                    Button(tr("not_fit_all")) { state.fitAll() }
                } label: {
                    percent.frame(minWidth: 52, minHeight: 36).contentShape(Rectangle())
                } primaryAction: { state.actualSize() }
                .accessibilityLabel(tr("not_actual_size"))
                // VoiceOver reads the zoom as on iPhone (the visible percentage is replaced by the label above).
                .accessibilityValue(Text(verbatim: "\(Int((viewport.zoom * 100).rounded())) %"))
                .accessibilityIdentifier("not-zoom")
                Button { state.zoom(1.18) } label: { KitIcon(name: "plus", side: 16).frame(width: 36, height: 36).contentShape(Rectangle()) }
                    .accessibilityLabel(tr("not_zoom_in"))
                    .accessibilityIdentifier("not-zoom-in")
            }
            .buttonStyle(.plain)
            .foregroundStyle(Theme.text)
            .padding(.horizontal, 4)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
            .shadow(color: .black.opacity(0.10), radius: 8, y: 3)
            .padding(.trailing, 16).padding(.bottom, 22)
        }
    }

    /// An empty wall: three labelled actions; the how-to line appears only the first time.
    private var emptyWall: some View {
        VStack(spacing: 16) {
            if hintVisible {
                Text(tr("not_empty_hint"))
                    .font(.subheadline)
                    .foregroundStyle(Theme.sub)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 380)
            }
            HStack(spacing: 12) {
                emptyAction(tr("not_new_note"), icon: "notes", id: "not-empty-note") { state.addCard(.note) }
                emptyAction(tr("not_new_checklist"), icon: "checkCircle", id: "not-empty-checklist") { state.addCard(.checklist) }
                emptyAction(tr("not_add_file"), icon: "attach", id: "not-empty-file") { state.importer = true }
            }
        }
        .padding(.horizontal, 16)
        .padding(.bottom, 90)
        .onAppear {
            if !store.emptyWallHintShown {
                hintVisible = true
                store.emptyWallHintShown = true
            }
        }
    }

    private func emptyAction(_ title: String, icon: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            VStack(spacing: 8) {
                KitIcon(name: icon, side: 24).foregroundStyle(Theme.accentText)
                Text(title).font(.footnote.weight(.medium)).multilineTextAlignment(.center).lineLimit(2).minimumScaleFactor(0.8)
            }
            .padding(.horizontal, 6)
            .frame(width: compact ? 108 : 132, height: 92)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
            .contentShape(RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
        }
        .buttonStyle(.plain)
        .foregroundStyle(Theme.text)
        .accessibilityIdentifier(id)
    }
}

// MARK: - World layer (frames, links and cards in wall coordinates)

private struct NotCardSizeKey: PreferenceKey {
    static var defaultValue: [String: CGSize] = [:]
    static func reduce(value: inout [String: CGSize], nextValue: () -> [String: CGSize]) { value.merge(nextValue()) { $1 } }
}

/// Everything on the wall, in wall coordinates. It does not observe the viewport, so panning and zooming only move
/// this layer and never rebuild the cards.
private struct NotWorld: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState
    let viewport: NotViewport
    let direction: LayoutDirection
    @State private var sizes: [String: CGSize] = [:]
    /// A frame being dragged moves its cards with it.
    @State private var groupDrag: (id: String, delta: CGSize, members: Set<String>)? = nil

    var body: some View {
        let notes = store.notes(onWall: state.currentWallId).filter(state.matches)
        let groups = store.groups(onWall: state.currentWallId)
        ZStack(alignment: .topLeading) {
            ForEach(groups) { g in
                NotGroupView(group: g, viewport: viewport, direction: direction, count: store.notes(in: g).count,
                             liveDelta: groupDrag?.id == g.id ? groupDrag!.delta : .zero,
                             onDrag: { delta in
                                 if let delta {
                                     let members = groupDrag?.members ?? Set(store.notes(in: g).map(\.fileName))
                                     groupDrag = (g.id, delta, members)
                                 } else if let d = groupDrag?.delta {
                                     groupDrag = nil
                                     store.moveGroup(id: g.id, delta: d)
                                 }
                             })
            }
            NotLinksShape(frames: linkFrames(notes))
                .stroke(Color.indigo.opacity(0.5), style: StrokeStyle(lineWidth: 2, lineCap: .round, dash: [6, 5]))
                .allowsHitTesting(false)
            ForEach(notes) { note in
                NotCard(note: note, viewport: viewport, direction: direction,
                        extraOffset: groupDrag.map { $0.members.contains(note.fileName) ? $0.delta : .zero } ?? .zero)
                    .zIndex(state.editing == note.fileName ? 10 : (state.selected.contains(note.fileName) ? 2 : 0))
            }
        }
        // A zero-sized box at the wall's origin: the cards overflow it, so the stage's own size (and the dock centred
        // on it) never grows with the wall.
        .frame(width: 0, height: 0, alignment: .topLeading)
        .onPreferenceChange(NotCardSizeKey.self) { new in
            sizes.merge(new) { $1 }
            state.cardSizes.merge(new) { $1 }
        }
    }

    private func linkFrames(_ notes: [NotItem]) -> [(CGRect, CGRect)] {
        let byName = Dictionary(notes.map { ($0.fileName, $0) }, uniquingKeysWith: { a, _ in a })
        func frame(_ n: NotItem) -> CGRect {
            let p = store.wallPositions[n.fileName] ?? NotPoint(x: 64, y: 84)
            var r = CGRect(origin: CGPoint(x: p.x, y: p.y), size: sizes[n.fileName] ?? CGSize(width: 268, height: 150))
            if let d = groupDrag, d.members.contains(n.fileName) { r = r.offsetBy(dx: d.delta.width, dy: d.delta.height) }
            return r
        }
        return store.wallLinks.compactMap { pair in
            guard pair.count == 2, let a = byName[pair[0]], let b = byName[pair[1]] else { return nil }
            return (frame(a), frame(b))
        }
    }
}

/// Links between cards: soft dashed curves from centre to centre (under the cards).
private struct NotLinksShape: Shape {
    let frames: [(CGRect, CGRect)]

    func path(in rect: CGRect) -> Path {
        var p = Path()
        for (fa, fb) in frames {
            let a = CGPoint(x: fa.midX, y: fa.midY), b = CGPoint(x: fb.midX, y: fb.midY)
            let midX = (a.x + b.x) / 2
            p.move(to: a)
            p.addCurve(to: b, control1: CGPoint(x: midX, y: a.y), control2: CGPoint(x: midX, y: b.y))
        }
        return p
    }
}

extension View {
    /// Reports the card's size to the wall (links and frames around selections use it).
    func notReportSize(_ fileName: String) -> some View {
        background(GeometryReader { g in Color.clear.preference(key: NotCardSizeKey.self, value: [fileName: g.size]) })
    }
}

// MARK: - Two-finger pan, pinch and trackpad scrolling (UIKit recognizers beside SwiftUI's)

/// SwiftUI on iOS 17 has no two-finger pan with a moving pinch centre, so the canvas adds UIKit recognizers to its
/// hosting view: pinch (zoom about the fingers), two-finger pan, and indirect scrolling (trackpad, mouse wheel).
/// They only take touches inside the canvas and run together with the cards' own gestures.
private struct NotGestureBridge: UIViewRepresentable {
    let viewport: NotViewport

    func makeUIView(context: Context) -> NotGestureView {
        let v = NotGestureView()
        v.viewport = viewport
        return v
    }

    func updateUIView(_ uiView: NotGestureView, context: Context) { uiView.viewport = viewport }

    static func dismantleUIView(_ uiView: NotGestureView, coordinator: ()) { uiView.detach() }
}

final class NotGestureView: UIView {
    weak var viewport: NotViewport?
    private weak var host: UIView?
    private lazy var pinch = UIPinchGestureRecognizer(target: self, action: #selector(onPinch(_:)))
    private lazy var pan2 = UIPanGestureRecognizer(target: self, action: #selector(onPan2(_:)))
    private lazy var scroll = UIPanGestureRecognizer(target: self, action: #selector(onScroll(_:)))
    private var active = 0
    private lazy var filter = Filter(view: self)

    /// The recognizers' delegate (UIView has its own gestureRecognizerShouldBegin, so it is a separate object).
    final class Filter: NSObject, UIGestureRecognizerDelegate {
        weak var view: NotGestureView?
        init(view: NotGestureView) { self.view = view }

        func gestureRecognizer(_ g: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            view?.inside(touch.location(in: view)) ?? false
        }

        func gestureRecognizerShouldBegin(_ g: UIGestureRecognizer) -> Bool { view?.inside(g.location(in: view)) ?? false }

        func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        backgroundColor = .clear
    }

    required init?(coder: NSCoder) { fatalError() }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil { detach() } else { attach() }
    }

    private func attach() {
        guard host == nil else { return }
        // The nearest SwiftUI hosting view: it sees every touch over the canvas, cards included.
        var v: UIView? = superview
        var found: UIView? = nil
        while let cur = v {
            if String(describing: type(of: cur)).contains("HostingView") { found = cur; break }
            v = cur.superview
        }
        guard let target = found ?? superview else { return }
        pan2.minimumNumberOfTouches = 2
        pan2.maximumNumberOfTouches = 2
        scroll.allowedTouchTypes = []
        scroll.allowedScrollTypesMask = .all
        for r in [pinch, pan2, scroll] as [UIGestureRecognizer] {
            r.delegate = filter
            r.cancelsTouchesInView = false
            r.delaysTouchesBegan = false
            r.delaysTouchesEnded = false
            target.addGestureRecognizer(r)
        }
        host = target
    }

    func detach() {
        for r in [pinch, pan2, scroll] as [UIGestureRecognizer] { r.view?.removeGestureRecognizer(r) }
        host = nil
    }

    /// Touches on sheets and popovers never reach the host view, so the canvas bounds are the only filter.
    fileprivate func inside(_ point: CGPoint) -> Bool { window != nil && bounds.contains(point) }

    private func track(_ state: UIGestureRecognizer.State) {
        viewport?.userMoved = true
        switch state {
        case .began: active += 1
        case .ended, .cancelled, .failed: active = max(0, active - 1)
        default: break
        }
        viewport?.multiTouch = active > 0
    }

    @objc private func onPinch(_ g: UIPinchGestureRecognizer) {
        track(g.state)
        guard let viewport, g.state == .began || g.state == .changed else { return }
        let anchor = g.location(in: self)
        viewport.zoom(by: g.scale, anchor: anchor)
        g.scale = 1
    }

    @objc private func onPan2(_ g: UIPanGestureRecognizer) {
        track(g.state)
        guard let viewport, g.state == .changed else { return }
        let t = g.translation(in: self)
        viewport.pan = CGSize(width: viewport.pan.width + t.x, height: viewport.pan.height + t.y)
        g.setTranslation(.zero, in: self)
    }

    @objc private func onScroll(_ g: UIPanGestureRecognizer) {
        guard let viewport, g.state == .changed else { return }
        viewport.userMoved = true
        let t = g.translation(in: self)
        viewport.pan = CGSize(width: viewport.pan.width + t.x, height: viewport.pan.height + t.y)
        g.setTranslation(.zero, in: self)
    }
}

// MARK: - The dock

/// The wall's floating dock (as on the Mac: material, radius 16, icon over a short name). iPad: Note, Checklist,
/// Sticky, Link, File | Group, Connect. iPhone (five at most): Add ▾, File, Group, Connect, List.
struct NotDock: View {
    @EnvironmentObject private var state: NotState
    let compact: Bool
    /// The iPhone's dock switches to the list; on iPad the bar's Wall/List does.
    var showsList = true

    var body: some View {
        HStack(alignment: .top, spacing: 2) {
            if compact {
                Menu {
                    Button { state.addCard(.note) } label: { Label(tr("not_kind_note"), suite: NotKind.note.icon) }
                        .accessibilityIdentifier("not-add-note")
                    Button { state.addCard(.checklist) } label: { Label(tr("not_kind_checklist"), suite: NotKind.checklist.icon) }
                        .accessibilityIdentifier("not-add-checklist")
                    Button { state.addCard(.sticky) } label: { Label(tr("not_kind_sticky"), suite: NotKind.sticky.icon) }
                        .accessibilityIdentifier("not-add-sticky")
                    Button { state.linkSheet = true } label: { Label(tr("not_kind_link"), suite: NotKind.link.icon) }
                        .accessibilityIdentifier("not-add-link")
                } label: {
                    NotDockLabel(title: tr("not_add"), icon: "plus")
                } primaryAction: {
                    state.addCard(.note)
                }
                .accessibilityIdentifier("not-dock-add")
            } else {
                NotDockButton(title: tr("not_kind_note"), icon: NotKind.note.icon, id: "not-dock-note") { state.addCard(.note) }
                NotDockButton(title: tr("not_kind_checklist"), icon: NotKind.checklist.icon, id: "not-dock-checklist") { state.addCard(.checklist) }
                NotDockButton(title: tr("not_kind_sticky"), icon: NotKind.sticky.icon, id: "not-dock-sticky") { state.addCard(.sticky) }
                NotDockButton(title: tr("not_kind_link"), icon: NotKind.link.icon, id: "not-dock-link") { state.linkSheet = true }
            }
            Menu {
                Button { state.importer = true } label: { Label(tr("not_files"), suite: "folder") }
                Button { state.photoPicker = true } label: { Label(tr("not_photos"), suite: "picture") }
                    .accessibilityIdentifier("not-add-photos")
            } label: {
                NotDockLabel(title: tr("not_kind_file"), icon: NotKind.file.icon)
            } primaryAction: {
                state.importer = true
            }
            .accessibilityIdentifier("not-dock-file")
            if !compact {
                Rectangle().fill(Theme.line).frame(width: 0.5, height: 34).padding(.horizontal, 4).padding(.top, 8)
            }
            NotDockButton(title: tr("not_group"), icon: "dashedFrame", id: "not-dock-group") { state.addGroup() }
            NotDockButton(title: state.connectMode ? (state.connectSource == nil ? tr("not_pick_card") : tr("not_pick_target")) : tr("not_connect"),
                          icon: "line", id: "not-dock-connect", active: state.connectMode) {
                state.connectMode.toggle()
                state.connectSource = nil
            }
            if compact && showsList {
                NotDockButton(title: tr("not_list"), icon: "bulletList", id: "not-dock-list") {
                    state.endEditing()
                    state.style = .list
                    state.filter = .wall(state.currentWallId)
                }
            }
        }
        .padding(6)
        .frame(maxWidth: compact ? 440 : 560)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
        .shadow(color: .black.opacity(0.14), radius: 12, y: 4)
        .padding(.horizontal, 12).padding(.top, 6).padding(.bottom, 8)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(tr("not_tools"))
        .accessibilityIdentifier("not-dock")
    }
}

private struct NotDockLabel: View {
    let title: String
    let icon: String
    var active = false

    var body: some View {
        VStack(spacing: 3) {
            KitIcon(name: icon, side: 22)
            Text(title).font(.caption2.weight(.medium)).lineLimit(1).minimumScaleFactor(0.75)
        }
        .frame(maxWidth: 76, minHeight: 50)
        .frame(maxWidth: .infinity)
        .background(active ? Theme.on : .clear, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
        .foregroundStyle(active ? Theme.onText : Theme.text)
        .contentShape(Rectangle())
    }
}

private struct NotDockButton: View {
    let title: String
    let icon: String
    let id: String
    var active = false
    let action: () -> Void

    var body: some View {
        Button(action: action) { NotDockLabel(title: title, icon: icon, active: active) }
            .buttonStyle(.plain)
            .accessibilityAddTraits(active ? .isSelected : [])
            .accessibilityIdentifier(id)
    }
}
