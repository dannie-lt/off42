import SwiftUI

// MARK: - New meeting, join by link, add contact, settings (the Mac's sheets)

struct ComNewMeetingSheet: View {
    @ObservedObject var state: ComAppState
    @Environment(\.dismiss) private var dismiss
    @State private var title = ""
    @State private var video = true

    var body: some View {
        KitSheet(title: tr("com_new_meeting"), primary: tr("com_create_and_start"), primaryIdentifier: "com-meeting-create",
                 closeIdentifier: "com-sheet-close", close: { dismiss() }, action: create) {
            KitLabel(text: tr("com_room_name"))
            KitField(text: $title, placeholder: tr("com_room_name_placeholder"), identifier: "com-meeting-title")
            KitSegments(items: [(true, tr("com_video_call")), (false, tr("com_voice_call"))], selection: $video,
                        identifier: "com-meeting-kind")
            Text(tr("com_meeting_note")).font(.footnote).foregroundStyle(Theme.sub)
        }
        .kitSheet([.medium])
    }

    private func create() {
        let clean = title.trimmingCharacters(in: .whitespacesAndNewlines)
        let audioOnly = !video
        dismiss()
        // The room is made only once the terms are accepted (Cancel creates nothing).
        state.withTerms { [state] in
            let slug = ComStore.shared.sanitizeSlug(clean.isEmpty ? "meet-\(Int.random(in: 100...999))" : clean)
            let r = ComStore.shared.ensureRoom(slug: slug, title: clean.isEmpty ? slug : clean, kind: .meeting, asHost: true)
            state.syncFromStore()
            state.startCall(in: r, audioOnly: audioOnly)
            state.copyInvite(for: r)
        }
    }
}

struct ComJoinLinkSheet: View {
    @ObservedObject var state: ComAppState
    @Environment(\.dismiss) private var dismiss
    @State private var link = ""
    @State private var video = true

    private var slug: String? { ComStore.parseInviteSlug(link) }

    var body: some View {
        KitSheet(title: tr("com_join_invitation"), primary: tr("com_join"), primaryIdentifier: "com-join-go", primaryEnabled: slug != nil,
                 closeIdentifier: "com-sheet-close", close: { dismiss() }, action: join) {
            KitLabel(text: tr("com_invitation_link"))
            HStack(spacing: 8) {
                TextField(tr("com_link_placeholder"), text: $link)
                    .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                    .padding(.horizontal, 12).frame(height: Theme.touch)
                    .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                    .accessibilityIdentifier("com-join-field")
                PasteButton(payloadType: String.self) { strings in if let s = strings.first { link = s } }
                    .labelStyle(.iconOnly).buttonBorderShape(.roundedRectangle)
            }
            KitSegments(items: [(true, tr("com_with_video")), (false, tr("com_voice_only"))], selection: $video, identifier: "com-join-kind")
            if let slug { Text(verbatim: "/join/\(slug)").font(.footnote.monospaced()).foregroundStyle(Theme.sub) }
        }
        .kitSheet([.medium])
    }

    private func join() {
        guard let slug else { return }
        let audioOnly = !video || link.contains("audioOnly=1")
        dismiss()
        state.withTerms { [state] in
            let r = ComStore.shared.ensureRoom(slug: slug, asHost: false)
            state.syncFromStore()
            state.startCall(in: r, audioOnly: audioOnly)
        }
    }
}

struct ComAddContactSheet: View {
    @ObservedObject var state: ComAppState
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var query = ""

    var body: some View {
        KitSheet(title: tr("com_add_contact"), primary: tr("com_save_contact"), primaryIdentifier: "com-contact-save",
                 primaryEnabled: !query.trimmingCharacters(in: .whitespaces).isEmpty,
                 closeIdentifier: "com-sheet-close", close: { dismiss() }, action: saveLocal) {
            KitField(text: $name, placeholder: tr("com_contact_name"), identifier: "com-contact-name")
            TextField(tr("com_contact_query"), text: $query)
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .textContentType(.telephoneNumber)
                .padding(.horizontal, 12).frame(height: Theme.touch)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                .accessibilityIdentifier("com-contact-query")
                .onSubmit(saveLocal)
            Text(tr("com_contact_on_device")).font(.footnote).foregroundStyle(Theme.sub)
        }
        .kitSheet()
    }

