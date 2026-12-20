package cc.off42.office.ui

import android.media.PlaybackParams
import android.widget.VideoView
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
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
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import cc.off42.office.MontageOverlay
import cc.off42.office.Off42ViewModel
import cc.off42.office.R
import cc.off42.office.SubtitleExport
import cc.off42.office.TITLE_COLOURS
import cc.off42.office.TitlePosition
import cc.off42.office.TitleSize
import cc.off42.office.VideoClip
import cc.off42.office.VideoOverlayPainter
import cc.off42.office.VideoTitle
import cc.off42.office.ui.theme.LocalKit
import kotlinx.coroutines.delay

private val SPEEDS = listOf(0.5f, 1f, 1.5f, 2f)
private val SHIFTS = listOf(-500L, -100L, 100L, 500L)

/**
 * IMG42's video player and editor (cross-platform system): the picture on black with titles and subtitles drawn over
 * it, the transport under it, and a panel of underline tabs: Trim (start/end of the current clip, split at the
 * playhead), Clips (order, remove, add), Text (titles; subtitles: open, show, shift, edit, save as SRT) and Export
 * (sound, what happens to subtitles; the MP4 is copied without re-encoding unless titles or burned-in subtitles have
 * to be drawn into the picture).
 */
@Composable
fun VideoScreen(viewModel: Off42ViewModel) {
    val kit = LocalKit.current
    val clips = viewModel.video.collectAsState().value ?: return
    val titles by viewModel.videoTitles.collectAsState()
    val subtitles by viewModel.videoSubtitles.collectAsState()
    var current by rememberSaveable { mutableIntStateOf(0) }
    if (current > clips.lastIndex) current = clips.lastIndex
    val clip = clips[current]
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var playing by remember { mutableStateOf(false) }
    var positionUs by remember { mutableLongStateOf(clip.startUs) }
    var speed by rememberSaveable { mutableFloatStateOf(1f) }
    var keepAudio by rememberSaveable { mutableStateOf(true) }
    var subtitleExport by rememberSaveable { mutableStateOf(SubtitleExport.FILE) }
    var progress by remember { mutableStateOf<Float?>(null) }
    var view by remember { mutableStateOf<VideoView?>(null) }
    var player by remember { mutableStateOf<android.media.MediaPlayer?>(null) }
    var ended by remember { mutableStateOf(false) }
    var aspect by remember { mutableFloatStateOf(16f / 9f) }
    val close = { view?.stopPlayback(); viewModel.closeVideo() }
    BackHandler(onBack = close)

    val totalUs = clips.sumOf { it.keptUs }
    // The playhead on the montage's timeline (titles are timed on it).
    val montageUs = clips.take(current).sumOf { it.keptUs } + (positionUs - clip.startUs).coerceIn(0, clip.keptUs)
    val subs = subtitles?.takeIf { s -> clips.any { it.uri == s.source } }
    val reencode = !MontageOverlay(titles, subs.takeIf { subtitleExport == SubtitleExport.BURN }).isEmpty

    fun update(c: VideoClip) = viewModel.setVideoClips(clips.toMutableList().also { it[current] = c })
    fun seek(us: Long) { positionUs = us; view?.seekTo((us / 1000).toInt()) }

    val saveSrtBeside = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/x-subrip")) { uri ->
        if (uri != null) viewModel.saveExportedSubtitles(uri)
    }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("video/mp4")) { uri ->
        if (uri != null) {
            progress = 0f
            viewModel.exportVideo(uri, keepAudio, subtitleExport, { progress = it }) { _, srt ->
                progress = null
                if (srt) saveSrtBeside.launch(saveName(clip.name).substringBeforeLast('.') + ".srt")
            }
        }
    }
    val addClip = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri -> if (uri != null) viewModel.addVideoClip(uri) }
    val openSubs = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri -> if (uri != null) viewModel.openSubtitles(uri, clip.uri) }
    val saveSubs = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/x-subrip")) { uri ->
        if (uri != null) viewModel.saveSubtitles(uri)
    }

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
        KitAppBar(clip.name, stringResource(R.string.video_subtitle, videoTime(totalUs)),
            navLabel = stringResource(R.string.close), navTag = "video-close", onNav = close) {
            KitIconButton("download", stringResource(R.string.video_save), "video-save-top", { export.launch(saveName(clip.name)) },
                enabled = progress == null)
        }
        Box(Modifier.fillMaxWidth().background(Color.Black).heightIn(max = 300.dp), contentAlignment = Alignment.Center) {
            // The picture's own shape, so that titles and subtitles are drawn over the picture as they will be saved.
            Box(Modifier.aspectRatio(aspect, matchHeightConstraintsFirst = aspect < 1f)) {
                key2(current) {
                    AndroidView({ ctx ->
                        VideoView(ctx).apply {
                            setVideoURI(clip.uri)
                            setOnPreparedListener { mp ->
                                player = mp
                                if (mp.videoWidth > 0 && mp.videoHeight > 0) aspect = mp.videoWidth.toFloat() / mp.videoHeight
                                if (playing) runCatching { mp.playbackParams = PlaybackParams().setSpeed(speed) }
                                seekTo((clip.startUs / 1000).toInt())
                                if (playing) start()
                            }
                            setOnCompletionListener { ended = true }
                            view = this
                        }
                    }, Modifier.fillMaxSize().testTag("video-view"))
                }
                val painter = remember { VideoOverlayPainter() }
                val shownTitles = titles.filter { it.shownAt(montageUs) }
                val subtitle = subs?.takeIf { it.shown && it.source == clip.uri }?.textAt(positionUs)
                val described = (shownTitles.map { it.text } + listOfNotNull(subtitle)).joinToString("\n")
                Canvas(Modifier.fillMaxSize().semantics { if (described.isNotEmpty()) contentDescription = described }.testTag("video-overlay")) {
                    drawIntoCanvas { painter.draw(it.nativeCanvas, size.width.toInt(), size.height.toInt(), shownTitles, subtitle) }
                }
            }
        }
        // Transport: time, seek bar over the current clip, -10 s, play/pause, +10 s, speed, subtitles on/off.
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
                Text("${formatNumber(speed)}×", Modifier.clip(RoundedCornerShape(8.dp)).clickable {
                    speed = SPEEDS[(SPEEDS.indexOf(speed) + 1) % SPEEDS.size]
                    // Setting a speed starts a paused player, so it is applied now only while playing (and on play otherwise).
                    if (playing) player?.let { mp -> runCatching { mp.playbackParams = mp.playbackParams.setSpeed(speed) } }
                }.padding(horizontal = 10.dp, vertical = 8.dp).testTag("video-speed"), color = Color(0xFFF2F2F4), fontSize = 14.sp,
                    fontWeight = FontWeight.Medium)
                subs?.let { s ->
                    KitIconButton("comment", stringResource(R.string.video_show_subtitles), "video-subtitles-toggle",
                        { viewModel.setVideoSubtitles(s.copy(shown = !s.shown)) }, tint = if (s.shown) kit.accent else Color(0xFF8A8A90))
                }
            }
        }
        KitTabs(listOf(stringResource(R.string.video_trim), stringResource(R.string.video_clips), stringResource(R.string.video_text),
            stringResource(R.string.video_export)), tab, listOf("video-tab-trim", "video-tab-clips", "video-tab-text", "video-tab-export"), { tab = it })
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
                            textAlign = TextAlign.Center)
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
                2 -> TextPanel(viewModel, titles, montageUs, totalUs, clip, { openSubs.launch(arrayOf("*/*")) },
                    { saveSubs.launch((subtitles?.name ?: clip.name).substringBeforeLast('.') + ".srt") }) { us -> seek(us) }
                else -> {
                    KitOption(stringResource(R.string.video_keep_audio), null, "video-keep-audio") {
                        KitSwitch(keepAudio, "video-keep-audio-switch") { keepAudio = it }
                    }
                    if (subs != null) {
                        KitLabel(stringResource(R.string.video_subtitles))
                        KitChoices(SubtitleExport.entries, subtitleExport, {
                            stringResource(when (it) {
                                SubtitleExport.FILE -> R.string.video_subs_file
                                SubtitleExport.BURN -> R.string.video_subs_burn
                                SubtitleExport.NONE -> R.string.video_subs_none
                            })
                        }, { "video-subs-${it.name.lowercase()}" }) { subtitleExport = it }
                        if (subtitleExport == SubtitleExport.FILE) Text(stringResource(R.string.video_subs_file_note), fontSize = 12.sp, color = kit.sub)
                    }
                    Text(stringResource(R.string.video_export_info, videoTime(totalUs)), fontSize = 14.sp, color = kit.text)
                    Text(stringResource(if (reencode) R.string.video_reencode_note else R.string.video_keyframe_note), fontSize = 12.sp,
                        color = kit.sub, modifier = Modifier.testTag(if (reencode) "video-reencode-note" else "video-copy-note"))
                    progress?.let {
                        LinearProgressIndicator({ it }, Modifier.fillMaxWidth().testTag("video-progress"), color = kit.accent)
                        KitSecondaryButton(stringResource(R.string.cancel), "video-cancel", { viewModel.cancelVideoExport() }, Modifier.fillMaxWidth())
                    }
                    Spacer(Modifier.height(4.dp))
                    KitPrimaryButton(stringResource(R.string.video_save), "video-save", { export.launch(saveName(clip.name)) },
                        Modifier.fillMaxWidth(), enabled = progress == null)
                }
            }
        }
    }
}

