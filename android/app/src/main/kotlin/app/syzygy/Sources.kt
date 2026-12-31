package app.syzygy

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.syzygy.engine.Source

@Composable
fun SourcesDialog(
    sources: List<Source>,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
    dimBars: Boolean = false,
) {
    AlertDialog(
        onDismissRequest = onClose,
        confirmButton = { TextButton(onClick = onClose) { Text(stringResource(R.string.close)) } },
        modifier = modifier,
        title = { Text(stringResource(R.string.sources)) },
        text = {
            DimSystemBars(dimBars)
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                for (source in sources) {
                    Column {
                        Text(source.title, color = MaterialTheme.colorScheme.onSurface)
                        Text(source.credit)
                    }
                }
                Text(stringResource(R.string.licence_data))
                Text(stringResource(R.string.licence_deep_sky))
                Text(stringResource(R.string.licence_cities))
                Text(stringResource(R.string.licence_satellites))
                Text(stringResource(R.string.licence_code))
            }
        },
    )
}

@Composable
private fun DialogPreview() {
    SyzygyTheme {
        SourcesDialog(
            listOf(
                Source("Gaia DR3 (ESA), CC BY-NC 3.0 IGO", "ESA, Gaia DPAC"),
                Source("JPL DE440 (NASA/JPL-Caltech), fitted by Syzygy", "NASA/JPL-Caltech"),
            ),
            {},
        )
    }
}

@Preview
@Composable
private fun SourcesPreview() {
    DialogPreview()
}

@Preview(fontScale = 2f)
@Composable
private fun SourcesLargeFontPreview() {
    DialogPreview()
}

@Preview(locale = "ar")
@Composable
private fun SourcesRightToLeftPreview() {
    DialogPreview()
}
