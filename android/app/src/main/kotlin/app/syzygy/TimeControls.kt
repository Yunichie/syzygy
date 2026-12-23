package app.syzygy

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.ElevatedAssistChip
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.LayoutDirection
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
import kotlin.math.abs
import kotlin.math.ln
import kotlin.math.pow

private val RATES =
    listOf(
        R.string.time_rate_back_hour to -3600.0,
        R.string.time_rate_back_minute to -60.0,
        R.string.time_rate_pause to 0.0,
        R.string.time_rate_real to 1.0,
        R.string.time_rate_minute to 60.0,
        R.string.time_rate_hour to 3600.0,
    )

enum class Jump(
    @param:StringRes val label: Int,
) {
    SUNSET(R.string.jump_sunset),
    DARKNESS(R.string.jump_darkness),
    MIDNIGHT(R.string.jump_midnight),
    MOONRISE(R.string.jump_moonrise),
    HIGHEST(R.string.jump_highest),
}

private const val TEN_MINUTES_MS = 600_000L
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

private data class ScrubStop(
    val speedDpPerS: Double,
    val msPerDp: Double,
)

private val SCRUB_STOPS = listOf(ScrubStop(50.0, 30_000.0), ScrubStop(400.0, 300_000.0), ScrubStop(1_500.0, 7_200_000.0))

fun scrubMsPerDp(speedDpPerS: Float): Double {
    val speed = speedDpPerS.toDouble()
    if (!(speed > SCRUB_STOPS.first().speedDpPerS)) return SCRUB_STOPS.first().msPerDp
    val (slower, faster) =
        SCRUB_STOPS.zipWithNext().firstOrNull { (_, faster) -> speed < faster.speedDpPerS } ?: return SCRUB_STOPS.last().msPerDp
    val share = ln(speed / slower.speedDpPerS) / ln(faster.speedDpPerS / slower.speedDpPerS)
    return slower.msPerDp * (faster.msPerDp / slower.msPerDp).pow(share)
}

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
fun TimeScrubber(
    shownText: String,
    onShift: (Long) -> Unit,
    modifier: Modifier = Modifier,
) {
    val shift by rememberUpdatedState(onShift)
    val later = if (LocalLayoutDirection.current == LayoutDirection.Ltr) 1 else -1
    var rolledPx by remember { mutableFloatStateOf(0f) }
    val tickColor = MaterialTheme.colorScheme.onSurfaceVariant
    val description = stringResource(R.string.time_scrubber)
    val actions =
        listOf(R.string.time_later to TEN_MINUTES_MS, R.string.time_earlier to -TEN_MINUTES_MS).map { (name, byMs) ->
            CustomAccessibilityAction(stringResource(name)) {
                onShift(byMs)
                true
            }
        }
    Column(
        modifier =
            modifier.fillMaxWidth().clearAndSetSemantics {
                contentDescription = description
                stateDescription = shownText
                customActions = actions
            },
        verticalArrangement = Arrangement.spacedBy(8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(text = shownText, textAlign = TextAlign.Center, style = MaterialTheme.typography.titleMedium)
        Spacer(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .height(48.dp)
                    .clip(MaterialTheme.shapes.small)
                    .background(MaterialTheme.colorScheme.surfaceContainerHighest)
                    .pointerInput(later) {
                        val velocity = VelocityTracker()
                        var finger: PointerId? = null
                        var leftoverMs = 0.0
                        detectHorizontalDragGestures { change, draggedPx ->
                            if (change.id != finger) {
                                finger = change.id
                                velocity.resetTracking()
                            }
                            velocity.addPointerInputChange(change)
                            val speedDpPerS = abs(velocity.calculateVelocity().x).toDp().value
                            val shiftMs = leftoverMs + later * draggedPx.toDp().value * scrubMsPerDp(speedDpPerS)
                            val wholeMs = shiftMs.toLong()
                            leftoverMs = shiftMs - wholeMs
                            rolledPx += draggedPx
                            shift(wholeMs)
                        }
                    }.drawBehind {
                        val stepPx = 10.dp.toPx()
                        val patternPx = 5 * stepPx
                        val startPx = rolledPx.mod(patternPx) - patternPx
                        for (tick in 0..((size.width + patternPx) / stepPx).toInt()) {
                            val x = startPx + tick * stepPx
                            val reach = Offset(0f, (if (tick % 5 == 0) 14.dp else 8.dp).toPx())
                            val middle = Offset(x, center.y)
                            drawLine(tickColor, middle - reach, middle + reach, 2.dp.toPx())
                        }
                    },
        )
    }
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
    var expanded by rememberSaveable { mutableStateOf(false) }
    Surface(
        modifier = modifier,
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            TimeScrubber(
                shownText = timeText(time.unixMs, LocalConfiguration.current.locales[0], ZoneId.systemDefault()),
                onShift = { onCommand(Command.ShiftTime(it)) },
            )
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Button(onClick = { onCommand(Command.Now) }, enabled = !time.live) { Text(stringResource(R.string.time_now)) }
                TextButton(onClick = { expanded = !expanded }) {
                    Text(stringResource(if (expanded) R.string.time_less else R.string.time_more))
                }
            }
            if (expanded) MoreTimeControls(time, canJumpToHighest, onCommand, onJump)
            if (missedJump) {
                Text(
                    text = stringResource(R.string.jump_none),
                    modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            if (time.atLimit) {
                Text(text = stringResource(R.string.time_limit), style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}

@Composable
private fun MoreTimeControls(
    time: TimeState,
    canJumpToHighest: Boolean,
    onCommand: (Command) -> Unit,
    onJump: (Jump) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((name, byMs) in SHIFTS) {
                OutlinedButton(onClick = { onCommand(Command.ShiftTime(byMs)) }) { Text(stringResource(name)) }
            }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((name, rate) in RATES) {
                FilterChip(
                    selected = time.rate == rate,
                    onClick = { onCommand(Command.SetRate(rate)) },
                    label = { Text(stringResource(name)) },
                )
            }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (jump in Jump.entries) {
                AssistChip(
                    onClick = { onJump(jump) },
                    label = { Text(stringResource(jump.label)) },
                    enabled = jump != Jump.HIGHEST || canJumpToHighest,
                )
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
    missedJump: Boolean = false,
) {
    MaterialTheme(colorScheme = darkColorScheme()) {
        TimePanel(time, false, missedJump, {}, {})
    }
}

@Composable
private fun MorePreview(time: TimeState) {
    MaterialTheme(colorScheme = darkColorScheme()) {
        Surface { MoreTimeControls(time, canJumpToHighest = true, onCommand = {}, onJump = {}) }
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
private fun FastForwardMorePreview() {
    MorePreview(fastForward)
}

@Preview(fontScale = 2f)
@Composable
private fun FastForwardMoreLargeFontPreview() {
    MorePreview(fastForward)
}

@Preview(locale = "ar")
@Composable
private fun FastForwardMoreRightToLeftPreview() {
    MorePreview(fastForward)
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
