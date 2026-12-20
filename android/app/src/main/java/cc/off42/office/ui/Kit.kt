package cc.off42.office.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import cc.off42.office.R
import cc.off42.office.ui.theme.LocalKit

/*
 * OFF42 mobile kit (mobile v3, approved 2026-12-09): the only building blocks of the phone screens, the same in all
 * seven apps. Sizes follow scratchpad mob2/gen_core.py: app bar 64; edit mode = accent check at the left + Undo,
 * Redo, More; selection = tinted bar; bottom actions = icon + label, at most five, Delete red and last; formatting
 * = tool strip above the keyboard; every sheet = handle, title + close, content, one primary pill; choices = chips,
 * view modes = segmented control; primary = filled accent pill 52; FAB always extended; text/object context = dark
 * context bar; overflow = light menu card. Colours come from LocalKit (KitTheme gives each app its accent).
 */

// ---------------------------------------------------------------- buttons

/** A 48 icon button (app bars, sheet close). */
@Composable
fun KitIconButton(icon: String, label: String, tag: String, onClick: () -> Unit, enabled: Boolean = true,
                  tint: Color = Color.Unspecified, size: Dp = 48.dp) {
    val kit = LocalKit.current
    IconButton(onClick = onClick, enabled = enabled, modifier = Modifier.size(size).testTag(tag),
        colors = IconButtonDefaults.iconButtonColors(contentColor = if (tint == Color.Unspecified) kit.text else tint,
            disabledContentColor = kit.dim)) {
        Icon(SuiteIcons.named(icon), label, Modifier.size(24.dp))
    }
}

/** The primary action: a capsule in the app's soft container, 48 high (capsules are only for actions and search). */
@Composable
fun KitPrimaryButton(label: String, tag: String, onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true) {
    val kit = LocalKit.current
    Box(modifier.heightIn(min = 48.dp).clip(RoundedCornerShape(24.dp))
        .background(if (enabled) kit.on else kit.surf2)
        .clickable(enabled = enabled, role = Role.Button, onClick = onClick).padding(horizontal = 22.dp).testTag(tag),
        contentAlignment = Alignment.Center) {
        Text(label, color = if (enabled) kit.onText else kit.dim, fontWeight = FontWeight.Medium, fontSize = 15.sp, maxLines = 1)
    }
}

/** Outlined capsule, 48 high. */
@Composable
fun KitSecondaryButton(label: String, tag: String, onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true) {
    val kit = LocalKit.current
    Box(modifier.heightIn(min = 48.dp).clip(RoundedCornerShape(24.dp)).border(1.dp, kit.line2, RoundedCornerShape(24.dp))
        .clickable(enabled = enabled, role = Role.Button, onClick = onClick).padding(horizontal = 22.dp).testTag(tag),
        contentAlignment = Alignment.Center) {
        Text(label, color = if (enabled) kit.text else kit.dim, fontWeight = FontWeight.Medium, fontSize = 15.sp, maxLines = 1)
    }
}

/** The bottom of a step screen: one or two pills across the width. */
@Composable
fun KitFooter(content: @Composable RowScope.() -> Unit) {
    val kit = LocalKit.current
    Column(Modifier.fillMaxWidth().background(kit.bar)) {
        HorizontalDivider(color = kit.line)
        Row(Modifier.fillMaxWidth().navigationBarsPadding().padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 24.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp), content = content)
    }
}

/** The screen's main action: always extended (icon + word), bottom-right. */
@Composable
fun KitFab(icon: String, label: String, tag: String, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val kit = LocalKit.current
    Row(modifier.shadow(6.dp, RoundedCornerShape(16.dp)).clip(RoundedCornerShape(16.dp)).background(kit.fab)
        .clickable(role = Role.Button, onClick = onClick).heightIn(min = 56.dp).padding(start = 18.dp, end = 22.dp).testTag(tag),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Icon(SuiteIcons.named(icon), null, Modifier.size(24.dp), tint = kit.onFab)
        Text(label, color = kit.onFab, fontWeight = FontWeight.Medium, fontSize = 15.sp)
    }
}

