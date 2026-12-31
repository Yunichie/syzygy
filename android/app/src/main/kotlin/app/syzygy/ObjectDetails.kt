package app.syzygy

import android.content.res.Resources
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import app.syzygy.engine.Curve
import app.syzygy.engine.Designation
import app.syzygy.engine.Details
import app.syzygy.engine.Distance
import app.syzygy.engine.SatellitePass
import app.syzygy.engine.Selected
import app.syzygy.engine.SkyObject
import java.math.BigDecimal
import java.math.MathContext
import java.math.RoundingMode
import java.text.NumberFormat
import java.util.Locale
import java.util.Optional
import kotlin.math.abs
import kotlin.math.roundToInt

private const val STAR_CLASSES = "OBAFGKM"
private val starType = Regex("([$STAR_CLASSES])[^IV+]*([IV]*).*")
private const val LARGE_FONT = 1.3f
private val SHEET_EDGE = 20.dp
private val CURVE_HEIGHT = 92.dp

fun starKind(
    resources: Resources,
    spectralType: String?,
): String {
    val (color, size) = starType.matchEntire(spectralType.orEmpty())?.destructured ?: return resources.getString(R.string.kind_star)
    val kinds =
        when (size) {
            "I" -> R.array.supergiants
            "II" -> R.array.bright_giants
            "III" -> R.array.giants
            "IV" -> R.array.subgiants
            else -> R.array.stars
        }
    return resources.getStringArray(kinds)[STAR_CLASSES.indexOf(color)]
}

fun distanceText(
    resources: Resources,
    distance: Distance,
    locale: Locale,
): String {
    val whole = NumberFormat.getIntegerInstance(locale)
    return when (distance) {
        is Distance.LightYears ->
            if (distance.exact) {
                resources.getString(R.string.distance_light_years, oneDecimal(locale).format(distance.value))
            } else {
                val rounded = BigDecimal(distance.value).round(MathContext(2, RoundingMode.HALF_UP))
                resources.getString(R.string.distance_about_light_years, whole.format(rounded))
            }
        is Distance.Kilometres ->
            if (distance.value < 1e6) {
                resources.getString(R.string.distance_km, whole.format(distance.value))
            } else {
                resources.getString(R.string.distance_million_km, whole.format(distance.value / 1e6))
            }
    }
}

fun angleText(
    resources: Resources,
    degrees: Double,
    signed: Boolean,
): String {
    val seconds = (abs(degrees) * 3_600).roundToInt()
    val text = resources.getString(R.string.angle_degrees, seconds / 3_600 % 360, seconds / 60 % 60, seconds % 60)
    return if (signed) (if (degrees < 0 && seconds > 0) "−" else "+") + text else text
}

fun hoursText(
    resources: Resources,
    degrees: Double,
): String {
    val seconds = (degrees / 15 * 3_600).roundToInt()
    return resources.getString(R.string.angle_hours, seconds / 3_600 % 24, seconds / 60 % 60, seconds % 60)
}

fun ageText(
    resources: Resources,
    ageMs: Long,
): String {
    val hours = (ageMs.coerceAtLeast(0) / 3_600_000).toInt()
    val (text, count) = if (hours < 48) R.plurals.hours_old to hours else R.plurals.days_old to hours / 24
    return resources.getQuantityString(text, count, count)
}

