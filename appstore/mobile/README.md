# Seven independent store products

DOC42, XLS42, PPT42, PDF42, IMG42, SCN42 and LBL42 each have a separate iOS scheme, Android product flavor and store listing. Their public identifiers are `cc.off42.doc42`, `cc.off42.xls42`, `cc.off42.ppt42`, `cc.off42.pdf42`, `cc.off42.img42`, `cc.off42.scn42` and `cc.off42.lbl42`. Use the matching macOS and iOS bundle ID when adding platforms to one Apple product. The older combined mobile preview uses `cc.off42.office`.

The mobile catalog includes [English](en-US.json), [Russian](ru-RU.json) and [18 other translations](translations.tsv). Google Play has 20 listings per editor, and App Store Connect supports 19 of those locales. Filipino remains available in the apps. Mac feature descriptions and language mappings live in [the Mac listings](../mac/listings/). Copy a product's full description from its platform folder. The same product can have different features on Mac and mobile.

## Prepare the upload folders

Run `python3 appstore/mobile/make-kit.py --require-captures` from the project root with Pillow installed. The command assembles material under `build/store-publication/materials/<APP>/` and reports missing device captures. Each Google Play folder contains a 512 × 512 icon, a 1024 × 500 feature graphic, short and full descriptions and separate phone and tablet galleries. The App Store folder holds listing fields and native iPhone and iPad screenshots. Mac galleries use 1440 × 900 PNGs. Locale identifiers follow each store's own naming scheme.

The Mac images come from OFF42's native window captures with fictional documents. When a current locale capture is missing, the kit uses the matching [archived Mac screenshot](../mac/fallback-shots/) if available. The LBL42 English and Russian screens use the standalone editor's current layout when available under `build/store-publication/mac-screens`. Android screenshots use the product-specific captures from `build/store-publication/android`. The iOS gallery comes from `build/store-ios/gallery`. For the required medium Dynamic Island display, use the 1206 × 2622 images in `iphone-medium`. They preserve the full 1320 × 2868 simulator screen. The `iphone` folder retains the large-display captures at full resolution. The Android framing preserves the complete screen at the Play Console aspect ratio. The English listing uses English device screens. For Russian, the completed kit has separate iPhone, iPad, Android phone and tablet captures with Russian controls and sample files. Use the `app-store/ru` and `google-play/ru-RU` galleries when editing Russian in the store consoles. The two PDF scanner captures lead with the two-page result.

## Signing and delivery

The upload certificate identifies the Android uploader. Google Play signs the copies delivered to users through Play App Signing. Match each signed AAB to the draft with its own package ID. [Android build and Play guide](../../android/play/README.md)

For Apple, each target needs its matching distribution profile. The iOS archive goes through Xcode export and upload, and its processed build then appears in App Store Connect. Native Mac App Store packages also use an installer distribution certificate. A Mac download outside the store uses Developer ID Application, notarization and stapling. [App Store signing](../README.md) · [iOS build](../../ios/README.md)

The mobile applications process documents locally. For review, the [support page](https://off42.cc/en/support/) and [privacy policy](https://off42.cc/en/privacy/) are public. SCN42 can be demonstrated by importing two page images and exporting a PDF, including on a device without an available camera.

## Content rating and Data safety for mail, calls, calendar and notes

Decided 2026-12-20 from the code (`ios/OFF42/Views/Suite`, `Sources/COM42`, `web/com42-guest`, `server/com42-relay`);
the same answers apply to the Android editions of EML42, COM42, CAL42 and NOT42 when their Play records are created.
The editors' Play answers stay as in the [Android Play guide](../../android/play/README.md#data-safety).

**IARC questionnaire (Play Console → App content → Content rating).** Category: *All other app types* (utility,
productivity, communication) for all four. Violence, fear, sexuality, language, controlled substances, crude humour,
gambling, simulated gambling: **No** to every question. Miscellaneous:

| Question | NOT42 | CAL42 | EML42 | COM42 |
| --- | --- | --- | --- | --- |
| Users can interact or exchange content (voice, text, images, audio) | No | No | **Yes** (email) | **Yes** (chat, voice and video calls, files) |
| Shares the user's current physical location with other users | No | No | No | No |
| Users can purchase digital goods | No | No | No | No |
| Web browser or search engine | No | No | No | No |

Expected result: the lowest rating in each region (ESRB Everyone, PEGI 3, USK 0 …) with the interactive element
*Users Interact* for EML42 and COM42; IARC computes it, and some authorities may rate unmoderated chat higher. Under
**Target audience and content**, select only the 13+ age groups for COM42 (13–15, 16–17, 18+), matching the App
Store 13+ and the privacy policy; do not select under-13 groups for any of the four (that brings in the Families
policy).

**User-generated content for COM42 on Play:** the Google Play user-generated content policy requires terms that users accept before
creating or sharing content, an in-app way to report objectionable content and users, action on reports, and a way
to block users. The Apple COM42 has Report… (email to info@dnn.cc), Block on the device and (since 2026-12-20) the
terms of use at https://off42.cc/<lang>/terms/, accepted in the app before the first message, file or call. Still open
for Play: the Android COM42 must offer the same Report, Block and terms acceptance before submission, and the
publisher must actually monitor info@dnn.cc to meet the stated 24-hour working-day response target — see
[ios/README.md](../ios/README.md#age-rating).

**Data safety for COM42** (the owner's decision A also applies here): collected, not shared (Cloudflare and
login.dannie.cc act for the publisher), encrypted in transit, not used for ads or tracking. Purposes: App
functionality; Account management for the sign-in data.

| Play data type | What | Optional |
| --- | --- | --- |
| Personal info → Name | display name shown in rooms and calls | required to join |
| Personal info → Email address, Phone number | Dannie ID account contacts from sign-in at login.dannie.cc | optional (guests join without an account) |
| Personal info → User IDs | Dannie ID (`sub`, DN number) | optional |
| Messages → Other in-app messages | chat messages, replies, reactions; deleted from the relay on delivery | optional |
| Photos and videos; Audio → Voice or sound recordings; Files and docs | files and voice messages sent in chats (≤ 8 MB), deleted on delivery | optional |

Call audio and video are relayed in real time (peer to peer or Cloudflare Realtime TURN) and not stored; if Play's
form is read to include live streams, declare them as Audio/Photos and videos *processed ephemerally*. Deletion: users
delete the Dannie ID in "Account & contacts" on login.dannie.cc (linked from COM42 settings); Play also asks for a
public web page describing account deletion — the privacy policy's "Your rights" section describes it, a dedicated page
naming COM42 would match Play's wording better. EML42, CAL42 and NOT42: **no data collected, no data shared** (mail
goes only to the user's own servers, calendar subscriptions only to the addresses the user adds, notes stay local).
