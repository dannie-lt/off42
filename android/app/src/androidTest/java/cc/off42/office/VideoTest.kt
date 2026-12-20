package cc.off42.office

import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.net.Uri
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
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
 * and first picture), dropping sound, refusing clips of another format, and the player's Trim/Clips/Export panel.
 * Fixtures: a.mp4 (6 s, 320×180, key frame every second, sound), b.mp4 (4 s, same format), other.mp4 (256×144, silent).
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

    private fun write(clips: List<VideoClip>, keepAudio: Boolean = true): File {
        val out = File(target.cacheDir, "montage-${System.nanoTime()}.mp4")
        android.os.ParcelFileDescriptor.open(out, android.os.ParcelFileDescriptor.MODE_CREATE or android.os.ParcelFileDescriptor.MODE_READ_WRITE).use {
            writeMontage(target, clips, it.fileDescriptor, keepAudio)
        }
        return out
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
}
