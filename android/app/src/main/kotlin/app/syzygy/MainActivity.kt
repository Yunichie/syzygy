package app.syzygy

import android.Manifest
import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.syzygy.engine.Details
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.Place
import app.syzygy.engine.Selected
import app.syzygy.engine.TimeState

class MainActivity : ComponentActivity() {
    private var skyFailed by mutableStateOf(false)
    private lateinit var places: Places
    private var place by mutableStateOf<Place?>(null)
    private var firstFrameShown by mutableStateOf(false)
    private var askForLocation by mutableStateOf(false)
    private var selected by mutableStateOf<Selected?>(null)
    private var details by mutableStateOf<Details?>(null)
    private var time by mutableStateOf<TimeState?>(null)
    private var options by mutableStateOf(SkyOptions())

    private val locationPermission =
        registerForActivityResult(RequestPermission()) { granted ->
            if (granted) locate() else places.declined = true
            askForLocation = false
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
        )
        val backend =
            when (intent.getStringExtra("backend")) {
                "vulkan" -> GraphicsBackend.VULKAN
                "gles" -> GraphicsBackend.GLES
                else -> GraphicsBackend.AUTO
            }
        places = Places(getSharedPreferences("places", MODE_PRIVATE))
        place = places.saved()
        val optionsStore = getSharedPreferences("options", MODE_PRIVATE)
        options = optionsStore.skyOptions()
        val located = hasCoarseLocation(this)
        askForLocation = !located && !places.declined
        if (located) locate()
        setContent {
            SkyScreen(
                failed = skyFailed,
                backend = backend,
                place = place,
                askForLocation = firstFrameShown && askForLocation,
                selected = selected,
                details = details,
                time = time,
                onUseLocation = { locationPermission.launch(Manifest.permission.ACCESS_COARSE_LOCATION) },
                onFirstFrame = {
                    firstFrameShown = true
                    reportFullyDrawn()
                },
                onError = {
                    skyFailed = true
                    selected = null
                    time = null
                },
                onSelected = { shown, itsDetails ->
                    selected = shown
                    details = itsDetails
                },
                onTime = { time = it },
                options = options,
                onOptions = { change ->
                    options = change(options)
                    optionsStore.save(options)
                },
            )
        }
    }

    override fun onStart() {
        super.onStart()
        skyFailed = false
    }

    private fun locate() {
        requestPlace(this) {
            places.save(it)
            place = it
        }
    }
}
