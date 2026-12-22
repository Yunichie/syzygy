package app.syzygy

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.ElevatedAssistChip
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.syzygy.engine.Command
import app.syzygy.engine.TimeState
import java.time.Instant
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.format.DecimalStyle
import java.time.format.FormatStyle
import java.time.temporal.ChronoUnit
import java.util.Locale

val TIME_RATES = listOf(-3600.0, -60.0, 0.0, 1.0, 60.0, 3600.0)

private val RATE_NAMES =
    listOf(
        R.string.time_rate_back_hour,
        R.string.time_rate_back_minute,
        R.string.time_rate_pause,
        R.string.time_rate_real,
        R.string.time_rate_minute,
        R.string.time_rate_hour,
    )

enum class Jump { SUNSET, DARKNESS, MIDNIGHT, MOONRISE, HIGHEST }

private val JUMP_NAMES =
    listOf(
        R.string.jump_sunset,
        R.string.jump_darkness,
        R.string.jump_midnight,
        R.string.jump_moonrise,
        R.string.jump_highest,
    )

private const val HOUR_MS = 3_600_000L
private const val DAY_MS = 86_400_000L

private val SHIFTS =
    listOf(
        R.string.time_minus_day to -DAY_MS,
        R.string.time_minus_hour to -HOUR_MS,
        R.string.time_plus_hour to HOUR_MS,
        R.string.time_plus_day to DAY_MS,
    )

fun timeText(
    unixMs: Long,
    locale: Locale,
    zone: ZoneId,
): String =
    DateTimeFormatter
        .ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT)
        .withLocale(locale)
        .withZone(zone)
        .withDecimalStyle(DecimalStyle.of(locale))
        .format(Instant.ofEpochMilli(unixMs))

fun nextMidnight(
    unixMs: Long,
    zone: ZoneId,
): Long =
    Instant
        .ofEpochMilli(unixMs)
        .atZone(zone)
        .toLocalDate()
        .plusDays(1)
        .atStartOfDay(zone)
        .toInstant()
        .toEpochMilli()

fun nearestMinute(
    unixMs: Long,
    zone: ZoneId,
): ZonedDateTime =
    Instant
        .ofEpochMilli(unixMs)
        .atZone(zone)
        .plusSeconds(30)
        .truncatedTo(ChronoUnit.MINUTES)

fun landingTime(
    foundUnixMs: Long,
    zone: ZoneId,
): Long = maxOf(foundUnixMs, nearestMinute(foundUnixMs, zone).toInstant().toEpochMilli())

@Composable
fun TimeChip(
    time: TimeState,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val locale = LocalConfiguration.current.locales[0]
    val text = if (time.live) stringResource(R.string.time_now) else timeText(time.unixMs, locale, ZoneId.systemDefault())
    val description = stringResource(R.string.time_chip_description, text)
    ElevatedAssistChip(
        onClick = onClick,
        label = { Text(text) },
        modifier = modifier.semantics { contentDescription = description },
    )
}

@Composable
fun TimePanel(
    time: TimeState,
    canJumpToHighest: Boolean,
    missedJump: Boolean,
    onCommand: (Command) -> Unit,
    onJump: (Jump) -> Unit,
    modifier: Modifier = Modifier,
) {
    Surface(
        modifier = modifier,
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((name, byMs) in SHIFTS) {
                    OutlinedButton(onClick = { onCommand(Command.ShiftTime(byMs)) }) { Text(stringResource(name)) }
                }
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((rate, name) in TIME_RATES.zip(RATE_NAMES)) {
                    FilterChip(
                        selected = time.rate == rate,
                        onClick = { onCommand(Command.SetRate(rate)) },
                        label = { Text(stringResource(name)) },
                    )
                }
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for ((jump, name) in Jump.entries.zip(JUMP_NAMES)) {
                    AssistChip(
                        onClick = { onJump(jump) },
                        label = { Text(stringResource(name)) },
                        enabled = jump != Jump.HIGHEST || canJumpToHighest,
                    )
                }
            }
            if (missedJump) {
                Text(
                    text = stringResource(R.string.jump_none),
                    modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            Button(onClick = { onCommand(Command.Now) }, enabled = !time.live) { Text(stringResource(R.string.time_now)) }
            if (time.atLimit) {
                Text(text = stringResource(R.string.time_limit), style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}

private const val PREVIEW_MS = 1_797_885_000_000L
private val live = TimeState(PREVIEW_MS, 1.0, live = true, atLimit = false)
private val shifted = TimeState(PREVIEW_MS + DAY_MS, 1.0, live = false, atLimit = false)
private val fastForward = TimeState(PREVIEW_MS, 3600.0, live = false, atLimit = false)
private val atLimit = TimeState(4_133_980_799_999L, 0.0, live = false, atLimit = true)

@Composable
private fun ChipPreview(time: TimeState) {
    MaterialTheme(colorScheme = darkColorScheme()) {
        TimeChip(time, {})
    }
}

@Composable
private fun PanelPreview(
    time: TimeState,
    canJumpToHighest: Boolean = false,
    missedJump: Boolean = false,
) {
    MaterialTheme(colorScheme = darkColorScheme()) {
        TimePanel(time, canJumpToHighest, missedJump, {}, {})
    }
}

@Preview
@Composable
private fun LiveChipPreview() {
    ChipPreview(live)
}

@Preview(fontScale = 2f)
@Composable
private fun LiveChipLargeFontPreview() {
    ChipPreview(live)
}

@Preview(locale = "ar")
@Composable
private fun LiveChipRightToLeftPreview() {
    ChipPreview(live)
}

@Preview
@Composable
private fun ShiftedChipPreview() {
    ChipPreview(shifted)
}

@Preview(fontScale = 2f)
@Composable
private fun ShiftedChipLargeFontPreview() {
    ChipPreview(shifted)
}

@Preview(locale = "ar")
@Composable
private fun ShiftedChipRightToLeftPreview() {
    ChipPreview(shifted)
}

@Preview
@Composable
private fun LivePanelPreview() {
    PanelPreview(live)
}

@Preview(fontScale = 2f)
@Composable
private fun LivePanelLargeFontPreview() {
    PanelPreview(live)
}

@Preview(locale = "ar")
@Composable
private fun LivePanelRightToLeftPreview() {
    PanelPreview(live)
}

@Preview
@Composable
private fun FastForwardPanelPreview() {
    PanelPreview(fastForward, canJumpToHighest = true)
}

@Preview(fontScale = 2f)
@Composable
private fun FastForwardPanelLargeFontPreview() {
    PanelPreview(fastForward, canJumpToHighest = true)
}

@Preview(locale = "ar")
@Composable
private fun FastForwardPanelRightToLeftPreview() {
    PanelPreview(fastForward, canJumpToHighest = true)
}

@Preview
@Composable
private fun AtLimitPanelPreview() {
    PanelPreview(atLimit)
}

@Preview(fontScale = 2f)
@Composable
private fun AtLimitPanelLargeFontPreview() {
    PanelPreview(atLimit)
}

@Preview(locale = "ar")
@Composable
private fun AtLimitPanelRightToLeftPreview() {
    PanelPreview(atLimit)
}

@Preview
@Composable
private fun MissedJumpPanelPreview() {
    PanelPreview(shifted, missedJump = true)
}

@Preview(fontScale = 2f)
@Composable
private fun MissedJumpPanelLargeFontPreview() {
    PanelPreview(shifted, missedJump = true)
}

@Preview(locale = "ar")
@Composable
private fun MissedJumpPanelRightToLeftPreview() {
    PanelPreview(shifted, missedJump = true)
}
