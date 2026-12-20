package cc.off42.office.comm

import android.Manifest
import android.content.ContentProviderOperation
import android.content.ContentUris
import android.content.Context
import android.content.pm.PackageManager
import android.provider.ContactsContract
import android.provider.ContactsContract.CommonDataKinds.Email
import android.provider.ContactsContract.CommonDataKinds.Organization
import android.provider.ContactsContract.CommonDataKinds.Phone
import android.provider.ContactsContract.CommonDataKinds.StructuredName
import androidx.core.content.ContextCompat
import cc.off42.mobile.SystemAddressBook
import cc.off42.mobile.SystemContactCard

/**
 * The phone's address book for the shared contacts engine (ContactsContract), used only after the user turned on
 * "Keep in sync with Contacts" and Android granted READ_CONTACTS (WRITE_CONTACTS for edits written back). Cards are
 * read on the device; nothing is uploaded.
 */
class SystemContacts(private val context: Context) : SystemAddressBook {
    override fun source(): String = "system"

    override fun canWrite(): Boolean =
        ContextCompat.checkSelfPermission(context, Manifest.permission.WRITE_CONTACTS) == PackageManager.PERMISSION_GRANTED

    override fun listContacts(): List<SystemContactCard> {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.READ_CONTACTS) != PackageManager.PERMISSION_GRANTED) {
            return emptyList()
        }
        val cards = linkedMapOf<Long, SystemContactCard>()
        val projection = arrayOf(ContactsContract.Data.CONTACT_ID, ContactsContract.Data.MIMETYPE, ContactsContract.Data.DATA1,
            ContactsContract.Data.DATA2, ContactsContract.Data.DATA3)
        val kinds = arrayOf(StructuredName.CONTENT_ITEM_TYPE, Email.CONTENT_ITEM_TYPE, Phone.CONTENT_ITEM_TYPE, Organization.CONTENT_ITEM_TYPE)
        context.contentResolver.query(ContactsContract.Data.CONTENT_URI, projection,
            "${ContactsContract.Data.MIMETYPE} IN (?, ?, ?, ?)", kinds, null)?.use { c ->
            while (c.moveToNext()) {
                val id = c.getLong(0)
                val card = cards.getOrPut(id) { SystemContactCard(id.toString(), "", "", "", emptyList(), emptyList()) }
                val data1 = c.getString(2).orEmpty()
                cards[id] = when (c.getString(1)) {
                    StructuredName.CONTENT_ITEM_TYPE -> card.copy(givenName = c.getString(3).orEmpty(), familyName = c.getString(4).orEmpty())
                    Email.CONTENT_ITEM_TYPE -> if (data1.isBlank()) card else card.copy(emails = card.emails + data1)
                    Phone.CONTENT_ITEM_TYPE -> if (data1.isBlank()) card else card.copy(phones = card.phones + data1)
                    Organization.CONTENT_ITEM_TYPE -> card.copy(organization = data1)
                    else -> card
                }
            }
        }
        return cards.values.toList()
    }

    private fun rawContactId(contactId: String): Long? = context.contentResolver.query(ContactsContract.RawContacts.CONTENT_URI,
        arrayOf(ContactsContract.RawContacts._ID), "${ContactsContract.RawContacts.CONTACT_ID} = ?", arrayOf(contactId), null)?.use {
        if (it.moveToFirst()) it.getLong(0) else null
    }

    override fun updateCard(card: SystemContactCard) {
        // The engine's callback has no error path: a card that cannot be written stays as it is on the phone.
        if (!canWrite()) return
        val raw = rawContactId(card.id) ?: return
        val existing = listContacts().find { it.id == card.id }
        val ops = arrayListOf<ContentProviderOperation>()
        ops += ContentProviderOperation.newUpdate(ContactsContract.Data.CONTENT_URI)
            .withSelection("${ContactsContract.Data.RAW_CONTACT_ID} = ? AND ${ContactsContract.Data.MIMETYPE} = ?",
                arrayOf(raw.toString(), StructuredName.CONTENT_ITEM_TYPE))
            .withValue(StructuredName.GIVEN_NAME, card.givenName).withValue(StructuredName.FAMILY_NAME, card.familyName).build()
        for (email in card.emails - existing?.emails.orEmpty().toSet()) ops += insertRow(raw, Email.CONTENT_ITEM_TYPE, email)
        for (phone in card.phones - existing?.phones.orEmpty().toSet()) ops += insertRow(raw, Phone.CONTENT_ITEM_TYPE, phone)
        runCatching { context.contentResolver.applyBatch(ContactsContract.AUTHORITY, ops) }
    }

    private fun insertRow(raw: Long, mime: String, value: String) = ContentProviderOperation.newInsert(ContactsContract.Data.CONTENT_URI)
        .withValue(ContactsContract.Data.RAW_CONTACT_ID, raw).withValue(ContactsContract.Data.MIMETYPE, mime)
        .withValue(ContactsContract.Data.DATA1, value).build()

    override fun addCard(card: SystemContactCard): String {
        if (!canWrite()) return ""
        val ops = arrayListOf(ContentProviderOperation.newInsert(ContactsContract.RawContacts.CONTENT_URI)
            .withValue(ContactsContract.RawContacts.ACCOUNT_TYPE, null).withValue(ContactsContract.RawContacts.ACCOUNT_NAME, null).build())
        ops += ContentProviderOperation.newInsert(ContactsContract.Data.CONTENT_URI).withValueBackReference(ContactsContract.Data.RAW_CONTACT_ID, 0)
            .withValue(ContactsContract.Data.MIMETYPE, StructuredName.CONTENT_ITEM_TYPE)
            .withValue(StructuredName.GIVEN_NAME, card.givenName).withValue(StructuredName.FAMILY_NAME, card.familyName).build()
        if (card.organization.isNotBlank()) ops += ContentProviderOperation.newInsert(ContactsContract.Data.CONTENT_URI)
            .withValueBackReference(ContactsContract.Data.RAW_CONTACT_ID, 0).withValue(ContactsContract.Data.MIMETYPE, Organization.CONTENT_ITEM_TYPE)
            .withValue(Organization.COMPANY, card.organization).build()
        for ((mime, values) in listOf(Email.CONTENT_ITEM_TYPE to card.emails, Phone.CONTENT_ITEM_TYPE to card.phones)) {
            for (v in values) ops += ContentProviderOperation.newInsert(ContactsContract.Data.CONTENT_URI)
                .withValueBackReference(ContactsContract.Data.RAW_CONTACT_ID, 0).withValue(ContactsContract.Data.MIMETYPE, mime)
                .withValue(ContactsContract.Data.DATA1, v).build()
        }
        return try {
            val results = context.contentResolver.applyBatch(ContactsContract.AUTHORITY, ops)
            val raw = ContentUris.parseId(requireNotNull(results[0].uri))
            context.contentResolver.query(ContactsContract.RawContacts.CONTENT_URI, arrayOf(ContactsContract.RawContacts.CONTACT_ID),
                "${ContactsContract.RawContacts._ID} = ?", arrayOf(raw.toString()), null)?.use { if (it.moveToFirst()) it.getLong(0).toString() else null }
                ?: raw.toString()
        } catch (e: Exception) {
            ""
        }
    }
}
