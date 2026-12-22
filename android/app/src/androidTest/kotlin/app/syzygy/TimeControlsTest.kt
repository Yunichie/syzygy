package app.syzygy

import android.os.Build
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Command
import app.syzygy.engine.Designation
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.Place
import app.syzygy.engine.Selected
import app.syzygy.engine.SkyObject
import app.syzygy.engine.TimeJump
import app.syzygy.engine.TimeState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.TimeUnit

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
            assertEquals(View.ACCESSIBILITY_LIVE_REGION_POLITE, node(MISSED).liveRegion)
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
    fun landingTimeIsNeverBeforeTheEvent() {
        val times =
            mapOf(
                "2026-12-21T15:53:31Z" to "2026-12-21T15:54:00Z",
                "2026-12-21T15:53:30Z" to "2026-12-21T15:54:00Z",
                "2026-12-21T15:53:29.999Z" to "2026-12-21T15:53:29.999Z",
                "2026-12-21T15:53:02Z" to "2026-12-21T15:53:02Z",
                "2026-12-21T15:53:00Z" to "2026-12-21T15:53:00Z",
            )
        assertEquals(
            times,
            times.mapValues { Instant.ofEpochMilli(landingTime(Instant.parse(it.key).toEpochMilli(), ZoneId.of("UTC"))).toString() },
        )
    }

    @Test
    fun aJumpShowsTheMinuteTheCardShows() {
        withPausedSky(GREENWICH, SHOWN_MS) { sky ->
            val found = CompletableFuture<Long?>()
            sky.findTime(TimeJump.SUNSET, found::complete)
            val foundMs = checkNotNull(found.get(5, TimeUnit.SECONDS))
            assertTrue("${Instant.ofEpochMilli(foundMs)} rounds down", foundMs % 60_000 >= 30_000)
            val sunsetMs = shownAfter("Sunset")
            val resources = InstrumentationRegistry.getInstrumentation().targetContext.resources
            val onCard = eventTime(foundMs, sunsetMs, Locale.getDefault(), ZoneId.systemDefault(), resources)
            val onChip = checkNotNull(chipText())
            assertTrue("$onChip, not $onCard", onChip.endsWith(onCard))
            val nextSunsetMs = shownAfter("Sunset")
            assertTrue("$sunsetMs to $nextSunsetMs", nextSunsetMs - sunsetMs in 82_800_000..90_000_000)
        }
    }

    @Test
    fun missedJumpLeavesTheTimeAlone() {
        withPausedSky(TROMSO, MIDSUMMER_MS) {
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

    @Test
    fun missedJumpNoticeLastsWhileItsQuestionStands() {
        selected = SIRIUS
        withPausedSky(TROMSO, MIDSUMMER_MS) {
            click("Darkness")
            node(MISSED)
            selected = SIRIUS.copy(altitudeDeg = 12.0, setUnixMs = MIDSUMMER_MS)
            node("12° above the horizon in the south")
            node(MISSED)
            for (change in listOf({ selected = VEGA }, { place = SVALBARD })) {
                change()
                assertTrue(eventually { find(MISSED) == null })
                click("Darkness")
                node(MISSED)
            }
        }
    }

    @Test
    fun aLateMissForAnOldQuestionIsIgnored() {
        selected = SIRIUS
        withPausedSky(TROMSO, MIDSUMMER_MS) { sky ->
            for (change in listOf({ selected = VEGA }, { place = SVALBARD })) {
                val held = hold(sky)
                click("Darkness")
                change()
                assertTrue(eventually { composed == place to selected })
                val later = CompletableFuture<Long?>()
                sky.findTime(TimeJump.DARKNESS, later::complete)
                held.countDown()
                assertEquals(null, later.get(5, TimeUnit.SECONDS))
                Thread.sleep(500)
                assertEquals(null, find(MISSED))
            }
        }
    }

    @Test
    fun theNextJumpClearsTheMissedOne() {
        withPausedSky(Place(60.0, 0.0), MIDSUMMER_MS) { sky ->
            click("Darkness")
            node(MISSED)
            val held = hold(sky)
            val before = chipText()
            click("Sunset")
            assertTrue("the notice stayed during the search", eventually { find(MISSED) == null })
            assertEquals(before, chipText())
            held.countDown()
            assertTrue(eventually { chipMoved(before) })
            assertEquals(null, find(MISSED))
            click("Darkness")
            node(MISSED)
            shownAfter("Midnight")
            assertTrue("the notice stayed after Midnight", eventually { find(MISSED) == null })
        }
    }

    private var place by mutableStateOf(GREENWICH)
    private var selected by mutableStateOf<Selected?>(null)
    private var time by mutableStateOf<TimeState?>(null)

    @Volatile private var composed: Pair<Place, Selected?>? = null

    private fun withPausedSky(
        at: Place,
        startMs: Long,
        test: (SkySurfaceView) -> Unit,
    ) {
        place = at
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    SkyScreen(false, GraphicsBackend.AUTO, place, false, selected, time, {}, {}, {}, {}, { time = it })
                    val shown = place to selected
                    SideEffect { composed = shown }
                }
            }
            assertTrue(eventually { time != null })
            clickTimeChip()
            click("Pause")
            assertTrue(eventually { time?.rate == 0.0 })
            lateinit var sky: SkySurfaceView
            scenario.onActivity {
                sky = checkNotNull(it.window.decorView.sky())
                sky.send(Command.SetTime(startMs))
            }
            val start = timeText(startMs, Locale.getDefault(), ZoneId.systemDefault())
            assertTrue(eventually { chipText() == start })
            test(sky)
        }
    }

    private fun hold(sky: SkySurfaceView): CountDownLatch {
        val engineThread = SkySurfaceView::class.java.getDeclaredField("engineThread").apply { isAccessible = true }
        val held = CountDownLatch(1)
        (engineThread.get(sky) as ExecutorService).execute { held.await(10, TimeUnit.SECONDS) }
        return held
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
        const val MIDSUMMER_MS = 1_782_043_200_000L
        val GREENWICH = Place(51.4779, 0.0)
        val TROMSO = Place(69.6, 18.9)
        val SVALBARD = Place(78.2, 15.6)
        val SIRIUS = Selected(SkyObject.Star("Sirius", Designation.Hipparcos(32349u)), -1.46, 29.6, 180.4, null, null, null, true)
        val VEGA = Selected(SkyObject.Star("Vega", Designation.Hipparcos(91262u)), 0.03, 60.0, 90.0, null, null, null, true)
        val LIVE = TimeState(SHOWN_MS, 1.0, true, false)
    }
}
