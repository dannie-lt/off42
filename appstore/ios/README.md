# App Store preparation for iPad and iPhone

The release consists of seven iOS app records, one each for DOC42, XLS42, PPT42, PDF42, IMG42, SCN42 and LBL42. Add the iOS and macOS versions as platforms on each matching record. A valid iOS distribution profile must match the app’s bundle ID. A profile for another product cannot sign an OFF42 editor. See [the edition table and archive instructions](../../ios/README.md).

The separate listing texts and publisher kit are in [mobile store materials](../mobile/README.md). Each gallery belongs to its own installed edition. The capture workflow produces `store-editors-iphone` and `store-editors-ipad`, with two English screens per app. SCN42 uses camera permission for the system document camera and also imports page images from Files. All resulting PDF pages stay on the device until saved or shared. Answer the export questionnaire for each record after reviewing its actual dependencies, including the shared PDF engine and its cryptographic dependencies for document handling.

## Seven store editions

The publishing kit has one folder per edition under `build/store-publication/materials/<APP>/app-store`. Open its `en-US` folder for the primary copy and the `iphone` and `ipad` galleries. The other locale folders contain the same edition’s translated fields.

In Chrome, open **App Store Connect → Apps** and select the matching product. Under **iOS App**, open the version page. Choose the language, enter its description and keywords, then add the images under **App Previews and Screenshots** for the corresponding display. Click **Save**. The version page shows the saved copy and thumbnails. After App Store Connect processes the matching build, select it under **Build**. The bundle ID and build number are recorded with each IPA in the delivery folder.

Open **App Privacy**, **Age Ratings** and the export-compliance questions for the selected product. SCN42 can use the system camera and processes scans locally. The mobile engine includes third-party PDF cryptography. Keep the export-compliance response aligned with the dependencies and the owner's determination for that product.

## Combined development app

The following listing drafts and privacy notes describe the older combined OFF42 integration app (`cc.off42.office`). Its copy and combined-editor screenshots apply only to that app.

