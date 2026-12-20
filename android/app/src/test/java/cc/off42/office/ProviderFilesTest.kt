package cc.off42.office

import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.nio.file.Files
import kotlinx.coroutines.CancellationException
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class ProviderFilesTest {
    @Test fun shortReadsAndExactLimitPreserveAllBytes() {
        for (size in listOf(0, 1, 65535, 65536, 65537, 150000)) {
            val bytes = ByteArray(size) { it.toByte() }
            val source = object : ByteArrayInputStream(bytes) {
                override fun available() = 0
                override fun read(b: ByteArray, off: Int, len: Int) = super.read(b, off, minOf(47, len))
            }
            assertArrayEquals(bytes, source.readBounded(size, "too large"))
            assertArrayEquals(bytes, bytes.inputStream().readBounded(size + 1, "too large"))
        }
    }

    @Test fun rejectsOversizeAndStalledStreams() {
        val extra = ByteArray(65538).inputStream()
        assertThrows(IOException::class.java) { extra.readBounded(65536, "too large") }
        assertEquals(1, extra.available())
        val stalled = object : ByteArrayInputStream(byteArrayOf(1)) {
            override fun read(b: ByteArray, off: Int, len: Int) = 0
        }
        assertThrows(IOException::class.java) { stalled.readBounded(100, "no progress") }
    }

    @Test fun cancelledReadStopsBeforeNextChunk() {
        val stream = ByteArray(150000).inputStream()
        assertThrows(CancellationException::class.java) {
            stream.readBounded(200000, "too large") {
                if (stream.available() < 150000) throw CancellationException()
            }
        }
        assertEquals(150000 - 65536, stream.available())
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
