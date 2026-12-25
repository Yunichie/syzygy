package app.syzygy

import android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_BACK
import android.content.pm.ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE
import android.content.res.Configuration
import android.graphics.Rect
import android.os.Build
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.BodyKind
import app.syzygy.engine.Command
import app.syzygy.engine.DeepSkyKind
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.Highlight
import app.syzygy.engine.MoonNight
import app.syzygy.engine.MoonPhase
import app.syzygy.engine.Place
import app.syzygy.engine.PlanetNight
import app.syzygy.engine.SkyEvent
import app.syzygy.engine.SkyObject
import app.syzygy.engine.TimeSpan
import app.syzygy.engine.TimeState
import app.syzygy.engine.TonightReport
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.time.Instant
import java.time.ZoneId
import java.util.Locale
import java.util.TimeZone
import java.util.concurrent.CopyOnWriteArrayList

@RunWith(AndroidJUnit4::class)
class TonightPanelTest {
    private val automation = InstrumentationRegistry.getInstrumentation().uiAutomation

    @Test
    fun showsDarknessMoonAndPlanets() {
        withPanel(REPORT) {
            row("Tonight", "21 Dec 2026")
            row(joined("Sunset 15:53", "Sunrise 08:04"))
            row(DARK_TEXT)
            row("Moon", joined("Waxing gibbous", "93% lit", "Sets 05:21", "Rises 11:58"))
            row("Venus", joined("05:10 – 07:20"))
            row("Jupiter", joined("21:40 – 07:15"))
        }
    }

    @Test
    fun highlightsFollowTheMoon() {
        val picked = CopyOnWriteArrayList<Pair<UInt, Long>>()
        withPanel(REPORT.copy(highlights = HIGHLIGHTS), onPick = { id, unixMs -> picked.add(id to unixMs) }) {
            row(MEETING_TITLE, joined("Best at 21:20"))
            row("Geminids", joined("Meteor shower peaks tonight", "Best at 02:00", "Meteors come from \u2068Gemini\u2069"))
            val ursids = listOf("Best at 06:00", "Meteors come from \u2068Ursa Minor\u2069", "Moonlight will hide the faint ones")
            row("Ursids", joined("Meteor shower peaks tonight", *ursids.toTypedArray()))
            assertTrue(checkNotNull(node("Highlights")).isHeading)
            val inOrder = listOf(DARK_TEXT, "Moon", "Highlights", MEETING_TITLE, "Geminids", "Ursids", "Planets")
            assertEquals(inOrder, nodes().mapNotNull { it.text?.toString() }.filter { it in inOrder })
            for (title in listOf(MEETING_TITLE, "Geminids")) assertTrue(title, eventually { press(title) })
            assertTrue(picked.toString(), eventually { picked.size == 2 })
            assertEquals(HIGHLIGHTS.take(2).map { it.id to it.bestUnixMs }, picked)
        }
    }

    @Test
    fun aCoveredPlanetIsBehindTheMoon() {
        val covered = Highlight(6u, ms("2026-12-21T21:20:00Z"), SkyEvent.Meeting(BodyKind.MOON, BodyKind.JUPITER, 0.02, covered = true))
        withPanel(REPORT.copy(highlights = listOf(covered))) {
            row(joined("\u2068Moon\u2069 passes in front of \u2068Jupiter\u2069"), joined("Around 21:20"))
        }
    }

    @Test
    fun aSuggestionRow() {
        val globular = SkyObject.DeepSky(DeepSkyKind.GLOBULAR_CLUSTER, "Hercules Globular Cluster", listOf("M 13"), 20.0, 20.0, null)
        val pleiades = SkyObject.DeepSky(DeepSkyKind.OPEN_CLUSTER, "Pleiades", listOf("M 45"), 150.0, 150.0, null)
        val suggestions =
            listOf(
                Highlight(50_090u, ms("2026-12-21T22:40:00Z"), SkyEvent.WellPlaced(globular, needsAid = true)),
                Highlight(50_091u, ms("2026-12-21T22:50:00Z"), SkyEvent.WellPlaced(pleiades, needsAid = false)),
            )
        withPanel(REPORT.copy(highlights = suggestions)) {
            row("Hercules Globular Cluster", joined("Globular cluster", "Best at 22:40", "needs binoculars"))
            row("Pleiades", joined("Open cluster", "Best at 22:50"))
        }
    }

