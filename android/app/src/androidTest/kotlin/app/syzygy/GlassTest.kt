package app.syzygy

import android.graphics.Bitmap
import android.graphics.Color
import android.os.ParcelFileDescriptor
import androidx.activity.compose.setContent
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Surface
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.filters.SdkSuppress
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Command
import app.syzygy.engine.GlassLens
import app.syzygy.engine.SkyLayer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import kotlin.math.abs

@RunWith(AndroidJUnit4::class)
class GlassTest {
    private var topPx by mutableIntStateOf(100)
    private var alpha by mutableFloatStateOf(1f)
    private var shown by mutableStateOf(true)
    private var solid by mutableStateOf(false)

    @Volatile private var lenses = emptyList<GlassLens>()

    @Test
    fun glassFollowsItsPanel() =
        withPanel {
            assertTrue(eventually { lenses == listOf(lens(100f, 1f)) })
            topPx = 340
            assertTrue("$lenses", eventually { lenses == listOf(lens(340f, 1f)) })
            alpha = 0.5f
            assertTrue("$lenses", eventually { lenses == listOf(lens(340f, 0.5f)) })
        }

    @Test
    fun hiddenGlassIsRemoved() =
        withPanel {
            assertTrue(eventually { lenses.size == 1 })
            alpha = 0f
            assertTrue("transparent: $lenses", eventually { lenses.isEmpty() })
            alpha = 1f
            assertTrue("back: $lenses", eventually { lenses.size == 1 })
            shown = false
            assertTrue("gone: $lenses", eventually { lenses.isEmpty() })
        }

    @Test
    fun aPressGlowsWithoutAnEdge() {
        val presses = MutableInteractionSource()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            var side = 0
            scenario.onActivity { activity ->
                side = (100 * activity.resources.displayMetrics.density).toInt()
                activity.setContent {
                    SyzygyTheme {
                        Surface(Modifier.fillMaxSize()) {
                            Box(contentAlignment = Alignment.Center) {
                                Box(Modifier.size(100.dp).clickable(presses, LocalIndication.current) {})
                            }
                        }
                    }
                }
            }
            val row = {
                val image =
                    checkNotNull(InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot())
                        .copy(Bitmap.Config.ARGB_8888, false)
                (0 until image.width).map { Color.red(image.getPixel(it, image.height / 2)) }
            }
            val replaced = {
                var gone = false
                scenario.onActivity { gone = it.window.decorView.sky() == null }
                gone
            }
            assertTrue("sky stayed", eventually { replaced() })
            assertTrue("never dark", eventually { row().all { it == 0 } })
            val press = PressInteraction.Press(Offset(side / 2f, side / 2f))
            assertTrue("no glow", eventually { presses.tryEmit(press) && row().max() > 60 })
            val glow = row()
            assertTrue("$glow", glow.zipWithNext().all { (a, b) -> abs(a - b) <= 4 })
        }
    }

    @Test
    fun tooManyLensesKeepTheNewest() {
        val state = GlassState { lenses = it }
        for (top in 1..9) state.change(top) { lens(top.toFloat(), 1f) }
        assertEquals((3..9).map { lens(it.toFloat(), 1f) }, lenses)
    }

    @Test
    fun alphaNeverPassesOne() =
        withPanel {
            alpha = 1.5f
            topPx = 200
            assertTrue("$lenses", eventually { lenses == listOf(lens(200f, 1f)) })
        }

    @Test
    fun theLastGlassIsDrawnAfterAWaitingFrame() {
        FirstFrames.clear()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            assertTrue("sky never drew after launch", FirstFrames.awaitOne())
            lateinit var sky: SkySurfaceView
            scenario.onActivity {
                sky = checkNotNull(it.window.decorView.sky())
                sky.send(Command.SetRate(0.0))
                sky.send(Command.SetTime(DAYLIGHT_MS, animated = false))
                sky.setGlassSolid(true)
            }
            Thread.sleep(2_000)
            assertTrue("already solid", !isSolid(sky))
            val held = CountDownLatch(1)
            engineThread(sky).execute { held.await() }
            scenario.onActivity { sky.send(Command.SetLayer(SkyLayer.GROUND, true, animated = false)) }
            Thread.sleep(500)
            scenario.onActivity {
                sky.setGlass(listOf(GlassLens(0f, sky.height / 4f, sky.width.toFloat(), sky.height / 2f, 40f, 18f, 1f, true)))
            }
            held.countDown()
            assertTrue("the glass never came", eventually { isSolid(sky) })
        }
    }

    private fun isSolid(sky: SkySurfaceView): Boolean {
        val image = checkNotNull(InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot())
        val pixel = image.getPixel(sky.width / 2, sky.height / 2)
        return listOf(Color.red(pixel), Color.green(pixel), Color.blue(pixel)).zip(listOf(22, 21, 20)).all { (shown, solid) ->
            abs(
                shown - solid,
            ) <=
                2
        }
    }

    private fun engineThread(sky: SkySurfaceView): ExecutorService =
        SkySurfaceView::class.java
            .getDeclaredField("engineThread")
            .apply { isAccessible = true }
            .get(sky) as ExecutorService

    @Test
    @SdkSuppress(minSdkVersion = 36)
    fun highContrastIsSolid() =
        withPanel {
            assertEquals(false, solid)
            shell("settings put secure high_text_contrast_enabled 1")
            try {
                assertTrue("contrast was ignored", eventually { solid })
            } finally {
                shell("settings delete secure high_text_contrast_enabled")
            }
            assertTrue("solid glass stayed", eventually { !solid })
        }

    private fun withPanel(check: () -> Unit) {
        val state = GlassState { lenses = it }
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { activity ->
                activity.setContent {
                    solid = wantsHighContrast()
                    CompositionLocalProvider(LocalGlass provides state, LocalDensity provides Density(2f)) {
                        if (shown) {
                            Box(Modifier.offset { IntOffset(40, topPx) }.glass(GlassKind.PANEL, 20.dp, 18.dp) { alpha }.size(100.dp, 50.dp))
                        }
                    }
                }
            }
            check()
        }
    }

    private fun lens(
        topPx: Float,
        alpha: Float,
    ) = GlassLens(40f, topPx, 200f, 100f, 40f, 18f, alpha, true)

    private fun shell(command: String) {
        val output = InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(command)
        ParcelFileDescriptor.AutoCloseInputStream(output).use { it.readBytes() }
    }

    private fun eventually(check: () -> Boolean): Boolean =
        (1..100).any { attempt ->
            if (attempt > 1) Thread.sleep(100)
            check()
        }

    private companion object {
        const val DAYLIGHT_MS = 1_782_000_000_000L
    }
}
