package cc.off42.office

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import androidx.core.content.edit
import androidx.core.net.toUri

/**
 * Pictures next to a Markdown/HTML file. Android's document picker grants the file, not its folder, so relative
 * pictures cannot be read. The app offers once per folder to grant access to the folder (ACTION_OPEN_DOCUMENT_TREE);
 * the grant is kept as a persisted URI permission and the pictures are read from it for the Continuous view, the
 * Pages layout and Save As PDF. Only pictures inside the document's folder (or its subfolders) are read, as on iOS.
 */
object PictureFolders {
    /** The path of a relative picture address inside the document's folder ("a/./b%20c.png" → [a, b c.png]), or null when it leaves the folder. */
    fun segments(src: String): List<String>? {
        val plain = src.trim().substringBefore('#').substringBefore('?')
        val decoded = try { java.net.URLDecoder.decode(plain.replace("+", "%2B"), "UTF-8") } catch (_: IllegalArgumentException) { plain }
        val parts = ArrayList<String>()
        for (part in decoded.replace('\\', '/').split('/')) when (part) {
            "", "." -> {}
            ".." -> if (parts.isEmpty()) return null else parts.removeAt(parts.lastIndex)
            else -> parts += part
        }
        return parts.takeIf { it.isNotEmpty() }
    }

    /** The folder of a path-like document id ("primary:Notes/notes.md" → "primary:Notes"), or null for opaque ids. */
    fun parentId(documentId: String): String? = documentId.takeIf { '/' in it }?.substringBeforeLast('/')

    /**
     * The id of a picture in a folder tree whose ids are paths (the device's storage): the document's folder lies in
     * the tree [treeId] and the picture at [segments] below it. Null when the ids are not paths or the folder is
     * outside the tree.
     */
    fun childId(treeId: String, documentId: String, segments: List<String>): String? {
        val folder = parentId(documentId) ?: return null
        val inside = folder == treeId || folder.startsWith("$treeId/") || (treeId.endsWith(":") && folder.startsWith(treeId))
        return if (inside) folder + "/" + segments.joinToString("/") else null
    }

    /** The key a folder is remembered by: the provider and the folder's id (the document's own id when ids are opaque). */
    fun folderKey(authority: String, documentId: String): String = authority + "|" + (parentId(documentId) ?: documentId)
}

/** The folder grants the user has given and the folders already offered, kept between sessions. */
class PictureFolderAccess(private val context: Context) {
    private val prefs = context.getSharedPreferences("picture-folders", Context.MODE_PRIVATE)

    private fun documentId(source: Uri): String? =
        try { if (DocumentsContract.isDocumentUri(context, source)) DocumentsContract.getDocumentId(source) else null }
        catch (_: RuntimeException) { null }

    /** The key of the folder of an opened file (by its document id, or its address when it is not a document). */
    fun folderKey(source: Uri): String =
        documentId(source)?.let { PictureFolders.folderKey(source.authority.orEmpty(), it) }
            ?: (source.authority.orEmpty() + "|" + (source.path?.substringBeforeLast('/') ?: source.toString()))

    fun offered(source: Uri): Boolean = folderKey(source) in prefs.getStringSet("offered", emptySet()).orEmpty()

    /** Remembers that the folder of [source] was offered (granted, declined or cancelled): it is not offered again. */
    fun markOffered(source: Uri) {
        val offered = prefs.getStringSet("offered", emptySet()).orEmpty() + folderKey(source)
        prefs.edit { putStringSet("offered", offered) }
    }

    /** Keeps the granted tree for the folder of [source] (the permission itself is persisted by the caller). */
    fun remember(source: Uri, tree: Uri) {
        prefs.edit { putString("tree:" + folderKey(source), tree.toString()) }
    }

    /** The granted tree that holds the folder of [source]: the one granted for it, or a granted parent folder. */
    fun treeFor(source: Uri): Uri? {
        prefs.getString("tree:" + folderKey(source), null)?.let { return it.toUri() }
        val id = documentId(source) ?: return null
        return context.contentResolver.persistedUriPermissions.asSequence()
            .filter { it.isReadPermission && it.uri.authority == source.authority && isTree(it.uri) }
            .map { it.uri }
            .firstOrNull { tree -> PictureFolders.childId(DocumentsContract.getTreeDocumentId(tree), id, listOf("x")) != null }
    }

    private fun isTree(uri: Uri) = uri.pathSegments.firstOrNull() == "tree"

    /** Keeps read access to a granted tree across restarts (some providers grant only for this session). */
    fun persist(tree: Uri) {
        try { context.contentResolver.takePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION) }
        catch (_: SecurityException) { /* A temporary grant still serves this session. */ }
    }

    /** The bytes of picture [src] of the file [source] in the granted [tree], or null. */
    fun read(tree: Uri, source: Uri, src: String): ByteArray? {
        val segments = PictureFolders.segments(src) ?: return null
        return try {
            val treeId = DocumentsContract.getTreeDocumentId(tree)
            // Ids that are paths (the device's storage) address the picture directly; others are found by name from
            // the granted folder down.
            val id = documentId(source)?.let { PictureFolders.childId(treeId, it, segments) } ?: find(tree, treeId, segments)
                ?: return null
            context.contentResolver.openInputStream(DocumentsContract.buildDocumentUriUsingTree(tree, id))?.use { it.readBounded(providerLimit(), "Unreadable picture") }
        } catch (_: Exception) {
            null
        }
    }

    private fun find(tree: Uri, rootId: String, segments: List<String>): String? {
        var id = rootId
        for (name in segments) {
            val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
            id = context.contentResolver.query(children, arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                DocumentsContract.Document.COLUMN_DISPLAY_NAME), null, null, null)?.use { c ->
                var found: String? = null
                while (found == null && c.moveToNext()) if (c.getString(1) == name) found = c.getString(0)
                found
            } ?: return null
        }
        return id
    }
}
