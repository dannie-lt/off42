import Contacts
import QuickLook
import SwiftUI
import UniformTypeIdentifiers

// EML42 on iPhone and iPad: reading a message — a clean sheet with the subject, the sender (Contact chip → call,
// write, meeting), the body (plain text, or HTML without scripts and remote content), attachments right under the
// text, and the quick reply bar pinned at the bottom. iPhone: message actions in the bottom toolbar; iPad: in the
// navigation bar over the message.

struct EmlReadingView: View {
    @ObservedObject var state: EmlAppState
    let message: EmlMessage
    @Environment(\.emlPhone) private var phone
    @Environment(\.emlInlineDetail) private var inlineDetail
    @State private var htmlHeight: CGFloat = 60
    @State private var allowRemote = false
    @State private var cardOpen = false
    @State private var previewURL: URL? = nil
    /// Save to Files: the file to write, its type and name (an .eml of the message or an attachment).
    @State private var saveDoc: EmlExportFile? = nil
    @State private var saveType: UTType = .emailMessage
    @State private var saveName = ""
    @State private var saving = false

    private var compact: Bool { phone }

    var body: some View {
        ScrollView(.vertical) {
            VStack(alignment: .leading, spacing: 0) {
                if message.mailbox == .drafts { draftBanner.padding(.bottom, 16) }
                header
                if let html = message.htmlBody, !html.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    if !allowRemote && EmlHTML.hasRemoteContent(html) { remoteBanner.padding(.top, 16) }
                    EmlHTMLView(html: html, allowRemote: allowRemote, height: $htmlHeight) { to in
                        state.compose = EmlComposeContext(initialTo: to)
                    }
                    .frame(height: htmlHeight)
                    .frame(maxWidth: .infinity)
                    .padding(.top, 18)
                } else {
                    Text(message.textBody)
                        .font(.body)
                        .lineSpacing(4)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.top, 18)
                        .accessibilityIdentifier("eml-body")
                }
                if !message.attachments.isEmpty {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 260, maximum: 400), spacing: 10, alignment: .leading)],
                              alignment: .leading, spacing: 10) {
                        ForEach(Array(message.attachments.enumerated()), id: \.offset) { i, att in attachmentCard(att, index: i) }
                    }
                    .padding(.top, 22)
                    .accessibilityIdentifier("eml-attachments")
                }
            }
            .padding(.horizontal, compact ? 18 : 40)
            .padding(.top, compact ? 8 : 24)
            .padding(.bottom, 24)
            .frame(maxWidth: 820, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .center)
        }
        .accessibilityIdentifier("eml-reader")
        .scrollDismissesKeyboard(.interactively)
        .scrollBounceBehavior(.always)
        // A tap on the message puts the keyboard of the reply bar away (short messages do not scroll).
        .simultaneousGesture(TapGesture().onEnded {
            UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        })
        .background(Theme.background)
        .safeAreaInset(edge: .bottom, spacing: 0) {
            EmlQuickReplyBar(state: state, message: message, compact: compact)
                .padding(.horizontal, compact ? 10 : 40)
                .padding(.top, 6)
                .padding(.bottom, compact ? 6 : 16)
                .frame(maxWidth: 820)
        }
        .emlDetailTitle(inlineDetail)
        .toolbar { toolbar }
        .quickLookPreview($previewURL)
        .fileExporter(isPresented: $saving, document: saveDoc, contentType: saveType, defaultFilename: saveName) { result in
            if case .success = result { state.show(EmlToast(text: tr("eml_saved_to_files"))) }
        }
    }

    /// Save to Files (the system document picker, in export mode).
    private func save(_ url: URL, type: UTType) {
        guard let data = try? Data(contentsOf: url) else { return }
        saveDoc = EmlExportFile(data: data)
        saveType = type
        saveName = url.deletingPathExtension().lastPathComponent
        saving = true
    }

    // MARK: Toolbar

    @ToolbarContentBuilder
    private var toolbar: some ToolbarContent {
        if compact {
            ToolbarItem(placement: .bottomBar) { archiveButton }
            ToolbarItem(placement: .bottomBar) { Spacer() }
            ToolbarItem(placement: .bottomBar) { deleteButton }
            ToolbarItem(placement: .bottomBar) { Spacer() }
            ToolbarItem(placement: .bottomBar) { starButton }
            ToolbarItem(placement: .bottomBar) { Spacer() }
            ToolbarItem(placement: .bottomBar) { replyMenu }
            ToolbarItem(placement: .bottomBar) { Spacer() }
            ToolbarItem(placement: .bottomBar) { composeButton }
            ToolbarItem(placement: .topBarTrailing) { moreMenu }
        } else {
            ToolbarItemGroup(placement: .topBarTrailing) {
                archiveButton
                deleteButton
                starButton
                replyMenu
                moreMenu
            }
        }
    }

    private var archiveButton: some View {
        Button { state.move(message, to: .archive) } label: { KitIcon(name: "archive", side: 22) }
            .disabled(message.mailbox == .archive)
            .accessibilityLabel(tr("eml_move_to_archive"))
            .accessibilityIdentifier("eml-archive")
    }

    private var deleteButton: some View {
        Button { state.move(message, to: .trash) } label: { KitIcon(name: "trash", side: 22) }
            .accessibilityLabel(tr("eml_delete"))
            .accessibilityIdentifier("eml-delete")
    }

    private var starButton: some View {
        Button { state.toggleStar(message) } label: {
            Image(suite: "star", side: 22, solid: message.isStarred).foregroundStyle(message.isStarred ? Color.orange : Theme.accent)
        }
        .accessibilityLabel(message.isStarred ? tr("eml_remove_important") : tr("eml_mark_important"))
        .accessibilityAddTraits(message.isStarred ? .isSelected : [])
        .accessibilityIdentifier("eml-flag")
    }

    private var replyMenu: some View {
        Menu {
            Button { state.compose = EmlComposeContext(replyTo: message, initialBody: takeDraft()) } label: { Label(tr("eml_reply"), suite: "arrowshape.turn.up.backward") }
            Button { state.compose = EmlComposeContext(replyTo: message, replyAll: true, initialBody: takeDraft()) } label: {
                Label(tr("eml_reply_all"), suite: "arrowshape.turn.up.backward.2")
            }
            Button { state.compose = EmlComposeContext(replyTo: message, forward: true, initialBody: takeDraft()) } label: {
                Label(tr("eml_forward"), suite: "arrowshape.turn.up.forward")
            }
        } label: {
            // A view, not a bare image: a bare UIImage menu label in a bar renders empty.
            KitIcon(name: "arrowshape.turn.up.backward", side: 22).frame(width: 30, height: 30)
        }
        .accessibilityLabel(tr("eml_reply"))
        .accessibilityIdentifier("eml-reply-menu")
    }

    private var composeButton: some View {
        Button { state.compose = EmlComposeContext() } label: { KitIcon(name: "rename", side: 22) }
            .accessibilityLabel(tr("eml_compose"))
            .accessibilityIdentifier("eml-compose")
    }

    private var moreMenu: some View {
        Menu {
            Button { state.markRead(message, read: !message.isRead) } label: {
                Label(message.isRead ? tr("eml_mark_unread") : tr("eml_mark_read"), suite: "envelope")
            }
            Button { cardOpen = true } label: { Label(tr("eml_call_sender"), suite: "phone") }
            Divider()
            if let url = state.emlFile(for: message) {
                ShareLink(item: url) { Label(tr("eml_share_eml"), suite: "share") }
                    .accessibilityIdentifier("eml-share-eml")
                Button { save(url, type: .emailMessage) } label: { Label(tr("eml_save_eml_files"), suite: "download") }
                    .accessibilityIdentifier("eml-save-eml")
            }
            if let pdf = state.pdfFile(for: message) {
                ShareLink(item: pdf) { Label(tr("eml_share_pdf"), suite: "file") }
                    .accessibilityIdentifier("eml-share-pdf")
            }
        } label: { KitIcon(name: "dotsH", side: 22) }
        .accessibilityLabel(tr("mob_more"))
        .accessibilityIdentifier("eml-more")
    }

    private func takeDraft() -> String {
        let d = state.quickReplyText
        state.quickReplyText = ""
        return d
    }

    // MARK: Header

    private var draftBanner: some View {
        HStack(spacing: 10) {
            Text(tr("eml_this_is_draft")).font(.subheadline)
            Spacer()
            Button(tr("eml_continue_editing")) { state.compose = EmlComposeContext(editingDraft: message) }
                .font(.subheadline.weight(.semibold))
                .accessibilityIdentifier("eml-continue-draft")
        }
        .padding(.horizontal, 14).padding(.vertical, 10)
        .background(Color.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(message.subject)
                .font(.title2.weight(.bold))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .textSelection(.enabled)
                .accessibilityAddTraits(.isHeader)
                .accessibilityIdentifier("eml-subject")
            HStack(alignment: .center, spacing: 12) {
                EmlAvatar(name: message.senderDisplayName, side: 40)
                VStack(alignment: .leading, spacing: 3) {
                    // The name and the labelled "Contact" chip flow onto two lines when the name is long.
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 8) { senderName; contactChip }
                        VStack(alignment: .leading, spacing: 4) { senderName; contactChip }
                    }
                    Text(recipientLine)
                        .font(.footnote)
                        .foregroundStyle(Theme.sub)
                        .lineLimit(2)
                }
                Spacer(minLength: 0)
            }
            .modifier(EmlCardPresentation(phone: phone, isPresented: $cardOpen) { EmlSenderCard(state: state, message: message) })
        }
    }

    private var senderName: some View {
        Button { cardOpen = true } label: {
            Text(message.senderDisplayName).font(.body.weight(.semibold)).foregroundStyle(Theme.text).lineLimit(1)
        }
        .buttonStyle(.plain)
        .accessibilityHint(tr("eml_call_write_meeting"))
    }

    private var contactChip: some View {
        EmlChip(icon: "person", title: tr("eml_contact")) { cardOpen = true }
            .accessibilityLabel(tr("eml_contact_card_of", message.senderDisplayName))
            .accessibilityHint(tr("eml_call_write_meeting"))
            .accessibilityIdentifier("eml-contact-chip")
    }

    private var recipientLine: String {
        let mine = Set(state.accounts.map { $0.email.lowercased() })
        let names = (message.to + (message.cc.isEmpty ? "" : ", " + message.cc))
            .split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
            .map { r -> String in
                if mine.contains(emlAddress(r).lowercased()) || r == "You" || r == "Вы" { return tr("eml_me") }
                return emlDisplayName(r)
            }
        let to = names.isEmpty ? "" : tr("eml_to_list", names.joined(separator: ", ")) + " · "
        return to + EmlDates.long(message.dateISO)
    }

    private var remoteBanner: some View {
        HStack(spacing: 10) {
            KitIcon(name: "eyeOff", side: 18).foregroundStyle(Theme.sub)
            Text(tr("eml_remote_hidden")).font(.footnote).foregroundStyle(Theme.sub)
            Spacer(minLength: 4)
            Button(tr("eml_load_remote")) { allowRemote = true }
                .font(.footnote.weight(.semibold))
                .accessibilityIdentifier("eml-load-remote")
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("eml-remote-banner")
    }

    // MARK: Attachments

    private func attachmentCard(_ att: EmlAttachment, index: Int) -> some View {
        let info = EmlApps.app(for: att.filename)
        let size = ByteCountFormatter.string(fromByteCount: Int64(att.sizeBytes), countStyle: .file)
        let file = state.attachmentFile(att, of: message)
        return HStack(spacing: 12) {
            Button { previewURL = file } label: {
                HStack(spacing: 12) {
                    EmlFileBadge(filename: att.filename)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(att.filename).font(.subheadline.weight(.semibold)).lineLimit(1).truncationMode(.middle)
                        Text(info.app.map { size + " · " + $0 } ?? size).font(.footnote).foregroundStyle(Theme.sub).lineLimit(1)
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(att.filename + ", " + size)
            .accessibilityHint(tr("eml_quick_look"))
            .accessibilityIdentifier("eml-attachment-\(index)")
            if let file {
                // The share sheet lists DOC42, XLS42, PPT42, PDF42, IMG42 (Open in…) and Save to Files.
                ShareLink(item: file) {
                    KitIcon(name: "share", side: 20).foregroundStyle(Theme.accentText).frame(width: 40, height: 40).contentShape(Rectangle())
                }
                .accessibilityLabel(info.app.map { tr("eml_open_in", $0) } ?? tr("share"))
                .accessibilityIdentifier("eml-attachment-share-\(index)")
            }
        }
        .padding(.leading, 12).padding(.trailing, 6).padding(.vertical, 10)
        .background(Theme.background, in: RoundedRectangle(cornerRadius: Theme.primaryRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.primaryRadius, style: .continuous).strokeBorder(Theme.line))
        .contextMenu {
            Button { previewURL = file } label: { Label(tr("eml_quick_look"), suite: "eye") }
            if let file {
                ShareLink(item: file) { Label(info.app.map { tr("eml_open_in", $0) } ?? tr("share"), suite: "share") }
                Button { save(file, type: UTType(filenameExtension: file.pathExtension) ?? .data) } label: {
                    Label(tr("eml_save_to_files"), suite: "download")
                }
                .accessibilityIdentifier("eml-attachment-save-\(index)")
            }
        }
    }
}

/// The sender card: a popover next to the name on iPad, a sheet on iPhone.
struct EmlCardPresentation<Card: View>: ViewModifier {
    let phone: Bool
    @Binding var isPresented: Bool
    @ViewBuilder var card: () -> Card

    func body(content: Content) -> some View {
        if phone {
            content.sheet(isPresented: $isPresented) { card().presentationDetents([.medium]).presentationDragIndicator(.visible) }
        } else {
            content.popover(isPresented: $isPresented, arrowEdge: .bottom) { card() }
        }
    }
}

// MARK: - Quick reply (Return sends; the expand button opens the full reply)

struct EmlQuickReplyBar: View {
    @ObservedObject var state: EmlAppState
    let message: EmlMessage
    let compact: Bool
    @FocusState private var focused: Bool

    private var firstName: String {
        String(message.senderDisplayName.split(separator: " ").first ?? Substring(message.senderDisplayName))
    }

    var body: some View {
        let empty = state.quickReplyText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        HStack(alignment: .bottom, spacing: 6) {
            TextField(tr("eml_reply_to", firstName), text: $state.quickReplyText, axis: .vertical)
                .font(.body)
                .lineLimit(1...5)
                .focused($focused)
                .submitLabel(.send)
                .onSubmit { state.sendQuickReply(to: message) }
                .padding(.vertical, 9)
                .accessibilityLabel(tr("eml_quick_reply"))
                .accessibilityIdentifier("eml-quick-reply")
            if !compact {
                HStack(spacing: 8) {
                    Button(tr("eml_reply_all")) { open(replyAll: true) }
                    Text(verbatim: "·").foregroundStyle(Theme.dim)
                    Button(tr("eml_forward")) { open(forward: true) }
                }
                .buttonStyle(.plain)
                .font(.footnote)
                .foregroundStyle(Theme.sub)
                .fixedSize()
                .frame(height: 40)
                .padding(.trailing, 4)
            }
            Button { open() } label: {
                KitIcon(name: "expand", side: 20).foregroundStyle(Theme.sub).frame(width: 40, height: 40).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(tr("eml_open_full_reply"))
            .accessibilityIdentifier("eml-full-reply")
            Button { state.sendQuickReply(to: message) } label: {
                KitIcon(name: "up", side: 20)
                    .foregroundStyle(.white)
                    .frame(width: 40, height: 40)
                    .background(Theme.accent.opacity(empty ? 0.4 : 1), in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
            }
            .buttonStyle(.plain)
            .disabled(empty)
            .keyboardShortcut("d", modifiers: [.command, .shift])
            .accessibilityLabel(tr("eml_send"))
            .accessibilityIdentifier("eml-quick-send")
        }
        .padding(.leading, 14).padding(.trailing, 4).padding(.vertical, 4)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous).strokeBorder(Theme.line, lineWidth: 0.5))
        .shadow(color: .black.opacity(0.10), radius: 10, y: 4)
    }

    private func open(replyAll: Bool = false, forward: Bool = false) {
        let draft = state.quickReplyText
        state.quickReplyText = ""
        focused = false
        state.compose = EmlComposeContext(replyTo: message, forward: forward, replyAll: replyAll, initialBody: draft)
    }
}

// MARK: - Person: call in COM42, write, meeting in CAL42

struct EmlPersonActions: View {
    @ObservedObject var state: EmlAppState
    let name: String
    let email: String
    let callSlug: String

    var body: some View {
        HStack(spacing: 8) {
            Button { state.call(name: name, slug: callSlug) } label: { label(tr("eml_call"), "phone") }
                .buttonStyle(.borderedProminent)
                .tint(.indigo)
                .accessibilityHint(tr("eml_call_in_com42"))
                .accessibilityIdentifier("eml-person-call")
            Button { state.compose = EmlComposeContext(initialTo: email) } label: { label(tr("eml_write"), "rename") }
                .buttonStyle(.bordered)
                .disabled(email.isEmpty)
                .accessibilityIdentifier("eml-person-write")
            Button { state.meeting(name: name, email: email) } label: { label(tr("eml_meeting"), "calendar") }
                .buttonStyle(.bordered)
                .accessibilityHint(tr("eml_schedule_in_cal42"))
                .accessibilityIdentifier("eml-person-meeting")
        }
        .buttonBorderShape(.roundedRectangle(radius: Theme.buttonRadius))
        .controlSize(.large)
    }

    private func label(_ title: String, _ icon: String) -> some View {
        VStack(spacing: 4) {
            KitIcon(name: icon, side: 20)
            Text(title).font(.footnote.weight(.medium)).lineLimit(1).minimumScaleFactor(0.8)
        }
        .frame(maxWidth: .infinity)
    }
}

struct EmlSenderCard: View {
    @ObservedObject var state: EmlAppState
    let message: EmlMessage
    @Environment(\.emlPhone) private var phone
    @ObservedObject private var contacts = EmlContactStore.shared
    @State private var addingContact = false

    var body: some View {
        let email = emlAddress(message.from)
        let contact = contacts.contact(email: email)
        let others = state.messages.filter { $0.id != message.id && $0.from.localizedCaseInsensitiveContains(email) }.count
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) {
                EmlAvatar(name: message.senderDisplayName, side: 48)
                VStack(alignment: .leading, spacing: 2) {
                    Text(message.senderDisplayName).font(.headline).lineLimit(1)
                    Text(contact?.isRegisteredInCOM42 == true ? email + " · " + tr("eml_in_com42") : email)
                        .font(.subheadline).foregroundStyle(Theme.sub).lineLimit(1).textSelection(.enabled)
                }
            }
            EmlPersonActions(state: state, name: message.senderDisplayName, email: email, callSlug: contact?.directCallSlug ?? "")
            if others > 0 {
                Text(tr("eml_n_more_messages", others)).font(.footnote).foregroundStyle(Theme.sub)
            }
            if contact == nil {
                // The system new-contact card, prefilled; saved only when the user taps Done there.
                Button(tr("eml_add_to_contacts")) { addingContact = true }
                .font(.subheadline.weight(.semibold))
                .accessibilityIdentifier("eml-add-contact")
            }
        }
        .padding(20)
        .frame(minWidth: 320, maxWidth: 420, alignment: .leading)
        // As a sheet on iPhone the card starts at the top, not in the middle of the detent.
        .frame(maxHeight: phone ? .infinity : nil, alignment: .top)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("eml-sender-card")
        .sheet(isPresented: $addingContact) {
            EmlNewSystemContact(name: message.senderDisplayName, email: email) { saved in
                addingContact = false
                guard let saved else { return }
                let name = [saved.givenName, saved.familyName].filter { !$0.isEmpty }.joined(separator: " ")
                let phone = saved.phoneNumbers.first?.value.stringValue ?? ""
                contacts.upsert(EmlContact(id: "ios-\(saved.identifier)", name: name.isEmpty ? message.senderDisplayName : name,
                                           email: (saved.emailAddresses.first?.value as String?) ?? email, phone: phone,
                                           company: saved.organizationName, com42Slug: "", favorite: false, source: "ios"))
                state.show(EmlToast(text: tr("eml_contact_added")))
            }
            .ignoresSafeArea()
        }
    }
}
