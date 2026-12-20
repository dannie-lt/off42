package cc.off42.office

import android.content.Context
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.media.MediaMuxer
import android.net.Uri
import java.io.FileDescriptor
import java.nio.ByteBuffer

/** Video files IMG42 opens in its player (by extension); everything else stays an image. */
val VIDEO_EXTENSIONS = setOf("mp4", "m4v", "mov", "3gp", "webm", "mkv")

fun isVideo(name: String, mime: String?): Boolean =
    mime?.startsWith("video/") == true || name.substringAfterLast('.', "").lowercase() in VIDEO_EXTENSIONS

/** One clip of a montage: a source and the part of it that is kept, in microseconds. */
data class VideoClip(val uri: Uri, val name: String, val durationUs: Long, val startUs: Long = 0, val endUs: Long = durationUs) {
    val keptUs: Long get() = (endUs - startUs).coerceAtLeast(0)
}

/** What a source holds: duration, picture size and whether it has sound. */
data class VideoInfo(val durationUs: Long, val width: Int, val height: Int, val rotation: Int, val hasAudio: Boolean)

fun videoInfo(context: Context, uri: Uri): VideoInfo {
    val r = MediaMetadataRetriever()
    try {
        r.setDataSource(context, uri)
        fun num(key: Int) = r.extractMetadata(key)?.toLongOrNull() ?: 0L
        return VideoInfo(num(MediaMetadataRetriever.METADATA_KEY_DURATION) * 1000,
            num(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH).toInt(), num(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT).toInt(),
            num(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION).toInt(),
            r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_HAS_AUDIO) == "yes")
    } finally {
        r.release()
    }
}

/** A montage that cannot be written as it is: [reason] is a string resource taking the clip's name. */
class VideoEditException(val reason: Int, val clip: String) : Exception(clip)

/**
 * Writes [clips] one after another into an MP4 at [out] without re-encoding: each clip starts at the key frame at or
 * before its start (the only place a copy can start), samples are copied up to its end, and the next clip continues
 * after it. All clips must share their video and audio formats (the same camera/settings); [keepAudio] false drops sound.
 * Returns the written duration in microseconds; [segments] receives where each clip went (subtitles saved beside the
 * video follow it), and [cancelled] is checked at every sample.
 */
