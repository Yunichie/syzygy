package app.syzygy

import android.content.Context.MODE_PRIVATE
import android.content.SharedPreferences
import androidx.core.content.edit
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Place
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.time.ZoneId
import java.util.TimeZone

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
        val sydney = SavedPlace(Place(-33.867, 151.217), "Sydney", ZoneId.of("Australia/Sydney"), chosen = true)
        Places(preferences).save(sydney)
        assertEquals(sydney, Places(preferences).saved())
        val spot = sydney.copy(name = null)
        Places(preferences).save(spot)
        assertEquals(spot, Places(preferences).saved())
    }

    @Test
    fun aLocatedPlaceKeepsThePhonesZone() {
        val phone = TimeZone.getDefault()
        try {
            TimeZone.setDefault(TimeZone.getTimeZone("Asia/Tokyo"))
            Places(preferences).save(Place(35.68, 139.69).here())
            TimeZone.setDefault(TimeZone.getTimeZone("America/Los_Angeles"))
            assertEquals(ZoneId.of("America/Los_Angeles"), Places(preferences).saved()?.shownZone)
        } finally {
            TimeZone.setDefault(phone)
        }
    }

    @Test
    fun olderSavedPlacesAreKept() {
        preferences.edit(commit = true) {
            putLong("latitude_deg", (-6.2).toRawBits())
            putLong("longitude_east_deg", 106.8.toRawBits())
        }
        assertEquals(Place(-6.2, 106.8).here(), Places(preferences).saved())
    }

    @Test
    fun anUnknownZoneFallsBack() {
        Places(preferences).save(Place(50.45, 30.52).here().copy(chosen = true))
        for (zone in listOf("Europe/Nowhere", "", "\u0000")) {
            preferences.edit(commit = true) { putString("time_zone", zone) }
            assertEquals(zone, ZoneId.systemDefault(), Places(preferences).saved()?.shownZone)
        }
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
}