@Composable
fun SelectionDetails(
    selected: Selected,
    details: Details?,
    nextPass: Optional<SatellitePass>?,
    shownUnixMs: Long,
    onSources: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier.padding(top = 14.dp)) {
        if (details != null) {
            val locale = LocalConfiguration.current.locales[0]
            val zone = LocalPlaceZone.current
            val time = { unixMs: Long? -> unixMs?.let { clockTime(it, locale, zone) } }
            details.curve?.let { HeightCurve(it, selected.altitudeDeg, shownUnixMs, { unixMs -> time(unixMs).orEmpty() }) }
            if (selected.`object` !is SkyObject.Satellite) {
                FlowRow(Modifier.fillMaxWidth().padding(top = 8.dp, bottom = 14.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                    time(details.riseUnixMs)?.let { PassTime(R.string.card_rise, it, Alignment.Start) }
                    time(details.transitUnixMs)?.let { PassTime(R.string.card_highest, it, Alignment.CenterHorizontally) }
                    time(details.setUnixMs)?.let { PassTime(R.string.card_set, it, Alignment.End) }
                }
            }
            HorizontalDivider(Modifier.padding(bottom = 8.dp))
            val next = nextPass?.orElse(null)
            if (nextPass != null && next?.isRunning(shownUnixMs) != true) {
                Fact(stringResource(R.string.fact_next_pass), listOf(nextPassText(next, shownUnixMs, locale)))
            }
            for ((name, values) in facts(selected, details, shownUnixMs, locale)) Fact(stringResource(name), values)
        }
        TextButton(onSources) { Text(stringResource(R.string.sources)) }
    }
}

@Composable
private fun nextPassText(
    next: SatellitePass?,
    shownUnixMs: Long,
    locale: Locale,
): String {
    if (next == null) return stringResource(R.string.next_pass_none)
    val time = eventTime(next.fromUnixMs, shownUnixMs, locale, LocalPlaceZone.current, LocalResources.current)
    val highest = NumberFormat.getIntegerInstance(locale).format(next.highestDeg)
    return stringResource(R.string.next_pass, time, highest, aboutMagnitude(next.vMag))
}

@Composable
private fun facts(
    selected: Selected,
    details: Details,
    shownUnixMs: Long,
    locale: Locale,
): List<Pair<Int, List<String>>> {
    val resources = LocalResources.current
    val sky = selected.`object`
    val deepSky = sky as? SkyObject.DeepSky
    val satellite = sky as? SkyObject.Satellite
    val magnitude = remember(locale) { decimals(locale, 2) }
    val percent = remember(locale) { NumberFormat.getPercentInstance(locale) }
    val otherNames =
        details.otherNames +
            listOfNotNull((sky as? SkyObject.Star)?.takeIf { it.name != null && it.designation !is Designation.Hipparcos })
                .map { designationText(resources, it.designation) }
    val hasOnePlace = sky !is SkyObject.Constellation && satellite == null
    val height = details.satellite?.let { Distance.Kilometres(it.heightKm) }
    return listOfNotNull(
        selected.vMag?.takeIf { satellite == null }?.let { R.string.fact_magnitude to listOf(magnitude.format(it).replace('-', '−')) },
        deepSky?.blueMag?.let { R.string.fact_blue_magnitude to listOf(magnitude.format(it)) },
        height?.let { R.string.fact_height to listOf(distanceText(resources, it, locale)) },
        details.distance?.let { R.string.fact_distance to listOf(distanceText(resources, it, locale)) },
        details.satellite?.let { R.string.fact_launched to listOf(it.launchYear.toString()) },
        satellite?.let { R.string.fact_number to listOf(it.number.toString()) },
        details.satellite?.let { R.string.fact_orbit_data to listOf(ageText(resources, shownUnixMs - it.orbitUnixMs)) },
        details.spectralType?.let { R.string.fact_spectral_type to listOf(it) },
        details.sizeArcsec?.let { R.string.fact_size to listOf(sizeText(resources, it / 60, deepSky?.minorArcmin, locale)) },
        details.lit?.let { R.string.fact_lit to listOf(percent.format(it)) },
        (R.string.fact_right_ascension to listOf(hoursText(resources, details.raDeg))).takeIf { hasOnePlace },
        (R.string.fact_declination to listOf(angleText(resources, details.decDeg, signed = true))).takeIf { hasOnePlace },
        R.string.fact_azimuth to listOf(angleText(resources, selected.azimuthDeg, signed = false)),
        R.string.fact_altitude to listOf(angleText(resources, selected.altitudeDeg, signed = true)),
        (R.string.fact_names to otherNames).takeIf { otherNames.isNotEmpty() },
    )
}

