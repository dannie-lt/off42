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
