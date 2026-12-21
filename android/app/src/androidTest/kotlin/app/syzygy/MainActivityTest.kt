package app.syzygy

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
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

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
                point = floatArrayOf(origin[0] + 24 * density, origin[1] + sky.height - bottomInset - 20 * density)
            }
            tap(point[0], point[1])
            assertTrue("a tap beside the bottom controls never reached the sky", tapped.await(5, TimeUnit.SECONDS))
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

    private fun View.sky(): SkySurfaceView? = this as? SkySurfaceView ?: (this as? ViewGroup)?.children?.firstNotNullOfOrNull { it.sky() }
}
