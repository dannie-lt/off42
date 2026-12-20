package cc.off42.office.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/**
 * The palette of the cross-platform system on Android (approved 2026-12-20, DESIGN.md "Cross-platform system on
 * Android"; design/android/gen.py): the web kit's neutrals and each app's accent, soft container and on-container text.
 * The app accent is the only per-app difference: [KitApp] overrides accent, accentText, on/onText (accent
 * container), fab/onFab and sel.
 */
@Immutable
data class KitColors(
    val dark: Boolean,
    val bg: Color, val surf: Color, val surf2: Color, val card: Color, val line: Color, val line2: Color,
    val text: Color, val sub: Color, val dim: Color,
    val accent: Color, val accentText: Color, val on: Color, val onText: Color, val fab: Color, val onFab: Color, val sel: Color,
    val desk: Color, val bar: Color, val sheet: Color, val handle: Color, val danger: Color,
    val toast: Color, val toastText: Color, val code: Color, val thumbBg: Color,
    val mdKeyword: Color, val mdString: Color, val mdComment: Color, val mdHeading: Color,
)

val KitLight = KitColors(
    dark = false,
    bg = Color(0xFFFFFFFF), surf = Color(0xFFEEF1F5), surf2 = Color(0xFFE2E2E5), card = Color(0xFFFFFFFF),
    line = Color(0xFFE2E2E5), line2 = Color(0xFFD2D2D7), text = Color(0xFF1D1D1F), sub = Color(0xFF6E6E73), dim = Color(0xFFA1A1A6),
    accent = Color(0xFF1659D6), accentText = Color(0xFF1659D6), on = Color(0xFFD6E3FB), onText = Color(0xFF0B2F6B),
    fab = Color(0xFFD6E3FB), onFab = Color(0xFF0B2F6B), sel = Color(0xFFD3E3FD),
    desk = Color(0xFFECECEE), bar = Color(0xFFF6F6F7), sheet = Color(0xFFF6F6F7), handle = Color(0xFFC7C7CC), danger = Color(0xFFB3261E),
    toast = Color(0xFF30333A), toastText = Color(0xFFF1F3F4), code = Color(0xFFF2F2F4), thumbBg = Color(0xFFF2F2F4),
    mdKeyword = Color(0xFF8430CE), mdString = Color(0xFF188038), mdComment = Color(0xFF6B7280), mdHeading = Color(0xFF2160CF),
)

val KitDark = KitColors(
    dark = true,
    bg = Color(0xFF1F1F21), surf = Color(0xFF2F2F32), surf2 = Color(0xFF3A3A3D), card = Color(0xFF2C2C2E),
    line = Color(0xFF3A3A3D), line2 = Color(0xFF4A4A4E), text = Color(0xFFF2F2F4), sub = Color(0xFFA1A1A6), dim = Color(0xFF6E6E73),
    accent = Color(0xFF3B78E7), accentText = Color(0xFF8AB4F8), on = Color(0xFF33415A), onText = Color(0xFFDCE7FF),
    fab = Color(0xFF33415A), onFab = Color(0xFFDCE7FF), sel = Color(0xFF33415A),
    desk = Color(0xFF161618), bar = Color(0xFF262628), sheet = Color(0xFF2C2C2E), handle = Color(0xFF4A4A4E), danger = Color(0xFFF28B82),
    toast = Color(0xFFE9EAEE), toastText = Color(0xFF1F1F21), code = Color(0xFF2F2F32), thumbBg = Color(0xFF2F2F32),
    mdKeyword = Color(0xFFC58AF9), mdString = Color(0xFF81C995), mdComment = Color(0xFF9AA0A6), mdHeading = Color(0xFF8FB4FF),
)

