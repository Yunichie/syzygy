package app.syzygy

import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.syzygy.engine.BodyKind
import app.syzygy.engine.DeepSkyKind
import app.syzygy.engine.Highlight
import app.syzygy.engine.MoonNight
import app.syzygy.engine.MoonPhase
import app.syzygy.engine.PlanetNight
import app.syzygy.engine.SkyEvent
import app.syzygy.engine.SkyObject
import app.syzygy.engine.TimeSpan
import app.syzygy.engine.TonightReport
import java.text.NumberFormat
import java.time.Duration
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.DecimalStyle
import java.time.format.FormatStyle

@Composable
fun TonightPanel(
    report: TonightReport?,
    onPick: (id: UInt, unixMs: Long) -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    BackHandler(onBack = onClose)
    val title = stringResource(R.string.tonight)
    Surface(modifier = modifier.semantics { paneTitle = title }, shape = MaterialTheme.shapes.medium, tonalElevation = 3.dp) {
        Column(modifier = Modifier.padding(horizontal = 8.dp, vertical = 4.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f).padding(8.dp).semantics(mergeDescendants = true) { heading() }) {
                    Text(stringResource(R.string.tonight), style = MaterialTheme.typography.titleLarge)
                    report?.let { Text(eveningDate(it), style = MaterialTheme.typography.bodyMedium) }
                }
                TextButton(onClick = onClose) { Text(stringResource(R.string.close)) }
            }
            Column(modifier = Modifier.verticalScroll(rememberScrollState())) {
                if (report == null) {
                    Fact(stringResource(R.string.tonight_unavailable))
                } else {
                    if (report.highlights.isNotEmpty()) {
                        Text(
                            text = stringResource(R.string.highlights),
                            modifier = Modifier.padding(8.dp).semantics { heading() },
                            color = MaterialTheme.colorScheme.primary,
                            style = MaterialTheme.typography.titleSmall,
                        )
                        for (highlight in report.highlights) HighlightRow(highlight, onPick)
                        HorizontalDivider(modifier = Modifier.padding(8.dp))
                    }
                    Fact(sunText(report))
                    Fact(darknessText(report.dark))
                    PanelRow(
                        title = stringResource(bodyName(BodyKind.MOON)),
                        details = moonText(report.moon, sunGoesDown = report.sunDown != null),
                        onClick = report.moon.upUnixMs?.let { { onPick(report.moon.id, it) } },
                    )
                    for (planet in report.planets) {
                        PanelRow(
                            title = stringResource(bodyName(planet.body)),
                            details = planetText(planet),
                            onClick = { onPick(planet.id, planet.bestUnixMs) },
                        )
                    }
                    if (report.planets.isEmpty()) Fact(stringResource(R.string.tonight_no_planets))
                }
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
    PanelRow(title, joined(details), onClick = { onPick(highlight.id, highlight.bestUnixMs) }, modifier)
}

@Composable
private fun Fact(text: String) {
    Text(text = text, modifier = Modifier.padding(8.dp), style = MaterialTheme.typography.bodyLarge)
}

@Composable
private fun eveningDate(report: TonightReport): String {
    val locale = LocalConfiguration.current.locales[0]
    return DateTimeFormatter
        .ofLocalizedDate(FormatStyle.MEDIUM)
        .withLocale(locale)
        .withZone(ZoneId.systemDefault())
        .withDecimalStyle(DecimalStyle.of(locale))
        .format(Instant.ofEpochMilli((report.sunDown ?: report.window).fromUnixMs))
}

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
    val zone = ZoneId.systemDefault()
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
        listOfNotNull(moon.riseUnixMs?.let { it to R.string.card_rises }, moon.setUnixMs?.let { it to R.string.card_sets })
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

@Composable
private fun planetText(planet: PlanetNight): String {
    val aid =
        when (planet.body) {
            BodyKind.URANUS -> stringResource(R.string.tonight_needs_binoculars)
            BodyKind.NEPTUNE -> stringResource(R.string.tonight_needs_telescope)
            else -> null
        }
    return joined(listOfNotNull(spanText(planet.seen), aid))
}

@Composable
private fun spanText(span: TimeSpan): String =
    stringResource(R.string.tonight_from_until, clockTime(span.fromUnixMs), clockTime(span.untilUnixMs))

@Composable
private fun clockTime(unixMs: Long): String = clockTime(unixMs, LocalConfiguration.current.locales[0], ZoneId.systemDefault())

@Composable
private fun joined(parts: List<String>): String =
    parts
        .map { stringResource(R.string.tonight_part, it) }
        .reduce { text, part -> stringResource(R.string.joined_texts, text, part) }

@StringRes
private fun phaseName(phase: MoonPhase): Int =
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
private fun PanelPreview(report: TonightReport?) {
    SyzygyTheme { TonightPanel(report, { _, _ -> }, {}) }
}

@Preview
@Preview(fontScale = 2f)
@Preview(locale = "ar")
@Composable
private fun WinterNightPreview() {
    PanelPreview(winterNight)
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
