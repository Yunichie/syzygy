package app.syzygy

import android.Manifest
import android.graphics.Color
import android.os.Bundle
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.lifecycleScope
import app.syzygy.engine.Details
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.Place
import app.syzygy.engine.Selected
import app.syzygy.engine.TimeState
import app.syzygy.engine.uniffiEnsureInitialized
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.time.ZoneId
import kotlin.concurrent.thread

class MainActivity : ComponentActivity() {
    private var skyFailed by mutableStateOf(false)
    private lateinit var places: Places
    private var place by mutableStateOf<SavedPlace?>(null)
    private var wantsLocation = false
    private var onLocated: (problem: Int?) -> Unit = {}
    private var firstFrameShown by mutableStateOf(false)
    private var askForLocation by mutableStateOf(false)
    private var selected by mutableStateOf<Selected?>(null)
    private var details by mutableStateOf<Details?>(null)
    private var latest: Pair<Selected?, Details?> = null to null
    private var refreshedAtMs = 0L
    private var detailsShown = true
    private var time by mutableStateOf<TimeState?>(TimeState(System.currentTimeMillis(), 1.0, live = true, atLimit = false).toMinute())
    private var options by mutableStateOf(SkyOptions())

    private val locationPermission =
        registerForActivityResult(RequestPermission()) { granted ->
            askForLocation = false
            if (granted) {
                useLocation()
            } else {
                places.declined = true
                answer(R.string.location_refused)
            }
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        val backend =
            when (intent.getStringExtra("backend")) {
                "vulkan" -> GraphicsBackend.VULKAN
                "gles" -> GraphicsBackend.GLES
                else -> GraphicsBackend.AUTO
            }
        NativeWindows.openEarly(backend)
        thread { uniffiEnsureInitialized() }
        thread { startWindowRenderer() }
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
        )
        places = Places(getSharedPreferences("places", MODE_PRIVATE))
        place = places.saved()
        val optionsStore = getSharedPreferences("options", MODE_PRIVATE)
        options = optionsStore.skyOptions()
        val located = hasCoarseLocation(this)
        wantsLocation = place?.chosen != true
        askForLocation = wantsLocation && !located && !places.declined
        place?.let(::nameIt)
        if (located && wantsLocation) locate()
        setContent {
            SkyScreen(
                failed = skyFailed,
                backend = backend,
                place = place,
                askForLocation = firstFrameShown && askForLocation,
                selected = selected,
                details = details,
                time = time,
                skyShown = firstFrameShown,
                onUseLocation = { onDone ->
                    onLocated = onDone
                    locationPermission.launch(Manifest.permission.ACCESS_COARSE_LOCATION)
                },
                onPlace = {
                    wantsLocation = false
                    askForLocation = false
                    keep(it)
                },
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
                    latest = shown to itsDetails
                    val ageMs = SystemClock.uptimeMillis() - refreshedAtMs
                    if (isRefreshDue(selected to details, latest, detailsShown, ageMs)) showLatest()
                },
                onTime = { time = it },
                options = options,
                onOptions = { change ->
                    options = change(options)
                    optionsStore.save(options)
                },
                onDetailsShown = {
                    detailsShown = it
                    if (it) showLatest()
                },
            )
        }
    }

    private fun showLatest() {
        selected = latest.first
        details = latest.second
        refreshedAtMs = SystemClock.uptimeMillis()
    }

    override fun onStart() {
        super.onStart()
        skyFailed = false
    }

    private fun useLocation() {
        wantsLocation = true
        if (!locate()) answer(R.string.location_off)
    }

    private fun locate(): Boolean = requestPlace(this, ::onLocation)

    internal fun onLocation(found: Place?) {
        if (!wantsLocation) return
        if (found == null) return answer(R.string.location_not_found)
        val name = place?.takeIf { it.isNear(found) }?.name
        val located = SavedPlace(found, name, ZoneId.systemDefault(), chosen = false)
        keep(located)
        nameIt(located)
        answer(null)
    }

    private fun answer(problem: Int?) {
        onLocated(problem)
        onLocated = {}
    }

    private fun keep(saved: SavedPlace) {
        places.save(saved)
        place = saved
    }

    private fun nameIt(saved: SavedPlace) {
        if (saved.chosen || saved.name != null) return
        lifecycleScope.launch {
            val near = withContext(Dispatchers.Default) { openCities(this@MainActivity).use { it.near(saved.place) } }
            if (near != null && place == saved) keep(saved.copy(name = near.name))
        }
    }
}
