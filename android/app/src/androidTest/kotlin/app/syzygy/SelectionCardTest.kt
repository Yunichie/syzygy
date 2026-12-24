package app.syzygy

import android.content.res.Configuration
import android.graphics.Rect
import android.os.Build
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.BodyKind
import app.syzygy.engine.Command
import app.syzygy.engine.DeepSkyKind
import app.syzygy.engine.Designation
import app.syzygy.engine.Selected
import app.syzygy.engine.SkyObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.time.Instant
import java.time.ZoneId
import java.util.Locale
import java.util.TimeZone
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.math.ceil

@RunWith(AndroidJUnit4::class)
class SelectionCardTest {
    @Test
    fun designationTexts() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val arabic = context.createConfigurationContext(Configuration().apply { setLocale(Locale.forLanguageTag("ar-EG")) }).resources
        assertEquals("HIP 32349", designationText(resources, Designation.Hipparcos(32349u)))
        assertEquals("TYC 4628-237-1", designationText(resources, Designation.Tycho2(4628u, 237u, 1u)))
        assertEquals("Gaia DR3 3", designationText(resources, Designation.GaiaDr3(3uL)))
        assertEquals("HIP 32349", designationText(arabic, Designation.Hipparcos(32349u)))
    }

    @Test
    fun sizesReadWell() {
        val sizes =
            listOf(
                Triple(177.83, 69.66, "3.0° × 1.2° across"),
                Triple(8.0, 4.0, "8.0′ × 4.0′ across"),
                Triple(0.75, null, "45″ across"),
                Triple(9.99, null, "10.0′ across"),
                Triple(10.0, 9.0, "10′ × 9′ across"),
                Triple(60.0, null, "1.0° across"),
                Triple(20.0, 20.0, "20′ across"),
            )
        for ((major, minor, text) in sizes) assertEquals(text, sizeText(resources, major, minor, Locale.UK))
        assertEquals("3,0° × 1,2° across", sizeText(resources, 177.83, 69.66, Locale.GERMANY))
    }

    @Test
    fun eventTimeOnTheSameDay() {
        assertEquals("15:53", eventTime(ms("2026-12-21T15:53:00Z"), SHOWN_MS, Locale.UK, UTC, resources))
    }

    @Test
    fun eventTimeNamesOtherDays() {
        val event = ms("2026-12-22T08:06:00Z")
        val british = eventTime(event, SHOWN_MS, Locale.UK, UTC, resources)
        assertTrue(british, "Tue" in british && "08:06" in british)
        val arabic = eventTime(event, SHOWN_MS, Locale.forLanguageTag("ar"), UTC, resources)
        assertTrue(arabic, arabic.isNotEmpty() && arabic != british)
        val egyptian = eventTime(event, SHOWN_MS, Locale.forLanguageTag("ar-EG"), UTC, resources)
        assertTrue(egyptian, egyptian.any { it in '\u0660'..'\u0669' } && egyptian.none { it in '0'..'9' })
    }

    @Test
    fun eventTimeTakesTheDayFromTheZone() {
        val event = ms("2026-12-21T17:30:00Z")
        assertEquals("17:30", eventTime(event, SHOWN_MS, Locale.UK, UTC, resources))
        assertEquals("Tue 00:30", eventTime(event, SHOWN_MS, Locale.UK, ZoneId.of("Asia/Jakarta"), resources))
    }

    @Test
    fun eventTimeRoundsToTheNearestMinute() {
        val times =
            mapOf(
                "2026-12-21T15:53:29.999Z" to "15:53",
                "2026-12-21T15:53:30Z" to "15:54",
                "2026-12-21T23:59:40Z" to "Tue 00:00",
            )
        assertEquals(times, times.mapValues { eventTime(ms(it.key), SHOWN_MS, Locale.UK, UTC, resources) })
    }

    @Test
    fun belowTheHorizonText() {
        cardShows("Below the horizon in the south-west" to star(-5.0, null, null))
    }

    @Test
    fun setText() {
        cardShows("Sets 15:53" to star(20.0, null, "2026-12-21T15:53:00Z"))
    }

    @Test
    fun noRiseText() {
        cardShows("Doesn't rise in the next day" to star(-5.0, null, null))
    }

    @Test
    fun noSetText() {
        cardShows("Doesn't set in the next day" to star(20.0, null, null))
    }

    @Test
    fun theNextEventIsShown() {
        cardShows(
            "Sets 15:01" to star(20.0, "2026-12-22T08:06:00Z", "2026-12-21T15:01:00Z"),
            "Sets 15:02" to star(-0.3, "2026-12-22T08:06:00Z", "2026-12-21T15:02:00Z"),
            "Rises 14:03" to star(-20.0, "2026-12-21T14:03:00Z", "2026-12-21T22:00:00Z"),
            "Rises 14:04" to star(-0.3, "2026-12-21T14:04:00Z", "2026-12-21T22:00:00Z"),
            "Rises 14:05" to star(0.3, "2026-12-21T14:05:00Z", "2026-12-21T22:00:00Z"),
            "Rises Tue 08:06" to star(-20.0, "2026-12-22T08:06:00Z", null),
        )
    }

    @Test
    fun theEngineDecidesWhatIsUp() {
        val setting = star(-0.1, null, "2026-12-21T15:53:00Z").copy(up = true)
        val staying = star(-0.1, null, null).copy(up = true)
        cardShows(
            "0° above the horizon in the south-west" to setting,
            "Sets 15:53" to setting,
            "Doesn't set in the next day" to staying,
        )
    }

    @Test
    fun cardNamesTheConstellation() {
        val placed = star(20.0, null, null)
        cardShows("In Triangulum Australe" to placed.copy(constellation = "Triangulum Australe"))
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { BritishCard(placed) } }
            assertTrue(appears("Doesn't set in the next day"))
            assertTrue(shownTexts().none { it.startsWith("In ") })
        }
    }

    @Test
    fun constellationCardHasNoMagnitude() {
        val orion = star(20.0, null, "2026-12-21T15:53:00Z").copy(`object` = SkyObject.Constellation("Orion"), vMag = null)
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { BritishCard(orion) } }
            assertTrue(appears("Orion"))
            assertTrue(shownTexts().toString(), "Constellation" in shownTexts() && shownTexts().none { "magnitude" in it })
        }
    }

    @Test
    fun aGalaxyCard() {
        cardShowsAll(
            deepSky(GALAXY).copy(vMag = 3.44),
            listOf("Andromeda Galaxy", "Galaxy · magnitude 3.4", "3.0° × 1.2° across", "M 31 · NGC 224", "Look closer"),
        )
    }

    @Test
    fun aBlueMagnitudeSaysSo() {
        cardShowsAll(deepSky(GALAXY.copy(blueMag = 12.76)), listOf("Galaxy · blue magnitude 12.8"))
    }

    @Test
    fun noMagnitudeShowsOnlyTheKind() {
        cardShowsAll(deepSky(GALAXY.copy(kind = DeepSkyKind.DARK_NEBULA, majorArcmin = null)), listOf("Dark nebula"))
    }

    @Test
    fun anUnnamedObjectUsesItsNumber() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { BritishCard(deepSky(GALAXY.copy(name = null, designations = listOf("NGC 891")))) } }
            assertTrue(appears("NGC 891"))
            assertEquals(1, shownTexts().count { "NGC 891" in it })
        }
    }

    @Test
    fun aLongCardFits() {
        val long = deepSky(GALAXY.copy(designations = listOf("M 31", "NGC 224", "IC 9001", "C 99", "UGC 454")))
        for (direction in LayoutDirection.entries) {
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                scenario.onActivity {
                    it.setContent {
                        CompositionLocalProvider(
                            LocalDensity provides Density(LocalDensity.current.density, 2f),
                            LocalLayoutDirection provides direction,
                        ) {
                            Box(Modifier.width(260.dp)) { BritishCard(long) }
                        }
                    }
                }
                val numbers = "M 31 · NGC 224 · IC 9001 · C 99 · UGC 454"
                assertTrue(appears(numbers))
                val density = resources.displayMetrics.density
                for (text in listOf("Andromeda Galaxy", "Galaxy", "3.0° × 1.2° across", numbers, "Centre", "Look closer")) {
                    val bounds = Rect().also(checkNotNull(shown()?.first { it.text?.toString() == text }, { text })::getBoundsInScreen)
                    assertTrue("$direction $text $bounds", bounds.height() > 0 && bounds.width() in 1..ceil(260 * density).toInt())
                }
            }
        }
    }

    @Test
    fun centreButtonReports() {
        val pressed = CountDownLatch(1)
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { BritishCard(star(20.0, null, null), onCentre = { pressed.countDown() }) } }
            press("Centre")
            assertTrue(pressed.await(30, TimeUnit.SECONDS))
        }
    }

    @Test
    fun planetCardOffersLookCloser() {
        val asked = CompletableFuture<Boolean>()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { BritishCard(jupiter(close = false), onLook = asked::complete) } }
            press("Look closer")
            assertTrue(asked.get(30, TimeUnit.SECONDS))
            assertTrue("Zoom out" !in shownTexts())
        }
    }

    @Test
    fun starCardDoesNotOfferLookCloser() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { BritishCard(star(20.0, null, null)) } }
            assertTrue(appears("Centre"))
            assertTrue(shownTexts().none { it == "Look closer" || it == "Zoom out" })
        }
    }

    @Test
    fun closeCardOffersZoomOut() {
        for (selected in listOf(jupiter(close = true), star(20.0, null, null).copy(close = true))) {
            val asked = CompletableFuture<Boolean>()
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                scenario.onActivity { it.setContent { BritishCard(selected, onLook = asked::complete) } }
                press("Zoom out")
                assertTrue(!asked.get(30, TimeUnit.SECONDS))
                assertTrue("Look closer" !in shownTexts())
            }
        }
    }

    @Test
    fun bothButtonsFitAtDoubleFontSize() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, 2f)) {
                        Box(Modifier.width(260.dp)) { BritishCard(jupiter(close = false)) }
                    }
                }
            }
            assertTrue(appears("Look closer"))
            val density = resources.displayMetrics.density
            val bounds = listOf("Centre", "Look closer").map { Rect().also(button(it)::getBoundsInScreen) }
            assertTrue("$bounds", bounds.all { it.height() >= 48 * density - 1 && it.width() <= 260 * density })
            assertTrue("$bounds", !Rect.intersects(bounds[0], bounds[1]))
        }
    }

    @Test
    fun lookCloserThenZoomOutInTheApp() {
        FirstFrames.clear()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            assertTrue("sky never drew after launch", FirstFrames.awaitOne())
            scenario.onActivity { checkNotNull(it.window.decorView.sky()).send(Command.SelectObject(JUPITER_ID)) }
            press("Look closer")
            press("Zoom out")
            assertTrue(appears("Look closer"))
        }
    }

    private fun button(text: String): AccessibilityNodeInfo =
        generateSequence(shown()?.first { it.text?.toString() == text }) { it.parent }.first { it.isClickable }

    private fun press(text: String) {
        assertTrue(text, appears(text))
        assertTrue(button(text).performAction(AccessibilityNodeInfo.ACTION_CLICK))
    }

    private val resources = InstrumentationRegistry.getInstrumentation().targetContext.resources

    private fun ms(time: String): Long = Instant.parse(time).toEpochMilli()

    private fun star(
        altitudeDeg: Double,
        rise: String?,
        set: String?,
    ) = Selected(
        SkyObject.Star(null, Designation.GaiaDr3(3uL)),
        8.0,
        altitudeDeg,
        225.0,
        rise?.let(::ms),
        null,
        set?.let(::ms),
        altitudeDeg >= 0,
        null,
        false,
    )

    private fun deepSky(sky: SkyObject.DeepSky) = star(20.0, null, null).copy(`object` = sky, vMag = null)

    private fun cardShowsAll(
        selected: Selected,
        texts: List<String>,
    ) {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { BritishCard(selected) } }
            for (text in texts) assertTrue("$text not in ${shownTexts()}", appears(text))
        }
    }

    private fun jupiter(close: Boolean) = star(20.0, null, null).copy(`object` = SkyObject.Body(BodyKind.JUPITER), close = close)

    private fun cardShows(vararg cases: Pair<String, Selected>) {
        val zone = TimeZone.getDefault()
        TimeZone.setDefault(TimeZone.getTimeZone("UTC"))
        try {
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                for ((text, selected) in cases) {
                    scenario.onActivity { it.setContent { BritishCard(selected) } }
                    assertTrue(text, appears(text))
                }
            }
        } finally {
            TimeZone.setDefault(zone)
        }
    }

    @Composable
    private fun BritishCard(
        selected: Selected,
        onCentre: () -> Unit = {},
        onLook: (Boolean) -> Unit = {},
    ) {
        val british = Configuration(LocalConfiguration.current).apply { setLocale(Locale.UK) }
        CompositionLocalProvider(LocalConfiguration provides british) {
            MaterialTheme {
                Column {
                    SelectionCard(selected, SHOWN_MS, {}, onCentre = onCentre, onLook = onLook)
                    SelectionDetails(selected, {})
                }
            }
        }
    }

    private fun appears(text: String): Boolean =
        (1..300).any { attempt ->
            if (attempt > 1) Thread.sleep(100)
            text in shownTexts()
        }

    private fun shown(): AccessibilityNodeInfo? {
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) automation.clearCache()
        return automation.rootInActiveWindow
    }

    private fun shownTexts(): List<String> = shown()?.texts().orEmpty()

    private fun AccessibilityNodeInfo.first(matches: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? =
        takeIf(matches) ?: (0 until childCount).firstNotNullOfOrNull { getChild(it)?.first(matches) }

    private fun AccessibilityNodeInfo.texts(): List<String> =
        listOfNotNull(text?.toString()) + (0 until childCount).flatMap { getChild(it)?.texts().orEmpty() }

    private companion object {
        const val JUPITER_ID = 4u
        val GALAXY =
            SkyObject.DeepSky(DeepSkyKind.GALAXY, "Andromeda Galaxy", listOf("M 31", "NGC 224"), 177.83, 69.66, null)
        const val SHOWN_MS = 1_797_854_400_000L
        val UTC: ZoneId = ZoneId.of("UTC")
    }
}
