package app.syzygy

import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringArrayResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.syzygy.engine.BodyKind
import app.syzygy.engine.Designation
import app.syzygy.engine.Highlight
import app.syzygy.engine.Hit
import app.syzygy.engine.SkyObject
import app.syzygy.engine.VisibleObject

const val MAX_SEARCH_CHARS = 64

@StringRes
fun heightText(altitudeDeg: Double): Int =
    when {
        altitudeDeg < 20 -> R.string.height_low
        altitudeDeg < 50 -> R.string.height_middle
        altitudeDeg < 75 -> R.string.height_high
        else -> R.string.height_overhead
    }

@Composable
fun SearchPanel(
    text: String,
    hits: List<Hit>?,
    highlights: List<Highlight>,
    whatsUp: List<VisibleObject>?,
    onText: (String) -> Unit,
    onPick: (id: UInt) -> Unit,
    onPickHighlight: (id: UInt, unixMs: Long) -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
    openKeyboard: Boolean = true,
) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(focus) { if (openKeyboard) focus.requestFocus() }
    Column(modifier) {
        SearchField(text, onText, R.string.search_the_sky, onClose, Modifier.focusRequester(focus))
        val nothing =
            when {
                text.isEmpty() && whatsUp?.isEmpty() == true -> R.string.whats_up_none
                text.isNotEmpty() && hits?.isEmpty() == true -> R.string.search_none
                else -> null
            }
        if (nothing != null) Notice(nothing)
        if (text.isEmpty()) {
            for (highlight in highlights) HighlightRow(highlight, onPickHighlight)
            if (!whatsUp.isNullOrEmpty()) SectionTitle(R.string.whats_up)
            for (seen in whatsUp.orEmpty()) {
                val direction = stringArrayResource(R.array.compass_points)[compassPoint(seen.azimuthDeg)]
                PanelRow(
                    title = objectTitle(LocalResources.current, seen.`object`),
                    details =
                        stringResource(
                            R.string.joined_texts,
                            stringResource(kindName(seen.`object`)),
                            stringResource(heightText(seen.altitudeDeg), direction),
                        ),
                    onClick = { onPick(seen.id) },
                )
            }
        }
        for (hit in if (text.isEmpty()) emptyList() else hits.orEmpty()) {
            val sky = hit.`object`
            val satellite = sky as? SkyObject.Satellite
            val kind = stringResource(kindName(sky))
            PanelRow(
                title = objectTitle(LocalResources.current, sky),
                details =
                    hit.up?.let { up ->
                        stringResource(
                            R.string.joined_texts,
                            satellite?.let { stringResource(R.string.joined_texts, kind, it.number.toString()) } ?: kind,
                            stringResource(if (up) R.string.search_up else R.string.search_down),
                        )
                    } ?: stringResource(if (satellite != null) R.string.satellite_days else R.string.asteroid_years),
                onClick = if (hit.up == null) null else ({ onPick(hit.id) }),
            )
        }
    }
}

@Composable
fun SearchField(
    text: String,
    onText: (String) -> Unit,
    @StringRes hint: Int,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val fill = MaterialTheme.colorScheme.secondaryContainer
    Row(
        modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        TextField(
            value = text,
            onValueChange = { onText(it.take(MAX_SEARCH_CHARS)) },
            modifier = modifier.weight(1f),
            placeholder = { Text(stringResource(hint), maxLines = 1, overflow = TextOverflow.Ellipsis) },
            leadingIcon = { Icon(painterResource(R.drawable.ic_search), null, Modifier.size(22.dp)) },
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Done),
            singleLine = true,
            shape = CircleShape,
            colors =
                TextFieldDefaults.colors(
                    focusedContainerColor = fill,
                    unfocusedContainerColor = fill,
                    focusedIndicatorColor = Color.Transparent,
                    unfocusedIndicatorColor = Color.Transparent,
                ),
        )
        CloseButton(onClose)
    }
}

@Composable
fun PanelRow(
    title: String,
    details: String,
    onClick: (() -> Unit)?,
    modifier: Modifier = Modifier,
    inset: Dp = 0.dp,
    between: @Composable () -> Unit = {},
) {
    val action = if (onClick == null) Modifier.semantics(mergeDescendants = true) {} else Modifier.clickable(onClick = onClick)
    Column(
        modifier =
            modifier
                .fillMaxWidth()
                .heightIn(min = 56.dp)
                .then(action)
                .padding(vertical = 8.dp, horizontal = inset),
        verticalArrangement = Arrangement.Center,
    ) {
        Text(title, style = MaterialTheme.typography.titleMedium)
        between()
        Text(text = details, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
    }
}

private val previewWhatsUp =
    listOf(
        VisibleObject(8u, SkyObject.Body(BodyKind.MOON), 82.0, 170.0),
        VisibleObject(4u, SkyObject.Body(BodyKind.JUPITER), 60.0, 225.0),
        VisibleObject(9u, SkyObject.Star("Sirius", Designation.Hipparcos(32349u)), 17.0, 150.0),
    )

@Composable
private fun PanelPreview(
    text: String,
    hits: List<Hit>? = null,
    highlights: List<Highlight> = emptyList(),
    whatsUp: List<VisibleObject>? = null,
    night: Boolean = false,
) {
    SyzygyTheme(night) { Surface { SearchPanel(text, hits, highlights, whatsUp, {}, {}, { _, _ -> }, {}) } }
}

@Preview
@Preview(fontScale = 2f)
@Preview(locale = "ar")
@Composable
private fun ResultsPreview() {
    PanelPreview(
        "ma",
        listOf(
            Hit(3u, SkyObject.Body(BodyKind.MARS), true),
            Hit(1u, SkyObject.Constellation("Triangulum Australe"), false),
            Hit(2u, SkyObject.Star("Markab", Designation.Hipparcos(113963u)), true),
        ),
    )
}

@Preview
@Preview(fontScale = 2f)
@Preview(locale = "ar")
@Composable
private fun EmptySearchPreview() {
    PanelPreview("", highlights = previewHighlights, whatsUp = previewWhatsUp)
}

@Preview
@Composable
private fun EmptySearchNightPreview() {
    PanelPreview("", highlights = previewHighlights, whatsUp = previewWhatsUp, night = true)
}

@Preview
@Composable
private fun NothingUpPreview() {
    PanelPreview("", whatsUp = emptyList())
}

@Preview
@Composable
private fun NothingFoundPreview() {
    PanelPreview("xyzzy", emptyList())
}
