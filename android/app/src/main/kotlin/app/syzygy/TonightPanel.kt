package app.syzygy

import androidx.annotation.StringRes
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringArrayResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import app.syzygy.engine.BodyKind
import app.syzygy.engine.DeepSkyKind
import app.syzygy.engine.Highlight
import app.syzygy.engine.MoonNight
import app.syzygy.engine.MoonPhase
import app.syzygy.engine.PassNews
import app.syzygy.engine.PlanetNight
import app.syzygy.engine.SatelliteKind
import app.syzygy.engine.SatellitePass
import app.syzygy.engine.SkyEvent
import app.syzygy.engine.SkyObject
import app.syzygy.engine.TimeSpan
import app.syzygy.engine.TonightReport
import java.text.NumberFormat
import java.time.Duration
import kotlin.math.roundToInt

@Composable
fun TonightPanel(
    report: TonightReport?,
    passes: PassNews?,
    shownUnixMs: Long,
    onPick: (id: UInt, unixMs: Long) -> Unit,
    onPickPass: (SatellitePass) -> Unit,
    onClose: () -> Unit,
    onSources: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier) {
        SheetHead(stringResource(R.string.tonight), report?.let { eveningDate(it) }, onClose)
        if (report == null) {
            Fact(stringResource(R.string.tonight_unavailable))
        } else {
            report.sunDown?.let {
                NightBar(
                    it,
                    report.dark,
                    shownUnixMs,
                    Color.Black.copy(alpha = 0.6f),
                    36.dp,
                    36.dp,
                    Modifier.padding(top = 16.dp, bottom = 4.dp),
                )
            }
            Fact(sunText(report))
            Fact(darknessText(report.dark))
            PanelRow(
                title = stringResource(bodyName(BodyKind.MOON)),
                details = moonText(report.moon, sunGoesDown = report.sunDown != null),
                onClick = report.moon.upUnixMs?.let { { onPick(report.moon.id, it) } },
            )
            if (report.highlights.isNotEmpty()) {
                SectionTitle(R.string.highlights)
                for (highlight in report.highlights) HighlightRow(highlight, onPick)
            }
            if (passes != null) Passes(passes, shownUnixMs, onPickPass)
            if (report.planets.isEmpty()) {
                Fact(stringResource(R.string.tonight_no_planets))
            } else {
                SectionTitle(R.string.planets)
            }
            for (planet in report.planets) {
                val aid = planetAid(planet.body)
                PanelRow(
                    title = stringResource(bodyName(planet.body)),
                    details = joined(listOfNotNull(spanText(planet.seen), aid?.let { stringResource(it) })),
                    onClick = { onPick(planet.id, planet.bestUnixMs) },
                ) {
                    val ink = MaterialTheme.colorScheme.onSurface.copy(alpha = if (aid == null) 1f else 0.45f)
                    NightBar(report.sunDown ?: report.window, planet.seen, shownUnixMs, ink, 20.dp, 10.dp)
                }
            }
        }
        TextButton(onSources) { Text(stringResource(R.string.sources)) }
    }
}

@Composable
private fun Passes(
    news: PassNews,
    shownUnixMs: Long,
    onPick: (SatellitePass) -> Unit,
) {
    SectionTitle(R.string.option_satellites)
    when (news) {
        is PassNews.Passes -> {
            if (news.passes.isEmpty()) Fact(stringResource(R.string.passes_none))
            for (pass in news.passes) PassRow(pass, shownUnixMs, onPick)
        }
        PassNews.NoData -> Fact(stringResource(R.string.passes_no_data))
        is PassNews.Old -> {
            val days = news.days.toInt()
            Fact(pluralStringResource(R.plurals.passes_old, days, days))
        }
        PassNews.TooFar -> Fact(stringResource(R.string.passes_too_far))
    }
}

