package cc.off42.office.ui

import android.media.PlaybackParams
import android.widget.VideoView
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.RangeSlider
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import cc.off42.office.Off42ViewModel
import cc.off42.office.R
import cc.off42.office.VideoClip
import cc.off42.office.ui.theme.LocalKit
import kotlinx.coroutines.delay

private val SPEEDS = listOf(0.5f, 1f, 1.5f, 2f)

/**
 * IMG42's video player and editor (cross-platform system): the picture on black, the transport under it, and a panel of
 * underline tabs: Trim (start/end of the current clip, split at the playhead), Clips (order, remove, add) and Export
 * (sound on/off, MP4 written without re-encoding, so it starts at a key frame).
 */
@Composable
fun VideoScreen(viewModel: Off42ViewModel) {
    val kit = LocalKit.current
    val clips = viewModel.video.collectAsState().value ?: return
    var current by rememberSaveable { mutableIntStateOf(0) }
    if (current > clips.lastIndex) current = clips.lastIndex
    val clip = clips[current]
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var playing by remember { mutableStateOf(false) }
    var positionUs by remember { mutableLongStateOf(clip.startUs) }
    var speed by rememberSaveable { mutableFloatStateOf(1f) }
    var keepAudio by rememberSaveable { mutableStateOf(true) }
    var progress by remember { mutableStateOf<Float?>(null) }
    var view by remember { mutableStateOf<VideoView?>(null) }
    var player by remember { mutableStateOf<android.media.MediaPlayer?>(null) }
    var ended by remember { mutableStateOf(false) }
    val close = { view?.stopPlayback(); viewModel.closeVideo() }
    BackHandler(onBack = close)

    fun update(c: VideoClip) = viewModel.setVideoClips(clips.toMutableList().also { it[current] = c })
    fun seek(us: Long) { positionUs = us; view?.seekTo((us / 1000).toInt()) }

    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("video/mp4")) { uri ->
        if (uri != null) { progress = 0f; viewModel.exportVideo(uri, keepAudio, { progress = it }) { progress = null } }
    }
    val addClip = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri -> if (uri != null) viewModel.addVideoClip(uri) }

    // The playhead follows the player; at the clip's end it goes on with the next clip (the montage as it will be saved).
    LaunchedEffect(view, current, playing) {
        val v = view ?: return@LaunchedEffect
        while (playing) {
            positionUs = v.currentPosition * 1000L
            if (positionUs >= clip.endUs || ended) {
                ended = false
                if (current < clips.lastIndex) { current += 1; return@LaunchedEffect }
                v.pause(); playing = false; seek(clip.startUs)
            }
            delay(50)
        }
    }

    Column(Modifier.fillMaxSize().background(kit.bg).testTag("video-screen")) {
        KitAppBar(clip.name, stringResource(R.string.video_subtitle, videoTime(clips.sumOf { it.keptUs })),
            navLabel = stringResource(R.string.close), navTag = "video-close", onNav = close) {
            KitIconButton("download", stringResource(R.string.video_save), "video-save-top", { export.launch(saveName(clip.name)) },
                enabled = progress == null)
        }
        Box(Modifier.fillMaxWidth().background(Color.Black).heightIn(max = 300.dp), contentAlignment = Alignment.Center) {
            key2(current) {
                AndroidView({ ctx ->
                    VideoView(ctx).apply {
                        setVideoURI(clip.uri)
                        setOnPreparedListener { mp ->
                            player = mp
                            if (playing) runCatching { mp.playbackParams = PlaybackParams().setSpeed(speed) }
                            seekTo((clip.startUs / 1000).toInt())
                            if (playing) start()
                        }
                        setOnCompletionListener { ended = true }
                        view = this
                    }
                }, Modifier.fillMaxWidth().aspectRatio(16f / 9f).testTag("video-view"))
            }
        }
        // Transport: time, seek bar over the current clip, -10 s, play/pause, +10 s, speed.
        Column(Modifier.fillMaxWidth().background(Color(0xFF121214)).padding(horizontal = 16.dp, vertical = 8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(videoTime(positionUs), fontSize = 12.sp, color = Color(0xFFF2F2F4), fontFamily = FontFamily.Monospace,
                    modifier = Modifier.testTag("video-position"))
                Slider(positionUs.toFloat(), { seek(it.toLong()) }, Modifier.weight(1f).padding(horizontal = 8.dp).testTag("video-seek"),
                    valueRange = 0f..clip.durationUs.toFloat().coerceAtLeast(1f),
                    colors = SliderDefaults.colors(thumbColor = Color.White, activeTrackColor = kit.accent, inactiveTrackColor = Color(0xFF3A3A3D)))
                Text(videoTime(clip.durationUs), fontSize = 12.sp, color = Color(0xFFF2F2F4), fontFamily = FontFamily.Monospace)
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly, verticalAlignment = Alignment.CenterVertically) {
                KitIconButton("undo", stringResource(R.string.video_back10), "video-back", { seek((positionUs - 10_000_000).coerceAtLeast(0)) },
                    tint = Color(0xFFD8D8DC))
                val label = stringResource(if (playing) R.string.video_pause else R.string.video_play)
                Box(Modifier.size(56.dp).clip(RoundedCornerShape(28.dp)).background(Color.White)
                    .clickable {
                        val v = view ?: return@clickable
                        if (playing) { v.pause(); playing = false }
                        else {
                            if (positionUs < clip.startUs || positionUs >= clip.endUs) seek(clip.startUs)
                            v.start(); playing = true
                            player?.let { mp -> runCatching { mp.playbackParams = mp.playbackParams.setSpeed(speed) } }
                        }
                    }.semantics { contentDescription = label }.testTag("video-play"), contentAlignment = Alignment.Center) {
                    if (playing) Row(horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                        repeat(2) { Box(Modifier.width(5.dp).height(18.dp).clip(RoundedCornerShape(1.dp)).background(Color(0xFF121214))) }
                    } else Icon(SuiteIcons.named("play"), null, Modifier.size(28.dp), tint = Color(0xFF121214))
                }
                KitIconButton("redo", stringResource(R.string.video_forward10), "video-forward",
                    { seek((positionUs + 10_000_000).coerceAtMost(clip.durationUs)) }, tint = Color(0xFFD8D8DC))
                Text("${formatSpeed(speed)}×", Modifier.clip(RoundedCornerShape(8.dp)).clickable {
                    speed = SPEEDS[(SPEEDS.indexOf(speed) + 1) % SPEEDS.size]
                    // Setting a speed starts a paused player, so it is applied now only while playing (and on play otherwise).
                    if (playing) player?.let { mp -> runCatching { mp.playbackParams = mp.playbackParams.setSpeed(speed) } }
                }.padding(horizontal = 10.dp, vertical = 8.dp).testTag("video-speed"), color = Color(0xFFF2F2F4), fontSize = 14.sp,
                    fontWeight = FontWeight.Medium)
            }
        }
        KitTabs(listOf(stringResource(R.string.video_trim), stringResource(R.string.video_clips), stringResource(R.string.video_export)), tab,
            listOf("video-tab-trim", "video-tab-clips", "video-tab-export"), { tab = it })
        Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)) {
            when (tab) {
                0 -> {
                    RangeSlider(clip.startUs.toFloat()..clip.endUs.toFloat(), { r ->
                        update(clip.copy(startUs = r.start.toLong(), endUs = r.endInclusive.toLong().coerceAtLeast(r.start.toLong() + 100_000)))
                    }, Modifier.fillMaxWidth().testTag("video-range"), valueRange = 0f..clip.durationUs.toFloat(),
                        colors = SliderDefaults.colors(thumbColor = kit.accent, activeTrackColor = kit.accent, inactiveTrackColor = kit.line2))
                    Row(Modifier.fillMaxWidth()) {
                        Text(videoTime(clip.startUs, true), Modifier.testTag("video-start"), fontSize = 13.sp, color = kit.sub, fontFamily = FontFamily.Monospace)
                        Text(stringResource(R.string.video_fragment, videoTime(clip.keptUs)), Modifier.weight(1f), fontSize = 13.sp, color = kit.text,
                            textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                        Text(videoTime(clip.endUs, true), Modifier.testTag("video-end"), fontSize = 13.sp, color = kit.sub, fontFamily = FontFamily.Monospace)
                    }
                    KitChipRow {
                        KitChip(stringResource(R.string.video_set_start), false, "video-set-start") {
                            update(clip.copy(startUs = positionUs.coerceAtMost(clip.endUs - 100_000).coerceAtLeast(0)))
                        }
                        KitChip(stringResource(R.string.video_set_end), false, "video-set-end") {
                            update(clip.copy(endUs = positionUs.coerceAtLeast(clip.startUs + 100_000).coerceAtMost(clip.durationUs)))
                        }
                        KitChip(stringResource(R.string.video_split), false, "video-split") {
                            if (positionUs > clip.startUs + 100_000 && positionUs < clip.endUs - 100_000) {
                                viewModel.setVideoClips(clips.toMutableList().apply {
                                    set(current, clip.copy(endUs = positionUs)); add(current + 1, clip.copy(startUs = positionUs))
                                })
                            }
                        }
                    }
                }
                1 -> {
                    clips.forEachIndexed { i, c ->
                        Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(if (i == current) kit.on else Color.Transparent)
                            .clickable { current = i; seek(c.startUs) }.padding(start = 12.dp).heightIn(min = 56.dp).testTag("video-clip-$i"),
                            verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(c.name, fontSize = 15.sp, color = if (i == current) kit.onText else kit.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text("${videoTime(c.startUs)}–${videoTime(c.endUs)} · ${videoTime(c.keptUs)}", fontSize = 12.sp, color = kit.sub)
                            }
                            KitIconButton("up", stringResource(R.string.move_left), "video-clip-up-$i", {
                                viewModel.setVideoClips(clips.toMutableList().apply { add(i - 1, removeAt(i)) }); current = i - 1
                            }, enabled = i > 0)
                            KitIconButton("down", stringResource(R.string.move_right), "video-clip-down-$i", {
                                viewModel.setVideoClips(clips.toMutableList().apply { add(i + 1, removeAt(i)) }); current = i + 1
                            }, enabled = i < clips.lastIndex)
                            KitIconButton("trash", stringResource(R.string.video_remove_clip), "video-clip-remove-$i", {
                                viewModel.setVideoClips(clips.toMutableList().apply { removeAt(i) }); current = 0
                            }, enabled = clips.size > 1, tint = kit.danger)
                        }
                    }
                    KitSecondaryButton(stringResource(R.string.video_add_clip), "video-add-clip", { addClip.launch(arrayOf("video/*")) })
                    Text(stringResource(R.string.video_join_note), fontSize = 12.sp, color = kit.sub)
                }
                else -> {
                    KitOption(stringResource(R.string.video_keep_audio), null, "video-keep-audio") {
                        KitSwitch(keepAudio, "video-keep-audio-switch") { keepAudio = it }
                    }
                    Text(stringResource(R.string.video_export_info, videoTime(clips.sumOf { it.keptUs })), fontSize = 14.sp, color = kit.text)
                    Text(stringResource(R.string.video_keyframe_note), fontSize = 12.sp, color = kit.sub)
                    progress?.let { LinearProgressIndicator({ it }, Modifier.fillMaxWidth().testTag("video-progress"), color = kit.accent) }
                    Spacer(Modifier.height(4.dp))
                    KitPrimaryButton(stringResource(R.string.video_save), "video-save", { export.launch(saveName(clip.name)) },
                        Modifier.fillMaxWidth(), enabled = progress == null)
                }
            }
        }
    }
}

@Composable
private fun key2(k: Any, content: @Composable () -> Unit) = androidx.compose.runtime.key(k) { content() }

private fun saveName(name: String) = name.substringBeforeLast('.') + "-edit.mp4"

private fun formatSpeed(s: Float): String = java.text.NumberFormat.getInstance().apply { maximumFractionDigits = 1 }.format(s)

private fun videoTime(us: Long, tenths: Boolean = false) = cc.off42.office.videoTime(us, tenths)
