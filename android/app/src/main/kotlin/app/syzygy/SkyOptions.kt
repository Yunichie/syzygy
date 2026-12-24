package app.syzygy

import android.content.SharedPreferences
import androidx.core.content.edit

data class SkyOptions(
    val names: Boolean = true,
    val atmosphere: Boolean = true,
    val ground: Boolean = true,
    val constellations: Boolean = true,
    val milkyWay: Boolean = true,
    val deepSky: Boolean = true,
    val night: Boolean = false,
)

fun SharedPreferences.skyOptions(): SkyOptions =
    SkyOptions(
        getBoolean(NAMES, true),
        getBoolean(ATMOSPHERE, true),
        getBoolean(GROUND, true),
        getBoolean(CONSTELLATIONS, true),
        getBoolean(MILKY_WAY, true),
        getBoolean(DEEP_SKY, true),
        getBoolean(NIGHT, false),
    )

fun SharedPreferences.save(options: SkyOptions) =
    edit {
        putBoolean(NAMES, options.names)
        putBoolean(ATMOSPHERE, options.atmosphere)
        putBoolean(GROUND, options.ground)
        putBoolean(CONSTELLATIONS, options.constellations)
        putBoolean(MILKY_WAY, options.milkyWay)
        putBoolean(DEEP_SKY, options.deepSky)
        putBoolean(NIGHT, options.night)
    }

private const val NAMES = "names"
private const val ATMOSPHERE = "atmosphere"
private const val GROUND = "ground"
private const val CONSTELLATIONS = "constellations"
private const val MILKY_WAY = "milky_way"
private const val DEEP_SKY = "deep_sky"
private const val NIGHT = "night"