/** The Text tab: titles over the montage, or the subtitles of the current video. */
@Composable
private fun ColumnScope.TextPanel(viewModel: Off42ViewModel, titles: List<VideoTitle>, montageUs: Long, totalUs: Long, clip: VideoClip,
                                  openSubtitles: () -> Unit, saveSubtitles: () -> Unit, seek: (Long) -> Unit) {
    val kit = LocalKit.current
    var mode by rememberSaveable { mutableIntStateOf(0) }
    var selected by rememberSaveable { mutableLongStateOf(-1L) }
    KitSegmented(listOf(stringResource(R.string.video_titles), stringResource(R.string.video_subtitles)), mode,
        listOf("video-text-titles", "video-text-subtitles"), { mode = it })
    if (mode == 0) {
        fun change(t: VideoTitle) = viewModel.setVideoTitles(titles.map { if (it.id == t.id) t else it })
        Text(stringResource(R.string.video_titles_note), fontSize = 12.sp, color = kit.sub)
        val defaultText = stringResource(R.string.video_title_default)
        titles.forEachIndexed { i, t ->
            val on = t.id == selected
            Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(if (on) kit.on else kit.surf)
                .clickable { selected = if (on) -1 else t.id }.padding(start = 12.dp).heightIn(min = 56.dp).testTag("video-title-$i"),
                verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(t.text, fontSize = 15.sp, color = if (on) kit.onText else kit.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text("${videoTime(t.startUs, true)}–${videoTime(t.endUs, true)}", fontSize = 12.sp, color = if (on) kit.onText else kit.sub,
                        fontFamily = FontFamily.Monospace)
                }
                KitIconButton("trash", stringResource(R.string.video_remove_title), "video-title-remove-$i", {
                    viewModel.setVideoTitles(titles.filter { it.id != t.id }); if (on) selected = -1
                }, tint = kit.danger)
            }
            if (on) Column(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                KitField(t.text, { change(t.copy(text = it)) }, "video-title-text", stringResource(R.string.video_title_text), singleLine = false)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    KitChip(stringResource(R.string.video_set_start), false, "video-title-start") {
                        change(t.copy(startUs = montageUs.coerceAtMost(t.endUs - 100_000).coerceAtLeast(0)))
                    }
                    KitChip(stringResource(R.string.video_set_end), false, "video-title-end") {
                        change(t.copy(endUs = montageUs.coerceAtLeast(t.startUs + 100_000).coerceAtMost(totalUs)))
                    }
                }
                KitLabel(stringResource(R.string.video_position))
                KitChoices(TitlePosition.entries, t.position, {
                    stringResource(when (it) { TitlePosition.TOP -> R.string.video_pos_top; TitlePosition.MIDDLE -> R.string.video_pos_middle
                        TitlePosition.BOTTOM -> R.string.video_pos_bottom })
                }, { "video-title-pos-${it.name.lowercase()}" }) { change(t.copy(position = it)) }
                KitLabel(stringResource(R.string.video_size))
                KitChoices(TitleSize.entries, t.size, {
                    stringResource(when (it) { TitleSize.SMALL -> R.string.video_size_small; TitleSize.MEDIUM -> R.string.video_size_medium
                        TitleSize.LARGE -> R.string.video_size_large })
                }, { "video-title-size-${it.name.lowercase()}" }) { change(t.copy(size = it)) }
                KitLabel(stringResource(R.string.video_colour))
                val names = listOf(R.string.video_colour_white, R.string.video_colour_black, R.string.video_colour_yellow,
                    R.string.video_colour_violet, R.string.video_colour_red, R.string.video_colour_blue).map { stringResource(it) }
                KitSwatches(TITLE_COLOURS.map { Color(it) }, t.colour, { "video-title-colour-$it" }, { names[it] }) { change(t.copy(colour = it)) }
            }
        }
        KitSecondaryButton(stringResource(R.string.video_add_title), "video-add-title", {
            val start = montageUs.coerceIn(0, (totalUs - 100_000).coerceAtLeast(0))
            val t = VideoTitle(System.nanoTime(), defaultText, start, (start + 3_000_000).coerceAtMost(totalUs))
            viewModel.setVideoTitles(titles + t)
            selected = t.id
        })
        return
    }
    val subs = viewModel.videoSubtitles.collectAsState().value
    if (subs == null) {
        Text(stringResource(R.string.video_subtitles_note), fontSize = 12.sp, color = kit.sub)
        KitSecondaryButton(stringResource(R.string.video_open_subtitles), "video-open-subtitles", openSubtitles)
        return
    }
    var editing by remember(subs.name) { mutableIntStateOf(-1) }
    Column {
        Text(subs.name, fontSize = 15.sp, color = kit.text, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.testTag("video-subtitles-name"))
        Text(stringResource(R.string.video_subtitle_lines, subs.cues.size), fontSize = 12.sp, color = kit.sub)
    }
    KitOption(stringResource(R.string.video_show_subtitles), null, "video-subtitles-shown") {
        KitSwitch(subs.shown, "video-subtitles-shown-switch") { viewModel.setVideoSubtitles(subs.copy(shown = it)) }
    }
    Text(stringResource(R.string.video_subtitle_shift, signed(subs.offsetMs)), fontSize = 14.sp, color = kit.text,
        modifier = Modifier.testTag("video-subtitle-shift"))
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        SHIFTS.forEach { step ->
            KitChip(signed(step), false, "video-shift-$step") { viewModel.setVideoSubtitles(subs.copy(offsetMs = subs.offsetMs + step)) }
        }
    }
    // The cues, the one being edited opened in a field; a tap also moves the playhead to it in a clip of this video.
    LazyColumn(Modifier.fillMaxWidth().heightIn(max = 360.dp).testTag("video-cues")) {
        itemsIndexed(subs.cues) { i, cue ->
            val on = i == editing
            Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).background(if (on) kit.on else Color.Transparent)
                .clickable {
                    editing = if (on) -1 else i
                    val at = (cue.startMs + subs.offsetMs) * 1000
                    if (subs.source == clip.uri && at in 0..clip.durationUs) seek(at)
                }.padding(horizontal = 8.dp, vertical = 6.dp).testTag("video-cue-$i")) {
                Text(videoTime((cue.startMs + subs.offsetMs).coerceAtLeast(0) * 1000, true), fontSize = 12.sp,
                    color = if (on) kit.onText else kit.sub, fontFamily = FontFamily.Monospace)
                if (on) KitField(cue.text, { text ->
                    viewModel.setVideoSubtitles(subs.copy(cues = subs.cues.toMutableList().also { it[i] = cue.copy(text = text) }))
                }, "video-cue-text", stringResource(R.string.video_cue_text), singleLine = false)
                else Text(cue.text, fontSize = 14.sp, color = kit.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
    }
    KitSecondaryButton(stringResource(R.string.video_save_subtitles), "video-save-subtitles", saveSubtitles, Modifier.fillMaxWidth())
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        KitSecondaryButton(stringResource(R.string.video_open_subtitles), "video-open-subtitles", openSubtitles, Modifier.weight(1f))
        KitSecondaryButton(stringResource(R.string.video_remove_subtitles), "video-remove-subtitles", { viewModel.setVideoSubtitles(null) },
            Modifier.weight(1f))
    }
}

@Composable
private fun key2(k: Any, content: @Composable () -> Unit) = androidx.compose.runtime.key(k) { content() }

private fun saveName(name: String) = name.substringBeforeLast('.') + "-edit.mp4"

private fun formatNumber(s: Float): String = java.text.NumberFormat.getInstance().apply { maximumFractionDigits = 1 }.format(s)

/** "+0.5" / "−1.2" / "0" seconds from milliseconds, in the user's number format. */
private fun signed(ms: Long): String {
    val n = java.text.NumberFormat.getInstance().apply { minimumFractionDigits = 1; maximumFractionDigits = 1 }.format(kotlin.math.abs(ms) / 1000.0)
    return when { ms > 0 -> "+$n"; ms < 0 -> "−$n"; else -> n }
}

private fun videoTime(us: Long, tenths: Boolean = false) = cc.off42.office.videoTime(us, tenths)
