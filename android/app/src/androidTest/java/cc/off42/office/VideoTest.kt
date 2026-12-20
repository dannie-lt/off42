package cc.off42.office

import android.graphics.Bitmap
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.net.Uri
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * IMG42's video player and montage: trimming and joining clips without re-encoding (the written file's length, tracks
 * and first picture), dropping sound, refusing clips of another format, the player's Trim/Clips/Export panel; subtitles
 * (engine parser, shift, SRT written back, cues mapped onto the saved montage, a sidecar file found beside the video,
 * edited and shown over the picture) and titles/burned-in subtitles drawn into a re-encoded video (decoded frames
 * compared with the source in the title area and elsewhere), rotation, and cancelling.
 * Fixtures: a.mp4 (6 s, 320×180, key frame every second, sound), b.mp4 (4 s, same format), other.mp4 (256×144, silent),
 * rotated.mp4 (b.mp4 with a 90° display rotation).
 */
@RunWith(AndroidJUnit4::class)
class VideoTest {
    @get:Rule
    val compose = createAndroidComposeRule<MainActivity>()

    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val target get() = instrumentation.targetContext

    private fun fixture(name: String): Uri {
        val file = File(target.cacheDir, "video-$name")
        instrumentation.context.assets.open("fixtures/video/$name").use { input -> file.outputStream().use { input.copyTo(it) } }
        return Uri.fromFile(file)
    }

    private fun clip(name: String, startUs: Long = 0, endUs: Long? = null): VideoClip {
        val uri = fixture(name)
        val duration = videoInfo(target, uri).durationUs
        return VideoClip(uri, name, duration, startUs, endUs ?: duration)
    }

    private fun write(clips: List<VideoClip>, keepAudio: Boolean = true, segments: MutableList<MontageSegment>? = null): File {
        val out = File(target.cacheDir, "montage-${System.nanoTime()}.mp4")
        android.os.ParcelFileDescriptor.open(out, android.os.ParcelFileDescriptor.MODE_CREATE or android.os.ParcelFileDescriptor.MODE_READ_WRITE).use {
            writeMontage(target, clips, it.fileDescriptor, keepAudio, segments = segments)
        }
        return out
    }

    private fun render(clips: List<VideoClip>, overlay: MontageOverlay, cancelled: () -> Boolean = { false }): Pair<File, List<MontageSegment>> {
        val out = File(target.cacheDir, "render-${System.nanoTime()}.mp4")
        val segments = android.os.ParcelFileDescriptor.open(out, android.os.ParcelFileDescriptor.MODE_CREATE or android.os.ParcelFileDescriptor.MODE_READ_WRITE).use {
            renderMontage(target, clips, it.fileDescriptor, true, overlay, cancelled = cancelled)
        }
        return out to segments
    }

    private fun frame(path: String, us: Long): Bitmap {
        val r = MediaMetadataRetriever()
        try {
            r.setDataSource(path)
            return r.getFrameAtTime(us, MediaMetadataRetriever.OPTION_CLOSEST)!!
        } finally { r.release() }
    }

    /** Mean difference (0–255) of the RGB channels of two pictures in a region given in shares of the picture. */
    private fun diff(a: Bitmap, b0: Bitmap, left: Float, top: Float, right: Float, bottom: Float): Double {
        val b = if (b0.width == a.width && b0.height == a.height) b0 else Bitmap.createScaledBitmap(b0, a.width, a.height, true)
        var sum = 0L
        var n = 0
        for (y in (a.height * top).toInt() until (a.height * bottom).toInt()) for (x in (a.width * left).toInt() until (a.width * right).toInt()) {
            val p = a.getPixel(x, y)
            val q = b.getPixel(x, y)
            sum += Math.abs((p shr 16 and 255) - (q shr 16 and 255)) + Math.abs((p shr 8 and 255) - (q shr 8 and 255)) + Math.abs((p and 255) - (q and 255))
            n += 3
        }
        return sum.toDouble() / n
    }

    private fun tracks(file: File): List<String> {
        val ex = MediaExtractor()
        try {
            ex.setDataSource(file.path)
            return (0 until ex.trackCount).map { ex.getTrackFormat(it).getString(MediaFormat.KEY_MIME).orEmpty() }
        } finally { ex.release() }
    }

