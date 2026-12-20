package cc.off42.office.ui.theme

import android.content.Context
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/*
 * The cross-platform system on Android (approved 2026-12-20): the web kit's neutrals, the DOC accent #1659D6 by
 * default, FABs in the soft accent container in both themes. Pages and slides stay white in both themes.
 */
private val Accent = Color(0xFF1659D6)

private val Light = lightColorScheme(
    primary = Accent,
    onPrimary = Color.White,
    primaryContainer = Color(0xFFD6E3FB),
    onPrimaryContainer = Color(0xFF0B2F6B),
    secondary = Color(0xFF1659D6),
    onSecondary = Color.White,
    secondaryContainer = Color(0xFFD6E3FB),
    onSecondaryContainer = Color(0xFF0B2F6B),
    tertiary = Color(0xFF1659D6),
    background = Color.White,
    onBackground = Color(0xFF1D1D1F),
    surface = Color.White,
    onSurface = Color(0xFF1D1D1F),
    surfaceVariant = Color(0xFFEEF1F5),
    onSurfaceVariant = Color(0xFF6E6E73),
    surfaceContainerLowest = Color.White,
    surfaceContainerLow = Color(0xFFF6F6F7),
    surfaceContainer = Color(0xFFF6F6F7),
    surfaceContainerHigh = Color(0xFFF2F2F4),
    surfaceContainerHighest = Color(0xFFE2E2E5),
    outline = Color(0xFFD2D2D7),
    outlineVariant = Color(0xFFE2E2E5),
)

private val Dark = darkColorScheme(
    primary = Color(0xFF8AB4F8),
    onPrimary = Color(0xFF0B2A66),
    primaryContainer = Color(0xFF33415A),
    onPrimaryContainer = Color(0xFFDCE7FF),
    secondary = Color(0xFF8AB4F8),
    onSecondary = Color(0xFF0B2A66),
    secondaryContainer = Color(0xFF33415A),
    onSecondaryContainer = Color(0xFFDCE7FF),
    tertiary = Color(0xFF8AB4F8),
    background = Color(0xFF1F1F21),
    onBackground = Color(0xFFF2F2F4),
    surface = Color(0xFF1F1F21),
    onSurface = Color(0xFFF2F2F4),
    surfaceVariant = Color(0xFF2F2F32),
    onSurfaceVariant = Color(0xFFA1A1A6),
    surfaceContainerLowest = Color(0xFF161618),
    surfaceContainerLow = Color(0xFF262628),
    surfaceContainer = Color(0xFF262628),
    surfaceContainerHigh = Color(0xFF2C2C2E),
    surfaceContainerHighest = Color(0xFF3A3A3D),
    outline = Color(0xFF4A4A4E),
    outlineVariant = Color(0xFF3A3A3D),
)

/**
 * The desk behind pages and sheets and the page itself. The page stays white in both themes; only the desk darkens.
 */
@Immutable
data class PaperColors(val desk: Color, val page: Color, val ink: Color, val pageLine: Color)

private val LightPaper = PaperColors(desk = Color(0xFFECECEE), page = Color.White, ink = Color(0xFF1D1D1F), pageLine = Color(0x1F000000))
private val DarkPaper = PaperColors(desk = Color(0xFF161618), page = Color.White, ink = Color(0xFF1D1D1F), pageLine = Color(0x33000000))

val LocalPaper = staticCompositionLocalOf { LightPaper }

/** Colours of the approved mobile screens that Material has no role for. */
@Immutable
data class MobileColors(
    /** The FAB: the soft accent container with on-container text, in both themes. */
    val fab: Color, val onFab: Color,
    /** Links and accent text ("All templates", "New"). */
    val accentText: Color,
    /** Selected text behind the caret, and a selected cell range. */
    val selection: Color, val rangeFill: Color,
    /** A dark chip over content ("Page 1 of 7"). */
    val chip: Color, val onChip: Color,
    /** A pressed toggle in a bottom sheet (B in the "A" sheet). */
    val on: Color, val onText: Color,
    /** Bars above the keyboard and grid headers. */
    val bar: Color, val line: Color,
)

private val LightMobile = MobileColors(
    fab = Color(0xFFD6E3FB), onFab = Color(0xFF0B2F6B), accentText = Color(0xFF1659D6),
    selection = Color(0xFFD3E3FD), rangeFill = Color(0xFFE8F0FD), chip = Color(0xFF30333A), onChip = Color.White,
    on = Color(0xFFD6E3FB), onText = Color(0xFF0B2F6B), bar = Color(0xFFF6F6F7), line = Color(0xFFE2E2E5),
)
private val DarkMobile = MobileColors(
    fab = Color(0xFF33415A), onFab = Color(0xFFDCE7FF), accentText = Color(0xFF8AB4F8),
    selection = Color(0xFF33415A), rangeFill = Color(0xFF243048), chip = Color(0xFF3A3A3D), onChip = Color(0xFFF2F2F4),
    on = Color(0xFF33415A), onText = Color(0xFFDCE7FF), bar = Color(0xFF262628), line = Color(0xFF3A3A3D),
)

val LocalMobile = staticCompositionLocalOf { LightMobile }

/** "system", "light" or "dark" (Settings in the drawer). */
const val THEME_KEY = "theme"

fun themePreference(context: Context): String =
    context.getSharedPreferences("settings", Context.MODE_PRIVATE).getString(THEME_KEY, "system") ?: "system"

fun setThemePreference(context: Context, value: String) =
    context.getSharedPreferences("settings", Context.MODE_PRIVATE).edit().putString(THEME_KEY, value).apply()

@Composable
fun Off42Theme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    androidx.compose.runtime.CompositionLocalProvider(
        LocalPaper provides if (dark) DarkPaper else LightPaper,
        LocalMobile provides if (dark) DarkMobile else LightMobile,
        LocalKit provides if (dark) KitDark else KitLight,
    ) {
        MaterialTheme(colorScheme = if (dark) Dark else Light, content = content)
    }
}
