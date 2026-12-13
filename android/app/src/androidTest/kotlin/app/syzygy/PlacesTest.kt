package app.syzygy

import android.content.Context.MODE_PRIVATE
import android.content.SharedPreferences
import androidx.core.content.edit
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Place
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class PlacesTest {
    private val preferences: SharedPreferences =
        InstrumentationRegistry.getInstrumentation().targetContext.getSharedPreferences("places-test", MODE_PRIVATE)

    @Before
    fun clear() {
        preferences.edit(commit = true) { clear() }
    }

    @Test
    fun nothingSavedGivesNoPlace() {
        val places = Places(preferences)
        assertNull(places.saved())
        assertFalse(places.declined)
    }

    @Test
    fun savedPlaceRoundTrips() {
        val places = Places(preferences)
        places.save(Place(-33.867, 151.217))
        assertEquals(Place(-33.867, 151.217), places.saved())
    }

    @Test
    fun invalidStoredValuesGiveNoPlace() {
        val stored =
            listOf(
                Double.NaN to 0.0,
                91.0 to 0.0,
                0.0 to -180.5,
            )
        stored.forEach { (latitudeDeg, longitudeEastDeg) ->
            preferences.edit(commit = true) {
                putLong("latitude_deg", latitudeDeg.toRawBits())
                putLong("longitude_east_deg", longitudeEastDeg.toRawBits())
            }
            assertNull("$latitudeDeg, $longitudeEastDeg", Places(preferences).saved())
        }
        preferences.edit(commit = true) {
            clear()
            putLong("latitude_deg", 10.0.toRawBits())
        }
        assertNull("only latitude", Places(preferences).saved())
    }

    @Test
    fun declinedPersists() {
        Places(preferences).declined = true
        assertTrue(Places(preferences).declined)
    }

    @Test
    fun placeOfChecksLimits() {
        assertNotNull(placeOf(90.0, 180.0))
        assertNull(placeOf(90.1, 0.0))
        assertNull(placeOf(0.0, Double.POSITIVE_INFINITY))
        assertNull(placeOf(Double.NaN, 0.0))
    }
}
