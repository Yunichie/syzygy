package app.syzygy

import android.os.Build
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.systemBars
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.GlassLens
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import kotlin.math.abs

@RunWith(AndroidJUnit4::class)
class GlassSheetTest {
    private val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
    private val density =
        InstrumentationRegistry
            .getInstrumentation()
            .targetContext.resources.displayMetrics.density
    private var stop by mutableStateOf(SheetStop.REST)

    @Volatile private var hidden = false

    @Volatile private var lens: GlassLens? = null

    private var title by mutableStateOf("Test")

    @Test
    fun aFlickMovesOneStep() =
        withSheet { restTop ->
            drag(10, -10f)
            settles(SheetStop.FULL)
            assertTrue("${top()} is not above $restTop", eventually { top() < restTop - 100 * density })
            drag(10, 10f)
            settles(SheetStop.REST)
            assertTrue("${top()} is not $restTop", eventually { abs(top() - restTop) <= 1 })
            drag(10, 10f)
            settles(SheetStop.HIDDEN)
            assertTrue("the sheet stayed", eventually { hidden && lens == null })
        }

    @Test
    fun theHandleClosesAScrolledSheet() =
        withSheet(moreDp = 2_000) {
            stop = SheetStop.FULL
            settled()
            drag(10, -10f)
            assertTrue("nothing scrolled", eventually { node("Rest")?.isVisibleToUser != true })
            repeat(2) {
                drag(10, 10f, fromDp = 12)
                settled()
            }
            assertTrue("the sheet stayed", eventually { hidden })
        }

    @Test
    fun anotherSheetStartsAtTheTop() =
        withSheet(moreDp = 2_000) {
            stop = SheetStop.FULL
            settled()
            drag(10, -10f)
            assertTrue("nothing scrolled", eventually { node("Rest")?.isVisibleToUser != true })
            title = "Next"
            assertTrue("the next sheet opened scrolled", eventually { node("Rest")?.isVisibleToUser == true })
        }

    @Test
    fun anotherSheetWithTheSameStopsComesUp() =
        withSheet(onStop = { title = "Next" }) { restTop ->
            drag(10, 10f)
            assertTrue(eventually { title == "Next" })
            settled()
            assertTrue("the next sheet never came: ${top()}", !hidden && abs(top() - restTop) <= 1)
        }

    @Test
    fun aSheetWorksInLittleSpace() {
        for ((spaceDp, leastDp) in listOf(60 to 40, 140 to 120, 300 to 200)) {
            stop = SheetStop.FULL
            withSheet(moreDp = 2_000, spaceDp = spaceDp) {
                val heightDp = checkNotNull(lens).heightPx / density
                assertTrue("$heightDp dp high in $spaceDp dp", heightDp >= leastDp && heightDp <= spaceDp)
            }
            lens = null
        }
    }

