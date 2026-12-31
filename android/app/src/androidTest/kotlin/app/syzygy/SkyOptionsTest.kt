package app.syzygy

import android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_BACK
import android.content.Context.MODE_PRIVATE
import android.content.SharedPreferences
import android.content.pm.ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.util.TypedValue
import android.view.InputDevice
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import androidx.core.view.WindowCompat
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.filters.SdkSuppress
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Command
import app.syzygy.engine.GridMark
import app.syzygy.engine.LabelText
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.util.Locale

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
    fun nightAndGridsAreOffUntilChanged() {
        assertEquals(SkyOptions(), preferences.skyOptions())
    }

    @Test
    fun savedOptionsRoundTrip() {
        for (bits in 0 until 1024) {
            val (names, atmosphere, ground, lines, milkyWay) = (0..4).map { bits and (1 shl it) != 0 }
            val options =
                SkyOptions(
                    names,
                    atmosphere,
                    ground,
                    lines,
                    milkyWay,
                    bits and 32 != 0,
                    bits and 64 != 0,
                    bits and 128 != 0,
                    bits and 256 != 0,
                    bits and 512 != 0,
                )
            preferences.save(options)
            assertEquals(options, preferences.skyOptions())
        }
    }

    @Test
    fun olderSavedOptionsKeepTheDefaults() {
        preferences.edit(commit = true) { putBoolean("ground", false) }
        assertEquals(SkyOptions(ground = false), preferences.skyOptions())
    }

    @Test
    fun satellitesAreOnUnlessSwitchedOff() {
        assertTrue(preferences.skyOptions().satellites)
        ActivityScenario.launch(MainActivity::class.java).use {
            click("Layers")
            assertTrue(eventually { isOn("Satellites") })
            click("Satellites")
            assertTrue(eventually { preferences.skyOptions() == SkyOptions(satellites = false) })
        }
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
            click("Lines")
            assertTrue(eventually { preferences.skyOptions() == SkyOptions(atmosphere = false, constellations = false) })
            click("Milky Way")
            assertTrue(eventually { preferences.skyOptions() == SkyOptions(atmosphere = false, constellations = false, milkyWay = false) })
            click("Clusters")
            assertTrue(eventually { preferences.skyOptions() == SkyOptions(true, false, true, false, false, false) })
            click("Ground")
            assertTrue(eventually { preferences.skyOptions() == SkyOptions(true, false, false, false, false, false) })
            click("Layers")
            assertTrue("the ground is still drawn: ${lowPixel()}", eventually { lowPixel() < 5 })
            scenario.recreate()
            assertTrue("the options were lost: ${lowPixel()}", eventually { timeChip() != null && lowPixel() < 5 })
        }
    }

    @Test
    fun gridsStartOff() {
        ActivityScenario.launch(MainActivity::class.java).use {
            click("Layers")
            assertTrue(eventually { chip("Azimuthal") != null && !isOn("Azimuthal") && !isOn("Equatorial") })
            click("Azimuthal")
            click("Equatorial")
            assertTrue(eventually { preferences.skyOptions() == SkyOptions(azimuthalGrid = true, equatorialGrid = true) })
        }
    }

    @Test
    fun theSwitchesFormThreeRows() {
        val names =
            listOf("Names", "Lines", "Azimuthal", "Equatorial", "Clusters", "Satellites", "Milky Way", "Atmosphere", "Ground")
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            for ((fontScale, rows) in listOf(1f to listOf(3, 3, 3), 2f to listOf(2, 2, 2, 2, 1))) {
                scenario.onActivity {
                    it.setContent {
                        CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, fontScale)) {
                            SyzygyTheme(false) { Box(Modifier.width(320.dp)) { LayersPopover(SkyOptions(), {}) } }
                        }
                    }
                }
                val density = instrumentation.targetContext.resources.displayMetrics.density
                val places = { names.mapNotNull { name -> button(name)?.let { Rect().apply(it::getBoundsInScreen) } } }
                assertTrue("$fontScale: ${places()}", eventually { places().groupBy { it.top }.values.map { it.size } == rows })
                assertTrue("${places()}", places().all { it.width() >= 48 * density && it.height() >= 48 * density })
            }
        }
    }

    @Test
    fun gridNumbersAreWrittenInTheLanguage() {
        val context = instrumentation.targetContext
        val german = context.createConfigurationContext(Configuration(context.resources.configuration).apply { setLocale(Locale.GERMANY) })
        val written = { mark: GridMark, arcmin: Int -> labelString(german.resources, LabelText.Grid(mark, arcmin)) }
        assertEquals("NE", written(GridMark.AZIMUTH, 45 * 60))
        assertEquals("15°", written(GridMark.AZIMUTH, 15 * 60))
        assertEquals("\u22120,5°", written(GridMark.HEIGHT, -30))
        assertEquals("+20°", written(GridMark.DECLINATION, 20 * 60))
        assertEquals("0°", written(GridMark.DECLINATION, 0))
        assertEquals("5h", written(GridMark.HOUR, 5 * 900))
        assertEquals("5h 20m", written(GridMark.HOUR, 5 * 900 + 300))
    }

    @Test
    fun twoQuickPressesBothCount() {
        ActivityScenario.launch(MainActivity::class.java).use {
            click("Layers")
            assertTrue(eventually { chip("Ground") != null })
            val chips = listOf("Names", "Atmosphere", "Lines", "Milky Way", "Clusters", "Ground").map { checkNotNull(chip(it)) }
            assertTrue(chips.all(::press))
            val off = SkyOptions(false, false, false, false, false, false)
            assertTrue(preferences.skyOptions().toString(), eventually { preferences.skyOptions() == off })
        }
    }

    @Test
    fun onlyOnePanelIsOpen() {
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
    fun iconsShowWhatIsOn() {
        preferences.save(SkyOptions(atmosphere = false))
        ActivityScenario.launch(MainActivity::class.java).use {
            click("Layers")
            assertTrue(eventually { isOn("Lines") && inkOf("Lines") > 240 })
            click("Lines")
            assertTrue("${inkOf("Lines")}", eventually { !isOn("Lines") && inkOf("Lines") in 170..220 })
            assertTrue(isOn("Names"))
        }
    }

    @Test
    fun theSkyClosesLayers() {
        ActivityScenario.launch(MainActivity::class.java).use {
            click("Layers")
            val names = Rect()
            assertTrue(eventually { chip("Names")?.getBoundsInScreen(names) != null })
            val density = instrumentation.targetContext.resources.displayMetrics.density
            tap(names.exactCenterX(), names.top - 48 * density)
            Thread.sleep(500)
            assertTrue("a touch on the panel reached the sky", chip("Names") != null)
            tap(names.exactCenterX(), 400 * density)
            assertTrue("Layers stayed", eventually { root() != null && chip("Names") == null })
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
    fun backClosesLayersBeforeTheCard() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            assertTrue(eventually { timeChip() != null })
            scenario.onActivity { checkNotNull(it.window.decorView.sky()).send(Command.SelectObject(MOON)) }
            assertTrue(eventually { chip("Centre") != null })
            click("Layers")
            assertTrue(eventually { chip("Atmosphere") != null })
            assertTrue("two panels are open", eventually { root() != null && chip("Centre") == null })
            assertTrue(instrumentation.uiAutomation.performGlobalAction(GLOBAL_ACTION_BACK))
            assertTrue("Layers stayed", eventually { root() != null && chip("Atmosphere") == null })
            assertTrue("the card left", eventually { chip("Centre") != null })
            assertTrue(instrumentation.uiAutomation.performGlobalAction(GLOBAL_ACTION_BACK))
            assertTrue("the card stayed", eventually { root() != null && chip("Centre") == null })
        }
    }

    @Test
    fun everyScreenIsRedAtNight() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            click("Night mode")
            assertTrue(eventually { preferences.skyOptions().night })
            assertRed("the sky")
            click("Layers")
            assertTrue(eventually { chip("Atmosphere") != null })
            assertRed("Layers")
            clickTimeChip()
            assertTrue(eventually { chip("Now") != null })
            assertRed("the time sheet")
            click("Close")
            click("Tonight")
            assertTrue(eventually { chip("Moon") != null })
            assertRed("Tonight")
            assertTrue(
                eventually {
                    root()?.first { it.isScrollable }?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
                    chip("Sources")?.let(::press) == true
                },
            )
            assertTrue(eventually { root() != null && chip("Drag handle") == null })
            assertRed("Sources")
            click("Close")
            assertTrue(eventually { chip("Drag handle") != null && scenario.hasFocus() })
            assertTrue(instrumentation.uiAutomation.performGlobalAction(GLOBAL_ACTION_BACK))
            click("Search the sky")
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
    fun theControlsBlendIntoRed() {
        ActivityScenario.launch(MainActivity::class.java).use {
            assertTrue(eventually { chip("Layers") != null && inkOf("Layers") > 240 })
            withAnimationsScaled(30) {
                click("Night mode")
                val inks = mutableListOf<Int>()
                assertTrue("not red", eventually { inkOf("Layers").also(inks::add) < 5 })
                assertTrue("no blend: $inks", inks.any { it in 20..235 })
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

    private fun ActivityScenario<MainActivity>.hasFocus(): Boolean {
        var focused = false
        onActivity { focused = it.hasWindowFocus() }
        return focused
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

    @Suppress("DEPRECATION")
    private fun button(layer: String): AccessibilityNodeInfo? = generateSequence(chip(layer)) { it.parent }.firstOrNull { it.isCheckable }

    private fun isOn(layer: String): Boolean = button(layer)?.isChecked == true

    private fun inkOf(layer: String): Int {
        val bounds = Rect().also { checkNotNull(chip(layer)).getBoundsInScreen(it) }
        val image = checkNotNull(instrumentation.uiAutomation.takeScreenshot()).copy(Bitmap.Config.ARGB_8888, false)
        return (bounds.left until bounds.right).maxOf { x ->
            (bounds.top until bounds.bottom).maxOf { y -> Color.green(image.getPixel(x, y)) }
        }
    }

    private fun tap(
        x: Float,
        y: Float,
    ) {
        val now = SystemClock.uptimeMillis()
        for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
            val event = MotionEvent.obtain(now, now, action, x, y, 0).apply { source = InputDevice.SOURCE_TOUCHSCREEN }
            assertTrue(instrumentation.uiAutomation.injectInputEvent(event, true))
            event.recycle()
        }
    }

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

    private companion object {
        const val MOON = 8u
    }
}