// ---------------------------------------------------------------- bars

/**
 * The app bar, 64 high: navigation (back, close or menu), title 18 medium with an optional 12 subtitle, at most three
 * icon buttons and then More. [tint] is the selection bar's accent container.
 */
@Composable
fun KitAppBar(
    title: String,
    subtitle: String? = null,
    navIcon: String? = "back",
    navLabel: String = "",
    navTag: String = "back",
    onNav: () -> Unit = {},
    tint: Boolean = false,
    titleTag: String = "file-title",
    navTint: Color = Color.Unspecified,
    actions: @Composable RowScope.() -> Unit = {},
) {
    val kit = LocalKit.current
    Column(Modifier.fillMaxWidth().background(if (tint) kit.on else kit.bg)) {
        Row(Modifier.fillMaxWidth().height(64.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            if (navIcon != null) KitIconButton(navIcon, navLabel, navTag, onNav, tint = if (navTint != Color.Unspecified) navTint else if (tint) kit.onText else kit.text)
            Column(Modifier.weight(1f).padding(start = if (navIcon != null) 4.dp else 12.dp)) {
                Text(title, fontSize = 18.sp, fontWeight = FontWeight.Medium, color = if (tint) kit.onText else kit.text,
                    maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.testTag(titleTag))
                if (!subtitle.isNullOrEmpty()) Text(subtitle, fontSize = 12.sp, color = kit.sub, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.testTag("$titleTag-sub"))
            }
            actions()
        }
        if (!tint) HorizontalDivider(color = kit.line)
    }
}

/** Edit mode: the accent check "Done" at the left in place of back, then Undo, Redo and More. */
@Composable
fun KitEditBar(
    title: String,
    subtitle: String? = null,
    onDone: () -> Unit,
    onUndo: () -> Unit,
    onRedo: () -> Unit,
    canUndo: Boolean,
    canRedo: Boolean,
    more: @Composable RowScope.() -> Unit = {},
) {
    val kit = LocalKit.current
    KitAppBar(title, subtitle, navIcon = "check", navLabel = stringResource(R.string.done), navTag = "edit-done", onNav = onDone,
        navTint = kit.accentText) {
        KitIconButton("undo", stringResource(R.string.editor_undo), "undo", onUndo, enabled = canUndo)
        KitIconButton("redo", stringResource(R.string.editor_redo), "redo", onRedo, enabled = canRedo)
        more()
    }
}

/** Several items chosen: tinted bar "Selected: N" with close, Select all and More. */
@Composable
fun KitSelectionBar(count: Int, onClose: () -> Unit, onSelectAll: (() -> Unit)?, more: @Composable RowScope.() -> Unit = {}) {
    val kit = LocalKit.current
    KitAppBar(stringResource(R.string.selected_count, count), navIcon = "close", navLabel = stringResource(R.string.close),
        navTag = "selection-close", onNav = onClose, tint = true, titleTag = "selection-count") {
        if (onSelectAll != null) KitIconButton("checkCircle", stringResource(R.string.select_all), "selection-all", onSelectAll, tint = kit.onText)
        more()
    }
}

/** Search: back + a 48 pill field with a match counter; Up/Down for in-document search. */
@Composable
fun KitSearchBar(
    query: String,
    onQuery: (String) -> Unit,
    placeholder: String,
    onBack: () -> Unit,
    count: String? = null,
    onStep: ((Int) -> Unit)? = null,
    fieldTag: String = "search-field",
    countTag: String = "$fieldTag-count",
    nextTag: String = "search-next",
    focus: androidx.compose.ui.focus.FocusRequester? = null,
) {
    val kit = LocalKit.current
    Column(Modifier.fillMaxWidth().background(kit.bg)) {
        Row(Modifier.fillMaxWidth().height(64.dp).padding(start = 4.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            KitIconButton("back", stringResource(R.string.close), "search-close", onBack)
            Row(Modifier.weight(1f).height(48.dp).clip(RoundedCornerShape(24.dp)).background(kit.surf).padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Box(Modifier.weight(1f)) {
                    if (query.isEmpty()) Text(placeholder, color = kit.dim, fontSize = 16.sp, maxLines = 1)
                    BasicTextField(query, onQuery, singleLine = true,
                        textStyle = TextStyle(color = kit.text, fontSize = 16.sp), cursorBrush = SolidColor(kit.accent),
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                        keyboardActions = KeyboardActions(onSearch = { onStep?.invoke(1) }),
                        modifier = Modifier.fillMaxWidth().semantics { contentDescription = placeholder }
                            .then(if (focus != null) Modifier.focusRequester(focus) else Modifier).testTag(fieldTag))
                }
                if (count != null) Text(count, fontSize = 13.sp, color = kit.sub, maxLines = 1, modifier = Modifier.testTag(countTag))
            }
            if (onStep != null) {
                KitIconButton("up", stringResource(R.string.editor_previous), "search-previous", { onStep(-1) }, size = 44.dp)
                KitIconButton("down", stringResource(R.string.editor_next), nextTag, { onStep(1) }, size = 44.dp)
            }
        }
        HorizontalDivider(color = kit.line)
    }
}

/** The tool strip (52 high) of tool groups, as in the web kit; scrolls sideways; "A" and "+" first where they exist. */
@Composable
fun KitToolStrip(modifier: Modifier = Modifier, tag: String = "tool-strip", content: @Composable RowScope.() -> Unit) {
    val kit = LocalKit.current
    Column(modifier.fillMaxWidth().background(kit.bar)) {
        HorizontalDivider(color = kit.line)
        Row(Modifier.fillMaxWidth().height(52.dp).horizontalScroll(rememberScrollState()).padding(horizontal = 8.dp).testTag(tag),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp), content = content)
        HorizontalDivider(color = kit.line)
    }
}

/** A group of related tools: a faint fill and hairline, radius 8 (the web kit's tool group). */
@Composable
fun KitToolGroup(content: @Composable RowScope.() -> Unit) {
    val kit = LocalKit.current
    val shape = RoundedCornerShape(8.dp)
    Row(Modifier.padding(horizontal = 3.dp).clip(shape).background(kit.text.copy(alpha = 0.045f))
        .border(1.dp, kit.text.copy(alpha = 0.08f), shape).padding(horizontal = 3.dp, vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp), content = content)
}

/** A 40×36 tool (radius 6; on = the app's soft container with the icon in the accent); 48 touch height in its group. */
@Composable
fun KitTool(icon: String, label: String, tag: String, active: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    val kit = LocalKit.current
    Box(Modifier.width(40.dp).height(36.dp).clip(RoundedCornerShape(6.dp)).background(if (active) kit.on else Color.Transparent)
        .selectable(selected = active, enabled = enabled, role = Role.Button, onClick = onClick)
        .semantics { contentDescription = label }.testTag(tag), contentAlignment = Alignment.Center) {
        Icon(SuiteIcons.named(icon), null, Modifier.size(20.dp), tint = when {
            !enabled -> kit.dim
            active -> kit.accentText
            else -> kit.text
        })
    }
}

/** A gap between tools outside groups. */
@Composable
fun KitToolDivider() {
    Spacer(Modifier.width(8.dp))
}

/** One item of the bottom action bar. */
data class KitAction(val icon: String, val label: String, val tag: String, val danger: Boolean = false,
                     val active: Boolean = false, val enabled: Boolean = true, val onClick: () -> Unit)

/** How far app messages (snackbars) sit above the bottom of the screen: the height of a bottom action bar showing. */
val LocalSnackbarLift = androidx.compose.runtime.staticCompositionLocalOf<androidx.compose.runtime.MutableState<androidx.compose.ui.unit.Dp>?> { null }

/** The bottom action bar, 80 high: icon 22 over a 12 label, the active item in the accent (no indicator); at most five; Delete red and last. */
@Composable
fun KitActionBar(items: List<KitAction>, modifier: Modifier = Modifier) {
    val kit = LocalKit.current
    // Messages rise above the bar instead of covering its actions (and their taps) while they show.
    val lift = LocalSnackbarLift.current
    val density = androidx.compose.ui.platform.LocalDensity.current
    androidx.compose.runtime.DisposableEffect(lift) { onDispose { lift?.value = 0.dp } }
    Column(modifier.fillMaxWidth().background(kit.bar)
        .then(if (lift == null) Modifier else Modifier.onGloballyPositioned { lift.value = with(density) { it.size.height.toDp() } })) {
        HorizontalDivider(color = kit.line)
        Row(Modifier.fillMaxWidth().navigationBarsPadding().height(80.dp).padding(start = 4.dp, end = 4.dp, top = 8.dp)) {
            items.take(5).forEach { item ->
                val color = when {
                    !item.enabled -> kit.dim
                    item.danger -> kit.danger
                    item.active -> kit.accentText
                    else -> kit.text
                }
                Column(Modifier.weight(1f).clip(RoundedCornerShape(12.dp))
                    .clickable(enabled = item.enabled, role = Role.Button, onClick = item.onClick).testTag(item.tag),
                    horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Box(Modifier.width(56.dp).height(32.dp), contentAlignment = Alignment.Center) {
                        Icon(SuiteIcons.named(item.icon), null, Modifier.size(22.dp), tint = color)
                    }
                    Text(item.label, fontSize = 12.sp, color = color, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        fontWeight = if (item.active) FontWeight.Bold else FontWeight.Medium)
                }
            }
        }
    }
}

// ---------------------------------------------------------------- sheets, menus, overlays

/**
 * A bottom sheet: handle, title 20 semibold + close, content, at most one primary pill at the bottom.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun KitSheet(
    title: String,
    tag: String,
    onDismiss: () -> Unit,
    primary: Pair<String, () -> Unit>? = null,
    primaryEnabled: Boolean = true,
    primaryTag: String = "$tag-primary",
    skipPartiallyExpanded: Boolean = true,
    scroll: Boolean = true,
    content: @Composable ColumnScope.() -> Unit,
) {
    val kit = LocalKit.current
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = skipPartiallyExpanded)
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = state, containerColor = kit.sheet, contentColor = kit.text,
        dragHandle = { Box(Modifier.padding(top = 10.dp, bottom = 6.dp).width(36.dp).height(4.dp).clip(CircleShape).background(kit.handle)) }) {
        Column(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp).testTag(tag)) {
            Row(Modifier.fillMaxWidth().height(48.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(title, Modifier.weight(1f), fontSize = 20.sp, fontWeight = FontWeight.SemiBold, color = kit.text)
                KitIconButton("close", stringResource(R.string.close), "$tag-close", onDismiss, size = 44.dp)
            }
            Column(Modifier.fillMaxWidth().padding(end = 8.dp).weight(1f, fill = false)
                .then(if (scroll) Modifier.verticalScroll(rememberScrollState()) else Modifier),
                verticalArrangement = Arrangement.spacedBy(12.dp), content = content)
            if (primary != null) {
                KitPrimaryButton(primary.first, primaryTag, primary.second, Modifier.fillMaxWidth().padding(end = 8.dp, top = 16.dp),
                    enabled = primaryEnabled)
            }
            Spacer(Modifier.height(16.dp))
        }
    }
}

/** A row of a sheet: icon, title, optional subtitle; destructive in red. */
@Composable
fun KitSheetRow(icon: String, title: String, tag: String, subtitle: String? = null, danger: Boolean = false,
                enabled: Boolean = true, trailing: @Composable (() -> Unit)? = null, onClick: () -> Unit) {
    val kit = LocalKit.current
    val color = if (!enabled) kit.dim else if (danger) kit.danger else kit.text
    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).clip(RoundedCornerShape(12.dp))
        .clickable(enabled = enabled, role = Role.Button, onClick = onClick).testTag(tag),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        Icon(SuiteIcons.named(icon), null, Modifier.size(22.dp), tint = if (danger) color else if (enabled) kit.sub else kit.dim)
        Column(Modifier.weight(1f)) {
            Text(title, fontSize = 15.sp, color = color)
            if (subtitle != null) Text(subtitle, fontSize = 12.sp, color = kit.sub)
        }
        trailing?.invoke()
    }
}

