package cc.off42.office.ui

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import cc.off42.office.Section
import java.util.UUID

// ============================================================================
// 1. EML42 (Android Mail)
// ============================================================================

private data class AndroidMailItem(val id: String, val from: String, val subject: String, val body: String)

@Composable
fun MailScreen() {
    val items = remember {
        mutableStateListOf(
            AndroidMailItem(
                "welcome",
                "team@off42.cc",
                "Добро пожаловать в EML42",
                "Локальная почта OFF42: создавайте, читайте и ищите письма .eml без обязательной регистрации."
            )
        )
    }
    var to by remember { mutableStateOf("") }
    var subject by remember { mutableStateOf("") }
    var body by remember { mutableStateOf("") }
    var composing by remember { mutableStateOf(false) }

    Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        ProductHeading(Section.MAIL)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { composing = !composing }) {
                Text(if (composing) "К списку" else "Написать письмо")
            }
        }
        if (composing) {
            OutlinedTextField(value = to, onValueChange = { to = it }, label = { Text("Кому") }, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(value = subject, onValueChange = { subject = it }, label = { Text("Тема") }, modifier = Modifier.fillMaxWidth())
            OutlinedTextField(value = body, onValueChange = { body = it }, label = { Text("Текст письма") }, modifier = Modifier.fillMaxWidth().height(160.dp))
            Button(onClick = {
                items.add(0, AndroidMailItem(UUID.randomUUID().toString(), to.ifBlank { "recipient@off42.cc" }, subject.ifBlank { "Новое письмо" }, body))
                to = ""; subject = ""; body = ""; composing = false
            }) { Text("Сохранить в черновики") }
        } else {
            LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                items(items, key = { it.id }) { m ->
                    Card(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(m.subject, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                            Text(m.from, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Text(m.body, style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                }
            }
        }
    }
}

// ============================================================================
// 2. COM42 (Android Voice & Video Calls on com.off42.cc)
// ============================================================================

@Composable
fun ComScreen() {
    val context = LocalContext.current
    var joinInput by remember { mutableStateOf("") }
    val recent = remember { mutableStateListOf<Pair<String, Boolean>>() }

    fun launchRoom(slug: String, audioOnly: Boolean) {
        val clean = slug.lowercase().replace(Regex("[^a-z0-9_-]"), "").ifBlank {
            "call-" + UUID.randomUUID().toString().take(6)
        }
        recent.removeAll { it.first == clean }
        recent.add(0, clean to audioOnly)
        val url = "https://com.off42.cc/join/$clean" + if (audioOnly) "?audioOnly=1" else ""
        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }
    }

    Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        ProductHeading(Section.COM)
        Text("Голосовые («Звуковая нить») и видеозвонки Cinema-First на com.off42.cc без регистрации.", style = MaterialTheme.typography.bodyMedium)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { launchRoom("", true) }) { Text("Голосовой звонок") }
            FilledTonalButton(onClick = { launchRoom("", false) }) { Text("Видеозвонок") }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(
                value = joinInput,
                onValueChange = { joinInput = it },
                label = { Text("Ссылка или код комнаты") },
                modifier = Modifier.weight(1f),
                singleLine = true,
            )
            OutlinedButton(onClick = {
                val raw = joinInput.trim()
                val slug = raw.substringAfter("/join/", raw.removePrefix("com42://join/")).substringBefore('?')
                if (slug.isNotBlank()) {
                    launchRoom(slug, raw.contains("audioOnly=1"))
                    joinInput = ""
                }
            }) { Text("Войти") }
        }
        HorizontalDivider()
        LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            items(recent) { (slug, audio) ->
                Card(Modifier.fillMaxWidth()) {
                    Row(Modifier.fillMaxWidth().padding(14.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                        Column {
                            Text(if (audio) "Голос · $slug" else "Видео · $slug", fontWeight = FontWeight.SemiBold)
                            Text("https://com.off42.cc/join/$slug", style = MaterialTheme.typography.bodySmall)
                        }
                        OutlinedButton(onClick = { launchRoom(slug, audio) }) { Text("Открыть") }
                    }
                }
            }
        }
    }
}

// ============================================================================
// 3. CAL42 (Android Calendar + COM42 Call Links)
// ============================================================================

private data class AndroidCalEvent(val id: String, val title: String, val whenText: String, val callUrl: String)

@Composable
fun CalendarScreen() {
    val context = LocalContext.current
    val events = remember {
        mutableStateListOf(
            AndroidCalEvent("ev-1", "Планёрка OFF42", "Сегодня, 10:00", "https://com.off42.cc/join/team-sync")
        )
    }
    var title by remember { mutableStateOf("") }
    var whenText by remember { mutableStateOf("Завтра, 11:00") }

    Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        ProductHeading(Section.CALENDAR)
        OutlinedTextField(value = title, onValueChange = { title = it }, label = { Text("Название события") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
        OutlinedTextField(value = whenText, onValueChange = { whenText = it }, label = { Text("Дата и время") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
        Button(onClick = {
            if (title.isNotBlank()) {
                val slug = "cal-" + UUID.randomUUID().toString().take(6)
                events.add(0, AndroidCalEvent(UUID.randomUUID().toString(), title.trim(), whenText.trim(), "https://com.off42.cc/join/$slug"))
                title = ""
            }
        }) { Text("Добавить со ссылкой COM42") }
        HorizontalDivider()
        LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            items(events, key = { it.id }) { ev ->
                Card(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(ev.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                        Text(ev.whenText, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        if (ev.callUrl.isNotBlank()) {
                            OutlinedButton(onClick = {
                                runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(ev.callUrl))) }
                            }) { Text("Открыть звонок COM42") }
                        }
                    }
                }
            }
        }
    }
}

// ============================================================================
// 4. NOT42 (Android Markdown Notes)
// ============================================================================

private data class AndroidNote(val id: String, val text: String)

@Composable
fun NotesScreen() {
    val notes = remember {
        mutableStateListOf(
            AndroidNote("n1", "# Добро пожаловать в NOT42\n\n#off42 #заметки\n- [x] Локальные заметки в Markdown\n- [ ] Добавить свои задачи")
        )
    }
    var selectedId by remember { mutableStateOf(notes.first().id) }
    val activeIdx = notes.indexOfFirst { it.id == selectedId }.takeIf { it >= 0 } ?: 0

    Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        ProductHeading(Section.NOTES)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = {
                val id = UUID.randomUUID().toString()
                notes.add(0, AndroidNote(id, "# Новая заметка\n\n- [ ] "))
                selectedId = id
            }) { Text("Новая заметка") }
            Text("${notes.size} зам.", modifier = Modifier.padding(top = 12.dp), style = MaterialTheme.typography.bodySmall)
        }
        OutlinedTextField(
            value = notes[activeIdx].text,
            onValueChange = { updated -> notes[activeIdx] = notes[activeIdx].copy(text = updated) },
            label = { Text("Markdown (#теги, [[ссылки]], - [ ] задачи)") },
            modifier = Modifier.fillMaxWidth().weight(1f),
        )
        Spacer(Modifier.height(4.dp))
    }
}
