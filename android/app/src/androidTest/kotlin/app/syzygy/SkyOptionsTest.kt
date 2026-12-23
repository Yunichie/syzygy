package app.syzygy

import android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_BACK
import android.content.Context.MODE_PRIVATE
import android.content.SharedPreferences
import android.graphics.Color
import android.os.Build
import android.view.accessibility.AccessibilityNodeInfo
import androidx.core.content.edit
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SkyOptionsTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val preferences: SharedPreferences = instrumentation.targetContext.getSharedPreferences("options", MODE_PRIVATE)

    @Before
    @After
    fun clear() {
        preferences.edit(commit = true) { clear() }
    }

    @Test
    fun allAreOnUntilChanged() {
        assertEquals(SkyOptions(atmosphere = true, ground = true, constellations = true, milkyWay = true), preferences.skyOptions())
    }

    @Test
    fun savedOptionsRoundTrip() {
        for (bits in 0 until 16) {
            val options = SkyOptions(bits and 1 != 0, bits and 2 != 0, bits and 4 != 0, bits and 8 != 0)
            preferences.save(options)
            assertEquals(options, preferences.skyOptions())
        }
    }

    @Test
    fun olderSavedOptionsKeepLinesAndTheMilkyWayOn() {
        preferences.edit(commit = true) { putBoolean("ground", false) }
        assertEquals(SkyOptions(atmosphere = true, ground = false, constellations = true, milkyWay = true), preferences.skyOptions())
    }

    @Test
    fun theSwitchesChangeTheSkyAndAreRemembered() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            click("Layers")
            click("Atmosphere")
            assertTrue(eventually { preferences.skyOptions() == SkyOptions(atmosphere = false, ground = true) })
            click("Layers")
            assertTrue("no night ground: ${lowPixel()}", eventually { lowPixel() in 15..45 })
            click("Layers")
            click("Constellations")
            assertTrue(eventually { preferences.skyOptions() == SkyOptions(atmosphere = false, constellations = false) })
            click("Milky Way")
            assertTrue(eventually { preferences.skyOptions() == SkyOptions(false, true, false, false) })
            click("Ground")
            assertTrue(eventually { preferences.skyOptions() == SkyOptions(false, false, false, false) })
            click("Layers")
            assertTrue("the ground is still drawn: ${lowPixel()}", eventually { lowPixel() < 5 })
            scenario.recreate()
            assertTrue("the options were lost: ${lowPixel()}", eventually { timeChip() != null && lowPixel() < 5 })
        }
    }

    @Test
    fun twoQuickPressesBothCount() {
        ActivityScenario.launch(MainActivity::class.java).use {
            click("Layers")
            assertTrue(eventually { chip("Ground") != null })
            val chips = listOf("Atmosphere", "Constellations", "Milky Way", "Ground").map { checkNotNull(chip(it)) }
            assertTrue(chips.all(::press))
            val off = SkyOptions(false, false, false, false)
            assertTrue(preferences.skyOptions().toString(), eventually { preferences.skyOptions() == off })
        }
    }

    @Test
    fun openingOnePanelClosesTheOther() {
        ActivityScenario.launch(MainActivity::class.java).use {
            clickTimeChip()
            assertTrue(eventually { chip("Time") != null && chip("Atmosphere") == null })
            click("Layers")
            assertTrue(eventually { chip("Atmosphere") != null && chip("Time") == null })
            clickTimeChip()
            assertTrue(eventually { chip("Time") != null && chip("Atmosphere") == null })
        }
    }

    @Test
    fun layersStayOpenAfterRecreation() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            click("Layers")
            assertTrue(eventually { chip("Atmosphere") != null })
            scenario.recreate()
            assertTrue(eventually { timeChip() != null && chip("Atmosphere") != null })
        }
    }

    @Test
    fun backClosesTheOpenPanel() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            for ((open, shown) in listOf(::clickTimeChip to "Time", { click("Layers") } to "Atmosphere")) {
                open()
                assertTrue(eventually { chip(shown) != null })
                assertTrue(instrumentation.uiAutomation.performGlobalAction(GLOBAL_ACTION_BACK))
                assertTrue(shown, eventually { timeChip() != null && chip(shown) == null })
                assertEquals(Lifecycle.State.RESUMED, scenario.state)
            }
        }
    }

    private fun chip(text: String): AccessibilityNodeInfo? =
        root()?.first { it.text?.toString() == text || it.contentDescription?.toString() == text }

    private fun lowPixel(): Int {
        val image = checkNotNull(instrumentation.uiAutomation.takeScreenshot())
        val reds =
            (0 until 40).map { step ->
                Color.red(image.getPixel(image.width * (2 + step) / 400, image.height * 84 / 100))
            }
        return reds.sorted()[reds.size / 2]
    }

    private fun timeChip(): AccessibilityNodeInfo? = root()?.first { it.contentDescription?.startsWith("Time: ") == true }

    private fun clickTimeChip() = assertTrue(eventually { timeChip()?.let(::press) == true })

    private fun click(text: String) = assertTrue(text, eventually { chip(text)?.let(::press) == true })

    private fun press(node: AccessibilityNodeInfo): Boolean =
        (generateSequence(node) { it.parent }.firstOrNull { it.isClickable } ?: node)
            .performAction(AccessibilityNodeInfo.ACTION_CLICK)

    private fun eventually(check: () -> Boolean): Boolean =
        (1..300).any { attempt ->
            if (attempt > 1) Thread.sleep(100)
            check()
        }

    private fun root(): AccessibilityNodeInfo? {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) instrumentation.uiAutomation.clearCache()
        return instrumentation.uiAutomation.rootInActiveWindow
    }

    private fun AccessibilityNodeInfo.first(matches: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? =
        takeIf(matches) ?: (0 until childCount).firstNotNullOfOrNull { getChild(it)?.first(matches) }
}
