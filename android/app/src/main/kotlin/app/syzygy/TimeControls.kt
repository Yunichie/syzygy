package app.syzygy

import android.animation.ValueAnimator
import android.icu.text.DateFormat
import android.icu.util.TimeZone
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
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
import java.time.format.TextStyle
import java.time.temporal.ChronoUnit
import java.util.Date
import java.util.Locale
import kotlin.math.abs
import kotlin.math.ln
import kotlin.math.pow

private val RATES =
    listOf(
        Triple(R.drawable.ic_back_hour, R.string.time_rate_back_hour, -3600.0),
        Triple(R.drawable.ic_back_minute, R.string.time_rate_back_minute, -60.0),
        Triple(R.drawable.ic_pause, R.string.time_rate_pause, 0.0),
        Triple(R.drawable.ic_real_time, R.string.time_rate_real, 1.0),
        Triple(R.drawable.ic_forward_minute, R.string.time_rate_minute, 60.0),
        Triple(R.drawable.ic_forward_hour, R.string.time_rate_hour, 3600.0),
    )

enum class Jump(
    @param:DrawableRes val icon: Int,
    @param:StringRes val label: Int,
) {
    SUNSET(R.drawable.ic_sunset, R.string.jump_sunset),
    DARKNESS(R.drawable.ic_darkness, R.string.jump_darkness),
    MIDNIGHT(R.drawable.ic_midnight, R.string.jump_midnight),
    MOONRISE(R.drawable.ic_moonrise, R.string.jump_moonrise),
    HIGHEST(R.drawable.ic_highest, R.string.jump_highest),
}

private const val TEN_MINUTES_MS = 600_000L
private const val DAY_MS = 86_400_000L

private val SHIFTS =
    listOf(
        R.string.time_minus_day to -DAY_MS,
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

fun shortTimeText(
    unixMs: Long,
    locale: Locale,
    zone: ZoneId,
): String =
    DateFormat
        .getInstanceForSkeleton("MMMdjmm", locale)
        .apply { timeZone = TimeZone.getTimeZone(zone.id) }
        .format(Date(unixMs))

fun dateText(
    unixMs: Long,
    locale: Locale,
    zone: ZoneId,
): String =
    DateTimeFormatter
        .ofLocalizedDate(FormatStyle.MEDIUM)
        .withLocale(locale)
        .withDecimalStyle(DecimalStyle.of(locale))
        .format(nearestMinute(unixMs, zone))

fun dayOf(
    unixMs: Long,
    zone: ZoneId,
): LongRange {
    val date = Instant.ofEpochMilli(unixMs).atZone(zone).toLocalDate()
    val (from, until) = listOf(date, date.plusDays(1)).map { it.atStartOfDay(zone).toInstant().toEpochMilli() }
    return from..<until
}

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
): Long =
    nearestMinute(foundUnixMs, zone)
        .toInstant()
        .toEpochMilli()
        .coerceIn(foundUnixMs, dayOf(foundUnixMs, zone).last)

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
fun TimeScrubber(
    shownText: String,
    onShift: (Long) -> Unit,
    modifier: Modifier = Modifier,
) {
    val shift by rememberUpdatedState(onShift)
    val later = if (LocalLayoutDirection.current == LayoutDirection.Ltr) 1 else -1
    var rolledPx by remember { mutableFloatStateOf(0f) }
    val tickColor = MaterialTheme.colorScheme.onSurfaceVariant
    val needleColor = MaterialTheme.colorScheme.onSurface
    val description = stringResource(R.string.time_scrubber)
    val actions =
        listOf(R.string.time_later to TEN_MINUTES_MS, R.string.time_earlier to -TEN_MINUTES_MS).map { (name, byMs) ->
            CustomAccessibilityAction(stringResource(name)) {
                onShift(byMs)
                true
            }
        }
    Spacer(
        modifier
            .fillMaxWidth()
            .height(56.dp)
            .clearAndSetSemantics {
                contentDescription = description
                stateDescription = shownText
                customActions = actions
            }.pointerInput(later) {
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
                val stepPx = 12.dp.toPx()
                val startPx = (center.x + rolledPx).mod(stepPx) - stepPx
                val reach = Offset(0f, 9.dp.toPx())
                for (tick in 0..(size.width / stepPx).toInt() + 1) {
                    val x = startPx + tick * stepPx
                    val fromEdge = (minOf(x, size.width - x) / (size.width * 0.22f)).coerceIn(0f, 1f)
                    drawLine(
                        tickColor.copy(alpha = tickColor.alpha * fromEdge),
                        Offset(x, center.y) - reach,
                        Offset(x, center.y) + reach,
                        1.5.dp.toPx(),
                    )
                }
                val needle = Offset(0f, 22.dp.toPx())
                drawLine(needleColor, center - needle, center + needle, 3.dp.toPx(), StrokeCap.Round)
            },
    )
}

