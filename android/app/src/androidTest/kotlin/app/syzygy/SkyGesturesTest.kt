package app.syzygy

import android.view.MotionEvent
import android.view.ViewConfiguration
import androidx.test.ext.junit.runners.AndroidJUnit4
import app.syzygy.engine.Command
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SkyGesturesTest {
    private val sent = mutableListOf<Command>()
    private val gestures = SkyGestures(50f, 8_000f, SLOP_PX, TAP_TIMEOUT_MS) { sent += it }

    private fun touch(
        action: Int,
        timeMs: Long,
        vararg points: Pair<Float, Float>,
    ) {
        val properties =
            Array(points.size) { index ->
                MotionEvent.PointerProperties().apply {
                    id = index
                    toolType = MotionEvent.TOOL_TYPE_FINGER
                }
            }
        val coords =
            Array(points.size) { index ->
                MotionEvent.PointerCoords().apply {
                    x = points[index].first
                    y = points[index].second
                    pressure = 1f
                    size = 1f
                }
            }
        val event = MotionEvent.obtain(0, timeMs, action, points.size, properties, coords, 0, 0, 1f, 1f, 0, 0, 0, 0)
        gestures.onTouchEvent(event)
        event.recycle()
    }

    private fun secondPointer(action: Int) = action or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)

    @Test
    fun oneFingerDragSendsStartMovesAndEnd() {
        touch(MotionEvent.ACTION_DOWN, 0, 100f to 100f)
        touch(MotionEvent.ACTION_MOVE, 16, 150f to 100f)
        touch(MotionEvent.ACTION_UP, 32, 150f to 100f)

        assertEquals(listOf(Command.DragStart(100f, 100f), Command.DragTo(150f, 100f)), sent.take(2))
        assertEquals(3, sent.size)
        val end = sent[2] as Command.DragEnd
        assertTrue("vx = ${end.velocityXPxPerS}", end.velocityXPxPerS > 0f)
        assertEquals(0f, end.velocityYPxPerS, 0f)
    }

    @Test
    fun secondFingerRestartsDragAtNewFocus() {
        touch(MotionEvent.ACTION_DOWN, 0, 100f to 100f)
        touch(secondPointer(MotionEvent.ACTION_POINTER_DOWN), 16, 100f to 100f, 300f to 100f)

        assertEquals(Command.DragStart(200f, 100f), sent.last())
    }

    @Test
    fun spreadingTwoFingersZoomsIn() {
        touch(MotionEvent.ACTION_DOWN, 0, 100f to 100f)
        touch(secondPointer(MotionEvent.ACTION_POINTER_DOWN), 16, 100f to 100f, 300f to 100f)
        sent.clear()
        touch(MotionEvent.ACTION_MOVE, 32, 50f to 100f, 350f to 100f)

        assertEquals(2, sent.size)
        assertEquals(1.5f, (sent[0] as Command.Zoom).scale, 1e-4f)
        assertEquals(Command.DragTo(200f, 100f), sent[1])
    }

    @Test
    fun twoFingersOnOneSpotDoNotZoom() {
        touch(MotionEvent.ACTION_DOWN, 0, 200f to 200f)
        touch(secondPointer(MotionEvent.ACTION_POINTER_DOWN), 16, 200f to 200f, 200f to 200f)
        touch(MotionEvent.ACTION_MOVE, 32, 200f to 201f, 200f to 201f)

        assertTrue(sent.toString(), sent.none { it is Command.Zoom })
    }

    @Test
    fun slowReleaseDoesNotFling() {
        touch(MotionEvent.ACTION_DOWN, 0, 100f to 100f)
        for (step in 1..10) touch(MotionEvent.ACTION_MOVE, step * 16L, 100f + step * 0.4f to 100f)
        touch(MotionEvent.ACTION_UP, 176, 104f to 100f)

        assertEquals(Command.DragEnd(0f, 0f), sent.last())
    }

    @Test
    fun cancelEndsDragWithoutFling() {
        touch(MotionEvent.ACTION_DOWN, 0, 100f to 100f)
        touch(MotionEvent.ACTION_CANCEL, 16, 100f to 100f)

        assertEquals(Command.DragEnd(0f, 0f), sent.last())
    }

    @Test
    fun tapSelects() {
        touch(MotionEvent.ACTION_DOWN, 0, 100f to 200f)
        touch(MotionEvent.ACTION_UP, 50, 100f to 200f)

        assertEquals(listOf(Command.DragEnd(0f, 0f), Command.Select(100f, 200f)), sent.takeLast(2))
    }

    @Test
    fun dragDoesNotSelect() {
        touch(MotionEvent.ACTION_DOWN, 0, 100f to 200f)
        touch(MotionEvent.ACTION_MOVE, 16, 100f + 3 * SLOP_PX to 200f)
        touch(MotionEvent.ACTION_UP, 32, 100f + 3 * SLOP_PX to 200f)

        assertTrue(sent.toString(), sent.none { it is Command.Select })
    }

    @Test
    fun longPressDoesNotSelect() {
        touch(MotionEvent.ACTION_DOWN, 0, 100f to 200f)
        touch(MotionEvent.ACTION_UP, TAP_TIMEOUT_MS + 100, 100f to 200f)

        assertTrue(sent.toString(), sent.none { it is Command.Select })
    }

    @Test
    fun pinchDoesNotSelect() {
        touch(MotionEvent.ACTION_DOWN, 0, 100f to 100f)
        touch(secondPointer(MotionEvent.ACTION_POINTER_DOWN), 16, 100f to 100f, 300f to 100f)
        touch(secondPointer(MotionEvent.ACTION_POINTER_UP), 32, 100f to 100f, 300f to 100f)
        touch(MotionEvent.ACTION_UP, 48, 100f to 100f)

        assertTrue(sent.toString(), sent.none { it is Command.Select })
    }

    private companion object {
        const val SLOP_PX = 2f
        val TAP_TIMEOUT_MS = ViewConfiguration.getLongPressTimeout().toLong()
    }
}
