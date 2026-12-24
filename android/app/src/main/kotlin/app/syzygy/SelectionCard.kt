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
import app.syzygy.engine.DeepSkyKind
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
        is SkyObject.DeepSky ->
            when (sky.kind) {
                DeepSkyKind.GALAXY -> R.string.kind_galaxy
                DeepSkyKind.GALAXY_GROUP -> R.string.kind_galaxy_group
                DeepSkyKind.OPEN_CLUSTER -> R.string.kind_open_cluster
                DeepSkyKind.GLOBULAR_CLUSTER -> R.string.kind_globular_cluster
                DeepSkyKind.CLUSTER_WITH_NEBULA -> R.string.kind_cluster_with_nebula
                DeepSkyKind.NEBULA -> R.string.kind_nebula
                DeepSkyKind.PLANETARY_NEBULA -> R.string.kind_planetary_nebula
                DeepSkyKind.SUPERNOVA_REMNANT -> R.string.kind_supernova_remnant
                DeepSkyKind.DARK_NEBULA -> R.string.kind_dark_nebula
                DeepSkyKind.STAR_GROUP -> R.string.kind_star_group
            }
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
        is SkyObject.DeepSky -> sky.name ?: sky.designations.first()
    }

private fun otherDesignations(
    resources: Resources,
    sky: SkyObject,
): String? =
    when (sky) {
        is SkyObject.Star -> sky.name?.let { designationText(resources, sky.designation) }
        is SkyObject.DeepSky ->
            sky.designations
                .drop(if (sky.name == null) 1 else 0)
                .reduceOrNull { joined, next -> resources.getString(R.string.joined_texts, joined, next) }
        is SkyObject.Body, is SkyObject.Constellation -> null
    }

fun sizeText(
    resources: Resources,
    majorArcmin: Double,
    minorArcmin: Double?,
    locale: Locale,
): String {
    val (unit, arcmin, decimals) =
        when {
            majorArcmin >= 60 -> Triple(R.string.size_degrees, 60.0, 1)
            majorArcmin >= 10 -> Triple(R.string.size_minutes, 1.0, 0)
            majorArcmin >= 1 -> Triple(R.string.size_minutes, 1.0, 1)
            else -> Triple(R.string.size_seconds, 1.0 / 60, 0)
        }
    val number = decimals(locale, decimals)
    val (longer, shorter) =
        listOf(majorArcmin, minorArcmin ?: majorArcmin).map { resources.getString(unit, number.format(it / arcmin)) }
    if (longer == shorter) return resources.getString(R.string.card_size, longer)
    return resources.getString(R.string.card_size_two, longer, shorter)
}

fun oneDecimal(locale: Locale): NumberFormat = decimals(locale, 1)

private fun decimals(
    locale: Locale,
    digits: Int,
): NumberFormat =
    NumberFormat.getInstance(locale).apply {
        minimumFractionDigits = digits
        maximumFractionDigits = digits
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
    val deepSky = sky as? SkyObject.DeepSky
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
                text =
                    selected.vMag?.let { stringResource(R.string.card_kind_magnitude, kind, magnitude.format(it)) }
                        ?: deepSky?.blueMag?.let { stringResource(R.string.card_kind_blue_magnitude, kind, magnitude.format(it)) }
                        ?: kind,
                style = MaterialTheme.typography.bodyMedium,
            )
            deepSky?.majorArcmin?.let {
                Text(text = sizeText(resources, it, deepSky.minorArcmin, locale), style = MaterialTheme.typography.bodyMedium)
            }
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
            otherDesignations(resources, sky)?.let {
                Text(text = it, style = MaterialTheme.typography.bodyMedium)
            }
            FlowRow(modifier = Modifier.align(Alignment.End), horizontalArrangement = Arrangement.End) {
                TextButton(onClick = onCentre, modifier = Modifier.heightIn(min = 48.dp)) {
                    Text(stringResource(R.string.card_centre))
                }
                if (selected.close || sky is SkyObject.Body || deepSky != null) {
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
private val galaxy =
    namedStar.copy(
        `object` = SkyObject.DeepSky(DeepSkyKind.GALAXY, "Andromeda Galaxy", listOf("M 31", "NGC 224"), 177.8, 69.7, null),
        vMag = 3.4,
        constellation = "Andromeda",
    )
private val starGroup =
    namedStar.copy(
        `object` = SkyObject.DeepSky(DeepSkyKind.STAR_GROUP, null, listOf("NGC 9009"), null, null, null),
        vMag = null,
    )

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
@Preview(fontScale = 2f)
@Preview(locale = "ar")
@Composable
private fun GalaxyPreview() {
    CardPreview(galaxy)
}

@Preview
@Preview(fontScale = 2f)
@Preview(locale = "ar")
@Composable
private fun StarGroupPreview() {
    CardPreview(starGroup)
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