    @Test
    fun trimsAndJoinsWithoutReencoding() {
        // a.mp4 from 2.4 s (the copy starts at the key frame at 2.0 s) to 5.0 s, then all of b.mp4: about 3 + 4 s.
        val out = write(listOf(clip("a.mp4", 2_400_000, 5_000_000), clip("b.mp4")))
        val info = videoInfo(target, Uri.fromFile(out))
        assertTrue("duration ${info.durationUs}", info.durationUs in 6_700_000..7_400_000)
        assertEquals(320, info.width)
        assertTrue(info.hasAudio)
        assertEquals(listOf("video/avc", "audio/mp4a-latm"), tracks(out).sorted().let { t -> t.filter { it.startsWith("video") } + t.filter { it.startsWith("audio") } })
        // Every frame decodes: the first and a late picture exist.
        val r = MediaMetadataRetriever()
        try {
            r.setDataSource(out.path)
            assertTrue(r.getFrameAtTime(0) != null)
            assertTrue(r.getFrameAtTime(6_000_000) != null)
        } finally { r.release() }
    }

    @Test
    fun dropsSound() {
        val out = write(listOf(clip("a.mp4")), keepAudio = false)
        assertEquals(listOf("video/avc"), tracks(out))
        assertFalse(videoInfo(target, Uri.fromFile(out)).hasAudio)
    }

    @Test
    fun refusesClipsOfAnotherFormat() {
        try {
            write(listOf(clip("a.mp4"), clip("other.mp4")))
            fail("joined clips of different formats")
        } catch (e: VideoEditException) {
            assertEquals(R.string.video_format_mismatch, e.reason)
            assertEquals("other.mp4", e.clip)
        }
    }

    @Test
    fun playerTrimsSplitsAndListsClips() {
        org.junit.Assume.assumeTrue(Section.IMAGES in productSections)
        val viewModel = compose.activity.viewModel
        compose.runOnUiThread { viewModel.open(fixture("a.mp4"), "video/mp4") }
        compose.waitUntil(20_000) { compose.onAllNodes(hasTestTag("video-screen")).fetchSemanticsNodes().isNotEmpty() }
        compose.onNodeWithTag("video-view").assertExists()
        // Split at 3 s: two clips, 0–3 and 3–6.
        compose.runOnUiThread {
            val c = viewModel.video.value!!.single()
            viewModel.setVideoClips(listOf(c.copy(endUs = 3_000_000), c.copy(startUs = 3_000_000)))
        }
        compose.onNodeWithTag("video-tab-clips").performClick()
        compose.waitUntil(5_000) { compose.onAllNodes(hasTestTag("video-clip-1")).fetchSemanticsNodes().isNotEmpty() }
        // Move the second clip up, remove the other, then add b.mp4 at the end.
        compose.onNodeWithTag("video-clip-up-1").performClick()
        compose.runOnIdle { assertEquals(3_000_000L, viewModel.video.value!!.first().startUs) }
        compose.onNodeWithTag("video-clip-remove-1").performClick()
        compose.runOnIdle { assertEquals(1, viewModel.video.value!!.size) }
        compose.runOnUiThread { viewModel.addVideoClip(fixture("b.mp4")) }
        compose.waitUntil(10_000) { viewModel.video.value?.size == 2 }
        compose.waitUntil(5_000) { compose.onAllNodes(hasText("video-b.mp4")).fetchSemanticsNodes().isNotEmpty() }
        compose.onNodeWithTag("video-tab-trim").performClick()
        compose.onNodeWithTag("video-range").assertExists()
        compose.onNodeWithTag("video-tab-export").performClick()
        compose.onNodeWithTag("video-save").assertExists()
        compose.onNodeWithTag("video-close").performClick()
        compose.runOnIdle { assertEquals(null, viewModel.video.value) }
    }