    @Test
    fun aScreenReaderScrollPullsTheSheetUp() =
        withSheet {
            assertTrue(eventually { scrollable()?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD) == true })
            settles(SheetStop.FULL)
            assertTrue(eventually { node("More")?.isVisibleToUser == true })
        }

    @Test
    fun aSmallSlowDragGoesBack() =
        withSheet { restTop ->
            drag(20, -1f, stepMs = 60)
            assertTrue("${top()} is not $restTop", eventually { abs(top() - restTop) <= 1 })
            assertEquals(SheetStop.REST, stop)
        }

    @Test
    fun aSheetCanBeCaughtMidway() =
        withSheet { restTop ->
            stop = SheetStop.FULL
            assertTrue(eventually { top() < restTop - 100 * density })
            drag(10, 10f)
            settles(SheetStop.REST)
            assertTrue("${top()} is not $restTop", eventually { abs(top() - restTop) <= 1 })
        }

    @Test
    fun aSecondFingerIsIgnored() =
        withSheet { restTop ->
            val finger = FINGER_X * density to restTop + 60 * density
            val other = finger.first + 80 * density to finger.second
            val startMs = SystemClock.uptimeMillis() - 200
            touch(MotionEvent.ACTION_DOWN, startMs, 0, finger)
            touch(MotionEvent.ACTION_POINTER_DOWN or SECOND, startMs, 10, finger, other)
            for (step in 1..10) {
                touch(
                    MotionEvent.ACTION_MOVE,
                    startMs,
                    10 + step * 16L,
                    finger,
                    other.first to other.second - step * 10 * density,
                )
            }
            touch(MotionEvent.ACTION_POINTER_UP or SECOND, startMs, 180, finger, other)
            touch(MotionEvent.ACTION_UP, startMs, 190, finger)
            assertTrue("${top()} is not $restTop", eventually { abs(top() - restTop) <= 1 })
            assertEquals(SheetStop.REST, stop)
        }

    @Test
    fun aHeldSheetStillCloses() =
        withSheet { restTop ->
            val startMs = SystemClock.uptimeMillis()
            val at = { step: Int -> FINGER_X * density to restTop + (60 - 10 * step) * density }
            touch(MotionEvent.ACTION_DOWN, startMs, 0, at(0))
            for (step in 1..4) touch(MotionEvent.ACTION_MOVE, startMs, step * 16L, at(step))
            stop = SheetStop.HIDDEN
            Thread.sleep(200)
            for (step in 5..8) touch(MotionEvent.ACTION_MOVE, startMs, step * 16L, at(step))
            touch(MotionEvent.ACTION_UP, startMs, 9 * 16L, at(8))
            assertTrue("the sheet stayed", eventually { hidden })
            assertEquals(SheetStop.HIDDEN, stop)
        }

    @Test
    fun theHandleActsForScreenReaders() =
        withSheet {
            handle(AccessibilityAction.ACTION_EXPAND)
            settles(SheetStop.FULL)
            handle(AccessibilityAction.ACTION_COLLAPSE)
            settles(SheetStop.REST)
            handle(AccessibilityAction.ACTION_DISMISS)
            settles(SheetStop.HIDDEN)
            assertTrue("the sheet stayed", eventually { hidden })
        }

    private fun withSheet(
        moreDp: Int = 240,
        spaceDp: Int? = null,
        onStop: (SheetStop) -> Unit = { stop = it },
        test: (restTop: Float) -> Unit,
    ) {
        val glass = GlassState { lens = it.lastOrNull() }
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { activity ->
                activity.setContent {
                    val space = if (spaceDp == null) Modifier else Modifier.height(spaceDp.dp).consumeWindowInsets(WindowInsets.systemBars)
                    SyzygyTheme(glass = glass) {
                        if (!hidden) {
                            GlassSheet(
                                title = title,
                                stop = stop,
                                onStop = onStop,
                                modifier = space,
                                onHidden = { hidden = true },
                                more = { Box(Modifier.fillMaxWidth().height(moreDp.dp)) { Text("More") } },
                            ) { Box(Modifier.fillMaxWidth().height(160.dp)) { Text("Rest") } }
                        }
                    }
                }
            }
            assertTrue(eventually { lens != null })
            settled()
            test(top())
        }
    }

    private fun settled() {
        var before = 0f
        var still = 0
        assertTrue(
            "the sheet never settled",
            eventually {
                val now = top()
                still = if (now == before) still + 1 else 0
                before = now
                still == 10
            },
        )
    }

    private fun top(): Float = lens?.topPx ?: Float.MAX_VALUE

    private fun settles(at: SheetStop) = assertTrue("$stop is not $at", eventually { stop == at })

    private fun drag(
        steps: Int,
        stepDp: Float,
        stepMs: Long = 16,
        fromDp: Int = 60,
    ) {
        val x = FINGER_X * density
        val y = top() + fromDp * density
        val startMs = SystemClock.uptimeMillis() - steps * stepMs
        touch(MotionEvent.ACTION_DOWN, startMs, 0, x to y)
        for (step in 1..steps) {
            touch(MotionEvent.ACTION_MOVE, startMs, step * stepMs, x to y + step * stepDp * density)
            Thread.sleep(REDRAW_MS)
        }
        touch(MotionEvent.ACTION_UP, startMs, steps * stepMs, x to y + steps * stepDp * density)
    }

    private fun touch(
        action: Int,
        startMs: Long,
        afterMs: Long,
        vararg fingers: Pair<Float, Float>,
    ) {
        val properties = Array(fingers.size) { index -> MotionEvent.PointerProperties().apply { id = index } }
        val coords =
            Array(fingers.size) { index ->
                MotionEvent.PointerCoords().apply {
                    x = fingers[index].first
                    y = fingers[index].second
                    pressure = 1f
                    size = 1f
                }
            }
        val source = InputDevice.SOURCE_TOUCHSCREEN
        val event = MotionEvent.obtain(startMs, startMs + afterMs, action, fingers.size, properties, coords, 0, 0, 1f, 1f, 0, 0, source, 0)
        assertTrue(automation.injectInputEvent(event, true))
        event.recycle()
    }

    private fun handle(action: AccessibilityAction) =
        assertTrue("no $action", eventually { node("Drag handle")?.takeIf { action in it.actionList }?.performAction(action.id) == true })

    private fun node(name: String): AccessibilityNodeInfo? =
        root()?.first { it.contentDescription?.toString() == name || it.text?.toString() == name }

    private fun scrollable(): AccessibilityNodeInfo? = root()?.first { it.isScrollable }

    private fun root(): AccessibilityNodeInfo? {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) automation.clearCache()
        return automation.rootInActiveWindow
    }

    private fun AccessibilityNodeInfo.first(matches: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? =
        takeIf(matches) ?: (0 until childCount).firstNotNullOfOrNull { getChild(it)?.first(matches) }

    private fun eventually(check: () -> Boolean): Boolean =
        (1..100).any { attempt ->
            if (attempt > 1) Thread.sleep(100)
            check()
        }

    private companion object {
        const val FINGER_X = 60f
        const val REDRAW_MS = 60L
        const val SECOND = 1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT
    }
}
