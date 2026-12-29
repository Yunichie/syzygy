package app.syzygy

import android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_BACK
import android.animation.ValueAnimator
import android.graphics.PointF
import android.graphics.Rect
import android.os.Build
import android.os.SystemClock
import android.view.Choreographer
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.core.view.accessibility.AccessibilityNodeInfoCompat
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.BodyKind
import app.syzygy.engine.Command
import app.syzygy.engine.Designation
import app.syzygy.engine.Details
import app.syzygy.engine.GlassLens
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.Place
import app.syzygy.engine.Selected
import app.syzygy.engine.SkyEngine
import app.syzygy.engine.SkyEvent
import app.syzygy.engine.SkyLayer
import app.syzygy.engine.SkyObject
import app.syzygy.engine.TimeJump
import app.syzygy.engine.TimeState
import app.syzygy.engine.TonightReport
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import java.util.concurrent.BlockingQueue
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.math.abs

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
            scenario.onActivity { it.setContent { MaterialTheme { TimePanels(LIVE, onCommand = { commands.add(it) }) } } }
            click("+1 day")
            click("−1 day")
            click("1 h/s")
            assertTrue(commands.toString(), eventually { commands.size >= 3 })
            assertEquals(listOf(Command.ShiftTime(86_400_000), Command.ShiftTime(-86_400_000), Command.SetRate(3600.0)), commands)
        }
    }

    @Test
    fun nowIsDisabledWhenLive() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { MaterialTheme { TimePanels(LIVE) } } }
            assertTrue(eventually { !clickable(node("Now")).isEnabled })
            scenario.onActivity { it.setContent { MaterialTheme { TimePanels(LIVE.copy(live = false)) } } }
            assertTrue(eventually { clickable(node("Now")).isEnabled })
        }
    }

    @Test
    fun theTimeSheetStartsLow() {
        ActivityScenario.launch(MainActivity::class.java).use {
            clickTimeChip()
            node("Now")
            node("−1 day")
            for (hidden in listOf("Pause", "Sunset")) assertEquals(null, find(hidden))
            openMore()
            for (shown in listOf("Pause", "1 h/s", "Sunset", "Highest")) node(shown)
        }
    }

    @Test
    fun noticesShowWhileShort() {
        val limit = InstrumentationRegistry.getInstrumentation().targetContext.getString(R.string.time_limit)
        withTimePanel(TimeState(SHOWN_MS, 0.0, live = false, atLimit = true), missedJump = true) {
            node(limit)
            node(MISSED)
        }
    }

    @Test
    fun aMissedJumpIsReportedAboveTheJumps() {
        withTimePanel(LIVE, missedJump = true) {
            val (jump, notice) = listOf("Darkness", MISSED).map { Rect().also(node(it)::getBoundsInScreen) }
            assertTrue("$notice is below $jump", notice.bottom <= jump.top)
        }
    }

    @Test
    fun nowStopsFastForwardWhileShort() {
        val commands = CopyOnWriteArrayList<Command>()
        withTimePanel(TimeState(SHOWN_MS, 3600.0, live = false, atLimit = false), onCommand = commands::add) {
            click("Now")
            assertTrue(eventually { commands == listOf(Command.Now(animated = true)) })
        }
    }

    @Test
    fun scrubbingLeavesHalfTheSkyVisible() {
        withPausedSky(GREENWICH, SHOWN_MS) { sky ->
            val handle = node("Drag handle")
            assertTrue(handle.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_COLLAPSE.id))
            val half = sky.height / 2f
            assertTrue("the sheet covers half the sky", eventually { Rect().also(node("Drag handle")::getBoundsInScreen).top > half })
        }
    }

    @Test
    fun jumpChipsReport() {
        val jumps = CopyOnWriteArrayList<Jump>()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    MaterialTheme {
                        TimePanels(LIVE, hasSelection = true, onJump = { jump ->
                            jumps.add(jump)
                        })
                    }
                }
            }
            for (text in listOf("Sunset", "Darkness", "Midnight", "Moonrise", "Highest")) click(text)
            assertTrue(jumps.toString(), eventually { jumps.size >= 5 })
            assertEquals(listOf(Jump.SUNSET, Jump.DARKNESS, Jump.MIDNIGHT, Jump.MOONRISE, Jump.HIGHEST), jumps)
        }
    }

    @Test
    @Suppress("DEPRECATION")
    fun theChosenSpeedIsMarked() {
        withTimePanel(TimeState(SHOWN_MS, 3600.0, live = false, atLimit = false)) {
            val speeds = listOf("−1 h/s", "−1 min/s", "Pause", "Real time", "1 min/s", "1 h/s")
            assertEquals(
                listOf("1 h/s"),
                speeds.filter { speed ->
                    generateSequence(node(speed)) { it.parent }.first { it.isCheckable }.isChecked
                },
            )
        }
    }

    @Test
    fun highestNeedsSelection() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            var hasSelection by mutableStateOf(false)
            scenario.onActivity { it.setContent { MaterialTheme { TimePanels(LIVE, hasSelection) } } }
            for (selected in listOf(false, true)) {
                hasSelection = selected
                assertTrue(eventually { clickable(node("Highest")).isEnabled == selected })
            }
        }
    }

    @Test
    fun missedJumpNotice() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { MaterialTheme { TimePanels(LIVE, missedJump = true) } } }
            assertEquals(View.ACCESSIBILITY_LIVE_REGION_POLITE, node(MISSED).liveRegion)
        }
    }

    @Test
    fun draggingMovesTime() {
        withScrubber { shifts ->
            drag(6, 1f)
            assertEquals(emptyList<Long>(), shifts)
            for (towards in listOf(1, -1)) {
                shifts.clear()
                drag(24, towards * 10 * DENSITY)
                val released = shifts.toList()
                val expectedMs = towards * 300_000.0 * draggedDp(24 * 10 * DENSITY)
                assertEquals(expectedMs, released.sum().toDouble(), abs(expectedMs) / 10)
                awaitFrames()
                assertEquals("time moved on after the finger lifted", released, shifts)
            }
        }
    }

    @Test
    fun slowDragsAddUp() {
        withScrubber { shifts ->
            for (towards in listOf(1, -1)) {
                shifts.clear()
                drag(60, towards * 2.5f)
                assertTrue("${shifts.size} shifts", shifts.size > 50)
                assertEquals(towards * 30_000.0 * draggedDp(60 * 2.5f), shifts.sum().toDouble(), 5.0)
            }
        }
    }

    @Test
    fun swappingFingersKeepsTheSpeed() {
        withScrubber { shifts ->
            val strip = strip()
            val y = strip.bottom - 40f
            val first = strip.centerX() - 100 * DENSITY
            val second = strip.centerX() + 100 * DENSITY
            val startMs = SystemClock.uptimeMillis() - 60 * STEP_MS
            val secondFinger = 1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT

            touch(MotionEvent.ACTION_DOWN, startMs, 0, 0 to PointF(first, y))
            touch(MotionEvent.ACTION_POINTER_DOWN or secondFinger, startMs, 0, 0 to PointF(first, y), 1 to PointF(second, y))
            for (step in 1..30) {
                touch(MotionEvent.ACTION_MOVE, startMs, step, 0 to PointF(first + step * 2.5f, y), 1 to PointF(second, y))
            }
            touch(MotionEvent.ACTION_POINTER_UP, startMs, 30, 0 to PointF(first + 30 * 2.5f, y), 1 to PointF(second, y))
            val swappedAt = shifts.size
            for (step in 31..60) touch(MotionEvent.ACTION_MOVE, startMs, step, 1 to PointF(second + (step - 30) * 2.5f, y))
            touch(MotionEvent.ACTION_UP, startMs, 60, 1 to PointF(second + 30 * 2.5f, y))

            assertTrue("the second finger moved nothing", shifts.size > swappedAt)
            assertEquals(30_000.0 * draggedDp(60 * 2.5f), shifts.sum().toDouble(), 5.0)
        }
    }

    @Test
    fun dragDirectionMirrorsInArabic() {
        withScrubber(LayoutDirection.Rtl) { shifts ->
            drag(24, -10 * DENSITY)
            assertTrue("$shifts", shifts.isNotEmpty() && shifts.all { it > 0 })
            shifts.clear()
            drag(24, 10 * DENSITY)
            assertTrue("$shifts", shifts.isNotEmpty() && shifts.all { it < 0 })
        }
    }

    @Test
    fun verticalDragStillScrolls() {
        val scroll = ScrollState(0)
        withScrubber(modifier = Modifier.height(120.dp).verticalScroll(scroll)) { shifts ->
            drag(20, 2f, -10f)
            assertTrue("the panel stayed at ${scroll.value}", eventually { scroll.value > 0 })
            assertEquals(emptyList<Long>(), shifts)
        }
    }

    @Test
    fun scrubbingStopsAtTheYearLimit() {
        val notice = InstrumentationRegistry.getInstrumentation().targetContext.getString(R.string.time_limit)
        withPausedSky(GREENWICH, LAST_DAY_MS) {
            assertEquals(null, find(notice))
            repeat(2) {
                drag(12, 54f)
                assertTrue("stopped at $time", eventually { time?.unixMs == LAST_MINUTE_MS && time?.atLimit == true })
                node(notice)
            }
            drag(12, -54f)
            assertTrue("stuck at $time", eventually { time?.let { it.unixMs < LAST_MINUTE_MS && !it.atLimit } == true })
            assertTrue(eventually { find(notice) == null })
        }
    }

    @Test
    fun screenReaderActionsShiftTime() {
        withScrubber { shifts ->
            val scrubber = scrubber()
            val shown = timeText(SHOWN_MS, Locale.getDefault(), ZoneId.systemDefault())
            assertEquals(shown, AccessibilityNodeInfoCompat.wrap(scrubber).stateDescription?.toString())
            assertEquals("the time is read twice", null, find(shown))
            for (name in listOf("10 minutes later", "10 minutes earlier")) {
                assertTrue(name, scrubber.performAction(scrubber.actionList.first { it.label == name }.id))
            }
            assertTrue("$shifts", eventually { shifts.size >= 2 })
            assertEquals(listOf(600_000L, -600_000L), shifts)
        }
    }

    @Test
    fun jumpsMoveThePausedSky() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            clickTimeChip()
            openMore()
            click("Pause")
            assertTrue(eventually { chipMoved("Now") })
            lateinit var sky: SkySurfaceView
            scenario.onActivity { sky = checkNotNull(it.window.decorView.sky()) }
            val midnightMs = shownAfter(sky, "Midnight")
            val day = dayOf(midnightMs, ZoneId.systemDefault())
            assertEquals(day.first, midnightMs)
            val sunsetMs = shownAfter(sky, "Sunset")
            assertTrue("$midnightMs to $sunsetMs", sunsetMs in day)
        }
    }

    @Test
    fun jumpsStayInTheShownDay() {
        val date = { unixMs: Long -> Instant.ofEpochMilli(unixMs).atZone(ZoneId.systemDefault()).toLocalDate() }
        withPausedSky(GREENWICH, SHOWN_MS) { sky ->
            val jumps = listOf("Midnight", "Sunset", "Midnight", "Darkness", "Sunset")
            assertEquals(jumps.map { it to date(SHOWN_MS) }, jumps.map { it to date(shownAfter(sky, it)) })
        }
    }

    @Test
    fun aJumpShowsTheMinuteTheCardShows() {
        withPausedSky(GREENWICH, Instant.parse("2026-12-22T12:00:00Z").toEpochMilli()) { sky ->
            val found = CompletableFuture<Long?>()
            sky.findTime(TimeJump.SUNSET, ZoneId.systemDefault(), found::complete)
            val foundMs = checkNotNull(found.get(30, TimeUnit.SECONDS))
            assertTrue("${Instant.ofEpochMilli(foundMs)} rounds down", foundMs % 60_000 >= 30_000)
            val sunsetMs = shownAfter(sky, "Sunset")
            val resources = InstrumentationRegistry.getInstrumentation().targetContext.resources
            val onCard = eventTime(foundMs, sunsetMs, Locale.getDefault(), ZoneId.systemDefault(), resources)
            val onChip = checkNotNull(chipText())
            assertTrue("$onChip, not $onCard", onChip.endsWith(onCard))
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
            openMore()
            node("Darkness")
            assertEquals(null, find(MISSED))
            click("Darkness")
            node(MISSED)
            click("+1 day")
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
            assertTrue(eventually { composed == place to selected })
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
                sky.findTime(TimeJump.DARKNESS, ZoneId.systemDefault(), later::complete)
                held.countDown()
                assertEquals(null, later.get(30, TimeUnit.SECONDS))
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
            shownAfter(sky, "Midnight")
            assertTrue("the notice stayed after Midnight", eventually { find(MISSED) == null })
        }
    }

    @Test
    fun closingTheTimeSheetBringsTheCardBack() {
        withAnimationsScaled(0) {
            selected = SIRIUS
            withPausedSky(GREENWICH, SHOWN_MS) {
                val highPx = strip().top
                drag(10, 0f, 10 * DENSITY)
                assertTrue("the sheet stayed high", eventually { strip().top > highPx + 100 * DENSITY })
                drag(10, 0f, 10 * DENSITY)
                isGone("Now")
                node("Centre")
            }
        }
    }

    @Test
    fun aTappedObjectShowsItsCardInPlaceOfAnyPanel() {
        withPausedSky(SIRIUS_DUE_SOUTH_AT_30_DEG, SIRIUS_TRANSIT_MS, { selected = it }) { sky ->
            val tapSirius = { sky.post { sky.send(Command.Select(sky.width / 2f, sky.height / 2f)) } }
            tapSirius()
            node("Centre")
            isGone("Now")
            clickTimeChip()
            node("Now")
            isGone("Centre")
            tapSirius()
            node("Centre")
            isGone("Now")
            openTonight()
            isGone("Centre")
            tapSirius()
            node("Centre")
            isGone("Moon")
        }
    }

    @Test
    fun aTapOnEmptySkyKeepsTheTimeOpen() {
        withAnimationsScaled(0) {
            withPausedSky(SIRIUS_DUE_SOUTH_AT_30_DEG, SIRIUS_TRANSIT_MS, { selected = it }) { sky ->
                sky.post { sky.send(Command.Select(sky.width / 2f, sky.height - 1f)) }
                awaitFrames()
                assertTrue(eventually { queued(sky).isEmpty() })
                engineThread(sky).submit {}.get(30, TimeUnit.SECONDS)
                Thread.sleep(500)
                assertTrue("the time left", find("Now") != null)
            }
        }
    }

    @Test
    fun theShownTimeIsAWholeMinute() {
        withPausedSky(GREENWICH, SHOWN_MS) { sky ->
            sky.post { sky.send(Command.SetTime(SHOWN_MS + 105_000, animated = false)) }
            assertTrue(eventually { time?.unixMs != SHOWN_MS })
            assertEquals(SHOWN_MS + 60_000, time?.unixMs)
        }
    }

    @Test
    fun midnightTwiceInARowIsOneMidnight() {
        withPausedSky(GREENWICH, SHOWN_MS) {
            val midnightMs = dayOf(SHOWN_MS, ZoneId.systemDefault()).first
            click("Midnight")
            assertTrue(eventually { time?.unixMs != SHOWN_MS })
            click("Midnight")
            assertTrue(eventually { time?.unixMs == midnightMs })
            Thread.sleep(1_000)
            assertEquals(midnightMs, time?.unixMs)
        }
    }

    @Test
    fun aJumpPassesTheTimesBetween() {
        withPausedSky(GREENWICH, SHOWN_MS) { sky ->
            val seen = CopyOnWriteArrayList<Long>()
            onTime = { seen.add(it.unixMs) }
            val midnightMs = dayOf(SHOWN_MS, ZoneId.systemDefault()).first
            val passed =
                (1..5).any {
                    sky.post { sky.send(Command.SetTime(SHOWN_MS, animated = false)) }
                    assertTrue("$seen", eventually { time?.unixMs == SHOWN_MS })
                    seen.clear()
                    click("Midnight")
                    assertTrue("$seen", eventually { seen.lastOrNull() == midnightMs })
                    assertEquals(seen.sortedDescending(), seen.toList())
                    seen.first() in midnightMs + 1..<SHOWN_MS
                }
            assertTrue("$seen", passed)
        }
    }

    @Test
    fun layersFadeUnlessAnimationsAreOff() {
        for (scale in listOf(1, 0)) {
            withAnimationsScaled(scale) {
                withPausedSky(GREENWICH, SHOWN_MS) { sky ->
                    assertTrue(eventually { ValueAnimator.areAnimatorsEnabled() == (scale != 0) })
                    val held = hold(sky)
                    sky.post { sky.setOptions(SkyOptions(ground = false)) }
                    val switched = Command.SetLayer(SkyLayer.GROUND, on = false, animated = scale != 0)
                    assertTrue("${queued(sky)}", eventually { switched in queued(sky) })
                    held.countDown()
                }
            }
        }
    }

    @Test
    fun centreJumpsWithoutAnimations() {
        withSiriusOffCentre { sky ->
            clickTimeChip()
            node("Centre")
            val held = hold(sky)
            click("Centre")
            assertTrue(eventually { queued(sky).lastOrNull() == Command.Centre(animated = false) })
            held.countDown()
            openTime()
            shownAfter(sky, "+1 day")
            assertEquals(SIRIUS.`object`, objectAt(sky, 0))
        }
    }

    @Test
    fun highestTurnsToTheObject() {
        withSiriusOffCentre { sky ->
            shownAfter(sky, "+1 day")
            shownAfter(sky, "Highest")
            shownAfter(sky, "+1 day")
            assertEquals(SIRIUS.`object`, objectAt(sky, 0))
        }
    }

    @Test
    fun otherJumpsLeaveTheViewAlone() {
        withSiriusOffCentre { sky ->
            for (jump in listOf("Sunset", "Midnight")) {
                shownAfter(sky, jump)
                shownAfter(sky, "+1 day")
                sky.post { sky.send(Command.SetTime(SIRIUS_TRANSIT_MS, animated = false)) }
                shownAfter(sky, "+1 day")
                assertEquals(jump, SIRIUS.`object`, objectAt(sky, OFF_CENTRE_DP))
            }
        }
    }

    @Test
    fun tonightTurnsToAPlanet() {
        withAnimationsScaled(0) {
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                assertTrue(eventually { chipText() != null && !ValueAnimator.areAnimatorsEnabled() })
                lateinit var sky: SkySurfaceView
                val report = CompletableFuture<TonightReport?>()
                scenario.onActivity {
                    sky = checkNotNull(it.window.decorView.sky())
                    sky.send(Command.SetPlace(GREENWICH))
                    sky.send(Command.SetTime(PLANETS_MS, animated = false))
                    sky.tonight(report::complete)
                }
                val night = checkNotNull(report.get(30, TimeUnit.SECONDS))
                val moonUpMs = checkNotNull(night.moon.upUnixMs)
                assertTrue("${Instant.ofEpochMilli(moonUpMs)} rounds down", moonUpMs % 60_000 >= 30_000)
                clickTimeChip()
                openMore()
                click("Pause")
                openTonight()
                isGone("Pause")
                click("Moon")
                chipShows(moonUpMs)
                node("Centre")
                node("Moon")
                isGone("Now")
                openTonight()
                isGone("Centre")
                click("Jupiter")
                chipShows(night.planets.first { it.body == BodyKind.JUPITER }.bestUnixMs)
                node("Centre")
                node("Jupiter")
                isGone("Moon")
                assertTrue(eventually { queued(sky).isEmpty() })
                assertEquals(SkyObject.Body(BodyKind.JUPITER), objectAt(sky, 0))
            }
        }
    }

    @Test
    fun pickingAShowerTurnsToItsConstellation() {
        withAnimationsScaled(0) {
            withPausedSky(GREENWICH, GEMINIDS_MS, { selected = it }) { sky ->
                assertTrue(eventually { !ValueAnimator.areAnimatorsEnabled() })
                val report = CompletableFuture<TonightReport?>()
                sky.tonight(report::complete)
                val night = checkNotNull(report.get(30, TimeUnit.SECONDS))
                val bestMs = night.highlights.first { it.event == SkyEvent.Shower("Geminids", "Gemini", moonlit = false) }.bestUnixMs
                for (open in listOf(::openTonight, ::openSearch)) {
                    closeSheet()
                    sky.post {
                        sky.send(Command.SetTime(GEMINIDS_MS, animated = false))
                        sky.send(Command.SelectObject(night.moon.id))
                        sky.centre()
                    }
                    chipShows(GEMINIDS_MS)
                    node("Moon")
                    open()
                    click("Geminids")
                    chipShows(bestMs)
                    node("Gemini")
                    assertTrue(eventually { queued(sky).isEmpty() })
                    assertEquals("Gemini", selectedAt(sky, 0)?.constellation)
                }
            }
        }
    }

    @Test
    fun pickingTheSuggestionShowsIt() {
        withAnimationsScaled(0) {
            withPausedSky(GREENWICH, PLANETS_MS, { selected = it }) { sky ->
                assertTrue(eventually { !ValueAnimator.areAnimatorsEnabled() })
                sky.post { sky.send(Command.SetLayer(SkyLayer.DEEP_SKY, false, animated = false)) }
                val report = CompletableFuture<TonightReport?>()
                sky.tonight(report::complete)
                val suggestion = checkNotNull(report.get(30, TimeUnit.SECONDS)).highlights.last()
                val wanted = (suggestion.event as SkyEvent.WellPlaced).`object`
                val resources = InstrumentationRegistry.getInstrumentation().targetContext.resources
                openTonight()
                click(objectTitle(resources, wanted))
                chipShows(suggestion.bestUnixMs)
                node(objectTitle(resources, wanted))
                assertTrue(eventually { queued(sky).isEmpty() })
                val shown = checkNotNull(selected)
                assertEquals(wanted, shown.`object`)
                assertEquals(shown.constellation, selectedAt(sky, 0)?.constellation)
            }
        }
    }

    @Test
    fun highlightsArriveBeforeTheFirstResults() {
        withPausedSky(GREENWICH, GEMINIDS_MS) { sky ->
            val shown = checkNotNull(time)
            val jobs = LinkedBlockingQueue<Runnable>()
            withJobsKept(sky, jobs) { engineThread ->
                val resultsComeAfterHighlights = {
                    while (find("What's up") == null) {
                        val job = checkNotNull(jobs.poll(30, TimeUnit.SECONDS)) { "no results" }
                        engineThread.submit(job).get(30, TimeUnit.SECONDS)
                        awaitFrames()
                    }
                    assertTrue(
                        "the results came first",
                        find("Geminids") != null,
                    )
                }
                repeat(2) {
                    openSearch()
                    resultsComeAfterHighlights()
                    click("Close")
                }
                openSearch()
                resultsComeAfterHighlights()
                time = null
                awaitFrames()
                isGone("What's up")
                time = shown
                resultsComeAfterHighlights()
            }
        }
    }

    @Test
    fun aPickFromTonightStopsFastForward() {
        withPausedSky(GREENWICH, PLANETS_MS) { sky ->
            val report = CompletableFuture<TonightReport?>()
            sky.tonight(report::complete)
            val night = checkNotNull(report.get(30, TimeUnit.SECONDS))
            click("1 h/s")
            assertTrue(eventually { time?.rate == 3600.0 })
            openTonight()
            node("Jupiter")
            val held = hold(sky)
            click("Jupiter")
            val jupiter = night.planets.first { it.body == BodyKind.JUPITER }
            val picked =
                listOf(
                    Command.SetRate(1.0),
                    Command.SetTime(landingTime(jupiter.bestUnixMs, ZoneId.systemDefault()), animated = true),
                    Command.SelectObject(jupiter.id),
                )
            assertTrue("${queued(sky)}", eventually { queued(sky).filter { it !is Command.Centre } == picked })
            held.countDown()
            assertTrue("still at ${time?.rate}", eventually { time?.rate == 1.0 })
            chipShows(jupiter.bestUnixMs)
        }
    }

    @Test
    fun aNewPlaceRefreshesTonight() {
        withPausedSky(GREENWICH, MIDSUMMER_MS) { sky ->
            openTonight()
            node("Moon")
            assertEquals(null, find(MIDNIGHT_SUN))
            val held = hold(sky)
            place = TROMSO
            assertTrue("the old report stayed", eventually { root() != null && find("Moon") == null })
            held.countDown()
            node(MIDNIGHT_SUN)
        }
    }

    @Test
    fun lateReportsAreDropped() {
        withPausedSky(GREENWICH, MIDSUMMER_MS) { sky ->
            val instrumentation = InstrumentationRegistry.getInstrumentation()
            var held = hold(sky)
            openTonight()
            Thread.sleep(1_000)
            assertEquals("a sentence came before the answer", null, find("Close"))
            goBack()
            Thread.sleep(1_000)
            val later = CompletableFuture<TonightReport?>()
            sky.tonight(later::complete)
            held.countDown()
            later.get(30, TimeUnit.SECONDS)
            assertEquals("the answer opened a closed panel", null, find("Close"))
            held = hold(sky)
            openTonight()
            assertEquals("a closed panel's report was kept", null, find("Moon"))
            held.countDown()
            node("Moon")
            goBack()
            isGone("Close")
            held = hold(sky)
            openTonight()
            instrumentation.waitForIdleSync()
            instrumentation.runOnMainSync {
                held.countDown()
                held = hold(sky)
                place = TROMSO
            }
            assertTrue(eventually { composed == place to selected })
            assertEquals("the old place's report was shown", null, find("Moon"))
            held.countDown()
            node(MIDNIGHT_SUN)
        }
    }

    @Test
    fun aNightTheEngineCannotDescribeSaysSo() {
        withPausedSky(GREENWICH, LAST_DAY_MS) {
            openTonight()
            node("Tonight isn't available for this date")
        }
    }

    @Test
    fun tonightGoesWhenTheSkyFails() {
        withPausedSky(GREENWICH, MIDSUMMER_MS) { sky ->
            openTonight()
            node("Moon")
            failed = true
            node("The sky can't be shown on this device.")
            isGone("Moon")
            goBack()
            val lifecycle = (sky.context as MainActivity).lifecycle
            assertTrue("Back didn't leave the app", eventually { !lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED) })
        }
    }

    private fun withTimePanel(
        time: TimeState,
        missedJump: Boolean = false,
        onCommand: (Command) -> Unit = {},
        test: () -> Unit,
    ) {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { MaterialTheme { TimePanels(time, missedJump = missedJump, onCommand = onCommand) } } }
            test()
        }
    }

    private fun openMore() {
        node("Now")
        val expand = AccessibilityNodeInfo.AccessibilityAction.ACTION_EXPAND
        assertTrue("no handle", eventually { find("Drag handle")?.takeIf { expand in it.actionList }?.performAction(expand.id) == true })
    }

    private fun openTime() {
        clickTimeChip()
        openMore()
        node("Pause")
    }

    @Composable
    private fun TimePanels(
        time: TimeState,
        hasSelection: Boolean = false,
        missedJump: Boolean = false,
        onCommand: (Command) -> Unit = {},
        onJump: (Jump) -> Unit = {},
    ) {
        Column {
            TimePanel(time, missedJump, onCommand, {})
            MoreTimeControls(time, hasSelection, onCommand, onJump)
        }
    }

    private fun withScrubber(
        layoutDirection: LayoutDirection = LayoutDirection.Ltr,
        modifier: Modifier = Modifier,
        test: (MutableList<Long>) -> Unit,
    ) {
        val shifts = CopyOnWriteArrayList<Long>()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    CompositionLocalProvider(LocalLayoutDirection provides layoutDirection, LocalDensity provides Density(DENSITY)) {
                        MaterialTheme {
                            Column(modifier) {
                                TimePanels(LIVE, onCommand = { command -> shifts.add((command as Command.ShiftTime).byMs) })
                            }
                        }
                    }
                }
            }
            test(shifts)
        }
    }

    private fun scrubber(): AccessibilityNodeInfo {
        var found: AccessibilityNodeInfo? = null
        eventually { root()?.first { it.contentDescription?.toString() == "Time" }.also { found = it } != null }
        return checkNotNull(found) { "no time scrubber" }
    }

    private fun strip() = Rect().also(scrubber()::getBoundsInScreen)

    private fun drag(
        steps: Int,
        stepXPx: Float,
        stepYPx: Float = 0f,
    ) {
        val strip = strip()
        val startX = strip.centerX() - stepXPx * steps / 2
        val startY = strip.bottom - 40f
        val startMs = SystemClock.uptimeMillis() - steps * STEP_MS

        fun at(step: Int) = 0 to PointF(startX + step * stepXPx, startY + step * stepYPx)

        touch(MotionEvent.ACTION_DOWN, startMs, 0, at(0))
        for (step in 1..steps) touch(MotionEvent.ACTION_MOVE, startMs, step, at(step))
        touch(MotionEvent.ACTION_UP, startMs, steps, at(steps))
    }

    private fun touch(
        action: Int,
        startMs: Long,
        step: Int,
        vararg fingers: Pair<Int, PointF>,
    ) {
        val properties = fingers.map { (id, _) -> MotionEvent.PointerProperties().also { it.id = id } }.toTypedArray()
        val coords =
            fingers
                .map { (_, at) ->
                    MotionEvent.PointerCoords().apply {
                        x = at.x
                        y = at.y
                        pressure = 1f
                        size = 1f
                    }
                }.toTypedArray()
        val source = InputDevice.SOURCE_TOUCHSCREEN
        val event =
            MotionEvent.obtain(startMs, startMs + step * STEP_MS, action, fingers.size, properties, coords, 0, 0, 1f, 1f, 0, 0, source, 0)
        assertTrue(InstrumentationRegistry.getInstrumentation().uiAutomation.injectInputEvent(event, true))
        event.recycle()
    }

    private fun draggedDp(px: Float): Double {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        return (px - ViewConfiguration.get(context).scaledTouchSlop) / DENSITY.toDouble()
    }

    private fun goBack() {
        assertTrue(InstrumentationRegistry.getInstrumentation().uiAutomation.performGlobalAction(GLOBAL_ACTION_BACK))
    }

    private fun chipShows(foundMs: Long) {
        val landed = timeText(landingTime(foundMs, ZoneId.systemDefault()), Locale.getDefault(), ZoneId.systemDefault())
        eventually { chipText() == landed }
        assertEquals(landed, chipText())
    }

    private fun openTonight() = open("Tonight")

    private fun openSearch() = open("Search the sky")

    private fun closeSheet() =
        assertTrue(
            "the sheet stayed",
            eventually {
                val close = find("Close")
                close?.let(::clickable)?.performAction(AccessibilityNodeInfo.ACTION_CLICK)
                root() != null && close == null
            },
        )

    private fun isGone(text: String) = assertTrue("$text stayed", eventually { root() != null && find(text) == null })

    private fun open(panel: String) {
        closeSheet()
        val press = {
            find(panel)?.let(::clickable)?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true
        }
        assertTrue("no $panel button", eventually(press))
    }

    private fun withSiriusOffCentre(test: (SkySurfaceView) -> Unit) {
        withAnimationsScaled(0) {
            withPausedSky(SIRIUS_DUE_SOUTH_AT_30_DEG, SIRIUS_TRANSIT_MS, { selected = it }) { sky ->
                assertTrue(eventually { !ValueAnimator.areAnimatorsEnabled() })
                sky.post { sky.send(Command.Select(sky.width / 2f, sky.height / 2f)) }
                node("Centre")
                sky.post {
                    sky.send(Command.DragStart(sky.width / 2f, sky.height / 2f))
                    sky.send(Command.DragTo(sky.width / 2f, below(sky, OFF_CENTRE_DP)))
                    sky.send(Command.DragEnd(0f, 0f))
                }
                openTime()
                test(sky)
            }
        }
    }

    private fun below(
        sky: SkySurfaceView,
        centreDp: Int,
    ): Float = sky.height / 2f + centreDp * sky.resources.displayMetrics.density

    private fun queued(sky: SkySurfaceView): List<Any?> = (field(sky, "commands") as Collection<*>).toList()

    private fun objectAt(
        sky: SkySurfaceView,
        belowCentreDp: Int,
    ): SkyObject? = selectedAt(sky, belowCentreDp)?.`object`

    @Test
    fun theBarsStayHiddenUntilTheSkyIsShown() {
        var skyShown by mutableStateOf(false)
        time = TimeState(SHOWN_MS, 1.0, live = false, atLimit = false)
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            lateinit var sky: SkySurfaceView
            scenario.onActivity {
                it.setContent {
                    val home = GREENWICH.here()
                    val onSky = { _: Selected?, _: Details? -> }
                    SkyScreen(false, GraphicsBackend.AUTO, home, false, null, null, time, {}, {}, {}, onSky, {}, skyShown = skyShown)
                }
            }
            val isDrawn = {
                scenario.onActivity { sky = checkNotNull(it.window.decorView.sky()) }
                field(sky, "stage").toString() == "DRAWN"
            }
            val start = timeText(SHOWN_MS, Locale.getDefault(), ZoneId.systemDefault())
            assertTrue("no sky", eventually { chipText() == start && isDrawn() })
            awaitFrames()
            assertEquals(emptyList<GlassLens>(), field(sky, "glass"))
            assertFalse("bars before the sky", timeChip()?.isVisibleToUser == true)
            skyShown = true
            assertTrue("no bars", eventually { timeChip()?.isVisibleToUser == true })
            assertTrue("no glass", eventually { (field(sky, "glass") as List<*>).size >= 4 })
        }
    }

    private fun selectedAt(
        sky: SkySurfaceView,
        belowCentreDp: Int,
    ): Selected? {
        val engine = field(sky, "engine") as SkyEngine
        val tapped =
            engineThread(sky).submit<Selected?> {
                engine.send(Command.Select(sky.width / 2f, below(sky, belowCentreDp)))
                engine.selected()
            }
        return tapped.get(30, TimeUnit.SECONDS)
    }

    private var failed by mutableStateOf(false)
    private var place by mutableStateOf(GREENWICH)
    private var selected by mutableStateOf<Selected?>(null)
    private var time by mutableStateOf<TimeState?>(null)
    private var onTime: (TimeState) -> Unit = {}

    @Volatile private var composed: Pair<Place, Selected?>? = null

    private fun withPausedSky(
        at: Place,
        startMs: Long,
        onSelected: (Selected?) -> Unit = {},
        test: (SkySurfaceView) -> Unit,
    ) {
        place = at
        time = null
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    val onSky = { shown: Selected?, _: Details? -> onSelected(shown) }
                    SkyScreen(failed, GraphicsBackend.AUTO, place.here(), false, selected, null, time, {}, {}, {}, onSky, {
                        time = it
                        onTime(it)
                    })
                    val shown = place to selected
                    SideEffect { composed = shown }
                }
            }
            assertTrue(eventually { time != null })
            clickTimeChip()
            openMore()
            click("Pause")
            assertTrue(eventually { time?.rate == 0.0 })
            lateinit var sky: SkySurfaceView
            scenario.onActivity {
                sky = checkNotNull(it.window.decorView.sky())
                sky.send(Command.SetTime(startMs, animated = false))
            }
            val start = timeText(startMs, Locale.getDefault(), ZoneId.systemDefault())
            assertTrue(eventually { chipText() == start })
            test(sky)
        }
    }

    private fun hold(sky: SkySurfaceView): CountDownLatch {
        val holding = CountDownLatch(1)
        val held = CountDownLatch(1)
        engineThread(sky).execute {
            holding.countDown()
            held.await(60, TimeUnit.SECONDS)
        }
        assertTrue(holding.await(30, TimeUnit.SECONDS))
        return held
    }

    private fun withJobsKept(
        sky: SkySurfaceView,
        jobs: BlockingQueue<Runnable>,
        test: (ExecutorService) -> Unit,
    ) {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val field = SkySurfaceView::class.java.getDeclaredField("engineThread").apply { isAccessible = true }
        val real = engineThread(sky)
        val keeping =
            object : ExecutorService by real {
                override fun execute(job: Runnable) {
                    jobs.add(job)
                }
            }
        instrumentation.runOnMainSync { field.set(sky, keeping) }
        try {
            test(real)
        } finally {
            instrumentation.runOnMainSync {
                field.set(sky, real)
                jobs.forEach(real::execute)
            }
        }
    }

    private fun awaitFrames() {
        repeat(3) {
            val drawn = CountDownLatch(1)
            InstrumentationRegistry.getInstrumentation().runOnMainSync {
                Choreographer.getInstance().postFrameCallback { drawn.countDown() }
            }
            assertTrue(drawn.await(30, TimeUnit.SECONDS))
        }
    }

    private fun engineThread(sky: SkySurfaceView): ExecutorService = field(sky, "engineThread") as ExecutorService

    private fun field(
        sky: SkySurfaceView,
        name: String,
    ): Any? =
        SkySurfaceView::class.java
            .getDeclaredField(name)
            .apply { isAccessible = true }
            .get(sky)

    private fun timeChip(): AccessibilityNodeInfo? = root()?.first { it.contentDescription?.startsWith("Time: ") == true }

    private fun chipText(): String? = timeChip()?.contentDescription?.removePrefix("Time: ")?.toString()

    private fun chipMoved(before: String?): Boolean = chipText().let { it != null && it != before }

    private fun clickTimeChip() {
        assertTrue(eventually { timeChip()?.let(::clickable)?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true })
    }

    private fun shownAfter(
        sky: SkySurfaceView,
        jump: String,
    ): Long {
        val before = chipText()
        click(jump)
        assertTrue(jump, eventually { chipMoved(before) })
        val heading = CompletableFuture<Long>()
        sky.headingTime(heading::complete)
        val landed = timeText(heading.get(30, TimeUnit.SECONDS), Locale.getDefault(), ZoneId.systemDefault())
        assertTrue("$jump never landed", eventually { chipText() == landed })
        val format = DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT).withZone(ZoneId.systemDefault())
        return Instant.from(format.parse(chipText())).toEpochMilli()
    }

    private fun eventually(check: () -> Boolean): Boolean =
        (1..300).any { attempt ->
            if (attempt > 1) Thread.sleep(100)
            check()
        }

    private fun click(text: String) {
        assertTrue(text, clickable(node(text)).performAction(AccessibilityNodeInfo.ACTION_CLICK))
    }

    private fun clickable(node: AccessibilityNodeInfo): AccessibilityNodeInfo =
        generateSequence(node) { it.parent }.firstOrNull { it.isClickable } ?: node

    private fun node(text: String): AccessibilityNodeInfo {
        repeat(300) { attempt ->
            if (attempt > 0) Thread.sleep(100)
            find(text)?.let { return it }
        }
        throw AssertionError("no node reads \"$text\"")
    }

    private fun find(text: String): AccessibilityNodeInfo? =
        root()?.first {
            it.text?.toString() == text ||
                it.contentDescription?.toString() == text
        }

    private fun root(): AccessibilityNodeInfo? {
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) automation.clearCache()
        return automation.rootInActiveWindow
    }

    private fun AccessibilityNodeInfo.first(matches: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? =
        takeIf(matches) ?: (0 until childCount).firstNotNullOfOrNull { getChild(it)?.first(matches) }

    private companion object {
        const val SHOWN_MS = 1_797_885_000_000L
        const val MISSED = "Not on this day"
        const val MIDNIGHT_SUN = "The Sun doesn't set"
        const val MIDSUMMER_MS = 1_782_043_200_000L
        const val LAST_DAY_MS = 4_133_937_600_000L
        const val LAST_MINUTE_MS = 4_133_980_740_000L
        const val DENSITY = 2.7f
        const val STEP_MS = 25L
        const val GEMINIDS_MS = 1_765_663_200_000L
        const val PLANETS_MS = 1_737_482_400_000L
        val GREENWICH = Place(51.4779, 0.0)
        val TROMSO = Place(69.6, 18.9)
        val SVALBARD = Place(78.2, 15.6)
        val SIRIUS_DUE_SOUTH_AT_30_DEG = Place(43.3, 84.0)
        const val OFF_CENTRE_DP = 100
        const val SIRIUS_TRANSIT_MS = 1_796_760_000_000L
        val SIRIUS =
            Selected(SkyObject.Star("Sirius", Designation.Hipparcos(32349u)), -1.46, 29.6, 180.4, null, null, null, true, null, false)
        val VEGA = Selected(SkyObject.Star("Vega", Designation.Hipparcos(91262u)), 0.03, 60.0, 90.0, null, null, null, true, null, false)
        val LIVE = TimeState(SHOWN_MS, 1.0, true, false)
    }
}