    @Test
    fun subtitlesParseShiftAndSaveAsSrt() {
        val (format, cues) = parseSubtitles("1\n00:00:01,000 --> 00:00:02,500\n<i>Hello</i>\nworld\n\n2\n00:00:03,000 --> 00:00:04,000\nBye\n".toByteArray())
        assertEquals("srt", format)
        assertEquals(listOf(SubtitleCue(1000, 2500, "Hello\nworld"), SubtitleCue(3000, 4000, "Bye")), cues)
        assertEquals("vtt", parseSubtitles("WEBVTT\n\n00:01.000 --> 00:02.000\nHi\n".toByteArray()).first)
        // "Привет" in Windows-1251.
        val cp1251 = "1\n00:00:00,000 --> 00:00:01,000\n".toByteArray() + byteArrayOf(0xCF.toByte(), 0xF0.toByte(), 0xE8.toByte(), 0xE2.toByte(), 0xE5.toByte(), 0xF2.toByte())
        assertEquals("Привет", parseSubtitles(cp1251).second.single().text)
        try { parseSubtitles("no cues here".toByteArray()); fail("read a file without cues") } catch (_: cc.off42.mobile.Off42Exception) {}
        // Shown at the video's time with the shift: +0.5 s moves "Bye" to 3.5–4.5 s.
        val subs = VideoSubtitles("a.srt", Uri.EMPTY, format, cues, offsetMs = 500)
        assertEquals(null, subs.textAt(3_200_000))
        assertEquals("Bye", subs.textAt(4_400_000))
        assertEquals("Hello\nworld", subs.textAt(1_600_000))
        // Saved as SRT with the shift applied, and read back.
        val srt = subtitlesToSrt(cues, 500)
        assertTrue(srt, srt.startsWith("1\r\n00:00:01,500 --> 00:00:03,000\r\nHello\r\nworld\r\n"))
        assertEquals(listOf(SubtitleCue(1500, 3000, "Hello\nworld"), SubtitleCue(3500, 4500, "Bye")), parseSubtitles(srt.toByteArray()).second)
    }

    @Test
    fun subtitleCuesFollowTheSavedMontage() {
        // a.mp4 kept from 2.4 s (copied from the key frame at 2.0 s) to 5.0 s, then b.mp4.
        val a = clip("a.mp4", 2_400_000, 5_000_000)
        val segments = ArrayList<MontageSegment>()
        write(listOf(a, clip("b.mp4")), segments = segments)
        assertEquals(2, segments.size)
        assertEquals(2_000_000L, segments[0].fromUs)
        assertEquals(0L, segments[0].offsetUs)
        assertTrue("second clip at ${segments[1].offsetUs}", segments[1].offsetUs in 2_900_000..3_100_000)
        val subs = VideoSubtitles("a.srt", a.uri, "srt", listOf(SubtitleCue(1000, 1500, "before"), SubtitleCue(2500, 3500, "kept"),
            SubtitleCue(4800, 5600, "cut")), offsetMs = 0)
        val cues = montageCues(subs, segments)
        assertEquals(listOf("kept", "cut"), cues.map { it.text })
        assertEquals(500L to 1500L, cues[0].startMs to cues[0].endMs)
        assertEquals(2800L, cues[1].startMs)
        assertTrue("cut at the clip's end: ${cues[1].endMs}", cues[1].endMs in 2900..3100)
    }

    @Test
    fun titlesAreDrawnIntoAReencodedVideo() {
        val a = clip("a.mp4", 1_000_000, 5_000_000)
        val b = clip("b.mp4")
        val title = VideoTitle(1, "OFF42", 500_000, 2_500_000, TitlePosition.MIDDLE, TitleSize.LARGE, 0)
        val (out, segments) = render(listOf(a, b), MontageOverlay(listOf(title), null))
        val info = videoInfo(target, Uri.fromFile(out))
        assertTrue("duration ${info.durationUs}", info.durationUs in 7_700_000..8_400_000)
        assertEquals(320 to 180, info.width to info.height)
        assertTrue(info.hasAudio)
        assertEquals(listOf("audio/mp4a-latm", "video/avc"), tracks(out).sorted())
        // Exact cut: the first frame is the one at the start, not the key frame before it.
        assertTrue("from ${segments[0].fromUs}", segments[0].fromUs in 1_000_000..1_034_000)
        assertTrue("b at ${segments[1].offsetUs}", segments[1].offsetUs in 3_900_000..4_100_000)
        val from = segments[0].fromUs
        // With the title (1.5 s): the middle differs from the source, the top does not.
        val titled = frame(out.path, 1_500_000)
        val source = frame(a.uri.path!!, from + 1_500_000)
        val inTitle = diff(titled, source, 0.38f, 0.43f, 0.62f, 0.57f)
        val outside = diff(titled, source, 0.1f, 0.02f, 0.9f, 0.25f)
        // Without it (3.0 s): the middle is the source picture again (only encoding differences).
        val plain = diff(frame(out.path, 3_000_000), frame(a.uri.path!!, from + 3_000_000), 0.38f, 0.43f, 0.62f, 0.57f)
        val second = diff(frame(out.path, 6_000_000), frame(b.uri.path!!, 6_000_000 - segments[1].offsetUs), 0.1f, 0.1f, 0.9f, 0.9f)
        assertTrue("title area $inTitle, outside $outside, plain $plain, second clip $second",
            inTitle > 30 && inTitle > 3 * maxOf(plain, 5.0) && outside < 15 && plain < 15 && second < 15)
    }

