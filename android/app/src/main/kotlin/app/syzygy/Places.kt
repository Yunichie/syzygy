package app.syzygy

import android.content.SharedPreferences
import androidx.core.content.edit
import app.syzygy.engine.Place
import kotlin.math.abs

fun placeOf(
    latitudeDeg: Double,
    longitudeEastDeg: Double,
): Place? =
    if (latitudeDeg.isFinite() && longitudeEastDeg.isFinite() && abs(latitudeDeg) <= 90.0 && abs(longitudeEastDeg) <= 180.0) {
        Place(latitudeDeg, longitudeEastDeg)
    } else {
        null
    }

class Places(
    private val preferences: SharedPreferences,
) {
    fun saved(): Place? {
        if (!preferences.contains(LATITUDE) || !preferences.contains(LONGITUDE)) return null
        return placeOf(
            Double.fromBits(preferences.getLong(LATITUDE, 0)),
            Double.fromBits(preferences.getLong(LONGITUDE, 0)),
        )
    }

    fun save(place: Place) {
        preferences.edit {
            putLong(LATITUDE, place.latitudeDeg.toRawBits())
            putLong(LONGITUDE, place.longitudeEastDeg.toRawBits())
        }
    }

    var declined: Boolean
        get() = preferences.getBoolean(DECLINED, false)
        set(value) = preferences.edit { putBoolean(DECLINED, value) }

    private companion object {
        const val LATITUDE = "latitude_deg"
        const val LONGITUDE = "longitude_east_deg"
        const val DECLINED = "location_declined"
    }
}
