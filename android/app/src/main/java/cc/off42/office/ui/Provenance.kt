package cc.off42.office.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import cc.off42.mobile.ImageProvenance
import cc.off42.mobile.ProvenanceSignature
import cc.off42.mobile.ProvenanceVerdict
import cc.off42.office.FileContent
import cc.off42.office.Off42ViewModel
import cc.off42.office.OpenedFile
import cc.off42.office.R
import cc.off42.office.RecentFile
import cc.off42.office.engine
import cc.off42.office.ui.theme.LocalKit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/*
 * Image provenance (owner request 2026-12-09): whether a picture was made or changed with AI, by whom and when, read
 * by the engine (imageProvenance: C2PA Content Credentials, IPTC/XMP, generator text in PNG, EXIF). It never fails;
 * "unknown" shows nothing in the viewer and "No provenance information" in Info, never "not AI".
 */

/** Provenance of [file]'s current version, read off the main thread once per version (null while reading). */
@Composable
fun rememberProvenance(viewModel: Off42ViewModel, file: OpenedFile): ImageProvenance? {
    if (file.content !is FileContent.Image) return null
    var value by remember(file.id) { mutableStateOf(viewModel.cachedProvenance(file)) }
    LaunchedEffect(file.id, file.version) {
        val read = viewModel.imageProvenance(file)
        withContext(Dispatchers.Main) { value = read }
    }
    return value
}

/** Stop at the size limit even for a provider with no reliable content length. */
internal fun readProvenanceBytes(stream: java.io.InputStream, limit: Int = 64 shl 20): ByteArray? {
    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
    val output = java.io.ByteArrayOutputStream()
    while (output.size() < limit) {
        val count = stream.read(buffer, 0, minOf(buffer.size, limit - output.size()))
        if (count < 0) return output.toByteArray()
        output.write(buffer, 0, count)
    }
    return if (stream.read() < 0) output.toByteArray() else null
}

/** Provenance of a picture in the file list (read from its document, at most 64 MB), or null. */
@Composable
fun rememberEntryProvenance(entry: RecentFile): ImageProvenance? {
    val context = LocalContext.current
    var value by remember(entry.uri) { mutableStateOf<ImageProvenance?>(null) }
    LaunchedEffect(entry.uri) {
        val read = withContext(Dispatchers.IO) {
            runCatching {
                context.contentResolver.openInputStream(android.net.Uri.parse(entry.uri))?.use { stream ->
                    readProvenanceBytes(stream)
                }
            }.getOrNull()
        }?.let { bytes -> engine { cc.off42.mobile.imageProvenance(bytes) } }
        withContext(Dispatchers.Main) { value = read }
    }
    return value
}

/** What the badge says: its text, icon, whether it is an AI declaration, and whether the file changed after signing. */
data class ProvenanceBadgeLook(val text: String, val icon: String, val ai: Boolean, val broken: Boolean)

private fun ImageProvenance.field(key: String) = fields.firstOrNull { it.key == key }?.value.orEmpty()

/** Who made the picture, for the badge: the organisation or generator for AI, the camera for a capture. */
private fun ImageProvenance.who(): String = when (verdict) {
    ProvenanceVerdict.CAMERA_CAPTURE -> {
        val make = field("exif.make")
        val camera = field("exif.model")
        // "Canon" + "Canon EOS R6" reads as "Canon EOS R6".
        (if (camera.startsWith(make)) camera else listOf(make, camera).filter { it.isNotBlank() }.joinToString(" "))
            .ifBlank { model.ifBlank { generator } }
    }
    ProvenanceVerdict.EDITED -> generator.ifBlank { organisation }
    else -> organisation.ifBlank { generator }.ifBlank { model }
}

@Composable
fun provenanceBadgeLook(p: ImageProvenance?): ProvenanceBadgeLook? {
    p ?: return null
    val broken = p.signature == ProvenanceSignature.INVALID
    val kind = when (p.verdict) {
        ProvenanceVerdict.AI_GENERATED -> R.string.prov_ai_generated
        ProvenanceVerdict.AI_EDITED -> R.string.prov_ai_edited
        ProvenanceVerdict.COMPOSITE_WITH_AI -> R.string.prov_composite
        ProvenanceVerdict.CAMERA_CAPTURE -> R.string.prov_camera
        ProvenanceVerdict.EDITED -> R.string.prov_edited
        ProvenanceVerdict.UNKNOWN -> null
    }
    val ai = p.verdict in setOf(ProvenanceVerdict.AI_GENERATED, ProvenanceVerdict.AI_EDITED, ProvenanceVerdict.COMPOSITE_WITH_AI)
    if (kind == null && !broken) return null
    // Changed after signing: the warning leads; an AI declaration stays visible after it.
    val declared = kind?.let { listOf(stringResource(it), p.who()).filter { s -> s.isNotBlank() }.joinToString(" · ") }
    val text = if (broken) listOfNotNull(stringResource(R.string.prov_changed_after_signing), declared.takeIf { ai }).joinToString(" · ")
        else declared ?: return null
    val icon = when {
        broken -> "warn"
        ai -> "magic"
        p.verdict == ProvenanceVerdict.CAMERA_CAPTURE -> "photoStack"
        else -> "pen"
    }
    return ProvenanceBadgeLook(text, icon, ai, broken)
}

