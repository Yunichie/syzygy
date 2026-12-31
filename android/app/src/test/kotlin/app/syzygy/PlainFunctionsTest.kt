package app.syzygy

import android.hardware.SensorManager
import androidx.compose.material3.ColorScheme
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import app.syzygy.engine.Command
import app.syzygy.engine.Place
import app.syzygy.engine.SatelliteKind
import app.syzygy.engine.Selected
import app.syzygy.engine.SkyObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.text.NumberFormat
import java.time.Instant
import java.time.ZoneId
import java.util.Locale
import kotlin.math.max
import kotlin.math.min

class PlainFunctionsTest {
    @Test
    fun readingsBecomeCommands() {
        assertEquals(
            Command.Point(0.7071f, 0f, 0f, 0.7071f, 1u, 2.5f),
            pointCommand(floatArrayOf(0.7071f, 0f, 0f, 0.7071f, 0.1f), 1, 2.5f),
        )
    }

    @Test
    fun oddReadingsAreDropped() {
        assertNull(pointCommand(floatArrayOf(0f, 0f, 1f), 0, 0f))
        assertNull(pointCommand(floatArrayOf(Float.NaN, 0f, 0f, 1f), 0, 0f))
        assertNull(pointCommand(floatArrayOf(0f, Float.POSITIVE_INFINITY, 0f, 1f), 0, 0f))
        assertNull(pointCommand(FloatArray(4), 0, 0f))
    }

    @Test
    fun poorCompass() {
        assertTrue(isCompassPoor(SensorManager.SENSOR_STATUS_UNRELIABLE, null, false))
        assertTrue(isCompassPoor(SensorManager.SENSOR_STATUS_ACCURACY_LOW, null, false))
        assertTrue(isCompassPoor(SensorManager.SENSOR_STATUS_ACCURACY_HIGH, 0.4f, false))
        for (status in listOf(SensorManager.SENSOR_STATUS_ACCURACY_MEDIUM, SensorManager.SENSOR_STATUS_ACCURACY_HIGH)) {
            for (error in listOf(null, -1f, 0.3f)) assertFalse(isCompassPoor(status, error, false))
            assertTrue(isCompassPoor(status, 0.3f, true))
            assertFalse(isCompassPoor(status, 0.25f, true))
        }
    }

    @Test
    fun aSatelliteChangesItsCardOnceASecond() {
        val star = Selected(SkyObject.Constellation("Lyra"), null, 40.1, 337.4, null, null, null, true, null, false)
        val station = star.copy(`object` = SkyObject.Satellite(25_544u, "ISS (ZARYA)", SatelliteKind.STATION))
        for ((shown, altitudeDeg, detailsShown, ageMs, isDue) in listOf(
            listOf(star, 40.2, true, 16L, true),
            listOf(star, 40.2, false, 5_000L, false),
            listOf(station, 40.2, true, 999L, false),
            listOf(station, 40.2, true, 1_000L, true),
            listOf(station, 41.2, true, 16L, true),
            listOf(station, 41.2, false, 16L, true),
        )) {
            shown as Selected
            val next = shown.copy(altitudeDeg = altitudeDeg as Double)
            assertEquals(isDue, isRefreshDue(shown to null, next to null, detailsShown as Boolean, ageMs as Long))
        }
    }

    @Test
    fun theCardRoundsAsItsTextDoes() {
        val degrees = NumberFormat.getIntegerInstance(Locale.US)
        for (altitudeDeg in listOf(-3.2, 0.5, 1.5, 2.5, 29.4999, 29.5001, 89.7)) {
            val selected = Selected(SkyObject.Constellation("Lyra"), null, altitudeDeg, 337.4, null, null, null, true, null, false)
            val onCard = selected.onCard()
            assertEquals(degrees.format(altitudeDeg.coerceAtLeast(0.0)), degrees.format(onCard.altitudeDeg))
            assertEquals(7.0, onCard.azimuthDeg, 0.0)
        }
    }

    @Test
    fun coordinatesAreRead() {
        val jakarta = Place(-6.2, 106.8)
        val spellings =
            listOf(
                "-6.2, 106.8",
                "6,2 S 106,8 E",
                " \u22126.2 106.8 ",
                "-6,2 106,8",
                "6.2° s; 106.8° e",
                "106.8 E, 6.2 S",
                "-6.2,106.8",
                "-6,2,106,8",
            )
        for (text in spellings) assertEquals(text, jakarta, coordinatesIn(text))
        assertEquals(Place(6.0, 106.0), coordinatesIn("6,106"))
        assertEquals(Place(90.0, -180.0), coordinatesIn("90 -180"))
        val refused =
            listOf(
                "91, 0",
                "0, 181",
                "12 Mile",
                "12",
                "",
                "-6.2",
                "-6.2 S 106.8 E",
                "6 S 106 S",
                "1e1 5",
                "NaN 0",
                "1 2 3",
                "\u0666 \u0667",
                "9".repeat(64),
            )
        for (text in refused) assertNull(text, coordinatesIn(text))
    }

    @Test
    fun heightsHaveWords() {
        val words =
            mapOf(
                R.string.height_low to listOf(0.0, 19.9),
                R.string.height_middle to listOf(20.0, 49.9),
                R.string.height_high to listOf(50.0, 74.9),
                R.string.height_overhead to listOf(75.0, 90.0),
            )
        for ((text, heights) in words) for (height in heights) assertEquals("$height", text, heightText(height))
    }

