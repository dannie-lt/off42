import AVKit
import SwiftUI

// MARK: - The call screen (full-screen stage, Apple call controls)

/// Video stage edge to edge, a quiet top bar (minimise, title, status, participants) and the call controls as round
/// buttons in a dark platter (mute, camera, audio route, more, red end), as in FaceTime. The stage is the relay's
/// call page (ComCallWebController); a tap on it shows or hides the controls.
struct ComCallScreen: View {
    @ObservedObject var state: ComAppState
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var hudHidden = false
    @State private var showPeople = false
    @State private var confirmLeave = false

    private var call: ComCallSnapshot { state.call }
    private var room: ComRoom? { state.callRoom }
    private var regular: Bool { sizeClass == .regular }

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            ComCallWebStage(controller: state.webView).ignoresSafeArea()

            if showsPlaceholder { placeholder.transition(.opacity) }
            if call.waiting { waitingCard }

            VStack(spacing: 10) {
                if !hudHidden || call.drawMode { topBar.transition(.move(edge: .top).combined(with: .opacity)) }
                if call.isHost, let first = call.waitingList.first { knockBanner(first) }
                Spacer(minLength: 0)
                if call.drawMode { drawPalette.transition(.move(edge: .bottom).combined(with: .opacity)) }
                else if !hudHidden { controls.transition(.move(edge: .bottom).combined(with: .opacity)) }
            }
            .padding(.horizontal, 12)
            .padding(.bottom, 8)
        }
        .environment(\.colorScheme, .dark)
        .statusBarHidden(hudHidden && !call.drawMode)
        .onAppear { state.webView.onTap = { withAnimation(.easeInOut(duration: 0.2)) { hudHidden.toggle() } } }
        .sheet(isPresented: $showPeople) { ComCallPeopleSheet(state: state) }
        .confirmationDialog(tr("com_leave_title"), isPresented: $confirmLeave, titleVisibility: .visible) {
            Button(tr("com_leave_call"), role: .destructive) { state.hangUp(endForAll: false) }
            Button(tr("com_end_for_all"), role: .destructive) { state.hangUp(endForAll: true) }
            Button(tr("cancel"), role: .cancel) {}
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("com-call-screen")
    }

    /// While nobody's video is on the stage: the room's avatar and name (the page shows tiles once media flows).
    private var showsPlaceholder: Bool {
        !call.joined || (ComEnvironment.isOffline && (call.camOff || call.others.isEmpty))
    }

    private var title: String { room?.title ?? "COM42" }

    private var status: String {
        if !call.joined { return state.callCallingName.map { tr("com_calling", $0) } ?? tr("com_connecting") }
        if call.waiting { return tr("com_waiting_room") }
        if call.others.isEmpty { return state.callCallingName.map { tr("com_calling", $0) } ?? tr("com_waiting_for_others") }
        return Self.duration(call.elapsed)
    }

    static func duration(_ s: Int) -> String {
        s >= 3600 ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60) : String(format: "%02d:%02d", s / 60, s % 60)
    }

    private var placeholder: some View {
        VStack(spacing: 14) {
            ComAvatar(kind: room?.kind ?? .meeting, title: title, size: 112, tint: Theme.accent)
            Text(title).font(.title.weight(.semibold)).foregroundStyle(.white).multilineTextAlignment(.center)
            Text(status).font(.body.monospacedDigit()).foregroundStyle(.white.opacity(0.7))
        }
        .padding(.horizontal, 32)
        .accessibilityElement(children: .combine)
    }

    // MARK: Top bar

    private var topBar: some View {
        HStack(spacing: 12) {
            ComRoundButton(symbol: "collapse", label: tr("com_minimize"), identifier: "com-call-minimize", size: 40) {
                withAnimation(.spring(duration: 0.3)) { state.callCollapsed = true }
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.headline).foregroundStyle(.white).lineLimit(1)
                Text(status).font(.subheadline.monospacedDigit()).foregroundStyle(.white.opacity(0.72)).lineLimit(1)
                    .accessibilityIdentifier("com-call-status")
            }
            Spacer(minLength: 8)
            Button { showPeople = true } label: {
                HStack(spacing: 6) {
                    KitIcon(name: "person.2", side: 18)
                    Text("\(max(1, call.peers.count))").font(.subheadline.weight(.semibold).monospacedDigit())
                    if !call.waitingList.isEmpty { Circle().fill(Color.orange).frame(width: 8, height: 8) }
                }
                .foregroundStyle(.white)
                .padding(.horizontal, 12).frame(height: 40)
                .background(.white.opacity(0.16), in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(tr("com_participants"))
            .accessibilityValue("\(max(1, call.peers.count))")
            .accessibilityIdentifier("com-call-people")
        }
        .padding(.horizontal, 6).padding(.top, 4)
    }

    private func knockBanner(_ guest: ComCallPeer) -> some View {
        HStack(spacing: 10) {
            ComAvatar(kind: .direct, title: guest.name, size: 34, tint: .orange)
            Text(call.waitingList.count > 1 ? tr("com_guests_waiting", call.waitingList.count) : tr("com_guest_waiting", guest.name))
                .font(.subheadline.weight(.medium)).foregroundStyle(.white).lineLimit(2)
            Spacer(minLength: 6)
            Button(tr("com_decline")) { state.webView.admit(guest.id, allow: false) }
                .buttonStyle(ComCardButtonStyle(primary: false, tint: .white))
                .accessibilityIdentifier("com-knock-decline")
            Button(call.waitingList.count > 1 ? tr("com_admit_all") : tr("com_admit")) {
                if call.waitingList.count > 1 { state.webView.admitAll() } else { state.webView.admit(guest.id, allow: true) }
            }
            .buttonStyle(ComCardButtonStyle(primary: true, tint: .green))
            .accessibilityIdentifier("com-knock-admit")
        }
        .padding(10)
        .frame(maxWidth: 520)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
    }

    private var waitingCard: some View {
        VStack(spacing: 12) {
            ProgressView().tint(.white)
            Text(tr("com_waiting_host")).font(.headline).foregroundStyle(.white).multilineTextAlignment(.center)
            Text(tr("com_waiting_host_detail")).font(.subheadline).foregroundStyle(.white.opacity(0.7)).multilineTextAlignment(.center)
        }
        .padding(22)
        .frame(maxWidth: 360)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
        .padding(24)
    }

    // MARK: Controls

    private var controls: some View {
        HStack(alignment: .top, spacing: regular ? 18 : 10) {
            ComCallControl(symbol: call.muted ? "mic.slash.fill" : "mic.fill", label: call.muted ? tr("com_unmute") : tr("com_mute"),
                           identifier: "com-call-mic", inverted: call.muted) { state.webView.toggleMic() }
            ComCallControl(symbol: call.camOff ? "video.slash.fill" : "video.fill", label: tr("com_camera"),
                           identifier: "com-call-camera", inverted: call.camOff) { state.webView.toggleCam() }
            if regular && !call.camOff {
                ComCallControl(symbol: "arrow.triangle.2.circlepath.camera", label: tr("com_flip"), identifier: "com-call-flip") {
                    state.webView.flipCamera()
                }
            }
            ComCallRouteControl()
            if regular {
                if call.canShare {
                    ComCallControl(symbol: "rectangle.on.rectangle", label: tr("com_share_screen"), identifier: "com-call-share",
                                   inverted: call.sharing) { state.webView.toggleScreenShare() }
                }
                if call.canDraw {
                    ComCallControl(symbol: "pencil.tip", label: tr("com_draw"), identifier: "com-call-draw") { state.webView.toggleDraw() }
                }
                if call.hasRemoteVideo {
                    ComCallControl(symbol: "pip.enter", label: tr("com_pip"), identifier: "com-call-pip") { state.webView.togglePictureInPicture() }
                }
            } else {
                moreMenu
            }
            ComCallControl(symbol: "phone.down.fill", label: tr("com_end"), identifier: "com-call-end", tint: .red) {
                if call.isHost && !call.others.isEmpty { confirmLeave = true } else { state.hangUp(endForAll: false) }
            }
        }
        .padding(.horizontal, regular ? 22 : 12).padding(.top, 12).padding(.bottom, 8)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: Theme.dockRadius + 8, style: .continuous))
        .frame(maxWidth: .infinity)
    }

    private var moreMenu: some View {
        Menu {
            if !call.camOff {
                Button { state.webView.flipCamera() } label: { Label(tr("com_flip"), systemImage: "arrow.triangle.2.circlepath.camera") }
            }
            if call.hasRemoteVideo {
                Button { state.webView.togglePictureInPicture() } label: { Label(tr("com_pip"), systemImage: "pip.enter") }
            }
            if call.canShare {
                Button { state.webView.toggleScreenShare() } label: { Label(tr("com_share_screen"), systemImage: "rectangle.on.rectangle") }
            }
            if call.canDraw {
                Button { state.webView.toggleDraw() } label: { Label(tr("com_draw"), systemImage: "pencil.tip") }
            }
            Button { showPeople = true } label: { Label(tr("com_participants"), suite: "person.2") }
            if let room {
                ShareLink(item: ComStore.shared.inviteLink(for: room)) { Label(tr("com_invite"), suite: "share") }
            }
        } label: {
            ComCallControlLabel(symbol: "more", label: tr("com_more"), inverted: false, tint: nil)
        }
        .accessibilityIdentifier("com-call-more")
    }

    /// Drawing on the shared screen (the Mac's annotations): colours, Clear, Done. Strokes go to everyone in the room.
    private var drawPalette: some View {
        HStack(spacing: 12) {
            ForEach(ComCallScreen.drawColors, id: \.self) { hex in
                Button { state.webView.setDrawColor(hex) } label: {
                    Circle().fill(Color(hex: hex) ?? .red).frame(width: 30, height: 30)
                        .overlay(Circle().stroke(.white.opacity(0.7), lineWidth: 1))
                }
                .buttonStyle(.plain)
                .accessibilityLabel(tr("com_draw_color"))
                .accessibilityIdentifier("com-draw-\(hex.dropFirst())")
            }
            Divider().frame(height: 26).overlay(Color.white.opacity(0.3))
            Button(tr("com_clear")) { state.webView.clearDrawing() }
                .buttonStyle(ComCardButtonStyle(primary: false, tint: .white))
                .accessibilityIdentifier("com-draw-clear")
            Button(tr("done")) { state.webView.toggleDraw() }
                .buttonStyle(ComCardButtonStyle(primary: true, tint: Theme.accent))
                .accessibilityIdentifier("com-draw-done")
        }
        .padding(12)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous))
        .overlay(alignment: .top) {
            Text(tr("com_draw_hint")).font(.footnote).foregroundStyle(.white.opacity(0.8)).offset(y: -26)
        }
    }

    static let drawColors = ["#ef4444", "#facc15", "#22c55e", "#38bdf8", "#ffffff"]
}

