package cc.off42.office

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.SurfaceTexture
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMuxer
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLContext
import android.opengl.EGLDisplay
import android.opengl.EGLExt
import android.opengl.EGLSurface
import android.opengl.GLES11Ext
import android.opengl.GLES20
import android.opengl.GLUtils
import android.opengl.Matrix
import android.os.HandlerThread
import android.view.Surface
import androidx.core.graphics.createBitmap
import java.io.FileDescriptor
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.FloatBuffer

/** Saving was stopped by the user; the partial file is deleted by the caller. */
class VideoCancelledException : Exception("cancelled")

/**
 * Writes [clips] into an MP4 at [out] with the picture re-encoded (H.264), so that [overlay] (titles and burned-in
 * subtitles) can be drawn into every frame: each clip is decoded to an OpenGL texture from the key frame before its
 * start, frames before the start are dropped (cuts are exact), the frame is drawn upright (the source's rotation
 * applied) and fitted into the first clip's picture size, the overlay is drawn over it and the result goes to the
 * encoder's input surface. Sound is copied without re-encoding, so clips must share their audio format ([keepAudio]
 * false drops sound). Returns where each clip went; [cancelled] is checked at every frame.
 */
fun renderMontage(context: Context, clips: List<VideoClip>, out: FileDescriptor, keepAudio: Boolean, overlay: MontageOverlay,
                  onProgress: (Float) -> Unit = {}, cancelled: () -> Boolean = { false }): List<MontageSegment> {
    require(clips.isNotEmpty())
    // Check every clip before writing anything: a video track each, the same audio format throughout.
    var audioFormat: MediaFormat? = null
    clips.forEachIndexed { i, clip ->
        val (v, a) = probe(context, clip)
        if (v == null) throw VideoEditException(R.string.video_no_track, clip.name)
        val af = if (keepAudio) a else null
        if (i == 0) audioFormat = af
        else if ((audioFormat != null) != (af != null) || (af != null && !sameAudio(audioFormat!!, af))) throw VideoEditException(R.string.video_format_mismatch, clip.name)
    }
    val first = videoInfo(context, clips[0].uri)
    val firstFormat = probe(context, clips[0]).first!!
    val upright = first.rotation % 180 != 0
    var (outW, outH) = (if (upright) first.height to first.width else first.width to first.height)
    if (outW <= 0 || outH <= 0) { outW = firstFormat.getInteger(MediaFormat.KEY_WIDTH); outH = firstFormat.getInteger(MediaFormat.KEY_HEIGHT) }
    val fps = if (firstFormat.containsKey(MediaFormat.KEY_FRAME_RATE)) runCatching { firstFormat.getInteger(MediaFormat.KEY_FRAME_RATE) }
        .getOrElse { firstFormat.getFloat(MediaFormat.KEY_FRAME_RATE).toInt() }.coerceIn(1, 120) else 30
    val (encW, encH) = encoderSize(outW, outH)
    val total = clips.sumOf { it.keptUs }.coerceAtLeast(1)

    val encoderFormat = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, encW, encH).apply {
        setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
        setInteger(MediaFormat.KEY_BIT_RATE, (encW.toLong() * encH * fps / 8).coerceIn(1_000_000, 40_000_000).toInt())
        setInteger(MediaFormat.KEY_FRAME_RATE, fps)
        setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 1)
    }
    val encoder = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
    val muxer = MediaMuxer(out, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
    val frames = HandlerThread("video-frames").apply { start() }
    var gl: Gl? = null
    var muxerStarted = false
    var videoTrack = -1
    var audioTrack = -1
    val segments = ArrayList<MontageSegment>()
    val pendingAudio = ArrayList<MontageSegment>()
    var lastAudioUs = -1L
    val info = MediaCodec.BufferInfo()

    fun drainEncoder(endOfStream: Boolean) {
        var idle = 0
        while (true) {
            val index = encoder.dequeueOutputBuffer(info, if (endOfStream) 10_000 else 0)
            when {
                index == MediaCodec.INFO_TRY_AGAIN_LATER -> {
                    if (!endOfStream) return
                    if (++idle > 500) throw IllegalStateException("encoder did not finish")
                }
                index == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                    check(!muxerStarted)
                    videoTrack = muxer.addTrack(encoder.outputFormat)
                    audioFormat?.let { audioTrack = muxer.addTrack(it) }
                    muxer.start(); muxerStarted = true
                }
                index >= 0 -> {
                    val buffer = encoder.getOutputBuffer(index)!!
                    if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) info.size = 0
                    if (info.size > 0) {
                        check(muxerStarted)
                        buffer.position(info.offset); buffer.limit(info.offset + info.size)
                        muxer.writeSampleData(videoTrack, buffer, info)
                    }
                    encoder.releaseOutputBuffer(index, false)
                    if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) return
                }
            }
        }
    }

    fun copyAudio(s: MontageSegment) {
        if (audioTrack < 0) return
        val ex = MediaExtractor()
        try {
            ex.setDataSource(context, s.clip.uri, null)
            val a = (0 until ex.trackCount).first { ex.getTrackFormat(it).getString(MediaFormat.KEY_MIME).orEmpty().startsWith("audio/") }
            ex.selectTrack(a)
            ex.seekTo(s.fromUs, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
            val buffer = ByteBuffer.allocate(1 shl 20)
            val sample = MediaCodec.BufferInfo()
            while (true) {
                val size = ex.readSampleData(buffer, 0)
                if (size < 0) break
                val t = ex.sampleTime
                if (t >= s.fromUs + s.lengthUs) break
                val at = s.offsetUs + (t - s.fromUs)
                if (t >= s.fromUs && at > lastAudioUs) {
                    sample.set(0, size, at, if (ex.sampleFlags and MediaExtractor.SAMPLE_FLAG_SYNC != 0) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0)
                    muxer.writeSampleData(audioTrack, buffer, sample)
                    lastAudioUs = at
                }
                ex.advance()
            }
        } finally { ex.release() }
    }

    try {
        encoder.configure(encoderFormat, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        val g = Gl(encoder.createInputSurface(), encW, encH).also { gl = it }
        encoder.start()
        val painter = VideoOverlayPainter()
        val overlayBitmap = createBitmap(encW, encH)
        val overlayCanvas = Canvas(overlayBitmap)
        var overlayKey: Any? = null
        var offsetUs = 0L
        var done = 0L
        var reported = 0f
        for (clip in clips) {
            val ex = MediaExtractor()
            var decoder: MediaCodec? = null
            var texture: SurfaceTexture? = null
            var surface: Surface? = null
            var firstUs = -1L
            var lastUs = -1L
            try {
                ex.setDataSource(context, clip.uri, null)
                val v = (0 until ex.trackCount).first { ex.getTrackFormat(it).getString(MediaFormat.KEY_MIME).orEmpty().startsWith("video/") }
                val vf = ex.getTrackFormat(v)
                val clipInfo = videoInfo(context, clip.uri)
                val rotation = (if (vf.containsKey(MediaFormat.KEY_ROTATION)) vf.getInteger(MediaFormat.KEY_ROTATION) else clipInfo.rotation).mod(360)
                val codedW = vf.getInteger(MediaFormat.KEY_WIDTH)
                val codedH = vf.getInteger(MediaFormat.KEY_HEIGHT)
                val frameUs = if (vf.containsKey(MediaFormat.KEY_FRAME_RATE)) 1_000_000L / runCatching { vf.getInteger(MediaFormat.KEY_FRAME_RATE) }
                    .getOrElse { vf.getFloat(MediaFormat.KEY_FRAME_RATE).toInt() }.coerceAtLeast(1) else 1_000_000L / fps
                // Upright size of this clip, fitted into the output frame.
                val (cw, ch) = if (rotation % 180 != 0) codedH to codedW else codedW to codedH
                val fit = minOf(encW.toFloat() / cw, encH.toFloat() / ch)
                val mvp = FloatArray(16).also {
                    Matrix.setIdentityM(it, 0)
                    Matrix.scaleM(it, 0, cw * fit / encW, ch * fit / encH, 1f)
                    Matrix.rotateM(it, 0, -rotation.toFloat(), 0f, 0f, 1f)
                }
                val frameLock = Object()
                var frameReady = false
                val videoTexture = g.newVideoTexture()
                texture = SurfaceTexture(videoTexture).apply {
                    setOnFrameAvailableListener({ synchronized(frameLock) { frameReady = true; frameLock.notifyAll() } }, android.os.Handler(frames.looper))
                }
                surface = Surface(texture)
                val codec = MediaCodec.createDecoderByType(vf.getString(MediaFormat.KEY_MIME)!!).also { decoder = it }
                vf.setInteger(MediaFormat.KEY_ROTATION, 0)
                codec.configure(vf, surface, null, 0)
                codec.start()
                ex.selectTrack(v)
                ex.seekTo(clip.startUs, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
                var inputDone = false
                var clipDone = false
                var idle = 0
                val texMatrix = FloatArray(16)
                while (!clipDone) {
                    if (cancelled()) throw VideoCancelledException()
                    if (++idle > 3_000) throw IllegalStateException("the decoder stopped")
                    if (!inputDone) {
                        val i = codec.dequeueInputBuffer(5_000)
                        if (i >= 0) {
                            val size = ex.readSampleData(codec.getInputBuffer(i)!!, 0)
                            if (size < 0) { codec.queueInputBuffer(i, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM); inputDone = true }
                            else { codec.queueInputBuffer(i, 0, size, ex.sampleTime, 0); ex.advance() }
                        }
                    }
                    val o = codec.dequeueOutputBuffer(info, 5_000)
                    if (o >= 0) {
                        idle = 0
                        val pts = info.presentationTimeUs
                        val eos = info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0
                        val render = info.size > 0 && pts >= clip.startUs && pts <= clip.endUs && pts > lastUs
                        codec.releaseOutputBuffer(o, render)
                        if (render) {
                            synchronized(frameLock) {
                                val until = System.currentTimeMillis() + 3_000
                                while (!frameReady) {
                                    val left = until - System.currentTimeMillis()
                                    if (left <= 0) throw IllegalStateException("no decoded frame")
                                    frameLock.wait(left)
                                }
                                frameReady = false
                            }
                            texture.updateTexImage()
                            texture.getTransformMatrix(texMatrix)
                            if (firstUs < 0) firstUs = pts
                            val outUs = offsetUs + (pts - firstUs)
                            val titles = overlay.titlesAt(outUs)
                            val subtitle = overlay.subtitleAt(clip, pts)
                            val key = titles to subtitle
                            if (titles.isEmpty() && subtitle == null) overlayKey = null
                            else if (key != overlayKey) {
                                overlayBitmap.eraseColor(0)
                                painter.draw(overlayCanvas, encW, encH, titles, subtitle)
                                g.upload(overlayBitmap)
                                overlayKey = key
                            }
                            g.draw(videoTexture, mvp, texMatrix, overlayKey != null)
                            g.present(outUs * 1000)
                            lastUs = pts
                            drainEncoder(false)
                            val f = ((done + (pts - clip.startUs)).toFloat() / total).coerceIn(0f, 0.99f)
                            if (f - reported >= 0.01f) { reported = f; onProgress(f) }
                        }
                        if (eos || pts > clip.endUs) clipDone = true
                    }
                }
                if (firstUs >= 0) {
                    val length = lastUs - firstUs + frameUs
                    val segment = MontageSegment(clip, firstUs, offsetUs, length)
                    segments += segment
                    pendingAudio += segment
                    offsetUs += length
                }
                done += clip.keptUs
            } finally {
                decoder?.let { runCatching { it.stop() }; it.release() }
                surface?.release()
                texture?.release()
                ex.release()
            }
            drainEncoder(false)
            if (muxerStarted) { pendingAudio.forEach { copyAudio(it) }; pendingAudio.clear() }
        }
        if (segments.isEmpty()) throw VideoEditException(R.string.video_no_track, clips[0].name)
        encoder.signalEndOfInputStream()
        drainEncoder(true)
        pendingAudio.forEach { copyAudio(it) }
        onProgress(1f)
        overlayBitmap.recycle()
        return segments
    } finally {
        gl?.release()
        runCatching { encoder.stop() }
        encoder.release()
        frames.quitSafely()
        if (muxerStarted) runCatching { muxer.stop() }
        muxer.release()
    }
}

/** The video and audio formats of a clip's source (either may be missing). */
private fun probe(context: Context, clip: VideoClip): Pair<MediaFormat?, MediaFormat?> {
    val ex = MediaExtractor()
    try {
        ex.setDataSource(context, clip.uri, null)
        var v: MediaFormat? = null
        var a: MediaFormat? = null
        for (t in 0 until ex.trackCount) {
            val f = ex.getTrackFormat(t)
            val mime = f.getString(MediaFormat.KEY_MIME).orEmpty()
            if (v == null && mime.startsWith("video/")) v = f
            if (a == null && mime.startsWith("audio/")) a = f
        }
        return v to a
    } finally { ex.release() }
}

private fun sameAudio(a: MediaFormat, b: MediaFormat): Boolean {
    fun s(f: MediaFormat, k: String) = if (f.containsKey(k)) f.getString(k) else null
    fun i(f: MediaFormat, k: String) = if (f.containsKey(k)) f.getInteger(k) else null
    return s(a, MediaFormat.KEY_MIME) == s(b, MediaFormat.KEY_MIME) && i(a, MediaFormat.KEY_SAMPLE_RATE) == i(b, MediaFormat.KEY_SAMPLE_RATE) &&
        i(a, MediaFormat.KEY_CHANNEL_COUNT) == i(b, MediaFormat.KEY_CHANNEL_COUNT)
}

/** The picture size the device's H.264 encoder takes: [w] × [h] made even, halved until the encoder supports it. */
private fun encoderSize(w: Int, h: Int): Pair<Int, Int> {
    val caps = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { it.isEncoder && MediaFormat.MIMETYPE_VIDEO_AVC in it.supportedTypes }
        .mapNotNull { runCatching { it.getCapabilitiesForType(MediaFormat.MIMETYPE_VIDEO_AVC).videoCapabilities }.getOrNull() }
    var ew = w
    var eh = h
    repeat(6) {
        val cw = ew and 1.inv()
        val ch = eh and 1.inv()
        if (caps.isEmpty() || caps.any { it.isSizeSupported(cw, ch) }) return cw.coerceAtLeast(2) to ch.coerceAtLeast(2)
        ew /= 2; eh /= 2
    }
    return (ew and 1.inv()).coerceAtLeast(2) to (eh and 1.inv()).coerceAtLeast(2)
}

/** The OpenGL ES 2 context drawing into the encoder's input surface: the video frame, then the overlay. */
private class Gl(private val window: Surface, private val width: Int, private val height: Int) {
    private val display: EGLDisplay = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
    private val context: EGLContext
    private val surface: EGLSurface
    private val videoProgram: Int
    private val overlayProgram: Int
    private val overlayTexture: Int
    private val quad: FloatBuffer = floats(-1f, -1f, 1f, -1f, -1f, 1f, 1f, 1f)
    private val uv: FloatBuffer = floats(0f, 0f, 1f, 0f, 0f, 1f, 1f, 1f)
    private val identity = FloatArray(16).also { Matrix.setIdentityM(it, 0) }
    // Bitmap rows run top to bottom; texture coordinates bottom to top.
    private val flip = FloatArray(16).also { Matrix.setIdentityM(it, 0); Matrix.translateM(it, 0, 0f, 1f, 0f); Matrix.scaleM(it, 0, 1f, -1f, 1f) }

    init {
        val version = IntArray(2)
        check(EGL14.eglInitialize(display, version, 0, version, 1)) { "EGL" }
        val configs = arrayOfNulls<EGLConfig>(1)
        val count = IntArray(1)
        EGL14.eglChooseConfig(display, intArrayOf(EGL14.EGL_RED_SIZE, 8, EGL14.EGL_GREEN_SIZE, 8, EGL14.EGL_BLUE_SIZE, 8, EGL14.EGL_ALPHA_SIZE, 8,
            EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT, EGL_RECORDABLE_ANDROID, 1, EGL14.EGL_NONE), 0, configs, 0, 1, count, 0)
        check(count[0] > 0) { "EGL config" }
        context = EGL14.eglCreateContext(display, configs[0], EGL14.EGL_NO_CONTEXT, intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE), 0)
        surface = EGL14.eglCreateWindowSurface(display, configs[0], window, intArrayOf(EGL14.EGL_NONE), 0)
        check(EGL14.eglMakeCurrent(display, surface, surface, context)) { "EGL current" }
        videoProgram = program(VERTEX, "#extension GL_OES_EGL_image_external : require\nprecision mediump float;varying vec2 vTex;" +
            "uniform samplerExternalOES sTex;void main(){gl_FragColor=texture2D(sTex,vTex);}")
        overlayProgram = program(VERTEX, "precision mediump float;varying vec2 vTex;uniform sampler2D sTex;void main(){gl_FragColor=texture2D(sTex,vTex);}")
        val textures = IntArray(1)
        GLES20.glGenTextures(1, textures, 0)
        overlayTexture = textures[0]
        GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, overlayTexture)
        filters(GLES20.GL_TEXTURE_2D)
    }

    /** A texture for the next clip's decoder (each clip gets its own SurfaceTexture). */
    fun newVideoTexture(): Int {
        val textures = IntArray(1)
        GLES20.glGenTextures(1, textures, 0)
        GLES20.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, textures[0])
        filters(GLES11Ext.GL_TEXTURE_EXTERNAL_OES)
        return textures[0]
    }

    fun upload(bitmap: Bitmap) {
        GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, overlayTexture)
        GLUtils.texImage2D(GLES20.GL_TEXTURE_2D, 0, bitmap, 0)
    }

    fun draw(videoTexture: Int, mvp: FloatArray, texMatrix: FloatArray, withOverlay: Boolean) {
        GLES20.glViewport(0, 0, width, height)
        GLES20.glClearColor(0f, 0f, 0f, 1f)
        GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT)
        GLES20.glDisable(GLES20.GL_BLEND)
        quadWith(videoProgram, GLES11Ext.GL_TEXTURE_EXTERNAL_OES, videoTexture, mvp, texMatrix)
        if (withOverlay) {
            // The bitmap is premultiplied.
            GLES20.glEnable(GLES20.GL_BLEND)
            GLES20.glBlendFunc(GLES20.GL_ONE, GLES20.GL_ONE_MINUS_SRC_ALPHA)
            quadWith(overlayProgram, GLES20.GL_TEXTURE_2D, overlayTexture, identity, flip)
        }
        check(GLES20.glGetError() == GLES20.GL_NO_ERROR) { "GL" }
    }

    fun present(nanos: Long) {
        EGLExt.eglPresentationTimeANDROID(display, surface, nanos)
        check(EGL14.eglSwapBuffers(display, surface)) { "EGL swap" }
    }

    fun release() {
        EGL14.eglMakeCurrent(display, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT)
        EGL14.eglDestroySurface(display, surface)
        EGL14.eglDestroyContext(display, context)
        EGL14.eglReleaseThread()
        EGL14.eglTerminate(display)
        window.release()
    }

    private fun quadWith(program: Int, target: Int, texture: Int, mvp: FloatArray, tex: FloatArray) {
        GLES20.glUseProgram(program)
        GLES20.glActiveTexture(GLES20.GL_TEXTURE0)
        GLES20.glBindTexture(target, texture)
        GLES20.glUniform1i(GLES20.glGetUniformLocation(program, "sTex"), 0)
        GLES20.glUniformMatrix4fv(GLES20.glGetUniformLocation(program, "uMvp"), 1, false, mvp, 0)
        GLES20.glUniformMatrix4fv(GLES20.glGetUniformLocation(program, "uTex"), 1, false, tex, 0)
        val pos = GLES20.glGetAttribLocation(program, "aPos")
        val uvs = GLES20.glGetAttribLocation(program, "aTex")
        GLES20.glEnableVertexAttribArray(pos)
        GLES20.glVertexAttribPointer(pos, 2, GLES20.GL_FLOAT, false, 0, quad)
        GLES20.glEnableVertexAttribArray(uvs)
        GLES20.glVertexAttribPointer(uvs, 2, GLES20.GL_FLOAT, false, 0, uv)
        GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4)
    }

    private fun filters(target: Int) {
        GLES20.glTexParameteri(target, GLES20.GL_TEXTURE_MIN_FILTER, GLES20.GL_LINEAR)
        GLES20.glTexParameteri(target, GLES20.GL_TEXTURE_MAG_FILTER, GLES20.GL_LINEAR)
        GLES20.glTexParameteri(target, GLES20.GL_TEXTURE_WRAP_S, GLES20.GL_CLAMP_TO_EDGE)
        GLES20.glTexParameteri(target, GLES20.GL_TEXTURE_WRAP_T, GLES20.GL_CLAMP_TO_EDGE)
    }

    private fun program(vertex: String, fragment: String): Int {
        fun shader(type: Int, src: String) = GLES20.glCreateShader(type).also {
            GLES20.glShaderSource(it, src); GLES20.glCompileShader(it)
            val ok = IntArray(1); GLES20.glGetShaderiv(it, GLES20.GL_COMPILE_STATUS, ok, 0)
            check(ok[0] != 0) { GLES20.glGetShaderInfoLog(it) }
        }
        return GLES20.glCreateProgram().also {
            GLES20.glAttachShader(it, shader(GLES20.GL_VERTEX_SHADER, vertex))
            GLES20.glAttachShader(it, shader(GLES20.GL_FRAGMENT_SHADER, fragment))
            GLES20.glLinkProgram(it)
            val ok = IntArray(1); GLES20.glGetProgramiv(it, GLES20.GL_LINK_STATUS, ok, 0)
            check(ok[0] != 0) { GLES20.glGetProgramInfoLog(it) }
        }
    }

    private companion object {
        const val EGL_RECORDABLE_ANDROID = 0x3142
        const val VERTEX = "uniform mat4 uMvp;uniform mat4 uTex;attribute vec4 aPos;attribute vec4 aTex;varying vec2 vTex;" +
            "void main(){gl_Position=uMvp*aPos;vTex=(uTex*aTex).xy;}"
        fun floats(vararg v: Float): FloatBuffer =
            ByteBuffer.allocateDirect(v.size * 4).order(ByteOrder.nativeOrder()).asFloatBuffer().apply { put(v); position(0) }
    }
}
