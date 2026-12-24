package app.syzygy

import android.content.pm.ActivityInfo.SCREEN_ORIENTATION_LOCKED
import android.hardware.GeomagneticField
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.view.accessibility.AccessibilityManager
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ElevatedCard
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import app.syzygy.engine.Command
import app.syzygy.engine.Place
import kotlin.math.sqrt

private const val POOR_HEADING_ERROR_RAD = 0.35f
private const val GOOD_HEADING_ERROR_RAD = 0.26f

fun pointCommand(
    values: FloatArray,
    quarterTurns: Int,
    declinationDeg: Float,
): Command.Point? {
    if (values.size < 4) return null
    val (x, y, z, w) = values
    if (sqrt(x * x + y * y + z * z + w * w) !in 0.5f..1.5f) return null
    return Command.Point(x, y, z, w, quarterTurns.toUByte(), declinationDeg)
}

fun isCompassPoor(
    status: Int,
    headingErrorRad: Float?,
    wasPoor: Boolean,
): Boolean =
    status == SensorManager.SENSOR_STATUS_UNRELIABLE ||
        status == SensorManager.SENSOR_STATUS_ACCURACY_LOW ||
        (headingErrorRad ?: 0f) > (if (wasPoor) GOOD_HEADING_ERROR_RAD else POOR_HEADING_ERROR_RAD)

fun declinationDeg(
    place: Place,
    unixMs: Long,
): Float = GeomagneticField(place.latitudeDeg.toFloat(), place.longitudeEastDeg.toFloat(), 0f, unixMs).declination

fun pointingSensor(manager: SensorManager): Sensor? =
    manager.getDefaultSensor(Sensor.TYPE_ROTATION_VECTOR)
        ?: manager.getDefaultSensor(Sensor.TYPE_GEOMAGNETIC_ROTATION_VECTOR)

@Composable
fun hasAccessibilityService(): Boolean {
    val manager = LocalContext.current.getSystemService(AccessibilityManager::class.java)
    var enabled by remember { mutableStateOf(manager.isEnabled) }
    DisposableEffect(manager) {
        val listener = AccessibilityManager.AccessibilityStateChangeListener { enabled = it }
        manager.addAccessibilityStateChangeListener(listener)
        onDispose { manager.removeAccessibilityStateChangeListener(listener) }
    }
    return enabled
}

@Composable
fun FollowPhone(
    sensor: Sensor,
    onReading: (values: FloatArray, status: Int) -> Unit,
) {
    val manager = LocalContext.current.getSystemService(SensorManager::class.java)
    val activity = LocalActivity.current
    val view = LocalView.current
    val read by rememberUpdatedState(onReading)
    LifecycleResumeEffect(sensor) {
        val listener =
            object : SensorEventListener {
                override fun onSensorChanged(event: SensorEvent) = read(event.values, event.accuracy)

                override fun onAccuracyChanged(
                    sensor: Sensor,
                    accuracy: Int,
                ) = Unit
            }
        val orientation = activity?.requestedOrientation
        manager.registerListener(listener, sensor, SensorManager.SENSOR_DELAY_GAME)
        activity?.requestedOrientation = SCREEN_ORIENTATION_LOCKED
        view.keepScreenOn = true
        onPauseOrDispose {
            manager.unregisterListener(listener)
            if (orientation != null) activity.requestedOrientation = orientation
            view.keepScreenOn = false
        }
    }
}

@Composable
fun CompassHint(modifier: Modifier = Modifier) {
    ElevatedCard(modifier = modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
        Text(stringResource(R.string.compass_hint), modifier = Modifier.padding(16.dp))
    }
}

@Preview
@Composable
private fun CompassHintPreview() {
    SyzygyTheme { CompassHint() }
}

@Preview
@Composable
private fun CompassHintNightPreview() {
    SyzygyTheme(night = true) { CompassHint() }
}

@Preview(fontScale = 2f)
@Composable
private fun CompassHintLargeFontPreview() {
    SyzygyTheme { CompassHint() }
}

@Preview(locale = "ar")
@Composable
private fun CompassHintRightToLeftPreview() {
    SyzygyTheme { CompassHint() }
}
