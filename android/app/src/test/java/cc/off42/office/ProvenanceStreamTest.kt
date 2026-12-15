package cc.off42.office

import cc.off42.office.ui.readProvenanceBytes
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.io.ByteArrayInputStream

class ProvenanceStreamTest {
    @Test fun acceptsAnEmptyFileAndShortReadsUpToTheLimit() {
        assertArrayEquals(byteArrayOf(), readProvenanceBytes(byteArrayOf().inputStream(), 4))
        val bytes = byteArrayOf(1, 2, 3, 4)
        val stream = object : ByteArrayInputStream(bytes) {
            override fun read(buffer: ByteArray, offset: Int, length: Int) =
                super.read(buffer, offset, minOf(1, length))
        }
        assertArrayEquals(bytes, readProvenanceBytes(stream, bytes.size))
    }

    @Test fun rejectsLargerFilesWithoutReadingTheRest() {
        val stream = ByteArray(100).inputStream()
        assertNull(readProvenanceBytes(stream, 4))
        assertEquals(95, stream.available())
    }
}
