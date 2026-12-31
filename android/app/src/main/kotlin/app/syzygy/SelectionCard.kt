package app.syzygy

import android.content.res.Resources
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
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
import app.syzygy.engine.Curve
import app.syzygy.engine.DeepSkyKind
import app.syzygy.engine.Designation
import app.syzygy.engine.Details
import app.syzygy.engine.Distance
import app.syzygy.engine.SatelliteFacts
import app.syzygy.engine.SatelliteKind
import app.syzygy.engine.SatellitePass
import app.syzygy.engine.Selected
import app.syzygy.engine.SkyObject
import java.text.NumberFormat
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.DecimalStyle
import java.time.format.FormatStyle
import java.util.Locale
import java.util.Optional
import kotlin.math.roundToInt

private const val DAY_MS = 86_400_000L
private const val CARD_REFRESH_MS = 1_000L
private const val SPACE_STATION = 25_544u
private const val TIANGONG = 48_274u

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
        is SkyObject.Asteroid -> if (sky.number in DWARF_PLANETS) R.string.kind_dwarf_planet else R.string.kind_asteroid
        is SkyObject.Satellite ->
            when (sky.kind) {
                SatelliteKind.STATION -> R.string.kind_space_station
                SatelliteKind.ROCKET_BODY -> R.string.kind_rocket_body
                SatelliteKind.OTHER -> R.string.kind_satellite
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
        is SkyObject.Asteroid ->
            sky.name?.let { resources.getString(R.string.asteroid_named, sky.number.toString(), it) }
                ?: resources.getString(R.string.asteroid_unnamed, sky.number.toString())
        is SkyObject.Satellite -> satelliteTitle(resources, sky.number, sky.name, sky.kind)
    }

fun satelliteTitle(
    resources: Resources,
    number: UInt,
    name: String,
    kind: SatelliteKind,
): String =
    when {
        number == SPACE_STATION -> resources.getString(R.string.space_station)
        number == TIANGONG -> resources.getString(R.string.tiangong)
        kind == SatelliteKind.ROCKET_BODY -> resources.getString(R.string.rocket_body_named, name)
        else -> name
    }

private val DWARF_PLANETS = setOf(1u, 134_340u, 136_108u, 136_199u, 136_472u)

@Composable
private fun kindText(
    selected: Selected,
    details: Details?,
): String {
    val sky = selected.`object`
    val kind =
        when {
            sky is SkyObject.Star -> starKind(LocalResources.current, details?.spectralType)
            else -> stringResource(details?.phase?.let(::phaseName) ?: kindName(sky))
        }
    return selected.constellation?.let { stringResource(R.string.card_kind_in, kind, it) } ?: kind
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
    return if (longer == shorter) longer else resources.getString(R.string.size_two, longer, shorter)
}

fun oneDecimal(locale: Locale): NumberFormat = decimals(locale, 1)

fun decimals(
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
    if (unixMs - shownUnixMs < DAY_MS) return time
    return resources.getString(R.string.event_day_time, DateTimeFormatter.ofPattern("EEE", locale).format(event), time)
}

@Composable
private fun nextEventText(
    selected: Selected,
    shownUnixMs: Long,
    locale: Locale,
): String {
    val resources = LocalResources.current
    val zone = LocalPlaceZone.current
    val time = { unixMs: Long -> eventTime(unixMs, shownUnixMs, locale, zone, resources) }
    val rise = selected.riseUnixMs
    val set = selected.setUnixMs
    return when {
        set != null && (rise == null || set < rise) -> stringResource(R.string.card_sets, time(set))
        rise != null -> stringResource(R.string.card_rises, time(rise))
        selected.up -> stringResource(R.string.card_no_set)
        else -> stringResource(R.string.card_no_rise)
    }
}

fun SatellitePass.isRunning(shownUnixMs: Long): Boolean = fromUnixMs < shownUnixMs + MINUTE_MS && shownUnixMs < untilUnixMs

@Composable
fun aboutMagnitude(vMag: Double): String {
    val whole = NumberFormat.getIntegerInstance(LocalConfiguration.current.locales[0])
    return stringResource(R.string.card_about_magnitude, whole.format(vMag.roundToInt()).replace('-', '−'))
}

@Composable
private fun satelliteState(
    vMag: Double?,
    running: SatellitePass?,
): String {
    if (vMag == null) return stringResource(R.string.card_in_shadow)
    if (running == null) return aboutMagnitude(vMag)
    val end = clockTime(running.untilUnixMs, LocalConfiguration.current.locales[0], LocalPlaceZone.current)
    val ending = stringResource(if (running.endsInShadow) R.string.card_fades else R.string.card_visible_until, end)
    return stringResource(R.string.joined_texts, aboutMagnitude(vMag), ending)
}

fun looksTheSame(
    shown: Pair<Selected?, Details?>,
    next: Pair<Selected?, Details?>,
): Boolean =
    shown.first?.onCard() == next.first?.onCard() &&
        shown.second?.run { phase to spectralType } == next.second?.run { phase to spectralType }

