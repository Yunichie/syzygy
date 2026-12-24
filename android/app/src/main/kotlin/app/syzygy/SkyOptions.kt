package app.syzygy

import android.content.SharedPreferences
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
    val deepSky: Boolean = true,
    val night: Boolean = false,
)

fun SharedPreferences.skyOptions(): SkyOptions =
    SkyOptions(
        getBoolean(ATMOSPHERE, true),
        getBoolean(GROUND, true),
        getBoolean(CONSTELLATIONS, true),
        getBoolean(MILKY_WAY, true),
        getBoolean(DEEP_SKY, true),
        getBoolean(NIGHT, false),
    )

fun SharedPreferences.save(options: SkyOptions) =
    edit {
        putBoolean(ATMOSPHERE, options.atmosphere)
        putBoolean(GROUND, options.ground)
        putBoolean(CONSTELLATIONS, options.constellations)
        putBoolean(MILKY_WAY, options.milkyWay)
        putBoolean(DEEP_SKY, options.deepSky)
        putBoolean(NIGHT, options.night)
    }

private const val ATMOSPHERE = "atmosphere"
private const val GROUND = "ground"
private const val CONSTELLATIONS = "constellations"
private const val MILKY_WAY = "milky_way"
private const val DEEP_SKY = "deep_sky"
private const val NIGHT = "night"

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
            ChoiceChip(
                options.atmosphere,
                { onOptions { it.copy(atmosphere = !it.atmosphere) } },
                stringResource(R.string.option_atmosphere),
            )
            ChoiceChip(options.ground, { onOptions { it.copy(ground = !it.ground) } }, stringResource(R.string.option_ground))
            ChoiceChip(options.constellations, {
                onOptions { it.copy(constellations = !it.constellations) }
            }, stringResource(R.string.option_constellations))
            ChoiceChip(options.milkyWay, { onOptions { it.copy(milkyWay = !it.milkyWay) } }, stringResource(R.string.option_milky_way))
            ChoiceChip(options.deepSky, { onOptions { it.copy(deepSky = !it.deepSky) } }, stringResource(R.string.option_deep_sky))
            TextButton(onClick = onSources) { Text(stringResource(R.string.sources)) }
        }
    }
}

@Composable
private fun OptionsPreview(night: Boolean = false) {
    SyzygyTheme(night) {
        SkyOptionsPanel(SkyOptions(atmosphere = false), {}, {})
    }
}

@Preview
@Composable
private fun SkyOptionsPreview() {
    OptionsPreview()
}

@Preview
@Composable
private fun SkyOptionsNightPreview() {
    OptionsPreview(night = true)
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
