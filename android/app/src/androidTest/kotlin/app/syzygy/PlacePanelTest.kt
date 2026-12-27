package app.syzygy

import android.Manifest
import android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_BACK
import android.content.Context.MODE_PRIVATE
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Command
import app.syzygy.engine.Details
import app.syzygy.engine.Distance
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.Place
import app.syzygy.engine.Selected
import app.syzygy.engine.TimeState
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.time.Instant
import java.time.ZoneId
import java.util.Locale
import java.util.TimeZone

@RunWith(AndroidJUnit4::class)
class PlacePanelTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val automation = instrumentation.uiAutomation
    private val context = instrumentation.targetContext
    private val phoneZone = TimeZone.getDefault()

    @Before
    @After
    fun reset() {
        context.getSharedPreferences("places", MODE_PRIVATE).edit(commit = true) { clear() }
        TimeZone.setDefault(phoneZone)
    }

    @Test
    fun aChosenPlaceSurvivesARestart() {
        assertEquals(PackageManager.PERMISSION_GRANTED, context.checkSelfPermission(Manifest.permission.ACCESS_COARSE_LOCATION))
        ActivityScenario.launch(MainActivity::class.java).use {
            choose("tokyo", "Tokyo")
            assertTrue(eventually { node("Place: Tokyo") != null })
        }
        ActivityScenario.launch(MainActivity::class.java).use {
            assertTrue(eventually { node("Place: Tokyo") != null })
            Thread.sleep(3_000)
            assertTrue("the phone's location replaced Tokyo", node("Place: Tokyo") != null)
        }
    }

    @Test
    fun useMyLocationReplacesAChosenPlace() {
        Places(context.getSharedPreferences("places", MODE_PRIVATE)).save(TOKYO)
        ActivityScenario.launch(MainActivity::class.java).use {
            assertTrue(eventually { press("Place: Tokyo") })
            assertTrue(eventually { press("Use my location") })
            assertTrue(eventually { chip()?.let { it != "Place: Tokyo" } == true && field() == null })
            assertFalse(checkNotNull(Places(context.getSharedPreferences("places", MODE_PRIVATE)).saved()).chosen)
        }
    }

    @Test
    fun anOlderPlaceGetsItsName() {
        Places(context.getSharedPreferences("places", MODE_PRIVATE)).save(Place(37.4, -122.08).here())
        ActivityScenario.launch(MainActivity::class.java).use {
            assertTrue(eventually { Places(context.getSharedPreferences("places", MODE_PRIVATE)).saved()?.name != null })
            assertTrue(eventually { chip()?.any { it.isDigit() } == false })
        }
    }

    @Test
    fun choosingACityMovesTheSky() {
        withScreen { screen ->
            choose("san jose, cr", "San José")
            assertTrue(eventually { field() == null && screen.place?.name == "San José" })
            assertEquals(ZoneId.of("America/Costa_Rica"), screen.place?.zone)
            assertTrue(eventually { barTime() == "Dec 21, 2026, 9:00\u202fAM" })
        }
    }

    @Test
    fun timesFollowThePlace() {
        TimeZone.setDefault(TimeZone.getTimeZone("America/Los_Angeles"))
        withScreen { screen ->
            screen.place = TOKYO
            assertTrue(eventually { barTime() == "Dec 22, 2026, 12:00\u202fAM" })
            assertTrue(eventually { press("Tonight") })
            assertTrue(texts().toString(), eventually { texts().any { "Sunset 4:3" in it && "Sunrise 6:4" in it } })
            assertTrue("no Tokyo date", texts().any { it == "Dec 21, 2026" })
            back()
            assertTrue(eventually { "Dec 21, 2026" !in texts() })
            assertTrue(eventually { press("Time: Dec 22, 2026, 12:00\u202fAM") })
            assertTrue(eventually { "Dec 22, 2026 · Japan Time" in texts() })
            assertTrue(eventually { press("Sunset") || expand() && false })
            assertTrue(eventually { barTime()?.startsWith("Dec 22, 2026, 4:3") == true })
            assertTrue(eventually { press("Midnight") })
            assertTrue(eventually { barTime() == "Dec 22, 2026, 12:00\u202fAM" })
            back()
            assertTrue(eventually { "Dec 22, 2026 · Japan Time" !in texts() })
            assertTrue(eventually { press("Tonight") })
            assertTrue(eventually { press("Moon") })
            assertTrue(eventually { screen.details != null && node("Centre") != null })
            val moonset = checkNotNull(screen.selected?.setUnixMs)
            val shown = checkNotNull(screen.time).unixMs
            val resources = context.createConfigurationContext(Configuration().apply { setLocale(Locale.US) }).resources
            val sets = eventTime(moonset, shown, Locale.US, TOKYO.zone, resources)
            assertTrue("$sets not in ${texts()}", eventually { texts().any { sets in it } })
            expand()
            val highest = clockTime(checkNotNull(screen.details?.transitUnixMs), Locale.US, TOKYO.zone)
            assertTrue("$highest not in ${texts()}", eventually { highest in texts() })
        }
    }

    @Test
    fun theCardKeepsUpWithRunningTime() {
        withScreen { screen ->
            screen.sky.post { screen.sky.send(Command.SelectObject(8u)) }
            assertTrue(eventually { screen.details?.distance != null })
            screen.sky.post { screen.sky.send(Command.SetRate(1.0)) }
            val distances = mutableSetOf<Distance?>()
            assertTrue("$distances", (1..80).any { Thread.sleep(100).let { distances.apply { add(screen.details?.distance) }.size >= 4 } })
        }
    }

    @Test
    fun coordinatesOfferThatSpot() {
        withScreen { screen ->
            openPlaces()
            type("6,2 S 106,8 E")
            assertTrue(eventually { "Near Jakarta" in texts() })
            assertTrue(press("6.2° S, 106.8° E"))
            assertTrue(eventually { field() == null })
            assertEquals(SavedPlace(Place(-6.2, 106.8), "Jakarta", ZoneId.of("Asia/Jakarta"), true), screen.place)
            openPlaces()
            type("30, -40")
            assertTrue(eventually { "Exactly this spot" in texts() && press("30° N, 40° W") })
            assertTrue(eventually { node("Place: 30° N, 40° W") != null })
        }
    }

    @Test
    fun refusedLocationStillAllowsCities() {
        withScreen { screen ->
            openPlaces()
            assertTrue(eventually { press("Use my location") })
            assertTrue(eventually { "Looking for your location…" in texts() && screen.answer != null })
            instrumentation.runOnMainSync { checkNotNull(screen.answer)(R.string.location_refused) }
            assertTrue(eventually { REFUSED in texts() })
            type("cairo")
            assertTrue(eventually { "Cairo, Egypt" in texts() && press("Cairo") })
            assertTrue(eventually { field() == null && screen.place?.name == "Cairo" })
            openPlaces()
            assertFalse(REFUSED in texts())
        }
    }

    @Test
    fun aLocationThatIsNotFoundSaysSo() {
        Places(context.getSharedPreferences("places", MODE_PRIVATE)).save(TOKYO)
        withScreen { screen ->
            screen.place = TOKYO
            openPlaces()
            assertTrue(eventually { press("Use my location") && screen.answer != null })
            instrumentation.runOnMainSync { checkNotNull(screen.answer)(R.string.location_not_found) }
            assertTrue(eventually { "Your location couldn't be found. Search for a city instead." in texts() })
            assertTrue(node("Place: Tokyo") != null)
        }
    }

    @Test
    fun aLateLocationDoesNotReplaceAChosenCity() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            choose("tokyo", "Tokyo")
            assertTrue(eventually { node("Place: Tokyo") != null })
            scenario.onActivity {
                it.onLocation(Place(1.0, 1.0))
                it.onLocation(null)
            }
            instrumentation.waitForIdleSync()
            assertEquals("Tokyo", Places(context.getSharedPreferences("places", MODE_PRIVATE)).saved()?.name)
            assertTrue(node("Place: Tokyo") != null)
        }
    }

    @Test
    fun halfAnEmojiIsHarmless() {
        withScreen {
            openPlaces()
            type("a".repeat(63) + "\uD83C\uDF03")
            assertTrue(eventually { "Nothing found" in texts() })
        }
    }

    @Test
    fun nothingFoundSaysSo() {
        withScreen {
            openPlaces()
            assertFalse("Nothing found" in texts())
            type("xx yy zz")
            assertTrue(eventually { "Nothing found" in texts() })
            type("")
            assertTrue(eventually { "Nothing found" !in texts() })
        }
    }

    @Test
    fun worksInAirplaneMode() {
        val asked = context.packageManager.getPackageInfo(context.packageName, PackageManager.GET_PERMISSIONS).requestedPermissions
        assertFalse(asked.orEmpty().contains(Manifest.permission.INTERNET))
    }

    @Test
    fun citiesFitLargeTextAndArabic() {
        withScreen(Locale.forLanguageTag("ar"), fontScale = 2f) { screen ->
            openPlaces()
            type("jakarta")
            val egypt = Locale.forLanguageTag("ar")
            val country =
                Locale
                    .Builder()
                    .setRegion("ID")
                    .build()
                    .getDisplayCountry(egypt)
            assertTrue(texts().toString(), eventually { texts().any { country in it } })
            assertTrue(press("Jakarta"))
            assertTrue(eventually { screen.place?.name == "Jakarta" })
        }
    }

    @Test
    fun theTimeFitsASmallPhone() {
        val time = TimeState(Instant.parse("2026-12-25T22:14:00Z").toEpochMilli(), 0.0, live = false, atLimit = false)
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    val localized = Configuration(LocalConfiguration.current).apply { setLocale(Locale.US) }
                    SyzygyTheme(zone = ZoneId.of("UTC")) {
                        CompositionLocalProvider(LocalConfiguration provides localized) {
                            Column(Modifier.systemBarsPadding()) {
                                for (width in listOf(332.dp, 400.dp)) {
                                    Box(Modifier.width(width)) { SkyTopBar("San José del Monte", time, false, { 1f }, {}, {}, {}, {}) }
                                }
                            }
                        }
                    }
                }
            }
            var widths = emptyList<Int>()
            assertTrue(
                eventually {
                    widths =
                        nodes()
                            .filter { it.contentDescription?.startsWith("Time: ") == true }
                            .map { Rect().also(it::getBoundsInScreen).width() }
                    widths.size == 2
                },
            )
            assertEquals("the time is cut short", widths[1], widths[0])
        }
    }

    private class Screen {
        var place by mutableStateOf<SavedPlace?>(Place(51.4779, 0.0).here())
        var time by mutableStateOf<TimeState?>(null)
        var selected by mutableStateOf<Selected?>(null)
        var details by mutableStateOf<Details?>(null)

        @Volatile var answer: ((Int?) -> Unit)? = null

        lateinit var sky: SkySurfaceView
    }

    private fun withScreen(
        locale: Locale = Locale.US,
        fontScale: Float = 1f,
        askForLocation: Boolean = false,
        test: (Screen) -> Unit,
    ) {
        val screen = Screen()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    val localized = Configuration(LocalConfiguration.current).apply { setLocale(locale) }
                    val direction = if (locale.language == "ar") LayoutDirection.Rtl else LayoutDirection.Ltr
                    CompositionLocalProvider(
                        LocalConfiguration provides localized,
                        LocalLayoutDirection provides direction,
                        LocalDensity provides Density(LocalDensity.current.density, fontScale),
                    ) {
                        SkyScreen(
                            failed = false,
                            backend = GraphicsBackend.AUTO,
                            place = screen.place,
                            askForLocation = askForLocation,
                            selected = screen.selected,
                            details = screen.details,
                            time = screen.time,
                            onUseLocation = { done -> screen.answer = done },
                            onFirstFrame = {},
                            onError = {},
                            onSelected = { selected, details ->
                                screen.selected = selected
                                screen.details = details
                            },
                            onTime = { time -> screen.time = time },
                            onPlace = { chosen -> screen.place = chosen },
                        )
                    }
                }
            }
            assertTrue(eventually { screen.time != null })
            scenario.onActivity {
                screen.sky = checkNotNull(it.window.decorView.sky())
                screen.sky.send(Command.SetRate(0.0))
                screen.sky.send(Command.SetTime(SHOWN_MS, animated = false))
            }
            assertTrue(eventually { screen.time?.unixMs == SHOWN_MS })
            test(screen)
        }
    }

    @Test
    fun theLocationButtonNeverSharesItsPlace() {
        withScreen(askForLocation = true) {
            assertTrue(eventually { node(LOCATION) != null })
            withAnimationsScaled(10) {
                assertTrue(eventually { press("Layers") })
                assertTrue("it stayed under Layers", eventually { node("Names") != null && node(LOCATION) == null })
                back()
                assertTrue(
                    eventually {
                        val shown = texts()
                        assertTrue("it came before Layers left", "Names" !in shown || LOCATION !in shown)
                        LOCATION in shown
                    },
                )
            }
            for (panel in listOf("Tonight", "Search the sky")) {
                assertTrue(panel, eventually { press(panel) })
                assertTrue("it stayed above $panel", eventually { node("Drag handle") != null && node(LOCATION) == null })
                assertTrue("no Close in $panel", eventually { press("Close") })
                assertTrue("it did not return after $panel", eventually { node(LOCATION) != null })
            }
        }
    }

    private fun expand(): Boolean =
        nodes()
            .firstOrNull { it.contentDescription?.toString() == "Drag handle" }
            ?.performAction(AccessibilityNodeInfo.ACTION_EXPAND) == true

    private fun choose(
        text: String,
        name: String,
    ) {
        openPlaces()
        type(text)
        assertTrue("no $name in ${texts()}", eventually { press(name) })
    }

    private fun openPlaces() {
        assertTrue("no place button", eventually { chip()?.let(::press) == true })
        assertTrue("no field", eventually { field() != null })
    }

    private fun chip(): String? =
        nodes().firstNotNullOfOrNull { node ->
            node.contentDescription?.toString()?.takeIf { it.startsWith("Place: ") || it == "Choose a place" }
        }

    private fun barTime(): String? =
        nodes()
            .firstNotNullOfOrNull {
                it.contentDescription?.toString()?.takeIf { text ->
                    text.startsWith("Time: ")
                }
            }?.removePrefix("Time: ")

    private fun back() {
        assertTrue(automation.performGlobalAction(GLOBAL_ACTION_BACK))
    }

    private fun type(text: String) {
        val arguments = Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text) }
        assertTrue(eventually { field()?.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, arguments) == true })
    }

    private fun field(): AccessibilityNodeInfo? = nodes().firstOrNull { it.isEditable }

    private fun node(name: String): AccessibilityNodeInfo? =
        nodes().firstOrNull { !it.isEditable && (it.text?.toString() == name || it.contentDescription?.toString() == name) }

    private fun press(name: String): Boolean =
        generateSequence(node(name)) { it.parent }
            .firstOrNull { it.isClickable }
            ?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true

    private fun texts(): List<String> = nodes().mapNotNull { it.text?.toString() }

    private fun nodes(): List<AccessibilityNodeInfo> {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) automation.clearCache()
        return automation.rootInActiveWindow?.let(::withDescendants).orEmpty()
    }

    private fun withDescendants(node: AccessibilityNodeInfo): List<AccessibilityNodeInfo> =
        listOf(node) + (0 until node.childCount).mapNotNull { node.getChild(it) }.flatMap(::withDescendants)

    private fun eventually(check: () -> Boolean): Boolean =
        (1..200).any { attempt ->
            if (attempt > 1) Thread.sleep(100)
            check()
        }

    private companion object {
        const val LOCATION = "Use my location"
        const val REFUSED = "Syzygy may not use your location. Search for a city instead."
        val SHOWN_MS = Instant.parse("2026-12-21T15:00:00Z").toEpochMilli()
        val TOKYO = SavedPlace(Place(35.6895, 139.6917), "Tokyo", ZoneId.of("Asia/Tokyo"), chosen = true)
    }
}
