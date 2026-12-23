package app.syzygy

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.syzygy.engine.BodyKind
import app.syzygy.engine.Designation
import app.syzygy.engine.Highlight
import app.syzygy.engine.Hit
import app.syzygy.engine.SkyObject

const val MAX_SEARCH_CHARS = 64

@Composable
fun SearchPanel(
    text: String,
    hits: List<Hit>?,
    highlights: List<Highlight>,
    onText: (String) -> Unit,
    onPick: (Hit) -> Unit,
    onPickHighlight: (id: UInt, unixMs: Long) -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(focus) { focus.requestFocus() }
    BackHandler(onBack = onClose)
    Surface(modifier = modifier.imePadding(), shape = MaterialTheme.shapes.medium, tonalElevation = 3.dp) {
        Column(modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                OutlinedTextField(
                    value = text,
                    onValueChange = { onText(it.take(MAX_SEARCH_CHARS)) },
                    modifier = Modifier.weight(1f).focusRequester(focus),
                    label = { Text(stringResource(R.string.search)) },
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Done),
                    singleLine = true,
                )
                TextButton(onClick = onClose) { Text(stringResource(R.string.close)) }
            }
            if (hits?.isEmpty() == true) {
                Text(
                    text = stringResource(R.string.search_none),
                    modifier = Modifier.padding(8.dp).semantics { liveRegion = LiveRegionMode.Polite },
                )
            }
            LazyColumn(state = remember(hits) { LazyListState() }) {
                if (text.isEmpty()) items(highlights) { HighlightRow(it, onPickHighlight) }
                items(hits.orEmpty()) { hit ->
                    PanelRow(
                        title = objectTitle(LocalResources.current, hit.`object`),
                        details =
                            stringResource(
                                R.string.joined_texts,
                                stringResource(kindName(hit.`object`)),
                                stringResource(if (hit.up) R.string.search_up else R.string.search_down),
                            ),
                        onClick = { onPick(hit) },
                    )
                }
            }
        }
    }
}

@Composable
fun PanelRow(
    title: String,
    details: String,
    onClick: (() -> Unit)?,
    modifier: Modifier = Modifier,
) {
    val action = if (onClick == null) Modifier.semantics(mergeDescendants = true) {} else Modifier.clickable(onClick = onClick)
    Column(
        modifier =
            modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp)
                .then(action)
                .padding(8.dp),
        verticalArrangement = Arrangement.Center,
    ) {
        Text(title, style = MaterialTheme.typography.titleMedium)
        Text(text = details, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun PanelPreview(
    text: String,
    hits: List<Hit>,
    highlights: List<Highlight> = emptyList(),
) {
    MaterialTheme(colorScheme = darkColorScheme()) { SearchPanel(text, hits, highlights, {}, {}, { _, _ -> }, {}) }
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
    PanelPreview("", listOf(Hit(0u, SkyObject.Body(BodyKind.SUN), false), Hit(8u, SkyObject.Body(BodyKind.MOON), true)), previewHighlights)
}

@Preview
@Composable
private fun NothingFoundPreview() {
    PanelPreview("xyzzy", emptyList())
}
