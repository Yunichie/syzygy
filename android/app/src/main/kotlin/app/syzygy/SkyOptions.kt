package app.syzygy

import android.content.SharedPreferences
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import androidx.core.content.edit

data class SkyOptions(
    val atmosphere: Boolean = true,
    val ground: Boolean = true,
    val constellations: Boolean = true,
    val milkyWay: Boolean = true,
)

fun SharedPreferences.skyOptions(): SkyOptions =
    SkyOptions(
        getBoolean(ATMOSPHERE, true),
        getBoolean(GROUND, true),
        getBoolean(CONSTELLATIONS, true),
        getBoolean(MILKY_WAY, true),
    )

fun SharedPreferences.save(options: SkyOptions) =
    edit {
        putBoolean(ATMOSPHERE, options.atmosphere)
        putBoolean(GROUND, options.ground)
        putBoolean(CONSTELLATIONS, options.constellations)
        putBoolean(MILKY_WAY, options.milkyWay)
    }

private const val ATMOSPHERE = "atmosphere"
private const val GROUND = "ground"
private const val CONSTELLATIONS = "constellations"
private const val MILKY_WAY = "milky_way"

@Composable
fun SkyOptionsPanel(
    options: SkyOptions,
    onOptions: ((SkyOptions) -> SkyOptions) -> Unit,
    onSources: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Surface(
        modifier = modifier,
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        FlowRow(modifier = Modifier.padding(16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(
                selected = options.atmosphere,
                onClick = { onOptions { it.copy(atmosphere = !it.atmosphere) } },
                label = { Text(stringResource(R.string.option_atmosphere)) },
            )
            FilterChip(
                selected = options.ground,
                onClick = { onOptions { it.copy(ground = !it.ground) } },
                label = { Text(stringResource(R.string.option_ground)) },
            )
            FilterChip(
                selected = options.constellations,
                onClick = { onOptions { it.copy(constellations = !it.constellations) } },
                label = { Text(stringResource(R.string.option_constellations)) },
            )
            FilterChip(
                selected = options.milkyWay,
                onClick = { onOptions { it.copy(milkyWay = !it.milkyWay) } },
                label = { Text(stringResource(R.string.option_milky_way)) },
            )
            TextButton(onClick = onSources) { Text(stringResource(R.string.sources)) }
        }
    }
}

@Composable
private fun OptionsPreview() {
    MaterialTheme(colorScheme = darkColorScheme()) {
        SkyOptionsPanel(SkyOptions(atmosphere = false), {}, {})
    }
}

@Preview
@Composable
private fun SkyOptionsPreview() {
    OptionsPreview()
}

@Preview(fontScale = 2f)
@Composable
private fun SkyOptionsLargeFontPreview() {
    OptionsPreview()
}

@Preview(locale = "ar")
@Composable
private fun SkyOptionsRightToLeftPreview() {
    OptionsPreview()
}