    @Test
    fun noHighlightsNoHeading() {
        withPanel(REPORT) {
            row("Tonight", "21 Dec 2026")
            assertEquals(null, node("Highlights"))
        }
    }

    @Test
    fun theSheetIsAnnouncedByItsTitle() {
        ActivityScenario.launch(MainActivity::class.java).use {
            openTonight()
            assertTrue("no pane title", eventually { nodes().any { it.paneTitle?.toString() == "Tonight" } })
        }
    }

    @Test
    fun faintPlanetsSayWhatTheyNeed() {
        withPanel(REPORT) {
            row("Uranus", joined("17:20 – 03:30", "needs binoculars"))
            row("Neptune", joined("18:00 – 21:10", "needs a telescope"))
        }
    }

    @Test
    fun planetBarsAreReadAloud() {
        withPanel(REPORT) {
            for (planet in REPORT.planets) {
                assertTrue(
                    eventually {
                        node(
                            planet.body.name
                                .lowercase()
                                .replaceFirstChar(Char::uppercase),
                        ) !=
                            null
                    },
                )
            }
            assertTrue(checkNotNull(node("Planets")).isHeading)
            assertTrue(row("Jupiter", joined("21:40 – 07:15")).isClickable)
            assertTrue(
                "a bar without words",
                nodes().filter { it.isScreenReaderFocusable }.all {
                    withDescendants(it).any {
                        it.text != null ||
                            it.contentDescription != null
                    }
                },
            )
        }
    }

    @Test
    fun aNightWithoutDarknessSaysSo() {
        withPanel(REPORT.copy(dark = null)) {
            row(joined("Sunset 15:53", "Sunrise 08:04"))
            row("It doesn't get fully dark")
            row("Jupiter", joined("21:40 – 07:15"))
        }
    }

    @Test
    fun midsummerWithoutSunsetStillDraws() {
        withPanel(REPORT.copy(sunDown = null, dark = null)) {
            row("The Sun doesn't set")
            row("Jupiter", joined("21:40 – 07:15"))
        }
        withPanel(REPORT.copy(sunDown = TimeSpan(5, 5), dark = null)) { row("Jupiter", joined("21:40 – 07:15")) }
    }

    @Test
    fun midnightSunSaysSo() {
        withPanel(REPORT.copy(sunDown = null, dark = null, planets = emptyList())) {
            row("Tonight", "21 Dec 2026")
            row("The Sun doesn't set")
            row("It doesn't get fully dark")
            row("No planets tonight")
        }
    }

    @Test
    fun polarNightSaysSo() {
        withPanel(REPORT.copy(sunDown = REPORT.window)) { row("The Sun doesn't rise") }
    }

    @Test
    fun solarNoonIsNeitherSunsetNorSunrise() {
        val sunDown = checkNotNull(REPORT.sunDown)
        withPanel(REPORT.copy(sunDown = sunDown.copy(untilUnixMs = REPORT.window.untilUnixMs))) { row(joined("Sunset 15:53")) }
        withPanel(REPORT.copy(sunDown = sunDown.copy(fromUnixMs = REPORT.window.fromUnixMs))) { row(joined("Sunrise 08:04")) }
    }

    @Test
    fun theLengthAgreesWithTheTimesShown() {
        val dark = span("2026-12-21T17:57:29Z", "2026-12-22T05:59:31Z")
        withPanel(REPORT.copy(dark = dark)) { row(DARK_TEXT) }
    }

    @Test
    fun theDateIsWhereTheEveningStarts() {
        withPanel(REPORT, zone = "Asia/Tokyo") { row("Tonight", "22 Dec 2026") }
    }