/** Round quick actions at the top of an object sheet (at most four). */
@Composable
fun KitQuickActions(items: List<KitAction>) {
    val kit = LocalKit.current
    Row(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
        items.take(4).forEach { item ->
            Column(Modifier.weight(1f).clip(RoundedCornerShape(12.dp)).clickable(enabled = item.enabled, role = Role.Button, onClick = item.onClick)
                .padding(vertical = 4.dp).testTag(item.tag), horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Box(Modifier.size(52.dp).clip(RoundedCornerShape(12.dp)).background(kit.surf), contentAlignment = Alignment.Center) {
                    Icon(SuiteIcons.named(item.icon), null, Modifier.size(22.dp), tint = if (item.enabled) kit.text else kit.dim)
                }
                Text(item.label, fontSize = 12.sp, color = if (item.enabled) kit.text else kit.dim, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

/** The light menu card from "More": icon + text rows, destructive item red and last. */
@Composable
fun KitMenu(expanded: Boolean, onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val kit = LocalKit.current
    DropdownMenu(expanded, onDismiss, shape = RoundedCornerShape(8.dp), containerColor = kit.sheet,
        modifier = Modifier.widthIn(min = 220.dp), content = content)
}

@Composable
fun KitMenuItem(icon: String?, text: String, tag: String, danger: Boolean = false, enabled: Boolean = true,
                selected: Boolean = false, onClick: () -> Unit) {
    val kit = LocalKit.current
    val color = if (danger) kit.danger else kit.text
    DropdownMenuItem(
        text = { Text(text, fontSize = 15.sp) },
        leadingIcon = icon?.let { { Icon(SuiteIcons.named(if (selected) "check" else it), null, Modifier.size(20.dp)) } },
        onClick = onClick, enabled = enabled,
        colors = MenuDefaults.itemColors(textColor = color, leadingIconColor = if (danger) kit.danger else kit.sub,
            disabledTextColor = kit.dim, disabledLeadingIconColor = kit.dim),
        modifier = Modifier.heightIn(min = 48.dp).semantics { this.selected = selected }.testTag(tag),
    )
}

@Composable
fun KitMenuDivider() = HorizontalDivider(Modifier.padding(vertical = 6.dp), color = LocalKit.current.line)

/** The dark rounded bar of text buttons above selected text or an object. */
@Composable
fun KitContextBar(items: List<Pair<String, () -> Unit>>, modifier: Modifier = Modifier, tags: List<String> = emptyList()) {
    val kit = LocalKit.current
    Row(modifier.shadow(8.dp, RoundedCornerShape(8.dp)).clip(RoundedCornerShape(8.dp)).background(kit.toast)
        .horizontalScroll(rememberScrollState()).height(44.dp).padding(horizontal = 4.dp).testTag("context-bar"),
        verticalAlignment = Alignment.CenterVertically) {
        items.forEachIndexed { i, (label, action) ->
            Box(Modifier.height(44.dp).clickable(role = Role.Button, onClick = action).padding(horizontal = 11.dp)
                .then(tags.getOrNull(i)?.let { Modifier.testTag(it) } ?: Modifier), contentAlignment = Alignment.Center) {
                Text(label, color = kit.toastText, fontSize = 14.sp, maxLines = 1)
            }
        }
    }
}

/** A dark pill over content ("Page 2 of 7"). */
@Composable
fun KitPageHint(text: String, modifier: Modifier = Modifier) {
    val kit = LocalKit.current
    Box(modifier.height(30.dp).clip(RoundedCornerShape(8.dp)).background(kit.toast).padding(horizontal = 12.dp).testTag("page-hint"),
        contentAlignment = Alignment.Center) {
        Text(text, color = kit.toastText, fontSize = 13.sp)
    }
}

/** The toast: dark bar with text and an optional text action ("Undo"). */
@Composable
fun KitToast(text: String, action: Pair<String, () -> Unit>? = null, modifier: Modifier = Modifier) {
    val kit = LocalKit.current
    Row(modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).background(kit.toast).heightIn(min = 48.dp).padding(start = 16.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Text(text, Modifier.weight(1f).padding(vertical = 10.dp), color = kit.toastText, fontSize = 14.sp, fontWeight = FontWeight.Medium)
        if (action != null) Box(Modifier.height(44.dp).clickable(role = Role.Button, onClick = action.second).padding(horizontal = 12.dp),
            contentAlignment = Alignment.Center) {
            Text(action.first, color = if (kit.dark) kit.accent else Color(0xFF8FB4FF), fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
        }
    }
}

/** An inline notice under the app bar: tonal card, text, text-button actions. */
@Composable
fun KitBanner(text: String, actions: List<Pair<String, () -> Unit>> = emptyList(), tag: String = "banner") {
    val kit = LocalKit.current
    Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp).clip(RoundedCornerShape(12.dp)).background(kit.on)
        .padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 6.dp).testTag(tag)) {
        Text(text, color = kit.onText, fontSize = 14.sp, lineHeight = 20.sp)
        if (actions.isNotEmpty()) Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            actions.forEach { (label, action) ->
                Box(Modifier.height(40.dp).clickable(role = Role.Button, onClick = action).padding(horizontal = 12.dp), contentAlignment = Alignment.Center) {
                    Text(label, color = kit.onText, fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
                }
            }
        }
    }
}

// ---------------------------------------------------------------- controls

/** A choice chip: tonal when chosen, outlined otherwise. */
@Composable
fun KitChip(text: String, selected: Boolean, tag: String, trailingIcon: String? = null, onClick: () -> Unit) {
    val kit = LocalKit.current
    Row(Modifier.heightIn(min = 36.dp).clip(RoundedCornerShape(8.dp))
        .then(if (selected) Modifier.background(kit.on) else Modifier.border(1.dp, kit.line2, RoundedCornerShape(8.dp)))
        .selectable(selected = selected, role = Role.Tab, onClick = onClick).padding(horizontal = 12.dp).testTag(tag),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(text, fontSize = 14.sp, color = if (selected) kit.onText else kit.text, fontWeight = FontWeight.Medium)
        if (trailingIcon != null) Icon(SuiteIcons.named(trailingIcon), null, Modifier.size(18.dp), tint = if (selected) kit.onText else kit.sub)
    }
}

/** Chips that wrap (choices of a sheet). */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun <T> KitChoices(items: List<T>, selected: T?, label: @Composable (T) -> String, tag: (T) -> String, onSelect: (T) -> Unit) {
    FlowRow(Modifier.fillMaxWidth().selectableGroup(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        items.forEach { item -> KitChip(label(item), item == selected, tag(item)) { onSelect(item) } }
    }
}

/** A row of filter chips under the home search (scrolls sideways). */
@Composable
fun KitChipRow(content: @Composable RowScope.() -> Unit) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically, content = content)
}

/** A toggle between view modes (Preview/Text): radius 8, the chosen segment in the soft container (radius 6). */
@Composable
fun KitSegmented(options: List<String>, selected: Int, tags: List<String>, onSelect: (Int) -> Unit, modifier: Modifier = Modifier) {
    val kit = LocalKit.current
    Row(modifier.fillMaxWidth().height(44.dp).clip(RoundedCornerShape(8.dp)).background(kit.surf).padding(3.dp).selectableGroup()) {
        options.forEachIndexed { i, label ->
            val on = i == selected
            Box(Modifier.weight(1f).fillMaxWidth().height(38.dp).clip(RoundedCornerShape(6.dp))
                .then(if (on) Modifier.background(kit.on) else Modifier)
                .selectable(selected = on, role = Role.Tab) { onSelect(i) }.testTag(tags[i]), contentAlignment = Alignment.Center) {
                Text(label, fontSize = 14.sp, fontWeight = FontWeight.Medium, color = if (on) kit.onText else kit.sub)
            }
        }
    }
}

/** Sections of a sheet or panel (Text/Paragraph, worksheets): underline tabs, the current one in the accent. */
@Composable
fun KitTabs(options: List<String>, selected: Int, tags: List<String>, onSelect: (Int) -> Unit, modifier: Modifier = Modifier) {
    val kit = LocalKit.current
    Column(modifier.fillMaxWidth()) {
        // Fixed, equal-width tabs (2–3 per bar): a sideways-scrolling row would also take scroll requests meant for
        // the panel around it.
        Row(Modifier.fillMaxWidth().selectableGroup()) {
            options.forEachIndexed { i, label ->
                val on = i == selected
                Box(Modifier.weight(1f).height(44.dp).underline(on, kit.accent).selectable(selected = on, role = Role.Tab) { onSelect(i) }.testTag(tags[i])) {
                    Text(label, fontSize = 14.sp, fontWeight = FontWeight.Medium, color = if (on) kit.accentText else kit.sub,
                        maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.align(Alignment.Center).padding(horizontal = 8.dp))
                }
            }
        }
        HorizontalDivider(color = kit.line)
    }
}

/** The 3 dp accent bar under a selected underline tab, drawn behind the tab so it works inside scrolling rows. */
fun Modifier.underline(on: Boolean, color: Color): Modifier = if (!on) this else drawBehind {
    val h = 3.dp.toPx()
    drawRect(color, topLeft = Offset(0f, size.height - h), size = Size(size.width, h))
}

/** A setting row: title, optional subtitle, a control at the end (a switch by default). */
@Composable
fun KitOption(title: String, subtitle: String? = null, tag: String, control: @Composable () -> Unit) {
    val kit = LocalKit.current
    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).testTag(tag), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Column(Modifier.weight(1f)) {
            Text(title, fontSize = 15.sp, color = kit.text)
            if (subtitle != null) Text(subtitle, fontSize = 12.sp, color = kit.sub)
        }
        control()
    }
}

