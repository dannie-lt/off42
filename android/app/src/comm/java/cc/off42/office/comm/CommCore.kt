package cc.off42.office.comm

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import cc.off42.mobile.CalendarEngine
import cc.off42.mobile.CallsEngine
import cc.off42.mobile.CallsSafety
import cc.off42.mobile.CommException
import cc.off42.mobile.ContactsEngine
import cc.off42.mobile.MailEngine
import cc.off42.mobile.MailSecrets
import cc.off42.mobile.NotesEngine
import cc.off42.office.R
import java.io.File
import java.security.KeyStore
import java.security.MessageDigest
import java.util.TimeZone
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * The shared engines of the communication apps (rust/crates/off42-mobile): one per app data folder in the app's
 * private storage, opened on first use. Every call blocks; screens call them through [io]. The contacts folder is
 * shared by the mail, calls and calendar screens of one app (separate apps cannot share it).
 */
object Comm {
    private lateinit var context: Context
    private var rootOverride: File? = null

    fun init(context: Context) {
        if (!::context.isInitialized) this.context = context.applicationContext
    }

    val app: Context get() = context

    /** The data root: `filesDir`, or a test folder ([useRootForTests]). */
    val root: File get() = rootOverride ?: context.filesDir

    private fun dir(name: String) = File(root, name).apply { mkdirs() }.absolutePath

    private var mailEngine: MailEngine? = null
    private var calendarEngine: CalendarEngine? = null
    private var notesEngine: NotesEngine? = null
    private var contactsEngine: ContactsEngine? = null
    private var callsEngine: CallsEngine? = null
    private var safetyEngine: CallsSafety? = null

    /** Mail; account passwords are kept encrypted with an Android Keystore key ([KeystoreSecrets]), never in plain files. */
    val mail: MailEngine
        @Synchronized get() = mailEngine ?: MailEngine.openWithSecrets(dir("EML42"), KeystoreSecrets(File(root, "EML42/keystore")))
            .also { mailEngine = it }

    val calendar: CalendarEngine
        @Synchronized get() = calendarEngine ?: CalendarEngine.open(dir("CAL42"), TimeZone.getDefault().id).also { calendarEngine = it }

    val notes: NotesEngine
        @Synchronized get() = notesEngine ?: NotesEngine.open(dir("NOT42")).also { notesEngine = it }

    val contacts: ContactsEngine
        @Synchronized get() = contactsEngine ?: ContactsEngine.open(dir("Contacts")).also { contactsEngine = it }

    val calls: CallsEngine
        @Synchronized get() = callsEngine ?: CallsEngine.open(dir("COM42")).also { callsEngine = it }

    /** Blocking and the terms gate; its account is the signed-in Dannie ID or "local". */
    val safety: CallsSafety
        @Synchronized get() = safetyEngine ?: CallsSafety.open(dir("COM42"), accountKey()).also { safetyEngine = it }

    fun accountKey(): String = calls.profile().userId.ifEmpty { "local" }

    /** Tests: a fresh data folder (the engines are reopened there). */
    @Synchronized
    fun useRootForTests(folder: File) {
        listOf(mailEngine, calendarEngine, notesEngine, contactsEngine, callsEngine, safetyEngine).forEach { it?.destroy() }
        mailEngine = null; calendarEngine = null; notesEngine = null; contactsEngine = null; callsEngine = null; safetyEngine = null
        rootOverride = folder.apply { mkdirs() }
    }
}

/** Runs an engine call off the main thread. */
suspend fun <T> io(block: () -> T): T = withContext(Dispatchers.IO) { block() }