/// A round call control with its caption underneath (inverted = white disc, the state that differs from normal).
struct ComCallControl: View {
    let symbol: String
    let label: String
    let identifier: String
    var inverted = false
    var tint: Color? = nil
    let action: () -> Void

    var body: some View {
        Button(action: action) { ComCallControlLabel(symbol: symbol, label: label, inverted: inverted, tint: tint) }
            .buttonStyle(.plain)
            .accessibilityLabel(label)
            .accessibilityAddTraits(inverted ? .isSelected : [])
            .accessibilityIdentifier(identifier)
    }
}

struct ComCallControlLabel: View {
    let symbol: String
    let label: String
    let inverted: Bool
    let tint: Color?
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 58

    var body: some View {
        VStack(spacing: 6) {
            Image(suite: symbol, side: 24)
                .font(.system(size: 22, weight: .semibold))
                .foregroundStyle(inverted ? Color.black : Color.white)
                .frame(width: min(side, 72), height: min(side, 72))
                .background(Circle().fill(tint ?? (inverted ? Color.white : Color.white.opacity(0.2))))
            Text(label).font(.caption2.weight(.medium)).foregroundStyle(.white.opacity(0.9)).lineLimit(1).minimumScaleFactor(0.7)
                .frame(maxWidth: min(side, 72) + 14)
        }
        .contentShape(Rectangle())
    }
}