@Composable
private fun PassRow(
    pass: SatellitePass,
    shownUnixMs: Long,
    onPick: (SatellitePass) -> Unit,
) {
    val whole = NumberFormat.getIntegerInstance(LocalConfiguration.current.locales[0])
    val directions = stringArrayResource(R.array.compass_points)
    val minutes = ((pass.untilUnixMs - pass.fromUnixMs).toDouble() / MINUTE_MS).roundToInt().coerceAtLeast(1)
    val details =
        listOf(
            if (pass.isRunning(shownUnixMs)) stringResource(R.string.pass_now) else clockTime(pass.fromUnixMs),
            aboutMagnitude(pass.vMag),
            stringResource(R.string.pass_minutes, whole.format(minutes)),
            stringResource(
                R.string.pass_path,
                directions[compassPoint(pass.fromAzimuthDeg)],
                whole.format(pass.highestDeg),
                directions[compassPoint(pass.highestAzimuthDeg)],
            ),
        )
    PanelRow(objectTitle(LocalResources.current, pass.`object`), joined(details), onClick = { onPick(pass) })
}

@Composable
private fun NightBar(
    night: TimeSpan,
    part: TimeSpan?,
    shownUnixMs: Long,
    partColour: Color,
    height: Dp,
    thickness: Dp,
    modifier: Modifier = Modifier,
) {
    val track = MaterialTheme.colorScheme.outlineVariant
    val ink = MaterialTheme.colorScheme.onSurface
    Canvas(modifier.fillMaxWidth().height(height)) {
        val corner = CornerRadius(minOf(thickness / 2, 12.dp).toPx())
        val top = (height - thickness).toPx() / 2
        val lengthMs = (night.untilUnixMs - night.fromUnixMs).coerceAtLeast(1)
        val x = { unixMs: Long -> size.width * ((unixMs - night.fromUnixMs).toFloat() / lengthMs).coerceIn(0f, 1f) }
        scale(if (layoutDirection == LayoutDirection.Ltr) 1f else -1f, 1f) {
            drawRoundRect(track, Offset(0f, top), Size(size.width, thickness.toPx()), corner)
            if (part != null) {
                val from = x(part.fromUnixMs)
                drawRoundRect(partColour, Offset(from, top), Size(x(part.untilUnixMs) - from, thickness.toPx()), corner)
            }
            if (shownUnixMs in night.fromUnixMs..night.untilUnixMs) {
                val now = x(shownUnixMs)
                drawLine(ink, Offset(now, 0f), Offset(now, size.height), 2.dp.toPx())
            }
        }
    }
}

@Composable
fun HighlightRow(
    highlight: Highlight,
    onPick: (id: UInt, unixMs: Long) -> Unit,
    modifier: Modifier = Modifier,
) {
    val hidden = (highlight.event as? SkyEvent.Meeting)?.covered == true
    val timeText = if (hidden) R.string.highlight_around else R.string.highlight_best
    val best = stringResource(timeText, clockTime(highlight.bestUnixMs))
    val (title, details) =
        when (val event = highlight.event) {
            is SkyEvent.Meeting -> {
                val degrees = oneDecimal(LocalConfiguration.current.locales[0]).format(event.separationDeg)
                val body = stringResource(bodyName(event.body))
                val near = stringResource(bodyName(event.near))
                val meeting =
                    if (event.covered) {
                        stringResource(R.string.highlight_covered, body, near)
                    } else {
                        stringResource(R.string.highlight_meeting, body, degrees, near)
                    }
                joined(listOf(meeting)) to listOf(best)
            }
            is SkyEvent.Shower -> {
                val moonlight = if (event.moonlit) stringResource(R.string.highlight_moonlit) else null
                val from = stringResource(R.string.highlight_from, event.constellation)
                event.name to listOfNotNull(stringResource(R.string.highlight_shower), best, from, moonlight)
            }
            is SkyEvent.WellPlaced -> {
                val aid = if (event.needsAid) stringResource(R.string.tonight_needs_binoculars) else null
                val title = objectTitle(LocalResources.current, event.`object`)
                title to listOfNotNull(stringResource(kindName(event.`object`)), best, aid)
            }
        }
    val card = modifier.padding(vertical = 4.dp).clip(RoundedCornerShape(20.dp)).background(MaterialTheme.colorScheme.secondaryContainer)
    PanelRow(title, joined(details), onClick = { onPick(highlight.id, highlight.bestUnixMs) }, card, inset = 16.dp)
}

