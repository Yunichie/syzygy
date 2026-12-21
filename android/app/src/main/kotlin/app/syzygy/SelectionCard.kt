package app.syzygy

import android.content.res.Resources
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringArrayResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.syzygy.engine.BodyKind
import app.syzygy.engine.Designation
import app.syzygy.engine.Selected
import app.syzygy.engine.SkyObject
import java.text.NumberFormat
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.DecimalStyle
import java.time.format.FormatStyle
import java.util.Locale

private const val SUN_MOON_HORIZON_DEG = -0.215

fun compassPoint(azimuthDeg: Double): Int = ((azimuthDeg + 22.5) / 45).toInt() % 8

@StringRes
fun bodyName(body: BodyKind): Int =
    when (body) {
        BodyKind.SUN -> R.string.body_sun
        BodyKind.MOON -> R.string.body_moon
        BodyKind.MERCURY -> R.string.body_mercury
        BodyKind.VENUS -> R.string.body_venus
        BodyKind.MARS -> R.string.body_mars
        BodyKind.JUPITER -> R.string.body_jupiter
        BodyKind.SATURN -> R.string.body_saturn
        BodyKind.URANUS -> R.string.body_uranus
        BodyKind.NEPTUNE -> R.string.body_neptune
    }

fun designationText(
    resources: Resources,
    designation: Designation,
): String =
    when (designation) {
        is Designation.Hipparcos -> resources.getString(R.string.designation_hip, designation.number.toString())
        is Designation.Tycho2 ->
            resources.getString(
                R.string.designation_tyc,
                designation.region.toString(),
                designation.number.toString(),
                designation.component.toString(),
            )
        is Designation.GaiaDr3 -> resources.getString(R.string.designation_gaia, designation.sourceId.toString())
    }

@StringRes
private fun kindName(sky: SkyObject): Int =
    when (sky) {
        is SkyObject.Star -> R.string.kind_star
        is SkyObject.Body ->
            when (sky.body) {
                BodyKind.SUN -> R.string.kind_star
                BodyKind.MOON -> R.string.kind_moon
                else -> R.string.kind_planet
            }
    }

private fun isUp(selected: Selected): Boolean {
    val body = (selected.`object` as? SkyObject.Body)?.body
    return selected.altitudeDeg >= if (body == BodyKind.SUN || body == BodyKind.MOON) SUN_MOON_HORIZON_DEG else 0.0
}

fun eventTime(
    unixMs: Long,
    shownUnixMs: Long,
    locale: Locale,
    zone: ZoneId,
    resources: Resources,
): String {
    val event = Instant.ofEpochMilli(unixMs).plusSeconds(30).atZone(zone)
    val time =
        DateTimeFormatter
            .ofLocalizedTime(FormatStyle.SHORT)
            .withLocale(locale)
            .withDecimalStyle(DecimalStyle.of(locale))
            .format(event)
    if (event.toLocalDate() == Instant.ofEpochMilli(shownUnixMs).atZone(zone).toLocalDate()) return time
    return resources.getString(R.string.event_day_time, DateTimeFormatter.ofPattern("EEE", locale).format(event), time)
}

@Composable
private fun nextEventText(
    selected: Selected,
    up: Boolean,
    shownUnixMs: Long,
    locale: Locale,
): String {
    val resources = LocalResources.current
    val time = { unixMs: Long -> eventTime(unixMs, shownUnixMs, locale, ZoneId.systemDefault(), resources) }
    val rise = selected.riseUnixMs
    val set = selected.setUnixMs
    return when {
        set != null && (rise == null || set < rise) -> stringResource(R.string.card_sets, time(set))
        rise != null -> stringResource(R.string.card_rises, time(rise))
        up -> stringResource(R.string.card_no_set)
        else -> stringResource(R.string.card_no_rise)
    }
}