/// The audio route (speaker, iPhone, AirPods…) as a call control: the system route picker inside the round button.
struct ComCallRouteControl: View {
    @ScaledMetric(relativeTo: .body) private var side: CGFloat = 58

    var body: some View {
        VStack(spacing: 6) {
            ZStack {
                Circle().fill(Color.white.opacity(0.2))
                ComRoutePicker().frame(width: 40, height: 40)
            }
            .frame(width: min(side, 72), height: min(side, 72))
            Text(tr("com_audio")).font(.caption2.weight(.medium)).foregroundStyle(.white.opacity(0.9)).lineLimit(1)
                .minimumScaleFactor(0.7).frame(maxWidth: min(side, 72) + 14)
        }
    }
}

/// A small round translucent button for the call's top bar and the minimised call.
struct ComRoundButton: View {
    let symbol: String
    let label: String
    let identifier: String
    var size: CGFloat = 36
    var fill: Color = .white.opacity(0.16)
    var ink: Color = .white
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(suite: symbol, side: size * 0.45).font(.system(size: size * 0.4, weight: .semibold))
                .foregroundStyle(ink).frame(width: size, height: size).background(Circle().fill(fill))
                .frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityIdentifier(identifier)
    }
}

// MARK: - Participants

struct ComCallPeopleSheet: View {
    @ObservedObject var state: ComAppState
    @Environment(\.dismiss) private var dismiss
    @State private var confirmRemove: ComCallPeer?

