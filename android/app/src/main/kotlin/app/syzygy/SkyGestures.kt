package app.syzygy

import android.view.MotionEvent
import android.view.VelocityTracker
import app.syzygy.engine.Command
import kotlin.math.hypot

class SkyGestures(
    private val minFlingPxPerS: Float,
    private val maxFlingPxPerS: Float,
    private val touchSlopPx: Float,
    private val tapTimeoutMs: Long,
    private val send: (Command) -> Unit,
) {
    private val velocity = VelocityTracker.obtain()
    private var spanPx = 0f
    private var downX = 0f
    private var downY = 0f
    private var tap = false

    fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            velocity.clear()
            downX = event.x
            downY = event.y
            tap = true
        }
        if (event.pointerCount > 1 || hypot(event.x - downX, event.y - downY) > touchSlopPx) tap = false
        velocity.addMovement(event)
        val lifting = if (event.actionMasked == MotionEvent.ACTION_POINTER_UP) event.actionIndex else -1
        val down = (0 until event.pointerCount).filter { it != lifting }
        val focusX = down.map(event::getX).average().toFloat()
        val focusY = down.map(event::getY).average().toFloat()
        val newSpanPx = down.map { hypot(event.getX(it) - focusX, event.getY(it) - focusY) }.average().toFloat()
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_POINTER_UP -> {
                send(Command.DragStart(focusX, focusY))
                spanPx = newSpanPx
            }
            MotionEvent.ACTION_MOVE -> {
                if (down.size >= 2 && spanPx > 1f && newSpanPx > 1f) send(Command.Zoom(newSpanPx / spanPx))
                spanPx = newSpanPx
                send(Command.DragTo(focusX, focusY))
            }
            MotionEvent.ACTION_UP -> {
                if (tap && event.eventTime - event.downTime <= tapTimeoutMs) {
                    send(Command.DragEnd(0f, 0f))
                    send(Command.Select(event.x, event.y))
                } else {
                    velocity.computeCurrentVelocity(1000, maxFlingPxPerS)
                    val id = event.getPointerId(0)
                    val vx = velocity.getXVelocity(id)
                    val vy = velocity.getYVelocity(id)
                    send(if (hypot(vx, vy) < minFlingPxPerS) Command.DragEnd(0f, 0f) else Command.DragEnd(vx, vy))
                }
            }
            MotionEvent.ACTION_CANCEL -> send(Command.DragEnd(0f, 0f))
        }
        return true
    }
}
