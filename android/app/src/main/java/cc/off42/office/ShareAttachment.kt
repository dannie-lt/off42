package cc.off42.office

import java.io.File
import java.io.IOException
import java.io.InputStream

// Use a separate directory per attachment, even if two sanitized display names coincide.
internal fun copyAttachment(batch: File, index: Int, name: String, input: InputStream,
                            buffer: ByteArray, checkActive: () -> Unit): File {
    val directory = File(batch, index.toString())
    val safe = name.replace(Regex("""[\\/:*?"<>|]"""), "_")
        .takeUnless { it.isBlank() || it == "." || it == ".." } ?: "file"
    if (!directory.mkdirs()) throw IOException("Cannot create attachment directory")
    val file = File(directory, safe)
    try {
        file.outputStream().use { output ->
            while (true) {
                checkActive()
                val n = input.read(buffer)
                if (n < 0) break
                if (n == 0) throw IOException("Empty read")
                output.write(buffer, 0, n)
            }
        }
        checkActive()
        return file
    } catch (e: Exception) {
        directory.deleteRecursively()
        throw e
    }
}