    @Test
    fun pickingReportsIdAndTime() {
        val picked = CopyOnWriteArrayList<Pair<UInt, Long>>()
        withPanel(REPORT, onPick = { id, unixMs -> picked.add(id to unixMs) }) {
            for (title in listOf("Moon", "Jupiter")) assertTrue(title, eventually { press(title) })
            assertTrue(picked.toString(), eventually { picked.size == 2 })
            assertEquals(listOf(2u to ms("2026-12-21T15:53:00Z"), 6u to ms("2026-12-22T02:30:00Z")), picked)
            val clickable =
                nodes().filter { it.isClickable }.map { row ->
                    withDescendants(row)
                        .firstNotNullOf {
                            it.text
                                ?: it.contentDescription
                        }.toString()
                }
            assertEquals(setOf("Close", "Moon", "Venus", "Jupiter", "Uranus", "Neptune", "Sources"), clickable.toSet())
        }
    }

    @Test
    fun missingReportSaysSo() {
        withPanel(null) {
            row("Tonight isn't available for this date")
            row("Tonight")
        }
    }

    @Test
    fun aMoonThatStaysDownCannotBePicked() {
        val byDay = MoonNight(2u, MoonPhase.NEW, 0.01, ms("2026-12-22T08:30:00Z"), ms("2026-12-21T15:20:00Z"), null)
        withPanel(REPORT.copy(moon = byDay)) {
            assertFalse(row("Moon", joined("New moon", "1% lit", "Sets 15:20", "Rises 08:30")).isClickable)
        }
    }

    @Test
    fun aMoonWithoutRiseOrSet() {
        val still = REPORT.moon.copy(riseUnixMs = null, setUnixMs = null)
        withPanel(REPORT.copy(moon = still)) {
            assertTrue(row("Moon", joined("Waxing gibbous", "93% lit", "Doesn't set tonight")).isClickable)
        }
        val down = still.copy(upUnixMs = null)
        withPanel(REPORT.copy(moon = down)) {
            assertFalse(row("Moon", joined("Waxing gibbous", "93% lit", "Doesn't rise tonight")).isClickable)
        }
        withPanel(REPORT.copy(moon = down, sunDown = null, dark = null, planets = emptyList())) {
            assertFalse(row("Moon", joined("Waxing gibbous", "93% lit")).isClickable)
        }
    }

    @Test
    fun numbersFollowTheLocale() {
        withPanel(REPORT.copy(highlights = HIGHLIGHTS), locale = Locale.forLanguageTag("ar-EG")) {
            for (number in listOf("\u2068٢٫١°\u2069", "(\u2068١٢ h ٣ min\u2069)", "٩٣٪")) {
                assertTrue(number, eventually { nodes().any { it.text?.contains(number) == true } })
            }
        }
    }

    @Test
    fun backClosesTheSheet() {
        ActivityScenario.launch(MainActivity::class.java).use {
            openTonight()
            assertTrue(automation.performGlobalAction(GLOBAL_ACTION_BACK))
            assertTrue("Back didn't close the sheet", eventually { node(SEARCH) != null && node("Moon") == null })
        }
    }

