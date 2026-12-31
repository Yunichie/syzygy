package app.syzygy

import android.content.SharedPreferences
import androidx.core.content.edit
import app.syzygy.engine.SkyLayer

data class SkyOptions(
    val names: Boolean = true,
    val atmosphere: Boolean = true,
    val ground: Boolean = true,
    val constellations: Boolean = true,
    val milkyWay: Boolean = true,
    val deepSky: Boolean = true,
    val night: Boolean = false,
    val azimuthalGrid: Boolean = false,
    val equatorialGrid: Boolean = false,
    val satellites: Boolean = true,
) {
    fun shows(layer: SkyLayer): Boolean =
        when (layer) {
            SkyLayer.ATMOSPHERE -> atmosphere
            SkyLayer.GROUND -> ground
            SkyLayer.NAMES -> names
            SkyLayer.CONSTELLATIONS -> constellations
            SkyLayer.MILKY_WAY -> milkyWay
            SkyLayer.DEEP_SKY -> deepSky
            SkyLayer.AZIMUTHAL_GRID -> azimuthalGrid
            SkyLayer.EQUATORIAL_GRID -> equatorialGrid
            SkyLayer.NIGHT -> night
            SkyLayer.SATELLITES -> satellites
        }
}

fun SharedPreferences.skyOptions(): SkyOptions =
    SkyOptions(
        getBoolean(NAMES, true),
        getBoolean(ATMOSPHERE, true),
        getBoolean(GROUND, true),
        getBoolean(CONSTELLATIONS, true),
        getBoolean(MILKY_WAY, true),
        getBoolean(DEEP_SKY, true),
        getBoolean(NIGHT, false),
        getBoolean(AZIMUTHAL_GRID, false),
        getBoolean(EQUATORIAL_GRID, false),
        getBoolean(SATELLITES, true),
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
        putBoolean(AZIMUTHAL_GRID, options.azimuthalGrid)
        putBoolean(EQUATORIAL_GRID, options.equatorialGrid)
        putBoolean(SATELLITES, options.satellites)
    }

private const val NAMES = "names"
private const val ATMOSPHERE = "atmosphere"
private const val GROUND = "ground"
private const val CONSTELLATIONS = "constellations"
private const val MILKY_WAY = "milky_way"
private const val DEEP_SKY = "deep_sky"
private const val NIGHT = "night"
private const val AZIMUTHAL_GRID = "azimuthal_grid"
private const val EQUATORIAL_GRID = "equatorial_grid"
private const val SATELLITES = "satellites"
