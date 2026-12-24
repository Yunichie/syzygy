package app.syzygy

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import app.syzygy.engine.Place

private const val LOCATION_TIMEOUT_MS = 30_000L

fun hasCoarseLocation(context: Context): Boolean =
    context.checkSelfPermission(Manifest.permission.ACCESS_COARSE_LOCATION) == PackageManager.PERMISSION_GRANTED

fun requestPlace(
    context: Context,
    onPlace: (Place?) -> Unit,
): Boolean {
    val manager = context.getSystemService(LocationManager::class.java) ?: return false
    val candidates =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            listOf(LocationManager.FUSED_PROVIDER, LocationManager.NETWORK_PROVIDER, LocationManager.GPS_PROVIDER)
                .filter(manager::hasProvider)
        } else {
            listOf(LocationManager.NETWORK_PROVIDER)
        }
    val provider = candidates.firstOrNull(manager::isProviderEnabled) ?: return false
    val deliver: (Location?) -> Unit = { location -> onPlace(location?.let { placeOf(it.latitude, it.longitude) }) }
    try {
        manager.getLastKnownLocation(provider)?.let(deliver)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            manager.getCurrentLocation(provider, null, context.mainExecutor) { deliver(it) }
        } else {
            Handler(Looper.getMainLooper()).postDelayed({ deliver(null) }, LOCATION_TIMEOUT_MS)
            @Suppress("DEPRECATION")
            manager.requestSingleUpdate(
                provider,
                object : LocationListener {
                    override fun onLocationChanged(location: Location) {
                        deliver(location)
                    }

                    override fun onProviderEnabled(provider: String) = Unit

                    override fun onProviderDisabled(provider: String) = Unit
                },
                Looper.getMainLooper(),
            )
        }
        return true
    } catch (_: SecurityException) {
        return false
    }
}