    var body: some View {
        NavigationStack {
            List {
                if state.call.isHost && !state.call.waitingList.isEmpty {
                    Section(tr("com_waiting_to_join")) {
                        ForEach(state.call.waitingList) { p in
                            HStack {
                                ComAvatar(kind: .direct, title: p.name, size: 34, tint: .orange)
                                Text(p.name).lineLimit(1)
                                Spacer()
                                Button(tr("com_decline")) { state.webView.admit(p.id, allow: false) }.buttonStyle(.bordered)
                                Button(tr("com_admit")) { state.webView.admit(p.id, allow: true) }.buttonStyle(.borderedProminent).tint(.green)
                            }
                        }
                    }
                }
                Section(tr("com_in_call")) {
                    ForEach(state.call.peers.isEmpty ? [ComCallPeer(id: "me", name: state.displayName, mic: !state.call.muted,
                                                                    cam: !state.call.camOff, screen: false, me: true)] : state.call.peers) { p in
                        HStack(spacing: 10) {
                            ComAvatar(kind: .direct, title: p.name, size: 34, tint: Theme.accent)
                            Text(p.me ? tr("com_you_name", p.name) : p.name).lineLimit(1)
                            Spacer()
                            if p.screen { Image(systemName: "rectangle.on.rectangle").foregroundStyle(.green).accessibilityLabel(tr("com_sharing_screen")) }
                            Image(systemName: p.cam ? "video.fill" : "video.slash").foregroundStyle(p.cam ? Theme.text : Theme.sub)
                                .accessibilityLabel(p.cam ? tr("com_camera_on") : tr("com_camera_off"))
                            Image(systemName: p.mic ? "mic.fill" : "mic.slash").foregroundStyle(p.mic ? Theme.text : Color.red)
                                .accessibilityLabel(p.mic ? tr("com_mic_on") : tr("com_mic_off"))
                        }
                        .accessibilityElement(children: .combine)
                        .swipeActions {
                            if state.call.isHost && !p.me {
                                Button(tr("com_remove"), role: .destructive) { confirmRemove = p }
                                Button(tr("com_mute")) { state.webView.moderate(p.id, action: "force_mute") }.tint(.orange)
                            }
                        }
                        .contextMenu {
                            if !p.me, let room = state.callRoom {
                                if state.call.isHost {
                                    Button(role: .destructive) { confirmRemove = p } label: {
                                        Label(tr("com_remove_from_call"), suite: "close")
                                    }
                                    .accessibilityIdentifier("com-call-remove")
                                    Divider()
                                }
                                ComPersonMenuItems(state: state, person: ComPeople.callPeer(id: p.id, name: p.name, roomSlug: room.slug),
                                                   roomSlug: room.slug, leaving: { dismiss() })
                            }
                        }
                    }
                }
                if let room = state.callRoom {
                    Section {
                        ShareLink(item: ComStore.shared.inviteLink(for: room)) { Label(tr("com_invite"), suite: "share") }
                        Button { state.copyInvite(for: room) } label: { Label(tr("com_copy_link"), suite: "link") }
                    } footer: {
                        Text(ComStore.shared.inviteLink(for: room)).textSelection(.enabled)
                    }
                }
            }
            .navigationTitle(tr("com_participants"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button(tr("done")) { dismiss() } } }
            .alert(tr("com_remove_title", confirmRemove?.name ?? ""),
                   isPresented: Binding(get: { confirmRemove != nil }, set: { if !$0 { confirmRemove = nil } })) {
                Button(tr("com_remove_from_call"), role: .destructive) {
                    if let p = confirmRemove { state.removeFromCall(p) }
                    confirmRemove = nil
                }
                Button(tr("cancel"), role: .cancel) { confirmRemove = nil }
            } message: {
                Text(tr("com_remove_detail"))
            }
        }
        .presentationDetents([.medium, .large])
    }
}