@Composable
fun KitSwitch(checked: Boolean, tag: String, enabled: Boolean = true, onChange: (Boolean) -> Unit) {
    val kit = LocalKit.current
    Switch(checked, onChange, enabled = enabled, modifier = Modifier.testTag(tag), colors = SwitchDefaults.colors(
        checkedTrackColor = kit.accent, checkedThumbColor = Color.White, uncheckedTrackColor = kit.surf2,
        uncheckedBorderColor = kit.line2, uncheckedThumbColor = kit.sub))
}

/** A labelled slider with its value at the right. */
@Composable
fun KitSlider(name: String, value: String, fraction: Float, tag: String, onChange: (Float) -> Unit,
              range: ClosedFloatingPointRange<Float> = 0f..1f) {
    val kit = LocalKit.current
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth()) {
            Text(name, Modifier.weight(1f), fontSize = 14.sp, color = kit.text)
            Text(value, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = kit.text)
        }
        Slider(fraction, onChange, valueRange = range, modifier = Modifier.testTag(tag), colors = SliderDefaults.colors(
            thumbColor = kit.accent, activeTrackColor = kit.accent, inactiveTrackColor = kit.line2))
    }
}

/** A 52 text field on the surface colour; [suffix] is the extension shown dimmed after the name. */
@Composable
fun KitField(value: String, onValue: (String) -> Unit, tag: String, label: String, suffix: String = "", singleLine: Boolean = true,
             keyboard: KeyboardOptions = KeyboardOptions.Default) {
    val kit = LocalKit.current
    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).clip(RoundedCornerShape(6.dp)).background(kit.surf).padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically) {
        BasicTextField(value, onValue, singleLine = singleLine, keyboardOptions = keyboard,
            textStyle = TextStyle(color = kit.text, fontSize = 16.sp), cursorBrush = SolidColor(kit.accent),
            modifier = Modifier.weight(1f).semantics { contentDescription = label }.testTag(tag))
        if (suffix.isNotEmpty()) Text(suffix, color = kit.sub, fontSize = 16.sp)
    }
}