fun writeMontage(context: Context, clips: List<VideoClip>, out: FileDescriptor, keepAudio: Boolean = true,
                 onProgress: (Float) -> Unit = {}, segments: MutableList<MontageSegment>? = null,
                 cancelled: () -> Boolean = { false }): Long {
    require(clips.isNotEmpty())
    val total = clips.sumOf { it.keptUs }.coerceAtLeast(1)
    val muxer = MediaMuxer(out, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
    var started = false
    var videoTrack = -1
    var audioTrack = -1
    var firstVideo: MediaFormat? = null
    var firstAudio: MediaFormat? = null
    var offsetUs = 0L
    var done = 0L
    var reported = 0f
    val buffer = ByteBuffer.allocate(4 * 1024 * 1024)
    val info = android.media.MediaCodec.BufferInfo()
    try {
        clips.forEachIndexed { index, clip ->
            val ex = MediaExtractor()
            try {
                ex.setDataSource(context, clip.uri, null)
                var v = -1
                var a = -1
                for (t in 0 until ex.trackCount) {
                    val mime = ex.getTrackFormat(t).getString(MediaFormat.KEY_MIME).orEmpty()
                    if (v < 0 && mime.startsWith("video/")) v = t
                    if (a < 0 && mime.startsWith("audio/")) a = t
                }
                if (v < 0) throw VideoEditException(R.string.video_no_track, clip.name)
                val vf = ex.getTrackFormat(v)
                val af = if (keepAudio && a >= 0) ex.getTrackFormat(a) else null
                if (index == 0) {
                    firstVideo = vf; firstAudio = af
                    videoTrack = muxer.addTrack(vf)
                    if (af != null) audioTrack = muxer.addTrack(af)
                    if (vf.containsKey(MediaFormat.KEY_ROTATION)) muxer.setOrientationHint(vf.getInteger(MediaFormat.KEY_ROTATION))
                    muxer.start(); started = true
                } else if (!sameFormat(firstVideo!!, vf) || (firstAudio != null) != (af != null) || (af != null && !sameFormat(firstAudio!!, af))) {
                    throw VideoEditException(R.string.video_format_mismatch, clip.name)
                }
                // The copy starts at the key frame at or before the chosen start, on both tracks.
                ex.selectTrack(v)
                ex.seekTo(clip.startUs, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
                val from = ex.sampleTime.coerceAtLeast(0)
                if (af != null) { ex.selectTrack(a); ex.seekTo(from, MediaExtractor.SEEK_TO_CLOSEST_SYNC) }
                var last = 0L
                while (true) {
                    if (cancelled()) throw VideoCancelledException()
                    val size = ex.readSampleData(buffer, 0)
                    if (size < 0) break
                    val time = ex.sampleTime
                    val track = ex.sampleTrackIndex
                    if (time > clip.endUs) { if (track == v) break else { ex.advance(); continue } }
                    if (time >= from && (track == v || track == a && af != null)) {
                        info.offset = 0; info.size = size
                        info.presentationTimeUs = offsetUs + (time - from)
                        info.flags = if (ex.sampleFlags and MediaExtractor.SAMPLE_FLAG_SYNC != 0) android.media.MediaCodec.BUFFER_FLAG_KEY_FRAME else 0
                        muxer.writeSampleData(if (track == v) videoTrack else audioTrack, buffer, info)
                        last = maxOf(last, time - from)
                        val f = ((done + (time - from)).toFloat() / total).coerceIn(0f, 1f)
                        if (f - reported >= 0.02f) { reported = f; onProgress(f) }
                    }
                    ex.advance()
                }
                // The next clip starts one frame after this one's last sample.
                segments?.add(MontageSegment(clip, from, offsetUs, last + frameUs(vf)))
                offsetUs += last + frameUs(vf)
                done += clip.keptUs
            } finally {
                ex.release()
            }
        }
        onProgress(1f)
        return offsetUs
    } finally {
        if (started) runCatching { muxer.stop() }
        muxer.release()
    }
}

private fun frameUs(f: MediaFormat): Long =
    if (f.containsKey(MediaFormat.KEY_FRAME_RATE)) (1_000_000L / f.getInteger(MediaFormat.KEY_FRAME_RATE).coerceAtLeast(1)) else 33_333L

private fun sameFormat(a: MediaFormat, b: MediaFormat): Boolean {
    fun s(f: MediaFormat, k: String) = if (f.containsKey(k)) f.getString(k) else null
    fun i(f: MediaFormat, k: String) = if (f.containsKey(k)) f.getInteger(k) else null
    return s(a, MediaFormat.KEY_MIME) == s(b, MediaFormat.KEY_MIME) &&
        i(a, MediaFormat.KEY_WIDTH) == i(b, MediaFormat.KEY_WIDTH) && i(a, MediaFormat.KEY_HEIGHT) == i(b, MediaFormat.KEY_HEIGHT) &&
        i(a, MediaFormat.KEY_SAMPLE_RATE) == i(b, MediaFormat.KEY_SAMPLE_RATE) && i(a, MediaFormat.KEY_CHANNEL_COUNT) == i(b, MediaFormat.KEY_CHANNEL_COUNT)
}

/** "1:05" or "1:02:05" (and tenths with [tenths]). */
fun videoTime(us: Long, tenths: Boolean = false): String {
    val ms = (us / 1000).coerceAtLeast(0)
    val s = ms / 1000
    val base = if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)
    return if (tenths) base + "." + (ms / 100 % 10) else base
}
