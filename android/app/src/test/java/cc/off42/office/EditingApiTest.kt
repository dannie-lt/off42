package cc.off42.office

import cc.off42.mobile.EditSession
import cc.off42.mobile.FileKind
import cc.off42.mobile.PdfAnnotationKind
import cc.off42.mobile.PdfPage
import cc.off42.mobile.imageBlank
import cc.off42.mobile.officeBlank
import cc.off42.mobile.pdfAddAnnotation
import cc.off42.mobile.pdfBlank
import cc.off42.mobile.pdfInfo
import cc.off42.mobile.pdfPages
import cc.off42.mobile.pdfPlaceImage
import cc.off42.mobile.spreadsheetAddSheet
import cc.off42.mobile.spreadsheetCellFormat
import cc.off42.mobile.spreadsheetDeleteSheet
import cc.off42.mobile.spreadsheetOpen
import cc.off42.mobile.spreadsheetRenameSheet
import cc.off42.mobile.spreadsheetSetFormat
import cc.off42.office.ui.NumberKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The engine calls behind typing on the page, cell formats, sheet commands, PDF markup and New PDF/image. */
class EditingApiTest {
    private fun latin1(bytes: ByteArray) = String(bytes, Charsets.ISO_8859_1)

    @Test
    fun offsetsAreCharactersAndEditsAreMinimal() {
        val text = "a😀b" // a, an emoji (two UTF-16 units), b
        assertEquals(2, charOffset(text, 3))
        assertEquals(3, utf16Index(text, 2))
        assertEquals(Triple(1, 1, "XY"), minimalEdit("ab", "aXYb"))
        assertEquals(Triple(1, 3, ""), minimalEdit("abcd", "ad"))
        assertNull(minimalEdit("same", "same"))
        // Replacing the emoji never cuts it in half.
        val (from, to, _) = minimalEdit(text, "a😁b")!!
        assertEquals(1, from)
        assertEquals(3, to)
    }

    @Test
    fun fileHistoryKeepsThePreviewWithItsOwnRevision() {
        EditSession.open(officeBlank(FileKind.DOCUMENT), "docx").use { doc ->
            doc.useFileHistory()
            val first = parseDocSnapshot(doc.snapshot("")).blocks.first { it.isParagraph }
            doc.apply("[" + DocCommand.replace(first.id, 0, 0, "Первый") + "]")
            val a = doc.saveDocumentWithPreview("docx")
            doc.apply("[" + DocCommand.replace(first.id, 0, 0, "Второй ") + "]")
            val b = doc.saveDocumentWithPreview("docx")
            assertTrue(!a.preview.html.contains("Второй"))
            for ((snapshot, expected) in listOf(a to "Первый", b to "Второй Первый")) {
                assertTrue(snapshot.preview.html.contains(expected))
                EditSession.open(snapshot.bytes, "docx").use { reopened ->
                    assertEquals(expected, parseDocSnapshot(reopened.snapshot("")).blocks.first { it.isParagraph }.text)
                }
            }
        }
    }

    @Test
    fun typingCommandsChangeTheDocumentAndSurviveSaving() {
        val session = EditSession.open(officeBlank(FileKind.DOCUMENT), "docx")
        val first = parseDocSnapshot(session.snapshot("")).blocks.first { it.isParagraph }
        // Typing with a line break makes two paragraphs; the caret is in the second.
        val caret = parseCaret(session.apply("[" + DocCommand.replace(first.id, 0, 0, "Hello \"world\"\nSecond") + "]"))
        var blocks = parseDocSnapshot(session.snapshot("")).blocks.filter { it.isParagraph }
        assertEquals(listOf("Hello \"world\"", "Second"), blocks.take(2).map { it.text })
        assertEquals(blocks[1].id, caret?.first)
        assertEquals(6, caret?.second)
        session.apply("[" + DocCommand.mark(blocks[0].id, 0, 5, "bold", true) + "," + DocCommand.style(blocks[1].id, "heading1") + "," +
            DocCommand.align(blocks[1].id, "center") + "]")
        blocks = parseDocSnapshot(session.snapshot("")).blocks.filter { it.isParagraph }
        assertTrue(blocks[0].runs.first().bold && blocks[0].runs.first().text == "Hello")
        assertEquals("heading1", blocks[1].style)
        assertEquals("center", blocks[1].align)
        // Backspace at the start of the second paragraph joins it to the first.
        session.apply("[" + DocCommand.join(blocks[0].id, blocks[0].text.length, blocks[1].id) + "]")
        val saved = session.save("docx", false)
        val reopened = parseDocSnapshot(EditSession.open(saved, "docx").snapshot("")).blocks.filter { it.isParagraph }
        assertEquals("Hello \"world\"Second", reopened.first().text)
        assertTrue(reopened.first().runs.first().bold)
        // Deleting typed text.
        val delete = EditSession.open(saved, "docx")
        delete.apply("[" + DocCommand.replace(reopened.first().id, 0, 6, "") + "]")
        assertEquals("\"world\"Second", parseDocSnapshot(delete.snapshot("")).blocks.first { it.isParagraph }.text)
    }

