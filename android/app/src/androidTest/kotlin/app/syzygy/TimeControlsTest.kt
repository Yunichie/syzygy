package app.syzygy

import android.os.Build
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Command
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.Place
import app.syzygy.engine.TimeState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import java.util.concurrent.CopyOnWriteArrayList

@RunWith(AndroidJUnit4::class)
class TimeControlsTest {
    @Test
    fun timeTextShowsDateAndTime() {
        val utc = timeText(SHOWN_MS, Locale.UK, ZoneId.of("UTC"))
        assertTrue(utc, "2026" in utc && "20:30" in utc)
        val jakarta = timeText(SHOWN_MS, Locale.UK, ZoneId.of("Asia/Jakarta"))
        assertTrue(jakarta, "03:30" in jakarta)
        val arabic = timeText(SHOWN_MS, Locale.forLanguageTag("ar-EG"), ZoneId.of("UTC"))
        assertTrue(arabic, arabic.any { it in '\u0660'..'\u0669' })
    }

    @Test
    fun panelSendsCommands() {
        val commands = CopyOnWriteArrayList<Command>()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { MaterialTheme { TimePanel(LIVE, false, false, { commands.add(it) }, {}) } } }
            click("+1 hour")
            click("−1 day")
            click("1 h/s")
            assertTrue(commands.toString(), eventually { commands.size >= 3 })
            assertEquals(listOf(Command.ShiftTime(3_600_000), Command.ShiftTime(-86_400_000), Command.SetRate(3600.0)), commands)
        }
    }

    @Test
    fun nowIsDisabledWhenLive() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { MaterialTheme { TimePanel(LIVE, false, false, {}, {}) } } }
            assertTrue(eventually { !clickable(node("Now")).isEnabled })
            scenario.onActivity { it.setContent { MaterialTheme { TimePanel(LIVE.copy(live = false), false, false, {}, {}) } } }
            assertTrue(eventually { clickable(node("Now")).isEnabled })
        }
    }

    @Test
    fun limitNoticeShows() {
        val notice = InstrumentationRegistry.getInstrumentation().targetContext.getString(R.string.time_limit)
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent { MaterialTheme { TimePanel(TimeState(SHOWN_MS, 0.0, false, true), false, false, {}, {}) } }
            }
            node(notice)
        }
    }

    @Test
    fun nextMidnightInLondon() {
        assertEquals(1_797_897_600_000, nextMidnight(SHOWN_MS, ZoneId.of("Europe/London")))
    }

    @Test
    fun nextMidnightSkippedByDst() {
        assertEquals(1_772_946_000_000, nextMidnight(1_772_902_800_000, ZoneId.of("America/Havana")))
    }

    @Test
    fun jumpChipsReport() {
        val jumps = CopyOnWriteArrayList<Jump>()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { MaterialTheme { TimePanel(LIVE, true, false, {}, { jump -> jumps.add(jump) }) } } }
            for (text in listOf("Sunset", "Darkness", "Midnight", "Moonrise", "Highest")) click(text)
            assertTrue(jumps.toString(), eventually { jumps.size >= 5 })
            assertEquals(listOf(Jump.SUNSET, Jump.DARKNESS, Jump.MIDNIGHT, Jump.MOONRISE, Jump.HIGHEST), jumps)
        }
    }

    @Test
    fun highestNeedsSelection() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            for (selected in listOf(false, true)) {
                scenario.onActivity { it.setContent { MaterialTheme { TimePanel(LIVE, selected, false, {}, {}) } } }
                assertTrue(eventually { clickable(node("Highest")).isEnabled == selected })
            }
        }
    }

    @Test
    fun missedJumpNotice() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { MaterialTheme { TimePanel(LIVE, false, true, {}, {}) } } }
            node(MISSED)
        }
    }

    @Test
    fun jumpsMoveThePausedSky() {
        ActivityScenario.launch(MainActivity::class.java).use {
            clickTimeChip()
            click("Pause")
            assertTrue(eventually { chipMoved("Now") })
            val midnightMs = shownAfter("Midnight")
            assertEquals(midnightMs, nextMidnight(midnightMs - 1, ZoneId.systemDefault()))
            val sunsetMs = shownAfter("Sunset")
            assertTrue("$midnightMs to $sunsetMs", sunsetMs in midnightMs + 1..midnightMs + 95_040_000)
            val nextSunsetMs = shownAfter("Sunset")
            assertTrue("$sunsetMs to $nextSunsetMs", nextSunsetMs - sunsetMs in 82_800_000..90_000_000)
        }
    }

    @Test
    fun missedJumpLeavesTheTimeAlone() {
        val poleWithoutNightfall = Place(if (LocalDate.now().monthValue <= 6) 90.0 else -90.0, 0.0)
        var time by mutableStateOf<TimeState?>(null)
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    SkyScreen(false, GraphicsBackend.AUTO, poleWithoutNightfall, false, null, time, {}, {}, {}, {}, { time = it })
                }
            }
            assertTrue(eventually { time != null })
            clickTimeChip()
            click("Pause")
            assertTrue(eventually { time?.rate == 0.0 })
            val paused = time
            click("Darkness")
            node(MISSED)
            assertEquals(paused, time)
            clickTimeChip()
            assertTrue(eventually { find("Darkness") == null })
            clickTimeChip()
            node("Darkness")
            assertEquals(null, find(MISSED))
            click("Darkness")
            node(MISSED)
            click("+1 hour")
            assertTrue(eventually { find(MISSED) == null })
        }
    }

    private fun timeChip(): AccessibilityNodeInfo? = root()?.first { it.contentDescription?.startsWith("Time: ") == true }

    private fun chipText(): String? = timeChip()?.contentDescription?.removePrefix("Time: ")?.toString()

    private fun chipMoved(before: String?): Boolean = chipText().let { it != null && it != before }

    private fun clickTimeChip() {
        assertTrue(eventually { timeChip()?.let(::clickable)?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true })
    }

    private fun shownAfter(jump: String): Long {
        val before = chipText()
        click(jump)
        assertTrue(jump, eventually { chipMoved(before) })
        val format = DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT).withZone(ZoneId.systemDefault())
        return Instant.from(format.parse(chipText())).toEpochMilli()
    }

    private fun eventually(check: () -> Boolean): Boolean =
        (1..50).any { attempt ->
            if (attempt > 1) Thread.sleep(100)
            check()
        }

    private fun click(text: String) {
        assertTrue(text, clickable(node(text)).performAction(AccessibilityNodeInfo.ACTION_CLICK))
    }

    private fun clickable(node: AccessibilityNodeInfo): AccessibilityNodeInfo =
        generateSequence(node) { it.parent }.firstOrNull { it.isClickable } ?: node

    private fun node(text: String): AccessibilityNodeInfo {
        repeat(50) { attempt ->
            if (attempt > 0) Thread.sleep(100)
            find(text)?.let { return it }
        }
        throw AssertionError("no node reads \"$text\"")
    }

    private fun find(text: String): AccessibilityNodeInfo? = root()?.first { it.text?.toString() == text }

    private fun root(): AccessibilityNodeInfo? {
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) automation.clearCache()
        return automation.rootInActiveWindow
    }

    private fun AccessibilityNodeInfo.first(matches: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? =
        takeIf(matches) ?: (0 until childCount).firstNotNullOfOrNull { getChild(it)?.first(matches) }

    private companion object {
        const val SHOWN_MS = 1_797_885_000_000L
        const val MISSED = "Not in the next day"
        val LIVE = TimeState(SHOWN_MS, 1.0, true, false)
    }
}