/**
 * The provenance pill (viewer and status bar): AI in the accent container tint, capture/edited neutral, changed after
 * signing in the danger colour; a check after the text when the signature is verified. Tap opens Info.
 */
@Composable
fun ProvenanceBadge(p: ImageProvenance?, onClick: () -> Unit, modifier: Modifier = Modifier, tag: String = "provenance-badge") {
    val look = provenanceBadgeLook(p) ?: return
    val kit = LocalKit.current
    val fill = when { look.broken -> kit.danger.copy(alpha = 0.16f); look.ai -> kit.on; else -> kit.surf }
    val ink = when { look.broken -> kit.danger; look.ai -> kit.onText; else -> kit.text }
    val verified = p?.signature == ProvenanceSignature.VALID
    val signer = p?.signer.orEmpty()
    val verifiedLabel = if (verified) stringResource(R.string.prov_signature_valid_by, signer.ifBlank { p?.organisation.orEmpty() }) else null
    Row(modifier.clip(RoundedCornerShape(16.dp)).background(fill).clickable(onClick = onClick)
        .heightIn(min = 32.dp).padding(horizontal = 12.dp, vertical = 6.dp).testTag(tag),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Icon(SuiteIcons.named(look.icon), null, Modifier.size(16.dp), tint = ink)
        Text(look.text, color = ink, fontSize = 13.sp, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f, fill = false).testTag("$tag-text"))
        if (verified) Icon(SuiteIcons.named("check"), verifiedLabel, Modifier.size(16.dp).testTag("$tag-verified"), tint = ink)
    }
}

/** Human names of C2PA actions ("c2pa.created" → Created); others are shown without the "c2pa." prefix. */
@Composable
private fun actionName(action: String): String = when (action.removePrefix("c2pa.")) {
    "created" -> stringResource(R.string.prov_act_created)
    "edited", "edited.metadata" -> stringResource(R.string.prov_act_edited)
    "opened" -> stringResource(R.string.prov_act_opened)
    "placed" -> stringResource(R.string.prov_act_placed)
    "cropped" -> stringResource(R.string.prov_act_cropped)
    "color_adjustments" -> stringResource(R.string.prov_act_colour)
    "resized" -> stringResource(R.string.prov_act_resized)
    "filtered" -> stringResource(R.string.prov_act_filtered)
    "drawing" -> stringResource(R.string.prov_act_drawing)
    "converted", "transcoded" -> stringResource(R.string.prov_act_converted)
    "published" -> stringResource(R.string.prov_act_published)
    "removed", "deleted" -> stringResource(R.string.prov_act_removed)
    "orientation" -> stringResource(R.string.prov_act_orientation)
    else -> action.removePrefix("c2pa.")
}

@Composable
private fun ProvRow(label: String, value: String, tag: String, subtitle: String = "") {
    if (value.isBlank()) return
    val kit = LocalKit.current
    Column(Modifier.fillMaxWidth().testTag(tag)) {
        Text(label, color = kit.sub, fontSize = 12.sp)
        Text(value, color = kit.text, fontSize = 15.sp, modifier = Modifier.testTag("$tag-value"))
        if (subtitle.isNotBlank()) Text(subtitle, color = kit.sub, fontSize = 13.sp)
    }
}

/**
 * Info → Provenance: verdict, generator and model, organisation, signer and issuer, date, actions, parent images,
 * title; the prompt (collapsed, with Copy); the signature state with the engine's reason; All fields grouped by
 * source; and the footnote that invisible watermarks are not checked.
 */