@Composable
fun TimePanel(
    time: TimeState,
    missedJump: Boolean,
    onCommand: (Command) -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val locale = LocalConfiguration.current.locales[0]
    val zone = LocalPlaceZone.current
    val date = dateText(time.unixMs, locale, zone)
    val details =
        if (zone == ZoneId.systemDefault()) {
            date
        } else {
            stringResource(R.string.joined_texts, date, zone.getDisplayName(TextStyle.FULL, locale))
        }
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SheetHead(clockTime(time.unixMs, locale, zone), details, onClose)
        TimeScrubber(shownText = timeText(time.unixMs, locale, zone), onShift = { onCommand(Command.ShiftTime(it)) })
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for ((name, byMs) in SHIFTS) {
                SheetButton(stringResource(name), onClick = { onCommand(Command.ShiftTime(byMs)) }, Modifier.weight(1f))
            }
            Button(onClick = {
                onCommand(Command.Now(ValueAnimator.areAnimatorsEnabled()))
            }, Modifier.weight(1f).heightIn(min = 48.dp), enabled = !time.live) {
                Text(stringResource(R.string.time_now))
            }
        }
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

@Composable
fun MoreTimeControls(
    time: TimeState,
    canJumpToHighest: Boolean,
    onCommand: (Command) -> Unit,
    onJump: (Jump) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(modifier) {
        SectionTitle(R.string.time_jump)
        IconOptions(Jump.entries, Jump.entries.size) { jump ->
            val enabled = jump != Jump.HIGHEST || canJumpToHighest
            IconOption(jump.icon, jump.label, enabled, Modifier.clickable(enabled, role = Role.Button) { onJump(jump) })
        }
        SectionTitle(R.string.time_speed)
        IconOptions(RATES, RATES.size / 2) { (icon, name, rate) ->
            val chosen = time.rate == rate
            IconOption(icon, name, chosen, Modifier.selectable(chosen, role = Role.RadioButton) { onCommand(Command.SetRate(rate)) })
        }
    }
}

private const val PREVIEW_MS = 1_797_885_000_000L
private val live = TimeState(PREVIEW_MS, 1.0, live = true, atLimit = false)
private val fastForward = TimeState(PREVIEW_MS, 3600.0, live = false, atLimit = false)
private val atLimit = TimeState(4_133_980_799_999L, 0.0, live = false, atLimit = true)

@Composable
private fun PanelPreview(
    time: TimeState,
    missedJump: Boolean = false,
) {
    SyzygyTheme {
        Surface { TimePanel(time, missedJump, {}, {}) }
    }
}

@Composable
private fun MorePreview(
    time: TimeState,
    night: Boolean = false,
) {
    SyzygyTheme(night) {
        Surface { MoreTimeControls(time, canJumpToHighest = true, onCommand = {}, onJump = {}) }
    }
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

@Preview
@Composable
private fun FastForwardMoreNightPreview() {
    MorePreview(fastForward, night = true)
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
    PanelPreview(fastForward, missedJump = true)
}

@Preview(fontScale = 2f)
@Composable
private fun MissedJumpPanelLargeFontPreview() {
    PanelPreview(fastForward, missedJump = true)
}

@Preview(locale = "ar")
@Composable
private fun MissedJumpPanelRightToLeftPreview() {
    PanelPreview(fastForward, missedJump = true)
}