/** The apps; each has its accent (light, dark): accent, accentText, on, onText, fab, onFab, sel. */
enum class KitApp(private val light: List<Long>?, private val darkTones: List<Long>?) {
    DOC(null, null),
    XLS(listOf(0xFF0E8A4A, 0xFF0B7A40, 0xFFCDEBD9, 0xFF073D21, 0xFFCDEBD9, 0xFF073D21, 0xFFCDEBD9),
        listOf(0xFF2FA866, 0xFF6FD69A, 0xFF1D4430, 0xFFC9F2D9, 0xFF1D4430, 0xFFC9F2D9, 0xFF1D4430)),
    PPT(listOf(0xFFE5671A, 0xFFB84D0E, 0xFFFBDDC9, 0xFF5C2606, 0xFFFBDDC9, 0xFF5C2606, 0xFFFBDDC9),
        listOf(0xFFE5671A, 0xFFFFAD73, 0xFF4A2A14, 0xFFFFDCC4, 0xFF4A2A14, 0xFFFFDCC4, 0xFF4A2A14)),
    PDF(listOf(0xFFD81E35, 0xFFB3192C, 0xFFF8D3D8, 0xFF5E0A15, 0xFFF8D3D8, 0xFF5E0A15, 0xFFF8D3D8),
        listOf(0xFFE04A5C, 0xFFFF9AA6, 0xFF4D1D24, 0xFFFFD6DB, 0xFF4D1D24, 0xFFFFD6DB, 0xFF4D1D24)),
    IMG(listOf(0xFF6A2BD9, 0xFF5A22BD, 0xFFE2D5F8, 0xFF2C0F66, 0xFFE2D5F8, 0xFF2C0F66, 0xFFE2D5F8),
        listOf(0xFF8B5CF6, 0xFFC4A8FF, 0xFF33245A, 0xFFE6DCFF, 0xFF33245A, 0xFFE6DCFF, 0xFF33245A)),
    SCN(listOf(0xFF0F7C86, 0xFF0B6A73, 0xFFCBE9EC, 0xFF053A3F, 0xFFCBE9EC, 0xFF053A3F, 0xFFCBE9EC),
        listOf(0xFF22B3C9, 0xFF7FDCEA, 0xFF14404A, 0xFFC8F3F9, 0xFF14404A, 0xFFC8F3F9, 0xFF14404A)),
    LBL(listOf(0xFFE2522C, 0xFFC8451F, 0xFFF9D8CE, 0xFF5A1C0B, 0xFFF9D8CE, 0xFF5A1C0B, 0xFFF9D8CE),
        listOf(0xFFF2603A, 0xFFFFAB91, 0xFF4D2418, 0xFFFFDCCF, 0xFF4D2418, 0xFFFFDCCF, 0xFF4D2418)),
    // The communication apps (accents of the desktop kit, egui42 theme.rs).
    EML(listOf(0xFF2563EB, 0xFF1D4FC4, 0xFFD7E3FC, 0xFF0C2A66, 0xFFD7E3FC, 0xFF0C2A66, 0xFFD7E3FC),
        listOf(0xFF4F86F7, 0xFF9DBCFF, 0xFF1E3157, 0xFFD7E3FC, 0xFF1E3157, 0xFFD7E3FC, 0xFF1E3157)),
    COM(listOf(0xFF5B53F0, 0xFF4A42D6, 0xFFDEDCFC, 0xFF211C6B, 0xFFDEDCFC, 0xFF211C6B, 0xFFDEDCFC),
        listOf(0xFF7E77F6, 0xFFB9B4FF, 0xFF2B2856, 0xFFDEDCFC, 0xFF2B2856, 0xFFDEDCFC, 0xFF2B2856)),
    CAL(listOf(0xFFE11D48, 0xFFBE123C, 0xFFF9D2DB, 0xFF5C0A1C, 0xFFF9D2DB, 0xFF5C0A1C, 0xFFF9D2DB),
        listOf(0xFFF0476B, 0xFFFF9EB3, 0xFF4D1A26, 0xFFFFD6DF, 0xFF4D1A26, 0xFFFFD6DF, 0xFF4D1A26)),
    NOT(listOf(0xFFD97706, 0xFFB45F04, 0xFFF8E2C2, 0xFF5A3102, 0xFFF8E2C2, 0xFF5A3102, 0xFFF8E2C2),
        listOf(0xFFF59E0B, 0xFFFFC970, 0xFF4A3212, 0xFFFFE4BA, 0xFF4A3212, 0xFFFFE4BA, 0xFF4A3212));

    fun colors(dark: Boolean): KitColors {
        val base = if (dark) KitDark else KitLight
        val tones = (if (dark) darkTones else light) ?: return base
        val c = tones.map { Color(it) }
        return base.copy(accent = c[0], accentText = c[1], on = c[2], onText = c[3], fab = c[4], onFab = c[5], sel = c[6])
    }
}

val LocalKit = staticCompositionLocalOf { KitLight }

/**
 * Gives [content] the colours of [app]: the kit palette and Material's primary roles (so switches, sliders and
 * progress bars follow the app accent). [forceDark] is the media palette (photo viewer, camera, slide show), dark in
 * both themes.
 */
@Composable
fun KitTheme(app: KitApp, forceDark: Boolean = false, content: @Composable () -> Unit) {
    val dark = forceDark || LocalKit.current.dark
    val kit = app.colors(dark)
    val base = MaterialTheme.colorScheme
    val scheme = base.copy(
        primary = if (dark) kit.accentText else kit.accent,
        primaryContainer = kit.on, onPrimaryContainer = kit.onText,
        secondaryContainer = kit.on, onSecondaryContainer = kit.onText,
    ).let {
        if (forceDark && !LocalKit.current.dark) it.copy(
            background = kit.bg, surface = kit.bg, onBackground = kit.text, onSurface = kit.text,
            surfaceVariant = kit.surf, onSurfaceVariant = kit.sub, surfaceContainer = kit.bar,
            surfaceContainerLow = kit.bar, surfaceContainerHigh = kit.surf, surfaceContainerHighest = kit.surf2,
            outline = kit.line2, outlineVariant = kit.line,
        ) else it
    }
    CompositionLocalProvider(LocalKit provides kit) {
        MaterialTheme(colorScheme = scheme, typography = MaterialTheme.typography, shapes = MaterialTheme.shapes, content = content)
    }
}
