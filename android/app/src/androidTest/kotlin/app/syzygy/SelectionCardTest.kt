package app.syzygy

import android.content.res.Configuration
import android.graphics.Rect
import android.os.Build
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.BodyKind
import app.syzygy.engine.Command
import app.syzygy.engine.Curve
import app.syzygy.engine.DeepSkyKind
import app.syzygy.engine.Designation
import app.syzygy.engine.Details
import app.syzygy.engine.Distance
import app.syzygy.engine.LabelText
import app.syzygy.engine.MoonPhase
import app.syzygy.engine.SatelliteFacts
import app.syzygy.engine.SatelliteKind
import app.syzygy.engine.SatellitePass
import app.syzygy.engine.Selected
import app.syzygy.engine.SkyObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.time.Instant
import java.time.ZoneId
import java.util.Locale
import java.util.Optional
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
                Triple(177.83, 69.66, "3.0° × 1.2°"),
                Triple(8.0, 4.0, "8.0′ × 4.0′"),
                Triple(0.75, null, "45″"),
                Triple(9.99, null, "10.0′"),
                Triple(10.0, 9.0, "10′ × 9′"),
                Triple(60.0, null, "1.0°"),
                Triple(20.0, 20.0, "20′"),
            )
        for ((major, minor, text) in sizes) assertEquals(text, sizeText(resources, major, minor, Locale.UK))
        assertEquals("3,0° × 1,2°", sizeText(resources, 177.83, 69.66, Locale.GERMANY))
    }

    @Test
    fun eventTimeOnTheSameDay() {
        assertEquals("15:53", eventTime(ms("2026-12-21T15:53:00Z"), SHOWN_MS, Locale.UK, UTC, resources))
    }

    @Test
    fun eventTimeNamesTheDayWhenADayAway() {
        assertEquals("08:06", eventTime(ms("2026-12-22T08:06:00Z"), SHOWN_MS, Locale.UK, UTC, resources))
        val event = ms("2026-12-22T14:06:00Z")
        val british = eventTime(event, SHOWN_MS, Locale.UK, UTC, resources)
        assertEquals("Tue 14:06", british)
        val arabic = eventTime(event, SHOWN_MS, Locale.forLanguageTag("ar"), UTC, resources)
        assertTrue(arabic, arabic.isNotEmpty() && arabic != british)
        val egyptian = eventTime(event, SHOWN_MS, Locale.forLanguageTag("ar-EG"), UTC, resources)
        assertTrue(egyptian, egyptian.any { it in '\u0660'..'\u0669' } && egyptian.none { it in '0'..'9' })
    }

    @Test
    fun eventTimeTakesTheDayFromTheZone() {
        val event = ms("2026-12-22T17:30:00Z")
        assertEquals("Tue 17:30", eventTime(event, SHOWN_MS, Locale.UK, UTC, resources))
        assertEquals("Wed 00:30", eventTime(event, SHOWN_MS, Locale.UK, ZoneId.of("Asia/Jakarta"), resources))
    }

    @Test
    fun eventTimeRoundsToTheNearestMinute() {
        val times =
            mapOf(
                "2026-12-21T15:53:29.999Z" to "15:53",
                "2026-12-21T15:53:30Z" to "15:54",
                "2026-12-22T23:59:40Z" to "Wed 00:00",
            )
        assertEquals(times, times.mapValues { eventTime(ms(it.key), SHOWN_MS, Locale.UK, UTC, resources) })
    }

    @Test
    fun spectralTypesHaveWords() {
        val kinds =
            mapOf(
                "M2Ib" to "Red supergiant",
                "A0m" to "White star",
                "B8Ia" to "Blue supergiant",
                "K0III" to "Orange giant",
                "K1III+..." to "Orange giant",
                "K2IIb" to "Orange bright giant",
                "F5IV-V" to "Yellow-white subgiant",
                "G2V" to "Yellow star",
                "M1: comp" to "Red star",
                "O5" to "Blue star",
                "F0Ib" to "Yellow-white supergiant",
                "DA" to "Star",
                "WC8+O9I" to "Star",
                "(G3w)F7" to "Star",
                "..." to "Star",
                "" to "Star",
                null to "Star",
            )
        assertEquals(kinds, kinds.mapValues { starKind(resources, it.key) })
    }

    @Test
    fun distancesAreHonest() {
        val distances =
            mapOf(
                Distance.LightYears(8.601, true) to "8.6 light years",
                Distance.LightYears(50.94, true) to "50.9 light years",
                Distance.LightYears(50.94, false) to "About 51 light years",
                Distance.LightYears(498.0, false) to "About 500 light years",
                Distance.LightYears(1_976.0, false) to "About 2,000 light years",
                Distance.LightYears(12_345.0, false) to "About 12,000 light years",
                Distance.Kilometres(352_004.4) to "352,004 km",
                Distance.Kilometres(701_234_567.0) to "701 million km",
                Distance.Kilometres(4_472_000_000.0) to "4,472 million km",
            )
        assertEquals(distances, distances.mapValues { distanceText(resources, it.key, Locale.UK) })
    }

    @Test
    fun anglesKeepTheirSign() {
        val angles =
            mapOf(
                7.411667 to "+07° 24′ 42″",
                -0.2 to "−00° 12′ 00″",
                0.2 to "+00° 12′ 00″",
                -69.99999 to "−70° 00′ 00″",
            )
        assertEquals(angles, angles.mapValues { angleText(resources, it.key, signed = true) })
        assertEquals("+00° 00′ 00″", angleText(resources, -0.0001, signed = true))
        assertEquals("225° 30′ 00″", angleText(resources, 225.5, signed = false))
        assertEquals("00° 00′ 00″", angleText(resources, 359.99999, signed = false))
        assertEquals("05h 56m 40s", hoursText(resources, 89.16667))
        assertEquals("00h 00m 00s", hoursText(resources, 359.99999))
    }

    @Test
    fun theNextEventIsShown() {
        cardShows(
            "20° up in the south-west, sets 15:01" to star(20.0, "2026-12-22T08:06:00Z", "2026-12-21T15:01:00Z"),
            "Below the horizon, sets 15:02" to star(-0.3, "2026-12-22T08:06:00Z", "2026-12-21T15:02:00Z"),
            "Below the horizon, rises 14:03" to star(-20.0, "2026-12-21T14:03:00Z", "2026-12-21T22:00:00Z"),
            "0° up in the south-west, rises 14:05" to star(0.3, "2026-12-21T14:05:00Z", "2026-12-21T22:00:00Z"),
            "Below the horizon, rises Tue 14:06" to star(-20.0, "2026-12-22T14:06:00Z", null),
        )
    }

    @Test
    fun neverSetsIsWritten() {
        cardShows(
            "20° up in the south-west, doesn't set in the next day" to star(20.0, null, null),
            "Below the horizon, doesn't rise in the next day" to star(-5.0, null, null),
        )
    }

    @Test
    fun theEngineDecidesWhatIsUp() {
        cardShows("0° up in the south-west, sets 15:53" to star(-0.1, null, "2026-12-21T15:53:00Z").copy(up = true))
    }

    @Test
    fun aStarCard() {
        val betelgeuse =
            star(20.0, null, null).copy(
                `object` = SkyObject.Star("Betelgeuse", Designation.Hipparcos(27989u)),
                vMag = 0.45,
                constellation = "Orion",
            )
        val details =
            NOTHING.copy(
                raDeg = 89.16667,
                decDeg = 7.411667,
                distance = Distance.LightYears(498.0, false),
                spectralType = "M2Ib",
                otherNames = listOf("α Ori", "58 Ori", "HD 39801"),
                riseUnixMs = ms("2026-12-20T17:24:00Z"),
                transitUnixMs = ms("2026-12-20T23:49:00Z"),
                setUnixMs = ms("2026-12-21T06:14:00Z"),
            )
        assertEquals(
            listOf(
                *arrayOf("Betelgeuse", "Red supergiant in Orion", "20° up in the south-west, doesn't set in the next day", "Centre"),
                *arrayOf("Rises", "17:24", "Highest", "23:49", "Sets", "06:14"),
                *arrayOf("Magnitude", "0.45", "Distance", "About 500 light years", "Spectral type", "M2Ib"),
                *arrayOf("Right ascension", "05h 56m 40s", "Declination", "+07° 24′ 42″"),
                *arrayOf("Azimuth", "225° 00′ 00″", "Altitude", "+20° 00′ 00″"),
                *arrayOf("Also known as", "α Ori", "58 Ori", "HD 39801", "Sources"),
            ),
            textsOf(betelgeuse, details),
        )
    }

    @Test
    fun aStarWithoutFactsShowsNoEmptyRows() {
        val texts = textsOf(star(20.0, null, null).copy(vMag = 8.0), NOTHING)
        assertEquals("Star", texts[1])
        assertEquals(listOf("Magnitude", "8.00", "Right ascension"), texts.subList(4, 7))
        assertTrue("$texts", "Also known as" !in texts && "Distance" !in texts)
    }

    @Test
    fun aNamedStarKeepsItsOtherNumber() {
        val named = star(20.0, null, null).copy(`object` = SkyObject.Star("Test", Designation.GaiaDr3(3uL)))
        assertEquals(listOf("Also known as", "Gaia DR3 3", "Sources"), textsOf(named, NOTHING).takeLast(3))
    }

    @Test
    fun aMoonCard() {
        val moon = star(20.0, null, null).copy(`object` = SkyObject.Body(BodyKind.MOON), vMag = -12.47, constellation = "Gemini")
        val details =
            NOTHING.copy(
                distance = Distance.Kilometres(352_004.0),
                sizeArcsec = 2_036.0,
                lit = 0.97,
                phase = MoonPhase.WANING_GIBBOUS,
            )
        val texts = textsOf(moon, details)
        assertEquals("Waning gibbous in Gemini", texts[1])
        val facts = listOf("Magnitude", "−12.47", "Distance", "352,004 km", "Size in the sky", "34′", "Lit", "97%", "Right ascension")
        assertEquals("$texts", facts, texts.dropWhile { it != "Magnitude" }.take(facts.size))
    }

    @Test
    fun planetAndSunCards() {
        val planet = NOTHING.copy(distance = Distance.Kilometres(7.01e8), sizeArcsec = 42.0, lit = 0.995)
        val jupiter = textsOf(jupiter(close = false).copy(constellation = "Leo"), planet)
        assertEquals("Planet in Leo", jupiter[1])
        assertTrue("$jupiter", jupiter.containsAll(listOf("701 million km", "42″", "Lit")) && "Spectral type" !in jupiter)
        val sun = jupiter(close = false).copy(`object` = SkyObject.Body(BodyKind.SUN))
        val texts = textsOf(sun, planet.copy(lit = null))
        assertEquals("Star", texts[1])
        assertTrue("$texts", "Lit" !in texts && "Size in the sky" in texts)
    }

    @Test
    fun constellationCardHasNoMagnitude() {
        val orion = star(20.0, null, null).copy(`object` = SkyObject.Constellation("Orion"), vMag = null)
        val texts = textsOf(orion, NOTHING)
        assertEquals(listOf("Orion", "Constellation"), texts.take(2))
        assertEquals(listOf("Azimuth", "225° 00′ 00″", "Altitude", "+20° 00′ 00″", "Sources"), texts.takeLast(5))
        assertTrue("$texts", "Magnitude" !in texts && "Right ascension" !in texts)
    }

    @Test
    fun aGalaxyCard() {
        val details = NOTHING.copy(sizeArcsec = 177.83 * 60, otherNames = listOf("M 31", "NGC 224"))
        val texts = textsOf(deepSky(GALAXY).copy(vMag = 3.44, constellation = "Andromeda"), details)
        assertEquals(listOf("Andromeda Galaxy", "Galaxy in Andromeda"), texts.take(2))
        val wanted = listOf("Look closer", "3.44", "3.0° × 1.2°", "M 31", "NGC 224")
        assertTrue("$texts", texts.containsAll(wanted) && "Distance" !in texts)
    }

    @Test
    fun aBlueMagnitudeSaysSo() {
        val texts = textsOf(deepSky(GALAXY.copy(blueMag = 12.76)), NOTHING)
        assertTrue("$texts", texts.containsAll(listOf("Blue magnitude", "12.76")) && "Magnitude" !in texts)
    }

    @Test
    fun aStationShowsItsFacts() {
        assertEquals(
            listOf(
                *arrayOf("Space Station", "Space station", "62° up in the south-west, about magnitude −3", "Centre"),
                *arrayOf("Height", "421 km", "Distance", "480 km", "Launched", "1998", "Number", "25544"),
                *arrayOf("Orbit data", "14 hours old", "Azimuth", "225° 00′ 00″", "Altitude", "+62° 00′ 00″", "Sources"),
            ),
            textsOf(satellite(STATION, -3.2), orbiting(14)),
        )
    }

    @Test
    fun aSatelliteInShadowSaysSo() {
        val texts = textsOf(satellite(STATION, null), orbiting(1))
        assertEquals("62° up in the south-west, in Earth's shadow", texts[2])
        assertTrue("$texts", texts.none { "magnitude" in it.lowercase() } && "1 hour old" in texts)
        val below = satellite(STATION, 1.0).copy(altitudeDeg = -20.0, up = false)
        assertEquals("Below the horizon", textsOf(below, orbiting(1))[2])
    }

    @Test
    fun theCardShowsTheNextPass() {
        val station = satellite(STATION, -3.2)
        val status = "62° up in the south-west, about magnitude −3"
        val hourMs = 3_600_000
        for ((next, state, fact) in listOf(
            Triple(null, status, null),
            Triple(Optional.empty<SatellitePass>(), status, "none known in the next 5 days"),
            Triple(Optional.of(pass(SHOWN_MS + 2 * hourMs)), status, "14:00, highest 48°, about magnitude −3"),
            Triple(Optional.of(pass(SHOWN_MS + 26 * hourMs)), status, "Tue 14:00, highest 48°, about magnitude −3"),
            Triple(Optional.of(pass(SHOWN_MS)), "$status · fades into shadow 12:05", null),
            Triple(Optional.of(pass(SHOWN_MS).copy(endsInShadow = false)), "$status · pass ends 12:05", null),
        )) {
            val texts = textsOf(station, orbiting(14), next)
            assertEquals(state, texts[2])
            assertEquals(fact, texts.indexOf("Next pass").takeIf { it >= 0 }?.let { texts[it + 1] })
        }
    }

    private fun pass(fromUnixMs: Long) =
        SatellitePass(0u, STATION, fromUnixMs, fromUnixMs + 300_000, fromUnixMs + 150_000, 48.2, 272.0, 170.0, -3.2, true)

    @Test
    fun oldOrbitDataCountsInDays() {
        for ((hours, text) in listOf(-3L to "0 hours old", 47L to "47 hours old", 49L to "2 days old", 240L to "10 days old")) {
            assertEquals(text, ageText(resources, hours * 3_600_000))
        }
    }

    @Test
    fun satelliteTitlesAreReadable() {
        for ((title, sky) in listOf(
            "Space Station" to STATION,
            "Tiangong" to SkyObject.Satellite(48_274u, "CSS (TIANHE)", SatelliteKind.STATION),
            "Rocket body SL-16" to SkyObject.Satellite(22_220u, "SL-16", SatelliteKind.ROCKET_BODY),
            "HST" to SkyObject.Satellite(20_580u, "HST", SatelliteKind.OTHER),
        )) {
            assertEquals(title, objectTitle(resources, sky))
            assertEquals(title, labelString(resources, LabelText.Satellite(sky.number, sky.name, sky.kind)))
        }
    }

    @Test
    fun theCurveIsDescribedAloud() {
        val curve = Curve(ms("2026-12-21T16:00:00Z"), ms("2026-12-22T08:00:00Z"), List(61) { it - 10.0 })
        inUtc { scenario ->
            for ((spoken, altitudes) in listOf(
                "Height from 16:00 to 08:00: up to 50°" to curve.altitudesDeg,
                "Below the horizon from 16:00 to 08:00" to curve.altitudesDeg.map { it - 60 },
            )) {
                val details = NOTHING.copy(curve = curve.copy(altitudesDeg = altitudes))
                scenario.onActivity { it.setContent { BritishCard(star(20.0, null, null), details) } }
                assertTrue(spoken, (1..100).any { Thread.sleep(100).let { shown()?.first { it.contentDescription == spoken } != null } })
            }
        }
    }

    @Test
    fun theCardWorksRightToLeft() {
        val arabic = Configuration(resources.configuration).apply { setLocale(Locale.forLanguageTag("ar-EG")) }
        val context = InstrumentationRegistry.getInstrumentation().targetContext.createConfigurationContext(arabic)
        val details = NOTHING.copy(distance = Distance.LightYears(498.0, false), decDeg = -0.2)
        val curve = Curve(SHOWN_MS - 1, SHOWN_MS + 1, List(61) { 30.0 })
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    CompositionLocalProvider(
                        LocalConfiguration provides arabic,
                        LocalResources provides context.resources,
                        LocalLayoutDirection provides LayoutDirection.Rtl,
                    ) {
                        SyzygyTheme { SelectionDetails(star(20.0, null, null), details.copy(curve = curve), null, SHOWN_MS, {}) }
                    }
                }
            }
            assertTrue(shownTexts().toString(), appears("−٠٠° ١٢′ ٠٠″"))
            val name = Rect().also(checkNotNull(shown()?.first { it.text?.toString() == "Distance" })::getBoundsInScreen)
            val value = Rect().also(checkNotNull(shown()?.first { "٥٠٠" in it.text?.toString().orEmpty() })::getBoundsInScreen)
            assertTrue("$name $value", value.right <= name.left)
        }
    }

    @Test
    fun aChangingPositionMovesNothing() {
        val details = NOTHING.copy(otherNames = listOf("M 31"))
        inUtc { scenario ->
            for (widthDp in 260..360 step 20) {
                val tops =
                    listOf(1.0 to 1.0, 259.9999 to -89.9999).map { (azimuthDeg, altitudeDeg) ->
                        val sky = star(altitudeDeg, null, null).copy(azimuthDeg = azimuthDeg)
                        scenario.onActivity { it.setContent { Box(Modifier.width(widthDp.dp)) { BritishCard(sky, details) } } }
                        assertTrue(appears(angleText(resources, azimuthDeg, signed = false)))
                        listOf("Azimuth", "M 31").map { text ->
                            Rect().also(checkNotNull(shown()?.first { it.text?.toString() == text })::getBoundsInScreen).top
                        }
                    }
                val (short, long) = tops.map { (position, names) -> names - position }
                assertEquals("$widthDp dp wide", short, long)
            }
        }
    }

    @Test
    fun aLongCardFits() {
        val long = deepSky(GALAXY)
        val numbers = listOf("M 31", "NGC 224", "IC 9001", "C 99", "UGC 454")
        val times = listOf("22:34", "10:48", "12:56")
        val (rise, transit, set) = times.map { ms("2026-12-21T$it:00Z") }
        val details =
            NOTHING.copy(
                sizeArcsec = 177.83 * 60,
                otherNames = numbers,
                riseUnixMs = rise,
                transitUnixMs = transit,
                setUnixMs = set,
            )
        for (direction in LayoutDirection.entries) {
            inUtc { scenario ->
                scenario.onActivity {
                    it.setContent {
                        CompositionLocalProvider(
                            LocalDensity provides Density(LocalDensity.current.density / 2, 2f),
                            LocalLayoutDirection provides direction,
                        ) {
                            Box(Modifier.width(260.dp)) { BritishCard(long, details) }
                        }
                    }
                }
                assertTrue(appears(numbers.last()))
                val density = resources.displayMetrics.density / 2
                for (text in listOf("Andromeda Galaxy", "Galaxy", "3.0° × 1.2°", "Centre", "Look closer") + times + numbers) {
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

    private fun satellite(
        sky: SkyObject.Satellite,
        vMag: Double?,
    ) = star(62.0, null, null).copy(`object` = sky, vMag = vMag)

    private fun orbiting(ageHours: Long) =
        NOTHING.copy(
            distance = Distance.Kilometres(480.4),
            satellite = SatelliteFacts(420.6, 1998u, SHOWN_MS - ageHours * 3_600_000),
        )

    private fun deepSky(sky: SkyObject.DeepSky) = star(20.0, null, null).copy(`object` = sky, vMag = null)

    private fun textsOf(
        selected: Selected,
        details: Details,
        nextPass: Optional<SatellitePass>? = null,
    ): List<String> {
        var texts = emptyList<String>()
        inUtc { scenario ->
            scenario.onActivity { it.setContent { BritishCard(selected, details, nextPass) } }
            assertTrue("${shownTexts()}", appears("Azimuth"))
            texts = shownTexts()
        }
        return texts
    }

    private fun inUtc(test: (ActivityScenario<MainActivity>) -> Unit) {
        val zone = TimeZone.getDefault()
        TimeZone.setDefault(TimeZone.getTimeZone("UTC"))
        try {
            ActivityScenario.launch(MainActivity::class.java).use(test)
        } finally {
            TimeZone.setDefault(zone)
        }
    }

    private fun jupiter(close: Boolean) = star(20.0, null, null).copy(`object` = SkyObject.Body(BodyKind.JUPITER), close = close)

    private fun cardShows(vararg cases: Pair<String, Selected>) =
        inUtc { scenario ->
            for ((text, selected) in cases) {
                scenario.onActivity { it.setContent { BritishCard(selected) } }
                assertTrue(text, appears(text))
            }
        }

    @Composable
    private fun BritishCard(
        selected: Selected,
        details: Details = NOTHING,
        nextPass: Optional<SatellitePass>? = null,
        onCentre: () -> Unit = {},
        onLook: (Boolean) -> Unit = {},
    ) {
        val british = Configuration(LocalConfiguration.current).apply { setLocale(Locale.UK) }
        CompositionLocalProvider(LocalConfiguration provides british) {
            SyzygyTheme {
                Column {
                    SelectionCard(selected, details, nextPass, SHOWN_MS, {}, onCentre = onCentre, onLook = onLook)
                    SelectionDetails(selected, details, nextPass, SHOWN_MS, {})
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
        val STATION = SkyObject.Satellite(25_544u, "ISS (ZARYA)", SatelliteKind.STATION)
        val GALAXY =
            SkyObject.DeepSky(DeepSkyKind.GALAXY, "Andromeda Galaxy", listOf("M 31", "NGC 224"), 177.83, 69.66, null)
        val NOTHING = Details(0.0, 0.0, null, null, null, null, null, emptyList(), null, null, null, null, null)
        const val SHOWN_MS = 1_797_854_400_000L
        val UTC: ZoneId = ZoneId.of("UTC")
    }
}