/** A navigation row on the surface colour: icon, small title, value, chevron (Folder › Documents). */
@Composable
fun KitNavRow(icon: String, title: String, value: String, tag: String, onClick: () -> Unit) {
    val kit = LocalKit.current
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).clip(RoundedCornerShape(12.dp)).background(kit.surf)
        .clickable(role = Role.Button, onClick = onClick).padding(start = 14.dp, end = 8.dp).testTag(tag),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        Icon(SuiteIcons.named(icon), null, Modifier.size(24.dp), tint = kit.accentText)
        Column(Modifier.weight(1f)) {
            Text(title, fontSize = 12.sp, color = kit.sub)
            Text(value, fontSize = 15.sp, color = kit.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Icon(SuiteIcons.named("next"), null, Modifier.size(20.dp), tint = kit.sub)
    }
}

/** A small grey label above a group of controls. */
@Composable
fun KitLabel(text: String) = Text(text, fontSize = 13.sp, color = LocalKit.current.sub)

/** Colour swatches; the chosen one is ringed in the accent. */
@Composable
fun KitSwatches(colors: List<Color>, selected: Int?, tag: (Int) -> String, label: (Int) -> String, onSelect: (Int) -> Unit) {
    val kit = LocalKit.current
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).selectableGroup(), horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically) {
        colors.forEachIndexed { i, color ->
            val on = i == selected
            Box(Modifier.size(44.dp).selectable(selected = on, role = Role.RadioButton) { onSelect(i) }
                .semantics { contentDescription = label(i) }.testTag(tag(i)), contentAlignment = Alignment.Center) {
                Box(Modifier.size(32.dp)
                    .then(if (on) Modifier.border(2.dp, kit.accent, CircleShape).padding(4.dp) else Modifier)
                    .clip(CircleShape).background(color).border(1.dp, Color(0x1F000000), CircleShape))
            }
        }
    }
}