    private func saveLocal() {
        let q = query.trimmingCharacters(in: .whitespaces)
        guard !q.isEmpty else { return }
        let norm = ComContact.normalizePhone(q)
        let isMail = q.contains("@") && !q.hasPrefix("@")
        let c = ComContact(id: UUID().uuidString, name: name.isEmpty ? q : name, email: isMail ? q : "",
                           phone: isMail ? "" : (norm.isEmpty ? q : norm), company: "", com42Slug: "", favorite: false, source: "local")
        ComContactStore.shared.upsert(c)
        state.tab = .contacts
        dismiss()
    }
}

struct ComSettingsSheet: View {
    @ObservedObject var state: ComAppState
    @Environment(\.dismiss) private var dismiss
    @State private var name = ComStore.shared.config.displayName
    @State private var server = ComStore.shared.config.publicBaseURL
    @State private var alwaysRelay = ComStore.shared.config.alwaysRelayWhenOffline
    @ObservedObject private var account = ComAccount.shared

    var body: some View {
        KitSheet(title: tr("com_settings"), primary: tr("com_save"), primaryIdentifier: "com-settings-save",
                 primaryEnabled: !name.trimmingCharacters(in: .whitespaces).isEmpty && URL(string: server)?.host != nil,
                 closeIdentifier: "com-sheet-close", close: { dismiss() }, action: save) {
            KitLabel(text: tr("com_your_name"))
            KitField(text: $name, placeholder: tr("com_your_name"), identifier: "com-settings-name")
            Text(tr("com_your_name_detail")).font(.footnote).foregroundStyle(Theme.sub)
            KitLabel(text: tr("com_server_address"))
            TextField("https://com.off42.cc", text: $server)
                .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                .padding(.horizontal, 12).frame(height: Theme.touch)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                .accessibilityIdentifier("com-settings-server")
            Toggle(tr("com_always_relay_setting"), isOn: $alwaysRelay).tint(Theme.accent)
            ComContactsSyncToggle(state: state)
            ComAccountSection(account: account)
            ComBlockedPeopleSection(state: state)
            ComTermsSection(state: state)
        }
        .kitSheet([.large])
    }

    private func save() {
        let cfg = ComStore.shared
        cfg.config.displayName = name.trimmingCharacters(in: .whitespaces)
        cfg.config.publicBaseURL = server.trimmingCharacters(in: .whitespaces)
        cfg.config.alwaysRelayWhenOffline = alwaysRelay
        cfg.save()
        state.syncFromStore()
        dismiss()
    }
}

/// Dannie ID in COM42 settings: sign in through login.dannie.cc in the browser sheet; when signed in, the name and
/// Dannie ID, "Account & contacts" and account deletion (both pages on login.dannie.cc) and signing out.
struct ComAccountSection: View {
    @ObservedObject var account: ComAccount
    @State private var confirmDelete = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(tr("com_account")).font(.subheadline.weight(.semibold))
            if account.isSignedIn {
                HStack(spacing: 10) {
                    ComAvatar(kind: .direct, title: account.profile.displayName, size: 36)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(account.profile.displayName).font(.body.weight(.medium))
                        if !account.profile.dnccId.isEmpty {
                            Text(account.profile.dnccId).font(.footnote.monospacedDigit()).foregroundStyle(Theme.sub)
                                .textSelection(.enabled)
                        }
                    }
                }
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("com-account-profile")
                Button(tr("com_account_contacts")) { account.openAccountAndContacts() }
                    .accessibilityIdentifier("com-account-contacts")
                Button(tr("com_sign_out")) { account.signOut() }
                    .accessibilityIdentifier("com-account-sign-out")
                Button(tr("com_delete_account"), role: .destructive) { confirmDelete = true }
                    .accessibilityIdentifier("com-account-delete")
            } else {
                Text(tr("com_account_note")).font(.footnote).foregroundStyle(Theme.sub)
                Button {
                    account.start()
                } label: {
                    HStack(spacing: 8) {
                        if account.busy { ProgressView() }
                        Text(tr("com_sign_in"))
                    }
                }
                .buttonStyle(ComCardButtonStyle(primary: true))
                .disabled(account.busy || ComEnvironment.isOffline)
                .accessibilityIdentifier("com-account-sign-in")
            }
            if let error = account.error {
                Text(error).font(.footnote).foregroundStyle(.red)
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
        .confirmationDialog(tr("com_delete_account"), isPresented: $confirmDelete, titleVisibility: .visible) {
            Button(tr("com_delete_account"), role: .destructive) { account.deleteAccount() }
            Button(tr("cancel"), role: .cancel) {}
        } message: {
            Text(tr("com_delete_account_detail"))
        }
    }
}
