package app.syzygy

import android.animation.ValueAnimator
import android.graphics.PixelFormat
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import androidx.core.view.children
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Command
import app.syzygy.engine.Place
import app.syzygy.engine.SkyLayer
import app.syzygy.engine.TimeJump
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.time.ZoneId
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

internal fun View.sky(): SkySurfaceView? = this as? SkySurfaceView ?: (this as? ViewGroup)?.children?.firstNotNullOfOrNull { it.sky() }

internal fun withAnimationsScaled(
    by: Int,
    block: () -> Unit,
) {
    val setting = "global animator_duration_scale"
    val before = shell("settings get $setting")
    shell("settings put $setting $by")
    try {
        block()
    } finally {
        shell("settings put $setting ${if (before == "null") "1" else before}")
        assertTrue((1..100).any { Thread.sleep(100).let { ValueAnimator.areAnimatorsEnabled() == (before.toFloatOrNull() != 0f) } })
    }
}

private fun shell(command: String): String {
    val output = InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(command)
    return ParcelFileDescriptor.AutoCloseInputStream(output).use { it.readBytes().decodeToString().trim() }
}

internal fun Place.here() = SavedPlace(this, null, ZoneId.systemDefault(), chosen = false)

@RunWith(AndroidJUnit4::class)
class MainActivityTest {
    @Test
    fun skyComesBackAfterBackgroundingAndRecreation() {
        FirstFrames.clear()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            assertTrue("sky never drew after launch", FirstFrames.awaitOne())
            repeat(5) { round ->
                scenario.moveToState(Lifecycle.State.CREATED)
                scenario.moveToState(Lifecycle.State.RESUMED)
                assertTrue("sky never came back after backgrounding #${round + 1}", FirstFrames.awaitOne())
            }
            scenario.recreate()
            assertTrue("sky never came back after recreation", FirstFrames.awaitOne())
        }
    }

    @Test
    fun skyComesBackAfterAnEngineError() {
        FirstFrames.clear()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            assertTrue("sky never drew after launch", FirstFrames.awaitOne())
            scenario.onActivity { activity ->
                checkNotNull(activity.window.decorView.sky()).send(Command.SetPlace(Place(latitudeDeg = 999.0, longitudeEastDeg = 0.0)))
            }
            assertTrue("sky never came back after an engine error", FirstFrames.awaitOne())
        }
    }

    @Test
    fun skyDrawsWhenItReturnsBehindAWaitingFrame() {
        FirstFrames.clear()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            assertTrue("sky never drew after launch", FirstFrames.awaitOne())
            scenario.onActivity { activity ->
                val sky = checkNotNull(activity.window.decorView.sky())
                sky.surfaceDestroyed(sky.holder)
                repeat(20) { sky.tonight {} }
                sky.send(Command.SetLayer(SkyLayer.GROUND, true, animated = false))
                sky.postDelayed({ sky.surfaceChanged(sky.holder, PixelFormat.RGBA_8888, sky.width, sky.height) }, 100)
            }
            assertTrue("sky never came back", FirstFrames.awaitOne())
        }
    }

    @Test
    fun tapBesideTheBottomControlsReachesTheSky() {
        FirstFrames.clear()
        val tapped = CountDownLatch(1)
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            assertTrue("sky never drew after launch", FirstFrames.awaitOne())
            var point = FloatArray(2)
            scenario.onActivity { activity ->
                val sky = checkNotNull(activity.window.decorView.sky())
                sky.setOnTouchListener { _, event ->
                    if (event.actionMasked == MotionEvent.ACTION_UP) tapped.countDown()
                    false
                }
                val origin = IntArray(2).also(sky::getLocationOnScreen)
                val bottomInset = sky.rootWindowInsets.getInsets(WindowInsets.Type.systemBars()).bottom
                val density = sky.resources.displayMetrics.density
                point = floatArrayOf(origin[0] + 7 * density, origin[1] + sky.height - bottomInset - 20 * density)
            }
            tap(point[0], point[1])
            assertTrue("a tap beside the bottom controls never reached the sky", tapped.await(30, TimeUnit.SECONDS))
        }
    }

    @Test
    fun findTimeSearchesFromAQueuedTime() {
        FirstFrames.clear()
        val found = CompletableFuture<Long?>()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            assertTrue("sky never drew after launch", FirstFrames.awaitOne())
            scenario.onActivity { activity ->
                val sky = checkNotNull(activity.window.decorView.sky())
                sky.send(Command.SetTime(QUEUED_MS, animated = false))
                sky.findTime(TimeJump.SUNSET, ZoneId.systemDefault(), found::complete)
            }
            val sunsetMs = checkNotNull(found.get(30, TimeUnit.SECONDS))
            assertTrue(sunsetMs.toString(), sunsetMs in dayOf(QUEUED_MS, ZoneId.systemDefault()))
        }
    }

    private fun tap(
        x: Float,
        y: Float,
    ) {
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        val down = SystemClock.uptimeMillis()
        for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
            val event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, x, y, 0)
            event.source = InputDevice.SOURCE_TOUCHSCREEN
            assertTrue(automation.injectInputEvent(event, true))
            event.recycle()
        }
    }

    private companion object {
        const val QUEUED_MS = 1_782_000_000_000L
    }
}