    @Test
    fun nightColoursAreRedOnly() {
        val roles =
            ColorScheme::class.java.declaredFields
                .filter { it.type == Long::class.java }
                .associate { it.name to Color(it.apply { isAccessible = true }.getLong(nightColors).toULong()) }
        assertTrue("$roles", roles.size > 40)
        assertEquals(emptyMap<String, Color>(), roles.filterValues { it.green > 0f || it.blue > 0f })
    }

    @Test
    fun nightTextIsReadable() {
        val colors = nightColors
        val pairs =
            listOf(colors.surface, colors.surfaceContainer, colors.surfaceContainerHigh, colors.surfaceContainerHighest)
                .flatMap { listOf(colors.onSurface to it, colors.onSurfaceVariant to it, colors.primary to it) } +
                listOf(colors.onPrimary to colors.primary, colors.onSecondaryContainer to colors.secondaryContainer)
        for ((text, behind) in pairs) assertTrue("$text on $behind", contrast(text, behind) >= 4.5f)
        assertTrue(contrast(colors.outline, colors.surfaceContainer) >= 3f)
    }

    private fun contrast(
        a: Color,
        b: Color,
    ): Float = (max(a.luminance(), b.luminance()) + 0.05f) / (min(a.luminance(), b.luminance()) + 0.05f)

    @Test
    fun placeOfChecksLimits() {
        assertNotNull(placeOf(90.0, 180.0))
        assertNull(placeOf(90.1, 0.0))
        assertNull(placeOf(0.0, Double.POSITIVE_INFINITY))
        assertNull(placeOf(Double.NaN, 0.0))
    }

    @Test
    fun aDayRunsFromMidnightToMidnight() {
        val london = ZoneId.of("Europe/London")
        val day = 1_797_811_200_000..<1_797_897_600_000
        for (unixMs in listOf(day.first, 1_797_885_000_000, day.last)) assertEquals(day, dayOf(unixMs, london))
    }

    @Test
    fun aDayWithoutMidnightStartsLater() {
        val havana = ZoneId.of("America/Havana")
        assertEquals(1_772_946_000_000 - 1, dayOf(1_772_902_800_000, havana).last)
        assertEquals(1_772_946_000_000..<1_772_946_000_000 + 23 * 3_600_000, dayOf(1_772_946_000_000, havana))
    }

    @Test
    fun landingTimeIsNeverBeforeTheEvent() {
        val times =
            mapOf(
                "2026-12-21T15:53:31Z" to "2026-12-21T15:54:00Z",
                "2026-12-21T15:53:30Z" to "2026-12-21T15:54:00Z",
                "2026-12-21T15:53:29.999Z" to "2026-12-21T15:53:29.999Z",
                "2026-12-21T15:53:02Z" to "2026-12-21T15:53:02Z",
                "2026-12-21T15:53:00Z" to "2026-12-21T15:53:00Z",
                "2026-12-21T23:59:40Z" to "2026-12-21T23:59:59.999Z",
            )
        assertEquals(
            times,
            times.mapValues { Instant.ofEpochMilli(landingTime(Instant.parse(it.key).toEpochMilli(), ZoneId.of("UTC"))).toString() },
        )
    }

    @Test
    fun compassPoints() {
        val expected = mapOf(0.0 to 0, 22.4 to 0, 22.6 to 1, 180.0 to 4, 337.4 to 7, 337.6 to 0, 359.9 to 0, 360.0 to 0)
        assertEquals(expected, expected.mapValues { compassPoint(it.key) })
    }

    @Test
    fun clockTimeHasNoWeekday() {
        val times =
            mapOf(
                "2026-12-21T15:53:00Z" to "22:53",
                "2026-12-21T17:29:59.999Z" to "00:30",
                "2026-12-22T17:30:00Z" to "00:30",
            )
        assertEquals(
            times,
            times.mapValues { clockTime(Instant.parse(it.key).toEpochMilli(), Locale.UK, ZoneId.of("Asia/Jakarta")) },
        )
    }

    @Test
    fun scrubSpeedAnchors() {
        val expected =
            mapOf(
                10f to 30_000.0,
                50f to 30_000.0,
                141.42136f to 94_868.33,
                400f to 300_000.0,
                774.5967f to 1_469_693.85,
                1_500f to 7_200_000.0,
                9_000f to 7_200_000.0,
            )
        for ((speedDpPerS, msPerDp) in expected) {
            assertEquals("$speedDpPerS dp/s", msPerDp, scrubMsPerDp(speedDpPerS), msPerDp * 1e-6)
        }
    }

    @Test
    fun scrubSpeedNeverDecreases() {
        val rates = (0..20_000).map { scrubMsPerDp(it / 10f) }
        rates.zipWithNext().forEachIndexed { index, (slower, faster) ->
            assertTrue("from ${index / 10f} dp/s: $slower to $faster", faster in slower..slower * 1.02)
        }
    }

    @Test
    fun scrubSpeedSurvivesOddInput() {
        for (speedDpPerS in listOf(0f, -0f, -1f, -2_000f, Float.NEGATIVE_INFINITY, Float.NaN)) {
            assertEquals("$speedDpPerS dp/s", 30_000.0, scrubMsPerDp(speedDpPerS), 0.0)
        }
        for (speedDpPerS in listOf(Float.MAX_VALUE, Float.POSITIVE_INFINITY)) {
            assertEquals("$speedDpPerS dp/s", 7_200_000.0, scrubMsPerDp(speedDpPerS), 0.0)
        }
    }
}