// MARK: - Minimised call and incoming call

/// The call minimised over the chats: who, how long, mute, back to the call, end.
struct ComCallCapsule: View {
    @ObservedObject var state: ComAppState

    var body: some View {
        HStack(spacing: 10) {
            ZStack {
                Circle().fill(Color.green).frame(width: 34, height: 34)
                Image(suite: state.callAudioOnly ? "phone.fill" : "video.fill", side: 16).foregroundStyle(.white)
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(state.callRoom?.title ?? "COM42").font(.subheadline.weight(.semibold)).lineLimit(1)
                Text(state.call.muted ? tr("com_mic_off_people", max(1, state.call.peers.count))
                     : ComCallScreen.duration(state.call.elapsed))
                    .font(.caption.monospacedDigit()).foregroundStyle(Theme.sub).lineLimit(1)
            }
            Spacer(minLength: 6)
            ComRoundButton(symbol: state.call.muted ? "mic.slash.fill" : "mic.fill", label: state.call.muted ? tr("com_unmute") : tr("com_mute"),
                           identifier: "com-capsule-mic", size: 34, fill: state.call.muted ? Color.red.opacity(0.2) : Theme.fill,
                           ink: state.call.muted ? .red : Theme.text) { state.webView.toggleMic() }
            ComRoundButton(symbol: "expand", label: tr("com_return_to_call"), identifier: "com-capsule-expand", size: 34,
                           fill: Theme.fill, ink: Theme.text) {
                withAnimation(.spring(duration: 0.3)) { state.callCollapsed = false }
            }
            ComRoundButton(symbol: "phone.down.fill", label: tr("com_end"), identifier: "com-capsule-end", size: 34, fill: .red, ink: .white) {
                state.hangUp(endForAll: false)
            }
        }
        .padding(.leading, 12).padding(.trailing, 4).padding(.vertical, 6)
        .frame(maxWidth: 460)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
        .shadow(color: .black.opacity(0.18), radius: 14, y: 6)
        .padding(.horizontal, 12)
        .contentShape(Rectangle())
        .onTapGesture { withAnimation(.spring(duration: 0.3)) { state.callCollapsed = false } }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("com-call-capsule")
    }
}

/// A direct call ringing while the app is open (the relay's call events; no push server exists for a closed app).
struct ComIncomingBanner: View {
    @ObservedObject var state: ComAppState
    let call: ComIncomingCall

    var body: some View {
        VStack(spacing: 12) {
            HStack(spacing: 12) {
                ComAvatar(kind: .direct, title: call.fromName, size: 44, tint: Theme.accent)
                VStack(alignment: .leading, spacing: 2) {
                    Text(call.fromName).font(.headline).lineLimit(1)
                    Text(call.audioOnly ? tr("com_incoming_voice") : tr("com_incoming_video")).font(.subheadline).foregroundStyle(Theme.sub)
                }
                Spacer()
            }
            HStack(spacing: 10) {
                Button { state.declineIncomingCall(quickText: tr("com_busy_reply")) } label: { Text(tr("com_busy")).frame(maxWidth: .infinity) }
                    .buttonStyle(.bordered)
                Button(role: .destructive) { state.declineIncomingCall() } label: { Text(tr("com_decline")).frame(maxWidth: .infinity) }
                    .buttonStyle(.borderedProminent).tint(.red)
                Button { state.acceptIncomingCall(withVideo: !call.audioOnly) } label: { Text(tr("com_answer")).frame(maxWidth: .infinity) }
                    .buttonStyle(.borderedProminent).tint(.green)
                    .accessibilityIdentifier("com-incoming-answer")
            }
            .controlSize(.large)
        }
        .padding(14)
        .frame(maxWidth: 480)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
        .shadow(color: .black.opacity(0.22), radius: 18, y: 8)
        .padding(.horizontal, 12)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("com-incoming-call")
    }
}
