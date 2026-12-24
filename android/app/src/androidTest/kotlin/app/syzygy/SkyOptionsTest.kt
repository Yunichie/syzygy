package app.syzygy

import android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_BACK
import android.content.Context.MODE_PRIVATE
import android.content.SharedPreferences
import android.content.pm.ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.util.TypedValue
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Column
import androidx.core.content.edit
import androidx.core.view.WindowCompat
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.filters.SdkSuppress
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
    fun onlyNightIsOffUntilChanged() {
        assertEquals(SkyOptions(true, true, true, true, true, night = false), preferences.skyOptions())
    }

    @Test
    fun savedOptionsRoundTrip() {
        for (bits in 0 until 64) {
            val options = SkyOptions(bits and 1 != 0, bits and 2 != 0, bits and 4 != 0, bits and 8 != 0, bits and 16 != 0, bits and 32 != 0)
            preferences.save(options)
            assertEquals(options, preferences.skyOptions())
        }
    }

    @Test
    fun olderSavedOptionsKeepTheDefaults() {
        preferences.edit(commit = true) { putBoolean("ground", false) }
        assertEquals(SkyOptions(true, false, true, true, true, night = false), preferences.skyOptions())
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
            click("Deep sky")
            assertTrue(eventually { preferences.skyOptions() == SkyOptions(false, true, false, false, false) })
            click("Ground")
            assertTrue(eventually { preferences.skyOptions() == SkyOptions(false, false, false, false, false) })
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
            val chips = listOf("Atmosphere", "Constellations", "Milky Way", "Deep sky", "Ground").map { checkNotNull(chip(it)) }
            assertTrue(chips.all(::press))
            val off = SkyOptions(false, false, false, false, false)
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

    @Test
    fun everyScreenIsRedAtNight() {
        ActivityScenario.launch(MainActivity::class.java).use {
            click("Night mode")
            assertTrue(eventually { preferences.skyOptions().night })
            assertRed("the sky")
            click("Layers")
            assertTrue(eventually { chip("Sources") != null })
            assertRed("Layers")
            click("Sources")
            assertTrue(eventually { chip("Close") != null })
            assertRed("Sources")
            click("Close")
            clickTimeChip()
            click("More")
            assertTrue(eventually { chip("Pause") != null })
            assertRed("the time panel")
            click("Tonight")
            assertTrue(eventually { chip("Moon") != null })
            assertRed("Tonight")
            click("Close")
            click("Search")
            type("moon")
            assertTrue(eventually { chip("Moon") != null })
            assertRed("Search")
            click("Moon")
            assertTrue(eventually { chip("Centre") != null })
            assertRed("the card")
            click("Night mode")
            assertTrue("night mode stays on", eventually { colours().any { Color.green(it) > 100 } })
            assertEquals(false, preferences.skyOptions().night)
        }
    }

    @Test
    @SdkSuppress(minSdkVersion = Build.VERSION_CODES.S)
    fun launchingShowsNoIcon() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                val icon = TypedValue()
                assertTrue(it.theme.resolveAttribute(android.R.attr.windowSplashScreenAnimatedIcon, icon, true))
                assertEquals(android.R.color.transparent, icon.resourceId)
            }
        }
    }

    @Test
    fun aSavedNightOpensRed() {
        preferences.edit(commit = true) { putBoolean("night", true) }
        ActivityScenario.launch(MainActivity::class.java).use {
            assertTrue(eventually { timeChip() != null })
            val colours = colours()
            assertTrue(colours.none(::isNotRed))
        }
    }

    @Test
    fun turningThePhoneKeepsTheNavigationBarDim() {
        preferences.edit(commit = true) { putBoolean("night", true) }
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            fun isDim(landscape: Boolean): Boolean {
                var dim = false
                scenario.onActivity {
                    val view = it.window.decorView
                    val bars = WindowCompat.getInsetsController(it.window, view)
                    dim = (view.width > view.height) == landscape && bars.isAppearanceLightNavigationBars
                }
                return dim
            }
            assertTrue(eventually { isDim(landscape = false) })
            scenario.onActivity { it.requestedOrientation = SCREEN_ORIENTATION_LANDSCAPE }
            assertTrue(eventually { isDim(landscape = true) })
        }
    }

    @Test
    fun chosenChipsHaveATick() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    SyzygyTheme {
                        Column {
                            ChoiceChip(true, {}, "Chosen")
                            ChoiceChip(false, {}, "Closed")
                        }
                    }
                }
            }
            assertTrue(eventually { chip("Chosen") != null && chip("Closed") != null })
            val (chosen, closed) =
                listOf("Chosen", "Closed").map { text ->
                    Rect()
                        .also {
                            generateSequence(chip(text)) { node -> node.parent }
                                .first { node ->
                                    node.isClickable
                                }.getBoundsInScreen(it)
                        }.width()
                }
            assertTrue("$chosen, $closed", chosen > closed + 10)
        }
    }

    private fun assertRed(screen: String) {
        assertTrue("$screen is not red", eventually { colours().run { none(::isNotRed) && any { Color.red(it) > 100 } } })
    }

    private fun isNotRed(colour: Int): Boolean = Color.green(colour) > 4 || Color.blue(colour) > 4

    private fun colours(): Set<Int> {
        val image = checkNotNull(instrumentation.uiAutomation.takeScreenshot()).copy(Bitmap.Config.ARGB_8888, false)
        val navigationBar = (48 * instrumentation.targetContext.resources.displayMetrics.density).toInt()
        val height = image.height - navigationBar
        val pixels = IntArray(image.width * height)
        image.getPixels(pixels, 0, image.width, 0, 0, image.width, height)
        return pixels.toSet()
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

    private fun type(text: String) {
        val arguments = Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text) }
        assertTrue(eventually { root()?.first { it.isEditable }?.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, arguments) == true })
    }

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