@Composable
private fun Fact(text: String) {
    Text(text = text, modifier = Modifier.padding(vertical = 4.dp), style = MaterialTheme.typography.bodyLarge)
}

@Composable
private fun eveningDate(report: TonightReport): String =
    dateText((report.sunDown ?: report.window).fromUnixMs, LocalConfiguration.current.locales[0], LocalPlaceZone.current)

@Composable
private fun sunText(report: TonightReport): String {
    val sunDown = report.sunDown ?: return stringResource(R.string.tonight_no_sunset)
    val events =
        listOfNotNull(
            sunDown.fromUnixMs.takeIf { it != report.window.fromUnixMs }?.let { stringResource(R.string.tonight_sunset, clockTime(it)) },
            sunDown.untilUnixMs.takeIf { it != report.window.untilUnixMs }?.let { stringResource(R.string.tonight_sunrise, clockTime(it)) },
        )
    return if (events.isEmpty()) stringResource(R.string.tonight_no_sunrise) else joined(events)
}

@Composable
private fun darknessText(dark: TimeSpan?): String {
    if (dark == null) return stringResource(R.string.tonight_not_dark)
    val zone = LocalPlaceZone.current
    val length = Duration.between(nearestMinute(dark.fromUnixMs, zone), nearestMinute(dark.untilUnixMs, zone))
    val number = NumberFormat.getInstance(LocalConfiguration.current.locales[0])
    return stringResource(
        R.string.tonight_dark,
        spanText(dark),
        stringResource(R.string.tonight_dark_length, number.format(length.toHours()), number.format(length.toMinutes() % 60)),
    )
}

@Composable
private fun moonText(
    moon: MoonNight,
    sunGoesDown: Boolean,
): String {
    val percent = NumberFormat.getPercentInstance(LocalConfiguration.current.locales[0])
    val events =
        listOfNotNull(moon.riseUnixMs?.let { it to R.string.tonight_moon_rises }, moon.setUnixMs?.let { it to R.string.tonight_moon_sets })
            .sortedBy { it.first }
            .map { (unixMs, text) -> stringResource(text, clockTime(unixMs)) }
    val staysPut =
        when {
            events.isNotEmpty() -> null
            moon.upUnixMs != null -> stringResource(R.string.tonight_moon_no_set)
            sunGoesDown -> stringResource(R.string.tonight_moon_no_rise)
            else -> null
        }
    return joined(
        listOf(stringResource(phaseName(moon.phase)), stringResource(R.string.tonight_moon_lit, percent.format(moon.illuminated))) +
            events + listOfNotNull(staysPut),
    )
}

@StringRes
private fun planetAid(body: BodyKind): Int? =
    when (body) {
        BodyKind.URANUS -> R.string.tonight_needs_binoculars
        BodyKind.NEPTUNE -> R.string.tonight_needs_telescope
        else -> null
    }

@Composable
private fun spanText(span: TimeSpan): String =
    stringResource(R.string.tonight_from_until, clockTime(span.fromUnixMs), clockTime(span.untilUnixMs))

@Composable
private fun clockTime(unixMs: Long): String = clockTime(unixMs, LocalConfiguration.current.locales[0], LocalPlaceZone.current)

@Composable
private fun joined(parts: List<String>): String =
    parts
        .map { stringResource(R.string.tonight_part, it) }
        .reduce { text, part -> stringResource(R.string.joined_texts, text, part) }

