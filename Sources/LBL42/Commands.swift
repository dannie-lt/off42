import AppKit
import Shared

/// Every LBL42 action, defined once and reused by menus and the toolbar.
enum Cmd {
    typealias W = LabelWindowController
    typealias A = AppDelegate

    // File
    static let gallery = Command(L("New from Template…"), #selector(A.showGalleryAction(_:)), symbol: "square.grid.2x2")
    static let importData = Command(L("Import Data…"), #selector(W.importDataAction(_:)), symbol: "tablecells", shortcut: Shortcut("i", [.command, .shift]),
                                    toolTip: L("Labels from a spreadsheet or CSV file, one per row"), label: L("Import"))
    static let exportPDF = Command(L("Save as PDF…"), #selector(W.exportPDFAction(_:)), symbol: "doc.richtext", shortcut: Shortcut("e", [.command, .shift]),
                                   toolTip: L("Save the sheets (or the roll) as a PDF to print later at 100 %"), label: L("PDF"))
    static let exportPNG = Command(L("Save Label as Picture…"), #selector(W.exportLabelPNGAction(_:)), symbol: "photo")
    static let exportPrinterFile = Command(L("Save Printer File…"), #selector(W.exportPrinterFileAction(_:)), symbol: "printer.dotmatrix")
    static let print = Command(L("Print…"), #selector(NSDocument.printDocument(_:)), symbol: "printer", shortcut: Shortcut("p"),
                               toolTip: L("Print the sheets or the roll"), label: L("Print"))
    static let testSheet = Command(L("Test Print and Adjustment…"), #selector(W.testSheetAction(_:)), symbol: "viewfinder",
                                   toolTip: L("Print the outlines on plain paper and adjust the position"), label: L("Test Sheet"))
    static let calibrate = testSheet

    // Edit
    static let paste = Command(L("Paste Table"), #selector(W.pasteTableAction(_:)), symbol: "doc.on.clipboard", shortcut: Shortcut("v", [.command, .shift]))
    static let duplicate = Command(L("Duplicate Element"), #selector(W.duplicateElementAction(_:)), symbol: "plus.square.on.square", shortcut: Shortcut("d"))
    static let delete = Command(L("Delete Element"), #selector(W.deleteElementAction(_:)), symbol: "trash")

    // History (toolbar; the Edit menu has its own Undo and Redo)
    static let undo = Command(L("Undo"), Selector(("undo:")), symbol: "arrow.uturn.backward")
    static let redo = Command(L("Redo"), Selector(("redo:")), symbol: "arrow.uturn.forward")

    // View
    static let showLabel = Command(L("Label"), #selector(W.showLabelAction(_:)), symbol: "rectangle.portrait", shortcut: Shortcut("1"))
    static let showSheet = Command(L("Sheet"), #selector(W.showSheetAction(_:)), symbol: "square.grid.3x3", shortcut: Shortcut("2"))

    // Insert
    static let text = Command(L("Text"), #selector(W.addTextAction(_:)), symbol: "textformat", shortcut: Shortcut("t", [.command, .option]))
    static let code = Command(L("Code"), #selector(W.addCodeAction(_:)), symbol: "qrcode", shortcut: Shortcut("b", [.command, .option]))
    static let picture = Command(L("Picture…"), #selector(W.addPictureAction(_:)), symbol: "photo", shortcut: Shortcut("p", [.command, .option]))
    static let mark = Command(L("Mark"), #selector(W.addMarkAction(_:)), symbol: "exclamationmark.triangle")
    static let frame = Command(L("Frame"), #selector(W.addFrameAction(_:)), symbol: "rectangle")
    static let line = Command(L("Line"), #selector(W.addLineAction(_:)), symbol: "line.diagonal")
    static let icon = Command(L("Icon…"), #selector(W.addIconAction(_:)), symbol: "star.square.on.square", shortcut: Shortcut("i", [.command, .option, .shift]))
    static let ellipse = Command(L("Ellipse"), #selector(W.addEllipseAction(_:)), symbol: "circle")
    static let polygon = Command(L("Polygon"), #selector(W.addPolygonAction(_:)), symbol: "hexagon")
    static let star = Command(L("Star"), #selector(W.addStarAction(_:)), symbol: "star")
    static let seal = Command(L("Seal"), #selector(W.addBurstAction(_:)), symbol: "seal")
    static let scallop = Command(L("Wavy shape"), #selector(W.addScallopAction(_:)), symbol: "rosette")
    static let tag = Command(L("Tag"), #selector(W.addTagAction(_:)), symbol: "tag")

    // Arrange
    static let front = Command(L("Bring to Front"), #selector(W.bringToFrontAction(_:)), shortcut: Shortcut("]", [.command, .shift]))
    static let forward = Command(L("Bring Forward"), #selector(W.bringForwardAction(_:)), shortcut: Shortcut("]"))
    static let backward = Command(L("Send Backward"), #selector(W.sendBackwardAction(_:)), shortcut: Shortcut("["))
    static let back = Command(L("Send to Back"), #selector(W.sendToBackAction(_:)), shortcut: Shortcut("[", [.command, .shift]))
    static let group = Command(L("Group"), #selector(W.groupAction(_:)), shortcut: Shortcut("g"))
    static let ungroup = Command(L("Ungroup"), #selector(W.ungroupAction(_:)), shortcut: Shortcut("g", [.command, .shift]))

    // Sheet
    static let chooseSheet = Command(L("Choose Sheet…"), #selector(W.chooseSheetAction(_:)), symbol: "square.grid.3x3", shortcut: Shortcut("k"))
    static let used = Command(L("Mark Missing Labels"), #selector(W.toggleUsedAction(_:)), symbol: "hand.tap", shortcut: Shortcut("u", [.command, .option]))
    static let clearUsed = Command(L("New Sheet — All Labels in Place"), #selector(W.clearUsedAction(_:)))
    static let previousSheet = Command(L("Previous Sheet"), #selector(W.previousPageAction(_:)), symbol: "chevron.left", shortcut: Shortcut(Shortcut.leftArrow, [.command, .option]))
    static let nextSheet = Command(L("Next Sheet"), #selector(W.nextPageAction(_:)), symbol: "chevron.right", shortcut: Shortcut(Shortcut.rightArrow, [.command, .option]))
    static let problems = Command(L("Show Problems"), #selector(W.showProblemsAction(_:)), symbol: "exclamationmark.triangle")

    static let statusBar = Command(L("Hide Status Bar"), #selector(W.toggleStatusBarAction(_:)))
    /// ⌥⌘I as in the other apps (Icon… moved to ⌥⇧⌘I).
    static let inspector = Command(L("Inspector"), #selector(W.toggleInspectorAction(_:)), symbol: "sidebar.right",
                                   shortcut: Shortcut("i", [.command, .option]), toolTip: L("Label, element and sheet settings"), label: L("Inspector"))

    static func menuBar() -> MenuBarSpec {
        var spec = MenuBarSpec(appName: "LBL42")
        spec.newFromTemplate = true
        spec.fileExtras = [.command(importData), .separator,
                           .command(exportPDF), .command(exportPNG), .command(exportPrinterFile), .separator, .command(testSheet)]
        spec.editExtras = [.command(paste), .command(duplicate), .command(delete)]
        spec.insert = [.command(text), .command(code), .command(picture), .command(mark), .command(icon), .separator,
                       .command(frame), .command(line), .command(ellipse), .command(polygon), .command(star), .command(seal),
                       .command(scallop), .command(tag)]
        spec.custom = [
            (L("Arrange"), [.command(front), .command(forward), .command(backward), .command(back), .separator,
                            .command(group), .command(ungroup)]),
            (L("Sheet"), [.command(showLabel), .command(showSheet), .separator, .command(chooseSheet), .separator, .command(used), .command(clearUsed), .separator,
                          .command(previousSheet), .command(nextSheet), .separator, .command(problems)]),
        ]
        spec.view = [.command(inspector), .command(statusBar)]
        return spec
    }
}
