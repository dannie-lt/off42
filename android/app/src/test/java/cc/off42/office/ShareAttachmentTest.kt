package cc.off42.office

import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.util.concurrent.CancellationException
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class ShareAttachmentTest {
    @Test fun readsInChunksAndKeepsCollidingSanitizedNamesSeparate() {
        val batch = Files.createTempDirectory("attachments").toFile()
        try {
            val bytes = ByteArray(196613) { it.toByte() }
            val buffer = ByteArray(65536)
            val first = copyAttachment(batch, 0, "a/b", bytes.inputStream(), buffer) {}
            val second = copyAttachment(batch, 1, "a:b", "second".byteInputStream(), buffer) {}
            assertEquals("a_b", first.name)
            assertEquals(first.name, second.name)
            assertArrayEquals(bytes, first.readBytes())
            assertEquals("second", second.readText())
        } finally { batch.deleteRecursively() }
    }

    @Test fun unreadableSourceLeavesNoPartialAttachment() {
        val batch = Files.createTempDirectory("attachments").toFile()
        try {
            val stream = object : java.io.InputStream() {
                override fun read() = throw IOException("failed")
            }
            assertThrows(IOException::class.java) {
                copyAttachment(batch, 3, "..", stream, ByteArray(128)) {}
            }
            assertFalse(File(batch, "3").exists())
        } finally { batch.deleteRecursively() }
    }

    @Test fun identicalNamesKeepBothContentsAndCancelledCopyIsRemoved() {
        val batch = Files.createTempDirectory("attachments").toFile()
        try {
            val buffer = ByteArray(2)
            val first = copyAttachment(batch, 0, "report.pdf", "one".byteInputStream(), buffer) {}
            val second = copyAttachment(batch, 1, "report.pdf", "two".byteInputStream(), buffer) {}
            assertNotEquals(first, second)
            assertEquals("report.pdf", first.name)
            assertEquals(first.name, second.name)
            val stream = "cancelled".byteInputStream()
            assertThrows(CancellationException::class.java) {
                copyAttachment(batch, 2, "../test", stream, buffer) {
                    if (stream.available() < 9) throw CancellationException()
                }
            }
            assertFalse(File(batch, "2").exists())
            assertEquals("one", first.readText())
            assertEquals("two", second.readText())
        } finally { batch.deleteRecursively() }
    }
}