/** A failure as the user reads it: a localized sentence by kind, the engine's English detail after it. */
fun Throwable.commText(context: Context): String {
    val e = this
    val (id, detail) = when (e) {
        is CommException.Network -> R.string.comm_err_network to e.reason
        is CommException.Timeout -> R.string.comm_err_timeout to e.reason
        is CommException.Tls -> R.string.comm_err_tls to e.reason
        is CommException.Auth -> R.string.comm_err_auth to e.reason
        is CommException.Http -> R.string.comm_err_server to "${e.status} ${e.reason}"
        is CommException.Protocol -> R.string.comm_err_server to e.reason
        is CommException.Unsupported -> R.string.comm_err_server to e.reason
        is CommException.Format -> R.string.comm_err_format to e.reason
        is CommException.NotSignedIn -> R.string.comm_err_not_signed_in to ""
        is CommException.FileTooLarge -> R.string.com_file_over_limit to ""
        is CommException.ReadOnly -> R.string.cal_read_only to ""
        is CommException.InvalidInput -> R.string.comm_err_invalid to e.reason
        is CommException.NotFound -> R.string.comm_err_invalid to e.reason
        is CommException.Cancelled -> R.string.eml_err_cancelled to ""
        is CommException.Unavailable -> R.string.comm_err_network to e.reason
        is CommException.Io -> R.string.comm_err_storage to e.reason
        is CommException.System -> R.string.comm_err_storage to e.reason
        is CommException.StateMismatch -> R.string.com_sign_in_failed to ""
        else -> R.string.comm_err_storage to (e.message ?: e.javaClass.simpleName)
    }
    val text = context.getString(id)
    return if (detail.isBlank()) text else "$text ($detail)"
}

/**
 * Mail account passwords, encrypted with an AES-256-GCM key that lives in the Android Keystore (it never leaves the
 * secure hardware where the device has it). One file per account, with a fresh IV each write. The engine calls this
 * instead of writing its plain `secrets/` files (MailEngine.openWithSecrets).
 */
class KeystoreSecrets(private val folder: File, private val alias: String = "off42-mail-secrets") : MailSecrets {
    private fun file(accountId: String): File {
        val digest = MessageDigest.getInstance("SHA-256").digest(accountId.toByteArray())
        return File(folder, digest.joinToString("") { "%02x".format(it) }.take(32) + ".bin")
    }

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(alias, null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        generator.init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256).build())
        return generator.generateKey()
    }

    override fun get(accountId: String): String? = try {
        val f = file(accountId)
        if (!f.exists()) null else {
            val data = f.readBytes()
            val iv = data.copyOfRange(1, 1 + data[0])
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, iv))
            String(cipher.doFinal(data, 1 + iv.size, data.size - 1 - iv.size), Charsets.UTF_8)
        }
    } catch (e: Exception) {
        throw CommException.Io(e.message ?: "keystore")
    }

    override fun set(accountId: String, secret: String) {
        try {
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, key())
            val iv = cipher.iv
            val sealed = cipher.doFinal(secret.toByteArray(Charsets.UTF_8))
            folder.mkdirs()
            val tmp = File(folder, file(accountId).name + ".tmp")
            tmp.writeBytes(byteArrayOf(iv.size.toByte()) + iv + sealed)
            check(tmp.renameTo(file(accountId)))
        } catch (e: Exception) {
            throw CommException.Io(e.message ?: "keystore")
        }
    }

    override fun delete(accountId: String) {
        file(accountId).delete()
    }
}

/** The bytes and display name of a picked or shared document, limited to [limit] bytes. */
fun readUri(context: Context, uri: Uri, limit: Long = 64L shl 20): Pair<String, ByteArray> {
    val name = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
        if (it.moveToFirst()) it.getString(0) else null
    } ?: uri.lastPathSegment?.substringAfterLast('/') ?: "file"
    val bytes = context.contentResolver.openInputStream(uri)?.use { input ->
        val out = java.io.ByteArrayOutputStream()
        val buffer = ByteArray(64 * 1024)
        var total = 0L
        while (true) {
            val n = input.read(buffer)
            if (n < 0) break
            total += n
            if (total > limit) throw CommException.FileTooLarge(total, limit)
            out.write(buffer, 0, n)
        }
        out.toByteArray()
    } ?: throw CommException.Io("cannot open $uri")
    return name to bytes
}

/** Writes bytes to a document the user created with the system save dialog. */
fun writeUri(context: Context, uri: Uri, bytes: ByteArray) {
    context.contentResolver.openOutputStream(uri, "wt")?.use { it.write(bytes) } ?: throw CommException.Io("cannot write $uri")
}
