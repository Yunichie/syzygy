package app.syzygy

import android.content.SharedPreferences
import androidx.compose.runtime.compositionLocalOf
import androidx.core.content.edit
import app.syzygy.engine.Place
import java.time.DateTimeException
import java.time.ZoneId
import kotlin.math.abs

val LocalPlaceZone = compositionLocalOf<ZoneId> { ZoneId.systemDefault() }

data class SavedPlace(
    val place: Place,
    val name: String?,
    val zone: ZoneId,
    val chosen: Boolean,
) {
    val shownZone: ZoneId get() = if (chosen) zone else ZoneId.systemDefault()

    fun isNear(other: Place): Boolean =
        abs(place.latitudeDeg - other.latitudeDeg) < NEAR_DEG && abs(place.longitudeEastDeg - other.longitudeEastDeg) < NEAR_DEG
}

private const val NEAR_DEG = 0.05

fun placeOf(
    latitudeDeg: Double,
    longitudeEastDeg: Double,
): Place? =
    if (latitudeDeg.isFinite() && longitudeEastDeg.isFinite() && abs(latitudeDeg) <= 90.0 && abs(longitudeEastDeg) <= 180.0) {
        Place(latitudeDeg, longitudeEastDeg)
    } else {
        null
    }

fun zoneOf(id: String?): ZoneId =
    try {
        id?.let(ZoneId::of)
    } catch (_: DateTimeException) {
        null
    } ?: ZoneId.systemDefault()

class Places(
    private val preferences: SharedPreferences,
) {
    fun saved(): SavedPlace? {
        if (!preferences.contains(LATITUDE) || !preferences.contains(LONGITUDE)) return null
        val place =
            placeOf(
                Double.fromBits(preferences.getLong(LATITUDE, 0)),
                Double.fromBits(preferences.getLong(LONGITUDE, 0)),
            ) ?: return null
        return SavedPlace(
            place,
            preferences.getString(NAME, null),
            zoneOf(preferences.getString(ZONE, null)),
            preferences.getBoolean(CHOSEN, false),
        )
    }

    fun save(saved: SavedPlace) {
        preferences.edit {
            putLong(LATITUDE, saved.place.latitudeDeg.toRawBits())
            putLong(LONGITUDE, saved.place.longitudeEastDeg.toRawBits())
            putString(NAME, saved.name)
            putString(ZONE, saved.zone.id.takeIf { saved.chosen })
            putBoolean(CHOSEN, saved.chosen)
        }
    }

    var declined: Boolean
        get() = preferences.getBoolean(DECLINED, false)
        set(value) = preferences.edit { putBoolean(DECLINED, value) }

    private companion object {
        const val LATITUDE = "latitude_deg"
        const val LONGITUDE = "longitude_east_deg"
        const val NAME = "name"
        const val ZONE = "time_zone"
        const val CHOSEN = "chosen"
        const val DECLINED = "location_declined"
    }
}
