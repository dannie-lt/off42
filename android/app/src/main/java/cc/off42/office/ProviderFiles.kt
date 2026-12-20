package cc.off42.office

import android.content.Context
import android.net.Uri
import java.io.File
import java.io.IOException
import java.io.InputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.runInterruptible

private const val CHUNK = 64 * 1024

// Providers can omit or misreport the length. Keep space for assembling the bytes and opening the editor.
internal fun providerLimit(): Int =
    (Runtime.getRuntime().maxMemory() / 4).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()

internal fun InputStream.readBounded(limit: Int, error: String, checkActive: () -> Unit = {}): ByteArray {
    val chunks = ArrayList<ByteArray>()
    var size = 0
    while (true) {
        checkActive()
        if (size == limit) {
            if (read() != -1) throw IOException(error)
            break
        }
        val chunk = ByteArray(minOf(CHUNK, limit - size))
        var used = 0
        while (used < chunk.size) {
            checkActive()
            val n = read(chunk, used, chunk.size - used)
            if (n < 0) break
            if (n == 0) throw IOException(error)
            used += n
        }
        if (used > 0) chunks.add(chunk)
        size += used
        if (used < chunk.size) break
    }
    checkActive()
    if (chunks.size == 1 && chunks[0].size == size) return chunks[0]
    val bytes = ByteArray(size)
    var offset = 0
    for (chunk in chunks) {
        checkActive()
        val count = minOf(chunk.size, size - offset)
        chunk.copyInto(bytes, offset, 0, count)
        offset += count
    }
    return bytes
}

internal suspend fun Context.readPickedFile(uri: Uri): ByteArray {
    val task = currentCoroutineContext()
    val error = getString(R.string.file_unreadable)
    return runInterruptible(Dispatchers.IO) {
        val stream = contentResolver.openInputStream(uri) ?: throw IOException(error)
        stream.use { it.readBounded(providerLimit(), error) { task.ensureActive() } }
    }
}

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
