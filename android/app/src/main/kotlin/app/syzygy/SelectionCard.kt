package app.syzygy

import android.content.res.Resources
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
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
fun kindName(sky: SkyObject): Int =
    when (sky) {
        is SkyObject.Star -> R.string.kind_star
        is SkyObject.Constellation -> R.string.kind_constellation
        is SkyObject.Body ->
            when (sky.body) {
                BodyKind.SUN -> R.string.kind_star
                BodyKind.MOON -> R.string.kind_moon
                else -> R.string.kind_planet
            }
    }

fun objectTitle(
    resources: Resources,
    sky: SkyObject,
): String =
    when (sky) {
        is SkyObject.Star -> sky.name ?: designationText(resources, sky.designation)
        is SkyObject.Body -> resources.getString(bodyName(sky.body))
        is SkyObject.Constellation -> sky.name
    }

fun oneDecimal(locale: Locale): NumberFormat =
    NumberFormat.getInstance(locale).apply {
        minimumFractionDigits = 1
        maximumFractionDigits = 1
    }

fun clockTime(
    unixMs: Long,
    locale: Locale,
    zone: ZoneId,
): String =
    DateTimeFormatter
        .ofLocalizedTime(FormatStyle.SHORT)
        .withLocale(locale)
        .withDecimalStyle(DecimalStyle.of(locale))
        .format(nearestMinute(unixMs, zone))

fun eventTime(
    unixMs: Long,
    shownUnixMs: Long,
    locale: Locale,
    zone: ZoneId,
    resources: Resources,
): String {
    val event = nearestMinute(unixMs, zone)
    val time = clockTime(unixMs, locale, zone)
    if (event.toLocalDate() == Instant.ofEpochMilli(shownUnixMs).atZone(zone).toLocalDate()) return time
    return resources.getString(R.string.event_day_time, DateTimeFormatter.ofPattern("EEE", locale).format(event), time)
}

@Composable
private fun nextEventText(
    selected: Selected,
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
        selected.up -> stringResource(R.string.card_no_set)
        else -> stringResource(R.string.card_no_rise)
    }
}

@Composable
fun SelectionCard(
    selected: Selected,
    shownUnixMs: Long,
    modifier: Modifier = Modifier,
    onCentre: () -> Unit = {},
    onLook: (Boolean) -> Unit = {},
) {
    val resources = LocalResources.current
    val locale = LocalConfiguration.current.locales[0]
    val magnitude = remember(locale) { oneDecimal(locale) }
    val degrees = remember(locale) { NumberFormat.getInstance(locale).apply { maximumFractionDigits = 0 } }
    val sky = selected.`object`
    val kind = stringResource(kindName(sky))
    val namedDesignation = (sky as? SkyObject.Star)?.takeIf { it.name != null }?.let { designationText(resources, it.designation) }
    val direction = stringArrayResource(R.array.compass_points)[compassPoint(selected.azimuthDeg)]
    Surface(
        modifier = modifier.semantics { liveRegion = LiveRegionMode.Polite },
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = objectTitle(resources, sky),
                style = MaterialTheme.typography.titleLarge,
            )
            Text(
                text = selected.vMag?.let { stringResource(R.string.card_kind_magnitude, kind, magnitude.format(it)) } ?: kind,
                style = MaterialTheme.typography.bodyMedium,
            )
            selected.constellation?.let {
                Text(text = stringResource(R.string.card_in_constellation, it), style = MaterialTheme.typography.bodyMedium)
            }
            Text(
                text =
                    if (selected.up) {
                        stringResource(R.string.card_above, degrees.format(selected.altitudeDeg.coerceAtLeast(0.0)), direction)
                    } else {
                        stringResource(R.string.card_below, direction)
                    },
                style = MaterialTheme.typography.bodyMedium,
            )
            Text(text = nextEventText(selected, shownUnixMs, locale), style = MaterialTheme.typography.bodyMedium)
            if (namedDesignation != null) {
                Text(text = namedDesignation, style = MaterialTheme.typography.bodyMedium)
            }
            FlowRow(modifier = Modifier.align(Alignment.End), horizontalArrangement = Arrangement.End) {
                TextButton(onClick = onCentre, modifier = Modifier.heightIn(min = 48.dp)) {
                    Text(stringResource(R.string.card_centre))
                }
                if (selected.close || sky is SkyObject.Body) {
                    TextButton(onClick = { onLook(!selected.close) }, modifier = Modifier.heightIn(min = 48.dp)) {
                        Text(stringResource(if (selected.close) R.string.card_zoom_out else R.string.card_look_closer))
                    }
                }
            }
        }
    }
}

@Composable
private fun CardPreview(
    selected: Selected,
    night: Boolean = false,
) {
    SyzygyTheme(night) {
        SelectionCard(selected, PREVIEW_MS)
    }
}

private const val PREVIEW_MS = 1_797_832_800_000L
private const val PREVIEW_SET_MS = 1_797_847_200_000L
private const val PREVIEW_RISE_MS = 1_797_926_760_000L
private val namedStar =
    Selected(
        SkyObject.Star("Atria", Designation.Hipparcos(82273u)),
        1.91,
        29.6,
        180.4,
        PREVIEW_RISE_MS,
        null,
        PREVIEW_SET_MS,
        true,
        "Triangulum Australe",
        false,
    )
private val planet = Selected(SkyObject.Body(BodyKind.JUPITER), -2.6, 41.2, 95.0, null, null, null, true, "Leo", false)
private val constellation =
    Selected(
        SkyObject.Constellation("Triangulum Australe"),
        null,
        29.6,
        180.4,
        PREVIEW_RISE_MS,
        null,
        PREVIEW_SET_MS,
        true,
        null,
        false,
    )
private val unnamedStarBelow =
    Selected(SkyObject.Star(null, Designation.Tycho2(4628u, 237u, 1u)), 9.8, -12.3, 310.0, PREVIEW_RISE_MS, null, null, false, null, false)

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
private fun NamedStarNightPreview() {
    CardPreview(namedStar, night = true)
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
@Preview(fontScale = 2f)
@Preview(locale = "ar")
@Composable
private fun ConstellationPreview() {
    CardPreview(constellation)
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