    @Test
    fun cellFormatsAndSheetCommandsAreWritten() {
        val book = officeBlank(FileKind.SPREADSHEET)
        val format = spreadsheetCellFormat(book, "xlsx", 0u, "B2")
        val next = format.copy(numberFormat = "0", decimals = 2u, thousands = true, bold = true, fill = "#FFF2CC",
            borderTop = true, borderBottom = true, align = "center")
        val formatted = spreadsheetSetFormat(book, "xlsx", 0u, "B2", next)
        val read = spreadsheetCellFormat(formatted, "xlsx", 0u, "B2")
        assertEquals("#,##0.00", read.numberFormat)
        assertTrue(read.thousands && read.bold && read.borderTop && read.borderBottom)
        assertEquals(2.toUByte(), read.decimals)
        assertEquals("#FFF2CC", read.fill.uppercase())
        assertEquals("center", read.align)
        assertEquals(NumberKind.NUMBER, NumberKind.of(read.numberFormat))

        val added = spreadsheetAddSheet(formatted, "xlsx", "Totals")
        val renamed = spreadsheetRenameSheet(added, "xlsx", 1u, "Summary")
        assertEquals(listOf("Summary"), spreadsheetOpen(renamed, "xlsx", 10u, 10u).sheets.drop(1).map { it.name })
        val deleted = spreadsheetDeleteSheet(renamed, "xlsx", 1u)
        assertEquals(1, spreadsheetOpen(deleted, "xlsx", 10u, 10u).sheets.size)
    }

    @Test
    fun numberKindsAreRecognised() {
        assertEquals(NumberKind.AUTOMATIC, NumberKind.of("General"))
        assertEquals(NumberKind.PERCENT, NumberKind.of("0.00%"))
        assertEquals(NumberKind.DATE, NumberKind.of("yyyy-mm-dd"))
        assertEquals(NumberKind.TIME, NumberKind.of("hh:mm"))
        assertEquals(NumberKind.TEXT, NumberKind.of("@"))
        assertEquals(NumberKind.SCIENTIFIC, NumberKind.of("0.00E+00"))
        assertEquals(NumberKind.CURRENCY, NumberKind.of("#,##0.00 \"€\""))
        assertEquals(NumberKind.NUMBER, NumberKind.of("#,##0.00;[Red]-#,##0.00"))
    }

    @Test
    fun pagePointsFollowTheRotation() {
        val page = PdfPage(0.0, 0.0, 600.0, 800.0, 0)
        assertEquals(0.0 to 800.0, displayToPdf(0.0, 0.0, page))
        assertEquals(600.0 to 0.0, displayToPdf(1.0, 1.0, page))
        // Turned a quarter clockwise: the shown top left is the page's bottom left.
        assertEquals(0.0 to 0.0, displayToPdf(0.0, 0.0, page.copy(rotation = 90)))
        assertEquals(0.0 to 800.0, displayToPdf(1.0, 0.0, page.copy(rotation = 90)))
        assertEquals(600.0 to 0.0, displayToPdf(0.0, 0.0, page.copy(rotation = 180)))
        assertEquals(600.0 to 800.0, displayToPdf(0.0, 0.0, page.copy(rotation = 270)))
        assertEquals(0.0 to 800.0, displayToPdf(0.0, 1.0, page.copy(rotation = 270)))
    }

    @Test
    fun blankFilesMarkupAndPlacedPictures() {
        val pdf = pdfBlank(1u, "A4")
        assertEquals(1u, pdfInfo(pdf).pages)
        val box = pdfPages(pdf).single()
        assertEquals(595.0, box.x1 - box.x0, 1.0)
        val inked = pdfAddAnnotation(pdf, 0u, PdfAnnotationKind.INK, listOf(100.0, 100.0, 150.0, 160.0, 200.0, 120.0), "#1E4FD8", 2.0, "")
        assertTrue(latin1(inked).contains("/Ink"))
        val boxed = pdfAddAnnotation(inked, 0u, PdfAnnotationKind.TEXT, listOf(100.0, 600.0, 300.0, 630.0), "#000000", 0.0, "Checked")
        assertTrue(latin1(boxed).contains("/FreeText"))
        val png = imageBlank(40u, 20u, "#FF0000")
        val image = javax.imageio.ImageIO.read(png.inputStream())
        assertEquals(40, image.width)
        assertEquals(20, image.height)
        val placed = pdfPlaceImage(boxed, 0u, 100.0, 100.0, 80.0, 40.0, png)
        assertNotEquals(boxed.size, placed.size)
        assertTrue(latin1(placed).contains("/Image"))
        assertFalse(latin1(pdf).contains("/Image"))
    }
}