@StringRes
fun phaseName(phase: MoonPhase): Int =
    when (phase) {
        MoonPhase.NEW -> R.string.moon_new
        MoonPhase.WAXING_CRESCENT -> R.string.moon_waxing_crescent
        MoonPhase.FIRST_QUARTER -> R.string.moon_first_quarter
        MoonPhase.WAXING_GIBBOUS -> R.string.moon_waxing_gibbous
        MoonPhase.FULL -> R.string.moon_full
        MoonPhase.WANING_GIBBOUS -> R.string.moon_waning_gibbous
        MoonPhase.LAST_QUARTER -> R.string.moon_last_quarter
        MoonPhase.WANING_CRESCENT -> R.string.moon_waning_crescent
    }

private val previewPasses =
    PassNews.Passes(
        listOf(
            SatellitePass(
                0u,
                SkyObject.Satellite(25_544u, "ISS (ZARYA)", SatelliteKind.STATION),
                hour(6),
                hour(6) + 290_000,
                hour(6) + 150_000,
                48.0,
                270.0,
                180.0,
                -3.2,
                true,
            ),
        ),
    )

private const val HOUR_MS = 3_600_000L
private const val PREVIEW_NOON_MS = 1_797_854_400_000L

private fun hour(afterNoon: Int): Long = PREVIEW_NOON_MS + afterNoon * HOUR_MS

private fun hours(
    from: Int,
    until: Int,
) = TimeSpan(hour(from), hour(until))

private val previewGalaxy = SkyObject.DeepSky(DeepSkyKind.GALAXY, "Andromeda Galaxy", listOf("M 31"), 177.8, 69.7, null)

internal val previewHighlights =
    listOf(
        Highlight(6u, hour(15), SkyEvent.Meeting(BodyKind.MOON, BodyKind.JUPITER, 2.1, covered = false)),
        Highlight(7u, hour(16), SkyEvent.Meeting(BodyKind.MOON, BodyKind.SATURN, 0.1, covered = true)),
        Highlight(50_085u, hour(18), SkyEvent.Shower("Ursids", "Ursa Minor", moonlit = true)),
        Highlight(50_101u, hour(9), SkyEvent.WellPlaced(previewGalaxy, needsAid = false)),
    )
private val winterNight =
    TonightReport(
        window = hours(0, 24),
        sunDown = hours(4, 20),
        dark = hours(6, 18),
        moon = MoonNight(2u, MoonPhase.WAXING_GIBBOUS, 0.93, null, hour(17), hour(4)),
        planets =
            listOf(
                PlanetNight(6u, BodyKind.JUPITER, hours(10, 19), hour(15)),
                PlanetNight(8u, BodyKind.URANUS, hours(5, 15), hour(10)),
                PlanetNight(9u, BodyKind.NEPTUNE, hours(6, 9), hour(7)),
            ),
        highlights = previewHighlights,
    )
private val midnightSun =
    TonightReport(hours(0, 24), null, null, MoonNight(2u, MoonPhase.NEW, 0.01, null, null, null), emptyList(), emptyList())

@Composable
private fun PanelPreview(
    report: TonightReport?,
    passes: PassNews = PassNews.NoData,
) {
    SyzygyTheme { Surface { TonightPanel(report, passes, hour(5), { _, _ -> }, {}, {}, {}) } }
}

@Preview
@Preview(fontScale = 2f)
@Preview(locale = "ar")
@Composable
private fun WinterNightPreview() {
    PanelPreview(winterNight, previewPasses)
}

@Preview
@Preview(fontScale = 2f)
@Preview(locale = "ar")
@Composable
private fun MidnightSunPreview() {
    PanelPreview(midnightSun)
}

@Preview
@Preview(fontScale = 2f)
@Preview(locale = "ar")
@Composable
private fun MissingReportPreview() {
    PanelPreview(null)
}
