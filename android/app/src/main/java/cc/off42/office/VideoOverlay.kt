package cc.off42.office

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Typeface
import android.net.Uri
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import androidx.core.graphics.withTranslation

/** The largest subtitle file read (as the engine's parser). */
const val SUBTITLE_LIMIT = 16 * 1024 * 1024

/** What a saved video does with the subtitles: an .srt saved beside it, drawn into the picture, or left out. */
enum class SubtitleExport { FILE, BURN, NONE }

/** Where a title stands in the picture. */
enum class TitlePosition { TOP, MIDDLE, BOTTOM }

/** A title's letter height as a share of the picture's shorter side. */
enum class TitleSize(val share: Float) { SMALL(0.06f), MEDIUM(0.09f), LARGE(0.13f) }

/** Title colours (kit: white, near-black, yellow and the IMG, PDF and DOC accents). */
val TITLE_COLOURS = listOf(0xFFFFFFFF.toInt(), 0xFF121214.toInt(), 0xFFFFD60A.toInt(), 0xFF6A2BD9.toInt(), 0xFFD81E35.toInt(),
    0xFF1659D6.toInt())

/** A text title over the montage, from [startUs] to [endUs] of the saved video (the montage's own timeline). */
data class VideoTitle(val id: Long, val text: String, val startUs: Long, val endUs: Long,
                      val position: TitlePosition = TitlePosition.MIDDLE, val size: TitleSize = TitleSize.MEDIUM, val colour: Int = 0) {
    fun shownAt(us: Long) = text.isNotBlank() && us in startUs..endUs
}

/** One subtitle, in milliseconds of its video. */
data class SubtitleCue(val startMs: Long, val endMs: Long, val text: String)

/**
 * Subtitles opened for the video [source] (they follow that file's own time, in every clip cut from it): the cues as
 * read, the user's timing shift ([offsetMs], positive delays them) and whether they are shown in the player.
 */
data class VideoSubtitles(val name: String, val source: Uri, val format: String, val cues: List<SubtitleCue>,
                          val offsetMs: Long = 0, val shown: Boolean = true) {
    /** The text shown at [sourceUs] of the video (overlapping cues one under another), or null. */
    fun textAt(sourceUs: Long): String? {
        val t = sourceUs / 1000 - offsetMs
        return cues.filter { t >= it.startMs && t <= it.endMs }.takeIf { it.isNotEmpty() }?.joinToString("\n") { it.text }
    }
}

/** Reads a subtitle file with the engine's parser (SRT, WebVTT, ASS; UTF-8, UTF-16 or Windows-1251). */
fun parseSubtitles(bytes: ByteArray): Pair<String, List<SubtitleCue>> {
    val track = cc.off42.mobile.videoParseSubtitles(bytes)
    return track.format to track.cues.map { SubtitleCue(it.startMs.toLong(), it.endMs.toLong(), it.text) }
}

/** Cues written as an SRT file, every time moved by [offsetMs]. */
fun subtitlesToSrt(cues: List<SubtitleCue>, offsetMs: Long = 0): String =
    cc.off42.mobile.videoSubtitlesToSrt(cues.map { cc.off42.mobile.VideoSubtitleCue(it.startMs.coerceAtLeast(0).toULong(),
        it.endMs.coerceAtLeast(0).toULong(), it.text) }, offsetMs)

/** Where a clip went in a written montage: copied from [fromUs] of its source, placed at [offsetUs], [lengthUs] long. */
data class MontageSegment(val clip: VideoClip, val fromUs: Long, val offsetUs: Long, val lengthUs: Long)

/** The subtitles' cues on the written montage's timeline (shift applied), cut to what each clip kept. */
fun montageCues(subtitles: VideoSubtitles, segments: List<MontageSegment>): List<SubtitleCue> {
    val out = ArrayList<SubtitleCue>()
    for (s in segments) {
        if (s.clip.uri != subtitles.source) continue
        val fromMs = s.fromUs / 1000
        val toMs = (s.fromUs + s.lengthUs) / 1000
        for (c in subtitles.cues) {
            val start = c.startMs + subtitles.offsetMs
            val end = c.endMs + subtitles.offsetMs
            if (end < fromMs || start > toMs) continue
            out += SubtitleCue(s.offsetUs / 1000 + (maxOf(start, fromMs) - fromMs), s.offsetUs / 1000 + (minOf(end, toMs) - fromMs), c.text)
        }
    }
    return out.sortedBy { it.startMs }
}