@Composable
private fun PassTime(
    name: Int,
    time: String,
    alignment: Alignment.Horizontal,
) {
    Column(Modifier.semantics(mergeDescendants = true) {}, horizontalAlignment = alignment) {
        Text(stringResource(name), color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
        Text(time, style = MaterialTheme.typography.titleMedium)
    }
}

@Composable
private fun Fact(
    name: String,
    values: List<String>,
) {
    val label =
        @Composable { modifier: Modifier ->
            Text(name, modifier, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
        }
    val content =
        @Composable { modifier: Modifier ->
            FlowRow(modifier, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                val style = MaterialTheme.typography.titleMedium.copy(textDirection = TextDirection.ContentOrLtr)
                for (value in values) Text(value, style = style)
            }
        }
    val spaced = Modifier.fillMaxWidth().padding(vertical = 5.dp).semantics(mergeDescendants = true) {}
    if (LocalDensity.current.fontScale > LARGE_FONT) {
        Column(spaced) {
            label(Modifier)
            content(Modifier)
        }
    } else {
        Row(spaced, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            label(Modifier.width(108.dp).alignByBaseline())
            content(Modifier.weight(1f).alignByBaseline())
        }
    }
}

@Composable
private fun HeightCurve(
    curve: Curve,
    altitudeDeg: Double,
    shownUnixMs: Long,
    time: (Long) -> String,
) {
    val highest = curve.altitudesDeg.max()
    val from = time(curve.fromUnixMs)
    val until = time(curve.untilUnixMs)
    val spoken =
        if (highest < 0) {
            stringResource(R.string.curve_below, from, until)
        } else {
            val degrees = NumberFormat.getIntegerInstance(LocalConfiguration.current.locales[0]).format(highest)
            stringResource(R.string.curve_heights, from, until, degrees)
        }
    val ink = MaterialTheme.colorScheme.onSurface
    Canvas(
        Modifier
            .layout { measurable, constraints ->
                val edge = SHEET_EDGE.roundToPx()
                val width = constraints.maxWidth + 2 * edge
                val placeable = measurable.measure(constraints.copy(minWidth = width, maxWidth = width))
                layout(constraints.maxWidth, placeable.height) { placeable.place(-edge, 0) }
            }.height(CURVE_HEIGHT)
            .semantics { contentDescription = spoken },
    ) {
        val ground = 78.dp.toPx()
        val height = { degrees: Double -> ground - (degrees / 90).toFloat() * 70.dp.toPx() }
        scale(if (layoutDirection == LayoutDirection.Ltr) 1f else -1f, 1f) {
            drawLine(ink, Offset(0f, ground), Offset(size.width, ground), 1.dp.toPx(), alpha = 0.3f)
            val line = Path()
            curve.altitudesDeg.forEachIndexed { index, degrees ->
                val x = size.width * index / curve.altitudesDeg.lastIndex
                if (index == 0) line.moveTo(x, height(degrees)) else line.lineTo(x, height(degrees))
            }
            clipRect(bottom = ground) { drawPath(line, ink, alpha = 0.85f, style = Stroke(2.dp.toPx())) }
            if (shownUnixMs in curve.fromUnixMs..curve.untilUnixMs) {
                val elapsed = (shownUnixMs - curve.fromUnixMs).toFloat() / (curve.untilUnixMs - curve.fromUnixMs)
                val now = Offset(size.width * elapsed, height(altitudeDeg.coerceAtLeast(0.0)))
                val dashes = PathEffect.dashPathEffect(floatArrayOf(2.dp.toPx(), 4.dp.toPx()))
                drawLine(ink, now.copy(y = ground), now, 1.dp.toPx(), pathEffect = dashes, alpha = 0.45f)
                drawCircle(ink, 5.dp.toPx(), now)
            }
        }
    }
}
