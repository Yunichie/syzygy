package app.syzygy

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.os.Build
import android.os.Looper
import app.syzygy.engine.Place

fun hasCoarseLocation(context: Context): Boolean =
    context.checkSelfPermission(Manifest.permission.ACCESS_COARSE_LOCATION) == PackageManager.PERMISSION_GRANTED

fun requestPlace(
    context: Context,
    onPlace: (Place) -> Unit,
) {
    val manager = context.getSystemService(LocationManager::class.java) ?: return
    val candidates =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            listOf(LocationManager.FUSED_PROVIDER, LocationManager.NETWORK_PROVIDER, LocationManager.GPS_PROVIDER)
                .filter(manager::hasProvider)
        } else {
            listOf(LocationManager.NETWORK_PROVIDER)
        }
    val provider = candidates.firstOrNull(manager::isProviderEnabled) ?: return
    val deliver: (Location?) -> Unit = { location -> location?.let { placeOf(it.latitude, it.longitude) }?.let(onPlace) }
    try {
        deliver(manager.getLastKnownLocation(provider))
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            manager.getCurrentLocation(provider, null, context.mainExecutor) { deliver(it) }
        } else {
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
    } catch (_: SecurityException) {
    }
}