| Item | Where |
| --- | --- |
| Name (≤30), subtitle (≤30), promotional text (≤170), description (≤4000), keywords (≤100 UTF-8 bytes), 20 languages | [listings/](listings) `<language>.json`, written by `python3 appstore/ios/make_listings.py` from [texts.json](texts.json) and the Play listing (`android/play/listing.json`); `--check` (run in CI) checks the limits and that the files are current. `appStoreLocale` names the App Store Connect localization; Filipino has none (`null`) |
| App icon 1024 × 1024 (no transparency) | `ios/OFF42/Assets.xcassets/AppIcon.appiconset/icon-1024.png` (the OFF42 group mark, `ios/scripts/make-icon.py`) |
| Screenshots, iPhone 6.9" (1320 × 2868) and iPad 13" (2752 × 2064 landscape) | CI artifacts `ios-screenshots-iphone-6.9` and `ios-screenshots-ipad-13` show the combined preview on the iPhone and iPad simulators. Use the product-specific captures above for the seven store listings. |
| Support URL | https://off42.cc/en/support/ |
| Marketing URL | https://off42.cc/ |
| Privacy Policy URL | https://off42.cc/en/privacy/ |
| Publisher | Dannie LT UAB · [dnn.cc](https://dnn.cc/) |
| App Review contact | Sergey Zorin, using the private work email configured in App Store Connect |
| Public support | [info@dnn.cc](mailto:info@dnn.cc) |
| Version copyright | 2026 UAB DANNIE LT |
| Category | Productivity (primary); Business (secondary, optional) |
| Price | Free, no in-app purchases |

Keywords avoid other companies' product names (App Review rejects them); `make_listings.py` checks for the obvious
ones. The 19 translated texts were written for this release and should be read by native speakers.

## App Privacy ("nutrition label")

Answer per app record (2026-12-20, from the code; [ios/README.md](../../ios/README.md) has the per-edition table and
`ios/scripts/check-app-bundle.sh` checks each built app against it). **Owner:** the categories below are a technical
reading of Apple's [App Privacy definitions](https://developer.apple.com/app-store/app-privacy-details/), not legal
advice. The privacy policy at `https://off42.cc/<lang>/privacy/` (off42-site `locales/<lang>.json` → `privacy`,
effective 2026-12-20, 20 languages) describes the same data per app: EML42, CAL42, NOT42, contacts, COM42 and
Dannie ID, relay retention, processors, GDPR legal bases, rights and the COM42 age limit (13+).

**DOC42, XLS42, PPT42, PDF42, IMG42, SCN42, LBL42 and NOT42 — Data Not Collected.**

- No account, analytics, advertising, crash reporting or third-party SDK. The only linked code besides Apple's
  frameworks is the off42 engine (Rust, `rust/crates/off42-mobile`), which takes and returns bytes.
- No network: these apps are built without the mail, calls and calendar code (`ios/project.yml` adds
  `OFF42/Views/Suite` only to the suite apps). The document preview's `WKWebView` loads only the in-memory page and its
  Content-Security-Policy blocks network loads. CI fails if the binary references a socket, Network.framework,
  URLSession or web sign-in API, names the publisher's relay or Dannie ID, or contains a suite app's screens. iOS
  itself offers no way to remove network access from an app, so the store text of these apps may say "makes no
  network connections".
- Files are read only when the user picks them (document picker) or sends them to the app ("Open in"/Share). Copies
  iOS places in `Documents/Inbox` for "Open in" are moved into the app's folder. Files are written only where the
  user saves them or handed to the app the user shares to. NOT42 keeps notes on the device and in folders the user
  picks. UI preferences stay in the app's own container.

**EML42 — Data Not Collected.** It connects over IMAP/SMTP only to the mail servers of the accounts the user adds;
messages, passwords (Keychain) and the address book stay on the device and on those servers. The publisher runs no
server for EML42 and receives nothing, so nothing is "collected" in Apple's sense (data a third party the user picks
receives is not collected by the developer: Apple counts data as collected only when the developer or its
partners can access it). Remote images and other remote content in
messages are blocked. Store text must not say "makes no network connections"; say instead that the app connects
only to the user's own mail servers.

**CAL42 — Data Not Collected.** Its only connections fetch the calendar subscriptions (webcal/https addresses) the
user adds; events and the system calendars (full calendar access, asked when the user turns it on) stay on the
device. The publisher receives nothing. COM42 call links in events only open COM42 or the link in the browser. Store
text: "connects only to the calendar subscriptions you add", not "no network connections".

**COM42 — Data Linked to You, used for App Functionality, no tracking.** COM42 talks to the publisher's relay
(`https://com.off42.cc`) and Dannie ID (`login.dannie.cc`). Declare:

