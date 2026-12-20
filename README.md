# OFF42

OFF42 is an open-source office toolkit for documents, spreadsheets, presentations, PDFs, images and scans. Edit files on your phone, tablet or computer, automate jobs with the `off42` CLI, or embed the Rust libraries in your own app.

[Open the web editor](https://off42.cc/app/en/documents/) · [Website](https://off42.cc/) · [Сайт на русском](https://off42.cc/ru/) · [CLI and Rust libraries](#command-line-and-rust-libraries)

<a id="install"></a>
<a id="downloads"></a>
<a id="current-status"></a>

## Apps and downloads

| Platform | Edition | Get it |
| --- | --- | --- |
| **Android 8+** | Seven product flavors for phones and tablets. Each has its own package, file associations and launcher icon. The combined preview is also available from earlier builds. | [Android build workflow](https://github.com/dannie-lt/off42/blob/main/.github/workflows/android.yml) · [Build guide](android/) |
| **iOS / iPadOS 17+** | Seven independent device and simulator targets. Choose the editor's scheme in Xcode. Device distribution requires the profile for that bundle ID. | [Xcode build guide](ios/README.md#build) · [iOS build workflow](https://github.com/dannie-lt/off42/blob/main/.github/workflows/ios.yml) |
| **Browser** | Seven separately installable web editors for documents, spreadsheets, presentations, PDFs, images, scans and labels. Each opens in its own window and has a file assistant. In SCN42, ask it to count or move pages. | [Choose a web editor](https://off42.cc/en/download/#web) · [Web guide](web/README.md) |
| **macOS 14+** | Seven native apps for Apple silicon, signed with Developer ID and notarized by Apple. Download one app as a ZIP or get all seven in the disk image. | [Individual apps](https://github.com/dannie-lt/off42/releases/tag/v1.0.1-macos-notarized) · [Download DMG](https://github.com/dannie-lt/off42/releases/download/v1.0.1-macos-notarized/off42-1.0-arm64-notarized.dmg) |
| **Windows 10 / 11** | Seven native x64 apps. Extract the full preview ZIP to run the unsigned executables. | [Download ZIP](https://github.com/dannie-lt/off42/releases/download/v1.0.0-windows-preview.10/off42-1.0.0-windows-preview.10-x64.zip) |
| **Linux** | Experimental x86_64 desktop apps and command line. | [Download tar.gz](https://github.com/dannie-lt/off42/releases/download/v1.0.0-linux-preview.4/off42-1.0.0-linux-preview.4-x86_64.tar.gz) |

On Android, iPhone and iPad, use DOC42 to edit a paragraph, XLS42 to change a formula, PPT42 to update slide notes, PDF42 to extract pages, IMG42 to rotate a photo, SCN42 to turn page images into a PDF and LBL42 to make codes and label sheets. To create a signature or stamp image, open a document in PDF42. [Store materials and product IDs](appstore/mobile/README.md) · [Compare features across platforms](PARITY.md)

In the Android source build, sharing files from different folders keeps both attachments even when they have the same name. The app copies one file at a time into temporary storage. When you send a converted copy from an editor, the file is prepared before the sharing sheet opens.

The Windows and Linux release workflows also build a download for each individual editor. A Windows ZIP contains the editor and the runtime files it uses. On Linux, extract one editor's archive and run `./install.sh` inside it to add just that editor to your applications menu. The preview links above are the existing suite downloads.

On iPhone the editor uses the full width in either orientation. On iPad the file list can stay beside the editor, and slide thumbnails move below the slide when the editor is narrow. On Android a narrow editor groups export formats under **Save as**. A wide tablet window can show the file list and the editor together. [iPhone and iPad guide](ios/README.md#screens) · [Android guide](android/README.md#screens)

## Command line and Rust libraries

**Automate file work.** Convert office files, extract text, merge or split PDFs, and generate labels or barcodes with `off42`. Download the [notarized CLI for Apple silicon](https://github.com/dannie-lt/off42/releases/download/v1.0.1-macos-notarized/off42-cli-1.0-macos-arm64-notarized.tar.gz). The Linux archive includes the CLI. To install the current CLI from this checkout on macOS, Windows or Linux, run `cargo install --locked --path rust/apps/off42-cli` from the repository root. [Command reference](rust/README.md#off42-command-line-and-the-linux-preview)

```sh
off42 convert notes.md notes.docx
off42 pdf extract contract.pdf 1-3 excerpt.pdf
```

**Embed the editor.** The format crates read and write files in memory. The `edit42` crate adds commands and undo for documents and workbooks. To generate a workbook from another Rust app, clone this repository alongside your project and add `edit42 = { path = "../off42/rust/crates/edit42" }` to its `[dependencies]`.

```rust
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut book = edit42::Session::blank("spreadsheet")?;
    book.apply(r#"{"command":"set_cells","range":"A1","values":[[19,23,"=A1+B1"]]}"#)?;
    std::fs::write("totals.xlsx", book.save("xlsx", false)?)?;
    Ok(())
}
```

The browser editor uses WebAssembly bindings. The Android and iOS apps use Kotlin and Swift bindings generated with UniFFI. [Rust crates](rust/crates/) · [Editing API](rust/crates/edit42/src/lib.rs) · [WebAssembly](rust/crates/off42-wasm/) · [Mobile bindings](rust/crates/off42-mobile/README.md)

<a id="build-and-install-on-macos"></a>
<a id="regression-checks"></a>
<a id="windows-rust-workspace"></a>

**Fonts.** Documents that use Calibri, Cambria, Arial, Times New Roman or Courier New keep their line and page breaks
on computers without those fonts: the open-source [font library](rust/crates/fonts42/README.md) draws them with
metric-compatible substitutes (Carlito, Caladea, Liberation) and adds more families to the font menus. The browser
loads each font only when a document uses it. On the desktop the library is an optional font pack (Font Pack… in
DOC42 on macOS, Help ▸ Font Pack… on Linux); it is not yet published at its download address. The Windows apps draw
with a pack installed in `%LOCALAPPDATA%\off42\fonts` (or `OFF42_FONTS_DIR`) but have no menu to install it yet.

The desktop apps are DOC42 for documents, XLS42 for spreadsheets, PPT42 for slides, PDF42 for PDFs, IMG42 for images, SCN42 for scanning and OCR, and LBL42 for labels.

In DOC42 the view buttons sit at the right of the status bar, as in Word: Word, OpenDocument and RTF files have Pages and Continuous, Markdown and HTML have Continuous and Text, EPUB has Continuous, and text and source files open in the text editor. File › Save As… picks the format — saving in another format is the conversion, and PDF is saved as a copy while the window stays on the original. There is no separate Export.

In PPT42 Play starts from the current slide (⌥ or ⇧⌘↩ from the beginning) and its menu opens the presenter view, which shows the next slide, notes, a timer you can pause, all slides and a pointer. Save As… also writes PDF, PDF with notes, slide images, a movie or an outline beside the deck. The Magic Move transition moves matching objects between slides; PowerPoint files store it as Morph, OpenDocument files as a fade.

IMG42 opens images in a viewer: Edit (E) shows the editing strip and becomes Done. Adjustments are in the inspector's Adjust tab, where holding M or Before / After shows the original. The crop frame shows a thirds grid and its size in pixels, with a straighten ruler under the image. The object tool selects the thing you click and offers Remove Background, Copy, Select Background and Refine. Save As shows the estimated file size and can remove the location. File › New Drawing (⌘N) opens an empty layered drawing, and New Vector Image (⌥⌘N) opens an artboard for shapes, paths and text. SVG files are edited as vectors and save back to SVG; PDF, Illustrator (PDF-compatible) and EPS files (preview only) open as copies kept with Save As. IMG42 cannot read Illustrator files saved without PDF compatibility or convert EPS PostScript, and vector import leaves out clipping, gradients beyond the first colour, masks and filters.

SCN42 keeps its inspector open with Scan, Page and Document tabs. ⌘R scans, ⇧⌘R scans the area marked on the overview, and ⌘. stops. Blank pages are left out by default and can be restored from the banner. Save As can name the file from the recognised text and split a stack into separate documents at blank pages.

In LBL42 the toolbar switches between A4 sheets and a label printer, Print… (⌘P) is the only print button, and a check box on each table row chooses what is printed. Use Missing Labels on a started sheet to mark the places where a label has been peeled off; printing skips them.

In PDF42 the markup strip is shown by default; the status bar switches between one page, two pages and a page grid with rotate and delete on each thumbnail, counts markups (a click goes to the next) and shows the signature state with a popover of signer details. Sign ▾ places a stamp where you click and signs from a popover that lists only certificates able to sign documents. Markup › Find and Redact… opens an inspector that finds text or names, phone and card numbers, e-mail addresses and passport numbers and redacts the checked matches. Save As… writes a smaller PDF, a password-protected PDF, PDF/A, Word, RTF, plain text, HTML or page images beside the PDF; there is no Export menu. Double-clicking page text with the selection tool edits it, with a notice when the document's font is not installed.

[macOS app and format guide](docs/macos.md) · [Mac build instructions](docs/macos.md#build-and-install-on-macos) · [Regression checks](docs/macos.md#regression-checks) · [Windows guide](rust/README.md#implemented-scope-and-limits) · [MIT license](LICENSE)

### Recheck an existing Windows build

In **Actions**, open **Rust Windows** and choose **Run workflow**. Select the branch containing the audit scripts.
Enable `audit_only` and `audit_full`. Enter the run ID of a build that uploaded `off42-windows-x64` in
`audit_run_id`. Leave `quick_ui` off and click **Run workflow**. The **native-ui** job runs the packaged
command tests on that ZIP and uploads the **native-windows-ui** report. Changes to the application itself
require a fresh build. This check leaves the published downloads unchanged.

## Developer and support

Dannie LT UAB publishes OFF42. For help with any of the seven apps, email [info@dnn.cc](mailto:info@dnn.cc). [Company website](https://dnn.cc/)