    @Test
    fun burnsShiftedSubtitlesIntoThePicture() {
        val a = clip("a.mp4")
        val subs = VideoSubtitles("a.srt", a.uri, "srt", listOf(SubtitleCue(1000, 3000, "Hello there")), offsetMs = 500)
        val (out, _) = render(listOf(a), MontageOverlay(emptyList(), subs))
        assertTrue(videoInfo(target, Uri.fromFile(out)).durationUs in 5_800_000..6_300_000)
        fun bottom(us: Long) = diff(frame(out.path, us), frame(a.uri.path!!, us), 0.3f, 0.8f, 0.7f, 0.95f)
        val before = bottom(1_200_000) // the cue starts at 1.5 s with the shift
        val during = bottom(2_000_000)
        val after = bottom(4_000_000)
        assertTrue("before $before, during $during, after $after", during > 30 && before < 15 && after < 15)
    }

    @Test
    fun reencodingDrawsRotatedVideosUpright() {
        val r = clip("rotated.mp4")
        assertEquals(90, videoInfo(target, r.uri).rotation)
        val (out, segments) = render(listOf(r), MontageOverlay(listOf(VideoTitle(1, "↑", 0, 500_000)), null))
        val info = videoInfo(target, Uri.fromFile(out))
        assertEquals(Triple(180, 320, 0), Triple(info.width, info.height, info.rotation))
        var source = frame(r.uri.path!!, 2_000_000)
        // Frames come upright or as stored, depending on the device; compare with the upright picture.
        if (source.width > source.height) source = Bitmap.createBitmap(source, 0, 0, source.width, source.height,
            android.graphics.Matrix().apply { postRotate(90f) }, true)
        val d = diff(frame(out.path, 2_000_000 - segments[0].fromUs), source, 0.05f, 0.05f, 0.95f, 0.95f)
        assertTrue("difference $d", d < 15)
    }

    @Test
    fun savingCanBeCancelled() {
        var frames = 0
        try {
            render(listOf(clip("a.mp4")), MontageOverlay(listOf(VideoTitle(1, "x", 0, 1_000_000)), null)) { ++frames > 20 }
            fail("not cancelled")
        } catch (_: VideoCancelledException) {}
        var samples = 0
        val out = File(target.cacheDir, "cancel.mp4")
        try {
            android.os.ParcelFileDescriptor.open(out, android.os.ParcelFileDescriptor.MODE_CREATE or android.os.ParcelFileDescriptor.MODE_READ_WRITE).use {
                writeMontage(target, listOf(clip("a.mp4")), it.fileDescriptor, cancelled = { ++samples > 20 })
            }
            fail("not cancelled")
        } catch (_: VideoCancelledException) {}
    }

    @Test
    fun playerShowsSidecarSubtitlesAndTitlesAndSavesThem() {
        org.junit.Assume.assumeTrue(Section.IMAGES in productSections)
        val viewModel = compose.activity.viewModel
        val video = fixture("a.mp4")
        val sidecar = File(target.cacheDir, "video-a.srt").apply { writeText("1\n00:00:01,000 --> 00:00:04,000\nSidecar line\n") }
        try { sidecarScenario(viewModel, video) } finally { sidecar.delete() }
    }

