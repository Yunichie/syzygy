package app.syzygy

import org.junit.Assert.assertEquals
import org.junit.Test

class SheetTest {
    private val stops = listOf(0f, 300f, 900f)

    @Test
    fun aFlickGoesOneStepItsWay() {
        assertEquals(2, nextStop(350f, 625f, stops, FLICK))
        assertEquals(0, nextStop(250f, -625f, stops, FLICK))
        assertEquals(1, nextStop(850f, -625f, stops, FLICK))
        assertEquals(1, nextStop(40f, 625f, stops, FLICK))
    }

    @Test
    fun aFlickPastTheEndStaysThere() {
        assertEquals(2, nextStop(900f, 5_000f, stops, FLICK))
        assertEquals(0, nextStop(0f, -5_000f, stops, FLICK))
    }

    @Test
    fun aSlowDragGoesToTheNearestStop() {
        assertEquals(1, nextStop(330f, 50f, stops, FLICK))
        assertEquals(2, nextStop(610f, 50f, stops, FLICK))
        assertEquals(1, nextStop(590f, -50f, stops, FLICK))
        assertEquals(0, nextStop(140f, 0f, stops, FLICK))
    }

    private companion object {
        const val FLICK = 250f
    }
}