@Composable
fun ColumnScope.ProvenanceSection(p: ImageProvenance?, modifier: Modifier = Modifier) {
    val kit = LocalKit.current
    val clipboard = LocalClipboardManager.current
    Column(modifier.fillMaxWidth().testTag("provenance-section"), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        HorizontalDivider(color = kit.line)
        Text(stringResource(R.string.prov_title), color = kit.text, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
        if (p == null || !p.hasAny()) {
            Text(stringResource(R.string.prov_none), color = kit.text, fontSize = 15.sp, modifier = Modifier.testTag("provenance-none"))
        }
        if (p != null && p.hasAny()) {
            val verdict = when (p.verdict) {
                ProvenanceVerdict.AI_GENERATED -> stringResource(R.string.prov_ai_generated)
                ProvenanceVerdict.AI_EDITED -> stringResource(R.string.prov_ai_edited)
                ProvenanceVerdict.COMPOSITE_WITH_AI -> stringResource(R.string.prov_composite)
                ProvenanceVerdict.CAMERA_CAPTURE -> stringResource(R.string.prov_camera)
                ProvenanceVerdict.EDITED -> stringResource(R.string.prov_edited)
                ProvenanceVerdict.UNKNOWN -> stringResource(R.string.prov_none)
            }
            ProvRow(stringResource(R.string.prov_verdict), verdict, "provenance-verdict")
            ProvRow(stringResource(R.string.prov_created_with), listOf(p.generator, p.model).filter { it.isNotBlank() }.distinct().joinToString(" · "),
                "provenance-generator")
            ProvRow(stringResource(R.string.prov_organisation), p.organisation, "provenance-organisation")
            ProvRow(stringResource(R.string.prov_signed_by), p.signer, "provenance-signer",
                subtitle = p.issuer.takeIf { it.isNotBlank() }?.let { stringResource(R.string.prov_issuer, it) }.orEmpty())
            ProvRow(stringResource(R.string.prov_date), p.`when`, "provenance-date")
            ProvRow(stringResource(R.string.prov_actions), p.actions.map { a ->
                listOf(actionName(a.action), a.description).filter { it.isNotBlank() }.joinToString(": ")
            }.joinToString(", "), "provenance-actions")
            if (p.ingredients > 0u) ProvRow(stringResource(R.string.prov_parents), p.ingredients.toString(), "provenance-parents")
            ProvRow(stringResource(R.string.prov_title_row), p.title, "provenance-title")
            // Signature: verified, not verified (with the reason) or does not match (with the reason).
            when (p.signature) {
                ProvenanceSignature.VALID -> ProvRow(stringResource(R.string.prov_signature), stringResource(R.string.prov_signature_valid), "provenance-signature")
                ProvenanceSignature.UNVERIFIED -> ProvRow(stringResource(R.string.prov_signature), stringResource(R.string.prov_signature_unverified),
                    "provenance-signature", subtitle = p.signatureDetail)
                ProvenanceSignature.INVALID -> ProvRow(stringResource(R.string.prov_signature), stringResource(R.string.prov_signature_invalid),
                    "provenance-signature", subtitle = p.signatureDetail)
                ProvenanceSignature.NONE -> Unit
            }
            // Prompt and generation settings: collapsed, with Copy.
            if (p.prompt.isNotBlank() || p.negativePrompt.isNotBlank()) {
                var open by rememberSaveable { mutableStateOf(false) }
                KitSheetRow(if (open) "up" else "down", stringResource(R.string.prov_prompt), "provenance-prompt-toggle") { open = !open }
                if (open) Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(kit.surf).padding(12.dp)
                    .testTag("provenance-prompt"), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    SelectionContainer { Text(p.prompt, color = kit.text, fontSize = 14.sp, modifier = Modifier.testTag("provenance-prompt-text")) }
                    if (p.negativePrompt.isNotBlank()) ProvRow(stringResource(R.string.prov_negative), p.negativePrompt, "provenance-negative")
                    ProvRow(stringResource(R.string.prov_seed), p.seed, "provenance-seed")
                    ProvRow(stringResource(R.string.prov_sampler), p.sampler, "provenance-sampler")
                    KitChip(stringResource(R.string.prov_copy), false, "provenance-prompt-copy") {
                        clipboard.setText(AnnotatedString(listOf(p.prompt, p.negativePrompt.takeIf { it.isNotBlank() }?.let { "Negative prompt: $it" })
                            .filterNotNull().joinToString("\n")))
                    }
                }
            }
        }
        // All fields as read, grouped by where they come from.
        if (p != null && p.fields.isNotEmpty()) {
            var all by rememberSaveable { mutableStateOf(false) }
            KitSheetRow(if (all) "up" else "down", stringResource(R.string.prov_all_fields), "provenance-all-toggle") { all = !all }
            if (all) Column(Modifier.fillMaxWidth().testTag("provenance-fields"), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                p.fields.groupBy { it.group }.forEach { (group, items) ->
                    Text(if (group == "XMP" || group == "IPTC") "IPTC/XMP · $group" else group, color = kit.sub, fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold, modifier = Modifier.testTag("provenance-group-$group"))
                    items.forEach { f ->
                        Row(Modifier.fillMaxWidth().testTag("provenance-field-${f.key}"), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(f.label, Modifier.width(120.dp), color = kit.sub, fontSize = 13.sp)
                            Text(f.value, Modifier.weight(1f), color = kit.text, fontSize = 13.sp, maxLines = 6, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
        }
        Text(stringResource(R.string.prov_footnote), color = kit.sub, fontSize = 12.sp, lineHeight = 16.sp,
            modifier = Modifier.testTag("provenance-footnote"))
    }
}

/** Whether converting [p]'s picture to another format loses what Info shows (the engine writes no provenance). */
fun ImageProvenance.hasAny(): Boolean = verdict != ProvenanceVerdict.UNKNOWN || signature != ProvenanceSignature.NONE