    private fun sidecarScenario(viewModel: Off42ViewModel, video: Uri) {
        compose.runOnUiThread { viewModel.open(video, "video/mp4") }
        compose.waitUntil(20_000) { viewModel.videoSubtitles.value != null }
        assertEquals("video-a.srt", viewModel.videoSubtitles.value!!.name)
        compose.onNodeWithTag("video-subtitles-toggle").assertExists()
        fun overlay() = compose.onNodeWithTag("video-overlay").fetchSemanticsNode().config.getOrNull(SemanticsProperties.ContentDescription).orEmpty()
        compose.onNodeWithTag("video-tab-text").performClick()
        compose.onNodeWithTag("video-text-subtitles").performScrollTo().performClick()
        compose.onNodeWithTag("video-subtitles-name").assertTextEquals("video-a.srt")
        // A tap on the cue moves the playhead to it: the subtitle is over the picture; then it is edited.
        compose.onNodeWithTag("video-cue-0").performScrollTo().performClick()
        compose.waitUntil(5_000) { overlay() == listOf("Sidecar line") }
        compose.onNodeWithTag("video-cue-text").performTextReplacement("Edited line")
        androidx.test.espresso.Espresso.closeSoftKeyboard()
        compose.waitUntil(5_000) { overlay() == listOf("Edited line") }
        // Shift +0.5 s: 1.0 s is now before the cue.
        compose.onNodeWithTag("video-shift-500").performScrollTo().performClick()
        compose.runOnIdle { assertEquals(500L, viewModel.videoSubtitles.value!!.offsetMs) }
        compose.waitUntil(5_000) { overlay().isEmpty() }
        compose.onNodeWithTag("video-shift--500").performScrollTo().performClick()
        compose.waitUntil(5_000) { overlay() == listOf("Edited line") }
        compose.onNodeWithTag("video-shift-500").performScrollTo().performClick()
        // Hidden subtitles are not drawn.
        compose.onNodeWithTag("video-subtitles-shown-switch").performScrollTo().performClick()
        compose.runOnIdle { assertFalse(viewModel.videoSubtitles.value!!.shown) }
        // A title at the playhead (1.0 s), moved to the top.
        compose.onNodeWithTag("video-text-titles").performScrollTo().performClick()
        compose.onNodeWithTag("video-add-title").performScrollTo().performClick()
        val titleText = target.getString(R.string.video_title_default)
        compose.waitUntil(5_000) { overlay() == listOf(titleText) }
        compose.onNodeWithTag("video-title-pos-top").performScrollTo().performClick()
        compose.onNodeWithTag("video-title-text").performTextReplacement("Top title")
        androidx.test.espresso.Espresso.closeSoftKeyboard()
        compose.runOnIdle {
            val t = viewModel.videoTitles.value.single()
            assertEquals(TitlePosition.TOP, t.position)
            assertEquals("Top title", t.text)
            assertEquals(1_000_000L, t.startUs)
            assertEquals(4_000_000L, t.endUs)
        }
        compose.onNodeWithTag("video-tab-export").performClick()
        compose.onNodeWithTag("video-reencode-note").assertExists()
        compose.onNodeWithTag("video-subs-file").performScrollTo().performClick()
        // Saved through the view model as the Save button does (the system file dialog is not driven here).
        val out = File(target.cacheDir, "saved-${System.nanoTime()}.mp4")
        var result: Pair<Boolean, Boolean>? = null
        compose.runOnUiThread { viewModel.exportVideo(Uri.fromFile(out), true, SubtitleExport.FILE, {}) { saved, srt -> result = saved to srt } }
        compose.waitUntil(120_000) { result != null }
        assertEquals(true to true, result)
        val info = videoInfo(target, Uri.fromFile(out))
        assertTrue("duration ${info.durationUs}", info.durationUs in 5_700_000..6_300_000)
        // The medium title's letters, centred 6 % below the top edge.
        val top = diff(frame(out.path, 2_000_000), frame(video.path!!, 2_000_000), 0.36f, 0.06f, 0.64f, 0.16f)
        val later = diff(frame(out.path, 5_000_000), frame(video.path!!, 5_000_000), 0.36f, 0.06f, 0.64f, 0.16f)
        assertTrue("title area $top, after the title $later", top > 20 && later < 15)
        // The .srt beside it: the edited text on the saved video's timeline, shift applied.
        val srt = File(target.cacheDir, "saved-${System.nanoTime()}.srt")
        compose.runOnUiThread { viewModel.saveExportedSubtitles(Uri.fromFile(srt)) }
        compose.waitUntil(10_000) { srt.length() > 0 }
        val saved = parseSubtitles(srt.readBytes()).second.single()
        assertEquals("Edited line", saved.text)
        // 1.0–4.0 s plus the 0.5 s shift, less the time of the source's first frame (0 or a few frames).
        assertTrue("$saved", saved.startMs in 1_400..1_500 && saved.endMs in 4_400..4_500)
        compose.onNodeWithTag("video-close").performClick()
        compose.runOnIdle { assertEquals(null, viewModel.videoSubtitles.value); assertTrue(viewModel.videoTitles.value.isEmpty()) }
    }
}