/** The common Save As sheet of every app: file name, Format chips, app options, folder row, Save. */
@Composable
fun <T> KitSaveAsSheet(
    name: String,
    onName: (String) -> Unit,
    extension: String,
    formats: List<T>,
    format: T,
    formatLabel: @Composable (T) -> String,
    formatTag: (T) -> String,
    onFormat: (T) -> Unit,
    folder: String,
    onFolder: () -> Unit,
    onSave: () -> Unit,
    onDismiss: () -> Unit,
    saveEnabled: Boolean = true,
    options: @Composable ColumnScope.() -> Unit = {},
) {
    KitSheet(stringResource(R.string.save_as_dialog).removeSuffix("…"), "save-formats", onDismiss,
        primary = stringResource(R.string.text_save) to onSave, primaryEnabled = saveEnabled) {
        KitField(name, onName, "save-name", stringResource(R.string.file_name), suffix = ".$extension")
        KitLabel(stringResource(R.string.save_format))
        KitChoices(formats, format, formatLabel, formatTag, onFormat)
        options()
        KitNavRow("folder", stringResource(R.string.folder), folder, "save-folder", onFolder)
    }
}

/** Content padding that keeps the last item clear of a FAB. */
val KitFabClearance = PaddingValues(bottom = 96.dp)

/** The surface behind a pill search field etc. */
@Composable
fun KitSurface(modifier: Modifier = Modifier, content: @Composable () -> Unit) =
    Surface(modifier, color = LocalKit.current.bg, contentColor = LocalKit.current.text, content = content)