    @Test
    fun rotationKeepsTheOpenSheet() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            openTonight()
            turnToLandscape(scenario)
            assertTrue("rotation closed the panel", shows("Close") && node(SEARCH) == null)
            scenario.recreate()
            assertTrue("recreation closed the panel", eventually { shows("Moon") && shows("Close") })
        }
    }

    @Test
    fun largeTextStillScrolls() {
        withLargeText { scenario ->
            turnToLandscape(scenario)
            openTonight()
            assertFalse(shows("Neptune"))
            scrollTo("Neptune")
            assertTrue(automation.performGlobalAction(GLOBAL_ACTION_BACK))
            assertTrue(eventually { node(SEARCH) != null && node("Moon") == null })
        }
    }

    @Test
    fun barsFitASmallPhone() {
        for (locale in listOf(Locale.UK, Locale.forLanguageTag("ar-EG"))) {
            withLargeText(width = 360.dp, locale = locale) { scenario ->
                assertTrue(eventually { chip()?.contentDescription?.contains("Time: Now") == false })
                var density = 0f
                scenario.onActivity { density = it.resources.displayMetrics.density }
                val rows =
                    listOf(
                        listOf(
                            nodes().first { it.contentDescription?.startsWith("Place: ") == true },
                            chip(),
                            node("Layers"),
                            node("Night mode"),
                        ),
                        listOf(node("Tonight"), node(SEARCH), node("Point at the sky")),
                    )
                for (row in rows) {
                    val bounds = row.map { Rect().apply(clickable(checkNotNull(it))::getBoundsInScreen) }.sortedBy { it.left }
                    assertTrue("$bounds", bounds.zipWithNext().all { (left, right) -> left.right <= right.left })
                    assertTrue("$bounds", bounds.first().left >= 0 && bounds.last().right <= 360 * density)
                    assertTrue("$bounds", bounds.all { it.width() >= 48 * density - 1 && it.height() >= 48 * density - 1 })
                }
            }
        }
    }

    private fun withLargeText(
        width: Dp = Dp.Unspecified,
        locale: Locale = Locale.UK,
        test: (ActivityScenario<MainActivity>) -> Unit,
    ) {
        var time by mutableStateOf<TimeState?>(null)
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    val localized = Configuration(LocalConfiguration.current).apply { setLocale(locale) }
                    val direction = if (locale.language == "ar") LayoutDirection.Rtl else LayoutDirection.Ltr
                    CompositionLocalProvider(
                        LocalConfiguration provides localized,
                        LocalLayoutDirection provides direction,
                        LocalDensity provides Density(LocalDensity.current.density, 2f),
                    ) {
                        Box(Modifier.width(width)) {
                            SkyScreen(false, GraphicsBackend.AUTO, GREENWICH.here(), false, null, null, time, {}, {}, {}, { _, _ -> }, {
                                time =
                                    it
                            })
                        }
                    }
                }
            }
            assertTrue(eventually { time != null })
            scenario.onActivity {
                checkNotNull(
                    it.window.decorView.sky(),
                ).send(Command.SetTime(ms("2025-01-21T18:00:00Z"), animated = false))
            }
            test(scenario)
        }
    }

    private fun turnToLandscape(scenario: ActivityScenario<MainActivity>) {
        scenario.onActivity { it.requestedOrientation = SCREEN_ORIENTATION_LANDSCAPE }
        assertTrue(
            "never turned to landscape",
            eventually {
                var landscape = false
                scenario.onActivity { landscape = it.window.decorView.run { width > height } }
                landscape
            },
        )
    }

    private fun openTonight() {
        assertTrue("no Tonight button", eventually { press("Tonight") })
        assertTrue("no report", eventually { node("Close") != null })
    }

    private fun scrollTo(title: String) {
        assertTrue(
            "never reached $title",
            eventually {
                nodes().firstOrNull { it.isScrollable }?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
                shows(title)
            },
        )
    }

    private fun shows(title: String): Boolean = node(title)?.isVisibleToUser == true

    private fun chip(): AccessibilityNodeInfo? = nodes().firstOrNull { it.contentDescription?.startsWith("Time: ") == true }

    private fun node(title: String): AccessibilityNodeInfo? =
        nodes().firstOrNull { it.text?.toString() == title || it.contentDescription?.toString() == title }

    private fun clickable(node: AccessibilityNodeInfo): AccessibilityNodeInfo =
        generateSequence(node) { it.parent }.firstOrNull { it.isClickable } ?: node

    private fun withPanel(
        report: TonightReport?,
        onPick: (UInt, Long) -> Unit = { _, _ -> },
        zone: String = "UTC",
        locale: Locale = Locale.UK,
        test: () -> Unit,
    ) {
        val before = TimeZone.getDefault()
        TimeZone.setDefault(TimeZone.getTimeZone(zone))
        try {
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                scenario.onActivity {
                    it.setContent {
                        val localized = Configuration(LocalConfiguration.current).apply { setLocale(locale) }
                        CompositionLocalProvider(LocalConfiguration provides localized, LocalPlaceZone provides ZoneId.of(zone)) {
                            MaterialTheme {
                                TonightPanel(
                                    report,
                                    ms("2026-12-21T22:00:00Z"),
                                    onPick,
                                    {},
                                    {},
                                    Modifier.verticalScroll(rememberScrollState()),
                                )
                            }
                        }
                    }
                }
                test()
            }
        } finally {
            TimeZone.setDefault(before)
        }
    }

    private fun row(vararg texts: String): AccessibilityNodeInfo {
        var found: AccessibilityNodeInfo? = null
        eventually {
            found =
                nodes().firstOrNull { row ->
                    row.isScreenReaderFocusable && withDescendants(row).mapNotNull { it.text?.toString() } == texts.toList()
                }
            found != null
        }
        return checkNotNull(found) { "no row reads ${texts.toList()} in ${nodes().mapNotNull { it.text }}" }
    }

    private fun joined(vararg parts: String): String = parts.joinToString(" · ") { "\u2068$it\u2069" }

    private fun press(title: String): Boolean = node(title)?.let(::clickable)?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true

    private fun eventually(check: () -> Boolean): Boolean =
        (1..300).any { attempt ->
            if (attempt > 1) Thread.sleep(100)
            check()
        }

    private fun nodes(): List<AccessibilityNodeInfo> {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) automation.clearCache()
        return automation.rootInActiveWindow?.let(::withDescendants).orEmpty()
    }

    private fun withDescendants(node: AccessibilityNodeInfo): List<AccessibilityNodeInfo> =
        listOf(node) + (0 until node.childCount).mapNotNull { node.getChild(it) }.flatMap(::withDescendants)

    private companion object {
        const val SEARCH = "Search the sky"
        const val DARK_TEXT = "Fully dark \u206817:57 – 06:00\u2069 (\u206812 h 3 min\u2069)"

        const val MEETING_TITLE = "\u2068\u2068Moon\u2069 \u20682.1°\u2069 from \u2068Jupiter\u2069\u2069"

        val GREENWICH = Place(51.4779, 0.0)

        fun ms(time: String): Long = Instant.parse(time).toEpochMilli()

        fun span(
            from: String,
            until: String,
        ) = TimeSpan(ms(from), ms(until))

        val HIGHLIGHTS =
            listOf(
                Highlight(6u, ms("2026-12-21T21:20:00Z"), SkyEvent.Meeting(BodyKind.MOON, BodyKind.JUPITER, 2.06, covered = false)),
                Highlight(50_037u, ms("2026-12-22T02:00:00Z"), SkyEvent.Shower("Geminids", "Gemini", moonlit = false)),
                Highlight(50_085u, ms("2026-12-22T06:00:00Z"), SkyEvent.Shower("Ursids", "Ursa Minor", moonlit = true)),
            )

        val REPORT =
            TonightReport(
                window = span("2026-12-21T11:58:00Z", "2026-12-22T11:59:00Z"),
                sunDown = span("2026-12-21T15:53:00Z", "2026-12-22T08:04:00Z"),
                dark = span("2026-12-21T17:57:00Z", "2026-12-22T06:00:00Z"),
                moon =
                    MoonNight(
                        2u,
                        MoonPhase.WAXING_GIBBOUS,
                        0.93,
                        ms("2026-12-22T11:58:00Z"),
                        ms("2026-12-22T05:21:00Z"),
                        ms("2026-12-21T15:53:00Z"),
                    ),
                planets =
                    listOf(
                        planet(4u, BodyKind.VENUS, "2026-12-22T05:10:00Z", "2026-12-22T07:20:00Z"),
                        planet(6u, BodyKind.JUPITER, "2026-12-21T21:40:00Z", "2026-12-22T07:15:00Z"),
                        planet(8u, BodyKind.URANUS, "2026-12-21T17:20:00Z", "2026-12-22T03:30:00Z"),
                        planet(9u, BodyKind.NEPTUNE, "2026-12-21T18:00:00Z", "2026-12-21T21:10:00Z"),
                    ),
                highlights = emptyList(),
            )

        fun planet(
            id: UInt,
            body: BodyKind,
            from: String,
            until: String,
        ) = PlanetNight(id, body, span(from, until), ms("2026-12-22T02:30:00Z"))
    }
}
