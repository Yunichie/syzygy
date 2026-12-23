package app.syzygy

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant
import java.time.ZoneId
import java.util.Locale

class PlainFunctionsTest {
    @Test
    fun placeOfChecksLimits() {
        assertNotNull(placeOf(90.0, 180.0))
        assertNull(placeOf(90.1, 0.0))
        assertNull(placeOf(0.0, Double.POSITIVE_INFINITY))
        assertNull(placeOf(Double.NaN, 0.0))
    }

    @Test
    fun nextMidnightInLondon() {
        assertEquals(1_797_897_600_000, nextMidnight(1_797_885_000_000, ZoneId.of("Europe/London")))
    }

    @Test
    fun nextMidnightSkippedByDst() {
        assertEquals(1_772_946_000_000, nextMidnight(1_772_902_800_000, ZoneId.of("America/Havana")))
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