@Composable
fun SelectionCard(
    selected: Selected,
    shownUnixMs: Long,
    modifier: Modifier = Modifier,
) {
    val resources = LocalResources.current
    val locale = LocalConfiguration.current.locales[0]
    val magnitude =
        remember(locale) {
            NumberFormat.getInstance(locale).apply {
                minimumFractionDigits = 1
                maximumFractionDigits = 1
            }
        }
    val degrees = remember(locale) { NumberFormat.getInstance(locale).apply { maximumFractionDigits = 0 } }
    val sky = selected.`object`
    val title =
        when (sky) {
            is SkyObject.Star -> sky.name ?: designationText(resources, sky.designation)
            is SkyObject.Body -> stringResource(bodyName(sky.body))
        }
    val namedDesignation = (sky as? SkyObject.Star)?.takeIf { it.name != null }?.let { designationText(resources, it.designation) }
    val up = isUp(selected)
    val direction = stringArrayResource(R.array.compass_points)[compassPoint(selected.azimuthDeg)]
    Surface(
        modifier = modifier.semantics { liveRegion = LiveRegionMode.Polite },
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleLarge,
            )
            Text(
                text = stringResource(R.string.card_kind_magnitude, stringResource(kindName(sky)), magnitude.format(selected.vMag)),
                style = MaterialTheme.typography.bodyMedium,
            )
            Text(
                text =
                    if (up) {
                        stringResource(R.string.card_above, degrees.format(selected.altitudeDeg.coerceAtLeast(0.0)), direction)
                    } else {
                        stringResource(R.string.card_below, direction)
                    },
                style = MaterialTheme.typography.bodyMedium,
            )
            Text(text = nextEventText(selected, up, shownUnixMs, locale), style = MaterialTheme.typography.bodyMedium)
            if (namedDesignation != null) {
                Text(text = namedDesignation, style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}

@Composable
private fun CardPreview(selected: Selected) {
    MaterialTheme(colorScheme = darkColorScheme()) {
        SelectionCard(selected, PREVIEW_MS)
    }
}

private const val PREVIEW_MS = 1_797_832_800_000L
private const val PREVIEW_SET_MS = 1_797_847_200_000L
private const val PREVIEW_RISE_MS = 1_797_926_760_000L
private val namedStar =
    Selected(SkyObject.Star("Sirius", Designation.Hipparcos(32349u)), -1.46, 29.6, 180.4, PREVIEW_RISE_MS, null, PREVIEW_SET_MS)
private val planet = Selected(SkyObject.Body(BodyKind.JUPITER), -2.6, 41.2, 95.0, null, null, null)
private val unnamedStarBelow =
    Selected(SkyObject.Star(null, Designation.Tycho2(4628u, 237u, 1u)), 9.8, -12.3, 310.0, PREVIEW_RISE_MS, null, null)

@Preview
@Composable
private fun NamedStarPreview() {
    CardPreview(namedStar)
}

@Preview(fontScale = 2f)
@Composable
private fun NamedStarLargeFontPreview() {
    CardPreview(namedStar)
}

@Preview(locale = "ar")
@Composable
private fun NamedStarRightToLeftPreview() {
    CardPreview(namedStar)
}

@Preview
@Composable
private fun PlanetPreview() {
    CardPreview(planet)
}

@Preview(fontScale = 2f)
@Composable
private fun PlanetLargeFontPreview() {
    CardPreview(planet)
}

@Preview(locale = "ar")
@Composable
private fun PlanetRightToLeftPreview() {
    CardPreview(planet)
}

@Preview
@Composable
private fun UnnamedStarBelowPreview() {
    CardPreview(unnamedStarBelow)
}

@Preview(fontScale = 2f)
@Composable
private fun UnnamedStarBelowLargeFontPreview() {
    CardPreview(unnamedStarBelow)
}

@Preview(locale = "ar")
@Composable
private fun UnnamedStarBelowRightToLeftPreview() {
    CardPreview(unnamedStarBelow)
}