| App Store category | Data | Why |
| --- | --- | --- |
| Identifiers → User ID | Dannie ID account (`sub`, `DN-…`): relay requests carry the login.dannie.cc access token; the relay's directory keeps `sub`, DN number, name and last seen | identifies the caller to the relay |
| Contact Info → Name | display name shown in rooms and calls | shown to other participants |
| Contact Info → Email Address, Phone Number | the contacts of the Dannie ID account the user signs in to on `login.dannie.cc` (operated by Dannie LT UAB) | neither the app nor the relay sends or stores them; declared because the sign-in is part of the app (owner's decision, 2026-12-20) |
| User Content → Emails or Text Messages | chat messages, replies, reactions (stored on the relay until every recipient has them, at most 30 days) | chats |
| User Content → Photos or Videos, Audio Data, Other User Content | files and voice messages sent in chats (≤ 8 MB each, stored with their message, same limits) | chats |

Not declared: address books (nothing from Contacts is uploaded; people are added by their Dannie ID), call audio and
video (WebRTC media goes peer to peer or through Cloudflare Realtime TURN in real time and is not stored by the relay —
"real-time servicing"), presence and in-call status (held in memory for about a minute). Relay retention after the
relay rework of 2026-12-20 (`server/com42-relay/README.md`, constants in `src/constants.js`; **not yet deployed** —
the live relay still runs the previous code until the owner deploys): a chat message and its file are deleted once
every intended recipient's app has acknowledged it, and after 30 days at the latest; at most 300 messages per room;
files never attached to a message after 24 hours; rooms unused for 30 days are deleted entirely; call rings expire
after 45 s and in-call state after 60 s; annotation strokes live in memory until the call ends; directory entries
(account `sub`, DN number, display name, last seen) stay until sign-out/`unlink-dnn` or 180 days without use. The
relay keeps no email addresses, phone numbers, hashes or address books and has no sign-in of its own. The call page
served by `com.off42.cc` loads no third-party resources; its ICE list names STUN servers of Cloudflare and Google
(`stun.l.google.com`), which see the device's IP address. No tracking: nothing is shared with data brokers or used for
ads. Store text must describe the relay and the Dannie ID sign-in.

**OFF42 (combined development app, `cc.off42.office`)** contains all of the above and declares COM42's data. It is not
uploaded by CI; its listing drafts in [texts.json](texts.json) and [listings/](listings) (20 languages) say that files are
processed on the device and that only mail, calls and calendar subscriptions use the network.

Privacy manifests: `ios/PrivacyInfo/<Editors|EML42|CAL42|COM42|OFF42>/PrivacyInfo.xcprivacy` (the editors and NOT42
share `Editors`). All: no tracking, no tracking domains; COM42 and OFF42 list the collected types above (linked, not
tracking, App Functionality). Required-reason categories: **UserDefaults CA92.1** (the app's own preferences) and
**file timestamp APIs C617.1 and 3B52.1**, because the binary references `stat`, `fstat` and `fstatat` through the
Rust standard library in the engine and the file browser shows modification dates of files the user granted. No
timestamp leaves the device. **Owner:** check that C617.1 is the answer you want to give; Apple's reasons do not
describe a library probing font paths exactly. CI fails if the binary references a required-reason category (file
timestamps, boot time, disk space) that the manifest does not declare, or names user-defaults, keyboard, boot-time or
disk-space Foundation APIs.

## Export compliance

`ITSAppUsesNonExemptEncryption` is `false` in `ios/OFF42/Info.plist` (the store editions' plists omit it and answer
the questionnaire per record). The editors have no encryption of their own and no network. EML42, CAL42 and COM42 use
only Apple's TLS (HTTPS, IMAPS/SMTPS), CryptoKit hashes for PKCE and WebRTC encryption in WebKit — standard
encryption that is usually exempt. (Technical summary, not legal advice; the owner confirms it when App Store
Connect asks.)

## Age rating

Current App Store Connect questionnaire (ratings 4+/9+/13+/16+/18+; Apple's
[age rating values](https://developer.apple.com/help/app-store-connect/reference/app-information/age-ratings-values-and-definitions/)).
Answers from the code, 2026-12-20; decided by the owner — fill them in as written.

Every record: **In-app controls** — Parental Controls No, Age Assurance No. **Mature themes, medical or wellness,
sexuality or nudity, violence, chance-based activities** — None / No for every item (the apps contain no such content
of their own). **Advertising** No. **Shared location** No.

| Record | Unrestricted web access | User-generated content | Messaging and chat | Calculated | Set |
| --- | --- | --- | --- | --- | --- |
| DOC42, XLS42, PPT42, PDF42, IMG42, SCN42, LBL42, NOT42 | No — previews load only the opened file, no links followed | No | No | 4+ | **4+** |
| CAL42 | No — subscriptions are calendar data; the app has no browser | No | No | 4+ | **4+** |
| EML42 | No — message HTML has JavaScript off and remote content blocked; links open in Safari | No — mail is not broadly distributed | **Yes** — email between users | 4+ | **4+** |
| COM42 | No — the call page is the publisher's own; no browsing | No — files in chats go only to the room's members, not broadly distributed | **Yes** — text, voice and video chat, rooms joined by link | 4+ | **13+** (choose the higher rating in the questionnaire's age-rating override) |
| OFF42 (combined) | as COM42 | No | **Yes** | 4+ | **13+** |

Why 13+ for COM42 and the combined app: anyone with a room link can join a call or chat as a guest without an account,
and a signed-in user can be rung by user id; reporting goes by email and blocking works on the device only (see
user-generated content below). The privacy policy states that COM42 and Dannie ID are for people aged 13 and over, with parental consent
where local law requires it. EML42 stays at 4+ like other mail clients: it shows mail the user's own provider
delivers, scripts are off and remote content needs a tap per message.

**User-generated content (App Review Guideline 1.2) for COM42 and the combined app.** Apple asks for a way to filter
objectionable material, a way to report offensive content with timely responses, the ability to block abusive users,
and published contact information. COM42 on iPhone, iPad and the Mac (2026-12-20) has:
- **Report…** on a message or a person: reason (spam, harassment or hate, sexual content, violence or threats, illegal
  content, other) and details, then a prefilled email to info@dnn.cc, subject "COM42 report", that the user sends;
  "Also block this person" in the same sheet.
- **Block** a Dannie account (everywhere on the device) or a guest (in that room): messages hidden behind "Show",
  files not downloaded, call invites declined without ringing, presence hidden, video and audio off locally in a
  call; Settings › Blocked People with Unblock. Blocking sends nothing to the relay.
- **Host moderation:** waiting room with admit/reject, Remove from Call (the relay's kick; a removed person can
  rejoin by link unless the waiting room is on), mute, stop screen share.

- **Terms of use** (added 2026-12-20): https://off42.cc/en/terms/ (20 languages, effective December 20, 2026):
  who may use COM42 (13+), what is not allowed, how to report and what the publisher does with reports (review,
  target response within 24 hours on working days, removal of content and blocking of the Dannie ID on the relay and
  login.dannie.cc, cooperation with authorities where the law requires), blocking, host moderation, no availability
  guarantee, Lithuanian law without removing consumers' mandatory rights. The apps ask for them (summary, link, I
  Agree / Cancel) before the first message, file, reaction, room or call, for guests too, keep the accepted version
  and ask again for a new one; Settings show the accepted version and the link. Linked from the site's footer,
  privacy and support pages.

Still open before submitting COM42: the 24-hour target is a commitment only if info@dnn.cc is actually monitored and
someone can act on reports (the owner must arrange this); blocking a Dannie ID on login.dannie.cc is a manual
operator action, not a tool in the apps; no automatic filter of objectionable text. The reworked relay (2026-12-20, not
yet deployed) authenticates every sender, lets only the author or the room's organizer delete a message, and lets the
organizer remove someone from a room's chat or ban them (account or guest; the call page has "Заблокировать"/ban for
the organizer; the native apps have no ban button yet) — see [STATUS.md](../../STATUS.md). Add the terms URL to the App Review notes and, if wanted, as a custom
EULA in App Store Connect. EML42 is not affected (mail clients are not treated as UGC apps).

## App Review notes (suggested)

Editors (DOC42, XLS42, PPT42, PDF42, IMG42, SCN42, LBL42) and NOT42: "No account is needed. The app opens and converts
files on the device and makes no network connections. To try it, open a DOCX, XLSX, PPTX or PDF from Files using Open file or Share › OFF42. Use Save as in the toolbar.
Open Labels & codes to create a QR code. To create a signature or stamp image, open a PDF and use its document tools."

EML42, CAL42, COM42 and the combined app must not use that sentence: say which servers they contact (the user's own
mail servers; the calendar subscriptions the user adds; the OFF42 call service at com.off42.cc and sign-in at
login.dannie.cc) and give review a test room link or Dannie ID for COM42.

The [iOS release instructions](../../ios/README.md#signing-and-release) cover the seven store schemes, local distribution archives and the CI profile names. Current verification and the status of App Store Connect, TestFlight and review are recorded in [STATUS.md](../../STATUS.md).