fun isRefreshDue(
    shown: Pair<Selected?, Details?>,
    next: Pair<Selected?, Details?>,
    detailsShown: Boolean,
    ageMs: Long,
): Boolean {
    val isCalm = next.first?.`object` !is SkyObject.Satellite || ageMs >= CARD_REFRESH_MS
    return detailsShown && isCalm || !looksTheSame(shown, next)
}

fun Selected.onCard(): Selected =
    copy(
        vMag = vMag?.takeIf { `object` is SkyObject.Satellite }?.let(Math::rint),
        altitudeDeg = Math.rint(altitudeDeg.coerceAtLeast(0.0)),
        azimuthDeg = compassPoint(azimuthDeg).toDouble(),
    )

@Composable
fun SelectionCard(
    selected: Selected,
    details: Details?,
    nextPass: Optional<SatellitePass>?,
    shownUnixMs: Long,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
    onCentre: () -> Unit = {},
    onLook: (Boolean) -> Unit = {},
) {
    val resources = LocalResources.current
    val locale = LocalConfiguration.current.locales[0]
    val degrees = remember(locale) { NumberFormat.getIntegerInstance(locale) }
    val sky = selected.`object`
    val isSatellite = sky is SkyObject.Satellite
    val state =
        if (isSatellite) {
            satelliteState(selected.vMag, nextPass?.orElse(null)?.takeIf { it.isRunning(shownUnixMs) })
        } else {
            nextEventText(selected, shownUnixMs, locale)
        }
    val direction = stringArrayResource(R.array.compass_points)[compassPoint(selected.azimuthDeg)]
    Column(modifier, verticalArrangement = Arrangement.spacedBy(14.dp)) {
        SheetHead(
            objectTitle(resources, sky),
            kindText(selected, details),
            onClose,
            Modifier.semantics { liveRegion = LiveRegionMode.Polite },
        )
        Text(
            text =
                when {
                    selected.up ->
                        stringResource(R.string.card_up, degrees.format(selected.altitudeDeg.coerceAtLeast(0.0)), direction, state)
                    isSatellite -> stringResource(R.string.search_down)
                    else -> stringResource(R.string.card_down, state)
                },
            style = MaterialTheme.typography.titleMedium,
        )
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            SheetButton(stringResource(R.string.card_centre), onCentre, Modifier.weight(1f))
            if (selected.close || sky is SkyObject.Body || sky is SkyObject.DeepSky) {
                SheetButton(
                    stringResource(if (selected.close) R.string.card_zoom_out else R.string.card_look_closer),
                    { onLook(!selected.close) },
                    Modifier.weight(1f),
                )
            }
        }
    }
}

@Composable
private fun CardPreview(
    selected: Selected,
    night: Boolean = false,
    details: Details = PREVIEW_DETAILS,
) {
    SyzygyTheme(night) {
        Surface {
            Column {
                SelectionCard(selected, details, PREVIEW_PASS, PREVIEW_MS, {})
                SelectionDetails(selected, details, PREVIEW_PASS, PREVIEW_MS, {})
            }
        }
    }
}

private const val PREVIEW_MS = 1_797_832_800_000L
private const val PREVIEW_SET_MS = 1_797_847_200_000L
private const val PREVIEW_RISE_MS = 1_797_926_760_000L
private val PREVIEW_PASS =
    Optional.of(
        SatellitePass(
            0u,
            SkyObject.Satellite(22_220u, "SL-16", SatelliteKind.ROCKET_BODY),
            PREVIEW_MS + 97_200_000,
            PREVIEW_MS + 97_500_000,
            PREVIEW_MS + 97_350_000,
            62.0,
            270.0,
            180.0,
            3.2,
            true,
        ),
    )
private val PREVIEW_DETAILS =
    Details(
        252.17,
        -69.03,
        Distance.LightYears(391.0, false),
        "K2IIb",
        null,
        null,
        null,
        listOf("α TrA", "HD 150798", "HR 6217", "HIP 82273", "SAO 253700"),
        PREVIEW_RISE_MS - 86_160_000,
        PREVIEW_MS - 3_600_000,
        PREVIEW_SET_MS,
        Curve(PREVIEW_MS - 14_400_000, PREVIEW_SET_MS, List(61) { 60.0 - (it - 24) * (it - 24) / 12.0 }),
        null,
    )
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
private val rocketBody =
    namedStar.copy(
        `object` = SkyObject.Satellite(22_220u, "SL-16", SatelliteKind.ROCKET_BODY),
        vMag = 3.2,
        constellation = null,
        riseUnixMs = null,
        setUnixMs = null,
    )
private val rocketBodyDetails =
    PREVIEW_DETAILS.copy(
        distance = Distance.Kilometres(1_204.0),
        spectralType = null,
        otherNames = emptyList(),
        riseUnixMs = null,
        transitUnixMs = null,
        setUnixMs = null,
        curve = null,
        satellite = SatelliteFacts(845.0, 1992u, PREVIEW_MS - 50_400_000),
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

@Preview
@Preview(fontScale = 2f)
@Preview(locale = "ar")
@Composable
private fun RocketBodyPreview() {
    CardPreview(rocketBody, details = rocketBodyDetails)
}

@Preview
@Composable
private fun RocketBodyNightPreview() {
    CardPreview(rocketBody, night = true, details = rocketBodyDetails)
}