/** What a montage shows over its picture: the titles and, when given, subtitles drawn into it. */
class MontageOverlay(val titles: List<VideoTitle>, val subtitles: VideoSubtitles?) {
    val isEmpty get() = titles.none { it.text.isNotBlank() } && (subtitles == null || subtitles.cues.isEmpty())
    fun titlesAt(outputUs: Long) = titles.filter { it.shownAt(outputUs) }
    fun subtitleAt(clip: VideoClip, sourceUs: Long): String? = subtitles?.takeIf { it.source == clip.uri }?.textAt(sourceUs)
}

/**
 * Draws titles and a subtitle over a picture of [width] × [height]. The player draws with it over the video and the
 * export into every frame, so both look the same: sizes are shares of the picture, not pixels. One painter per thread.
 */
class VideoOverlayPainter {
    private val text = TextPaint(Paint.ANTI_ALIAS_FLAG).apply { typeface = Typeface.create(Typeface.DEFAULT, Typeface.BOLD) }
    private val plate = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.argb(170, 0, 0, 0) }

    fun draw(canvas: Canvas, width: Int, height: Int, titles: List<VideoTitle>, subtitle: String?) {
        if (width <= 0 || height <= 0) return
        val short = minOf(width, height).toFloat()
        for (t in titles) {
            val layout = layout(t.text, short * t.size.share, width)
            val margin = height * 0.06f
            val y = when (t.position) {
                TitlePosition.TOP -> margin
                TitlePosition.MIDDLE -> (height - layout.height) / 2f
                TitlePosition.BOTTOM -> height - margin - layout.height
            }
            val colour = TITLE_COLOURS.getOrElse(t.colour) { Color.WHITE }
            val light = Color.luminance(colour) > 0.4f
            canvas.withTranslation((width - layout.width) / 2f, y) {
                // An outline in the opposite tone keeps the title readable on any picture.
                text.style = Paint.Style.STROKE
                text.strokeJoin = Paint.Join.ROUND
                text.strokeWidth = text.textSize * 0.12f
                text.color = if (light) Color.argb(200, 0, 0, 0) else Color.argb(220, 255, 255, 255)
                layout.draw(this)
                text.style = Paint.Style.FILL
                text.color = colour
                layout.draw(this)
            }
        }
        if (!subtitle.isNullOrBlank()) {
            val layout = layout(subtitle, maxOf(short * 0.065f, 10f), width)
            val padX = layout.paint.textSize * 0.5f
            val padY = layout.paint.textSize * 0.2f
            val top = height - height * 0.05f - layout.height
            var left = Float.MAX_VALUE
            var right = 0f
            for (i in 0 until layout.lineCount) { left = minOf(left, layout.getLineLeft(i)); right = maxOf(right, layout.getLineRight(i)) }
            val x = (width - layout.width) / 2f
            canvas.drawRoundRect(RectF(x + left - padX, top - padY, x + right + padX, top + layout.height + padY),
                layout.paint.textSize * 0.2f, layout.paint.textSize * 0.2f, plate)
            canvas.withTranslation(x, top) {
                text.style = Paint.Style.FILL
                text.color = Color.WHITE
                layout.draw(this)
            }
        }
    }

    private fun layout(s: String, size: Float, width: Int): StaticLayout {
        text.textSize = size
        text.style = Paint.Style.FILL
        val w = (width * 0.9f).toInt().coerceAtLeast(1)
        return StaticLayout.Builder.obtain(s, 0, s.length, text, w).setAlignment(Layout.Alignment.ALIGN_CENTER)
            .setIncludePad(false).build()
    }
}
