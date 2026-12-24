package app.syzygy

import android.Manifest
import android.graphics.Color
import android.hardware.Sensor
import android.hardware.SensorManager
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ElevatedAssistChip
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.FilledTonalIconToggleButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import app.syzygy.engine.Command
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.Hit
import app.syzygy.engine.Place
import app.syzygy.engine.Selected
import app.syzygy.engine.Source
import app.syzygy.engine.TimeJump
import app.syzygy.engine.TimeState
import app.syzygy.engine.TonightReport
import app.syzygy.engine.VisibleObject
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import java.time.ZoneId
import java.util.Optional
import java.util.concurrent.atomic.AtomicReference
import kotlin.math.abs

class MainActivity : ComponentActivity() {
    private var skyFailed by mutableStateOf(false)
    private lateinit var places: Places
    private var place by mutableStateOf<Place?>(null)
    private var firstFrameShown by mutableStateOf(false)
    private var askForLocation by mutableStateOf(false)
    private var selected by mutableStateOf<Selected?>(null)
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
                onSelected = { selected = it },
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

private const val WHATS_UP_MAX_AGE_MS = 600_000

enum class SkyPanel { TIME, LAYERS }

@Composable
fun SkyScreen(
    failed: Boolean,
    backend: GraphicsBackend,
    place: Place?,
    askForLocation: Boolean,
    selected: Selected?,
    time: TimeState?,
    onUseLocation: () -> Unit,
    onFirstFrame: () -> Unit,
    onError: () -> Unit,
    onSelected: (Selected?) -> Unit,
    onTime: (TimeState) -> Unit,
    modifier: Modifier = Modifier,
    options: SkyOptions = SkyOptions(),
    onOptions: ((SkyOptions) -> SkyOptions) -> Unit = {},
    sensor: Sensor? = pointingSensor(LocalContext.current.getSystemService(SensorManager::class.java)),
    controlsFade: Boolean = !hasAccessibilityService(),
    isCompassPoor: (Int, Float?, Boolean) -> Boolean = ::isCompassPoor,
) {
    var wantsPointing by rememberSaveable { mutableStateOf(false) }
    var compassPoor by remember { mutableStateOf(false) }
    var controlsShown by remember { mutableStateOf(true) }
    var touches by remember { mutableIntStateOf(0) }
    val pointing = wantsPointing && sensor != null && !failed
    var panel by rememberSaveable { mutableStateOf<SkyPanel?>(null) }
    var showSources by rememberSaveable { mutableStateOf(false) }
    var sources by remember { mutableStateOf(emptyList<Source>()) }
    var searchText by rememberSaveable { mutableStateOf<String?>(null) }
    var hits by remember { mutableStateOf<List<Hit>?>(null) }
    var whatsUp by remember { mutableStateOf<List<VisibleObject>?>(null) }
    val shownTime = time?.takeUnless { failed }
    var showTonight by rememberSaveable { mutableStateOf(false) }
    val needsTonight = showTonight || searchText != null
    val tonight = remember(place, needsTonight, shownTime == null) { mutableStateOf<Optional<TonightReport>?>(null) }
    var missedJump by remember(place, selected?.`object`) { mutableStateOf(false) }
    val sky = remember { AtomicReference<SkySurfaceView>() }
    val glass = remember { GlassState { sky.get()?.setGlass(it) } }
    val solidGlass = wantsHighContrast()

    fun send(command: Command) {
        missedJump = false
        sky.get()?.send(command)
    }

    fun find(
        jump: TimeJump,
        onFound: () -> Unit = {},
    ) {
        missedJump = false
        sky.get()?.findTime(jump) { unixMs ->
            if (unixMs == null) {
                missedJump = true
            } else {
                send(Command.SetTime(landingTime(unixMs, ZoneId.systemDefault())))
                onFound()
            }
        }
    }

    fun toggle(toggled: SkyPanel) {
        panel = toggled.takeIf { it != panel }
        missedJump = false
    }

    fun centre() {
        wantsPointing = false
        sky.get()?.centre()
    }

    fun look(closer: Boolean) {
        wantsPointing = false
        sky.get()?.look(closer)
    }

    fun pickTonight(
        id: UInt,
        unixMs: Long,
    ) {
        showTonight = false
        searchText = null
        panel = null
        if (shownTime != null && abs(shownTime.rate) > 1) send(Command.SetRate(1.0))
        send(Command.SetTime(landingTime(unixMs, ZoneId.systemDefault())))
        send(Command.SelectObject(id))
        centre()
    }

    LaunchedEffect(tonight) {
        if (needsTonight && shownTime != null) sky.get()?.tonight { tonight.value = Optional.ofNullable(it) }
    }

    LaunchedEffect(searchText, shownTime == null) {
        val text = searchText
        if (text.isNullOrEmpty() || shownTime == null) {
            hits = null
        } else {
            sky.get()?.search(text) { if (text == searchText) hits = it }
        }
    }

    val listsWhatsUp = searchText?.isEmpty() == true && shownTime != null
    LaunchedEffect(listsWhatsUp, place, shownTime?.unixMs?.div(WHATS_UP_MAX_AGE_MS)) {
        if (listsWhatsUp) sky.get()?.whatsUp { if (searchText == "") whatsUp = it } else whatsUp = null
    }

    val fadeAfterMs = LocalAccessibilityManager.current?.calculateRecommendedTimeoutMillis(4_000, containsControls = true) ?: 4_000
    val touching = LocalInputModeManager.current.inputMode == InputMode.Touch
    val mayFade = pointing && controlsFade && touching && panel == null && !needsTonight
    LaunchedEffect(mayFade) {
        snapshotFlow { touches }.collectLatest {
            controlsShown = true
            if (mayFade) {
                delay(fadeAfterMs)
                controlsShown = false
            }
        }
    }

    if (pointing) {
        FollowPhone(sensor) { values, status ->
            if (wantsPointing) sky.get()?.point(values)
            compassPoor = isCompassPoor(status, values.getOrNull(4), compassPoor)
        }
    }

    SyzygyTheme(options.night, glass) {
        DimSystemBars(options.night)
        Surface(modifier = modifier.fillMaxSize()) {
            if (failed) {
                SkyUnavailable()
            } else {
                AndroidView(
                    factory = { context ->
                        SkySurfaceView(context, backend, place, onFirstFrame, onError, onSelected, onTime) { sources = it }
                            .also(sky::set)
                            .apply { onTouched = { touches++ } }
                    },
                    modifier = Modifier.fillMaxSize(),
                    update = { view ->
                        place?.let(view::setPlace)
                        view.setOptions(options)
                        view.setGlassSolid(solidGlass)
                    },
                )
            }
            val clearOfBars = Modifier.windowInsetsPadding(WindowInsets.systemBars.union(WindowInsets.displayCutout))
            val panelInsets = clearOfBars.padding(horizontal = 16.dp, vertical = 8.dp)
            val text = searchText?.takeUnless { failed }
            if (text != null) {
                val report = tonight.value?.orElse(null)
                Box(modifier = panelInsets) {
                    SearchPanel(
                        text = text,
                        hits = hits,
                        highlights = report?.highlights.orEmpty(),
                        whatsUp = whatsUp,
                        onText = { searchText = it },
                        onPick = { id ->
                            searchText = null
                            panel = null
                            send(Command.SelectObject(id))
                            centre()
                        },
                        onPickHighlight = ::pickTonight,
                        onClose = { searchText = null },
                        openKeyboard = !options.night,
                    )
                }
            } else if (showTonight && !failed) {
                val answer = tonight.value
                if (answer == null) {
                    BackHandler { showTonight = false }
                } else {
                    Box(modifier = panelInsets) {
                        TonightPanel(
                            report = answer.orElse(null),
                            onPick = ::pickTonight,
                            onClose = { showTonight = false },
                        )
                    }
                }
            } else {
                BackHandler(enabled = panel != null && shownTime != null) { panel = null }
                Column(
                    modifier = Modifier.fillMaxSize().then(clearOfBars).padding(16.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    shownTime?.let {
                        AnimatedVisibility(visible = controlsShown, enter = fadeIn(), exit = fadeOut()) {
                            Column(modifier = Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                                    TimeChip(it, onClick = { toggle(SkyPanel.TIME) }, modifier = Modifier.weight(1f, fill = false))
                                    FilledTonalIconButton(onClick = {
                                        showTonight = true
                                        searchText = null
                                    }) {
                                        Icon(painterResource(R.drawable.ic_tonight), stringResource(R.string.tonight))
                                    }
                                    FilledTonalIconButton(onClick = {
                                        searchText = ""
                                        showTonight = false
                                    }) {
                                        Icon(painterResource(R.drawable.ic_search), stringResource(R.string.search))
                                    }
                                    FilledTonalIconButton(onClick = { toggle(SkyPanel.LAYERS) }) {
                                        Icon(painterResource(R.drawable.ic_layers), stringResource(R.string.layers))
                                    }
                                }
                                Row(modifier = Modifier.align(Alignment.End), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    if (sensor != null) {
                                        FilledTonalIconToggleButton(
                                            checked = pointing,
                                            onCheckedChange = { point ->
                                                wantsPointing = point
                                                if (!point) sky.get()?.stopPointing()
                                            },
                                        ) {
                                            Icon(painterResource(R.drawable.ic_point), stringResource(R.string.point_at_sky))
                                        }
                                    }
                                    FilledTonalIconToggleButton(
                                        checked = options.night,
                                        onCheckedChange = { night -> onOptions { it.copy(night = night) } },
                                        colors =
                                            IconButtonDefaults.filledTonalIconToggleButtonColors(
                                                checkedContainerColor = MaterialTheme.colorScheme.secondaryContainer,
                                                checkedContentColor = MaterialTheme.colorScheme.onSecondaryContainer,
                                            ),
                                    ) {
                                        Icon(painterResource(R.drawable.ic_night), stringResource(R.string.night_mode))
                                    }
                                }
                            }
                        }
                    }
                    Box(modifier = Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.BottomCenter) {
                        Column(
                            modifier = Modifier.padding(top = 8.dp).verticalScroll(rememberScrollState(), reverseScrolling = true),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            if (askForLocation) {
                                ElevatedAssistChip(
                                    onClick = onUseLocation,
                                    label = { Text(stringResource(R.string.use_my_location)) },
                                )
                            }
                            if (panel == SkyPanel.LAYERS && shownTime != null) {
                                SkyOptionsPanel(options, onOptions, { showSources = true }, Modifier.fillMaxWidth())
                            }
                            if (panel == SkyPanel.TIME && shownTime != null) {
                                TimePanel(
                                    time = shownTime,
                                    canJumpToHighest = selected != null,
                                    missedJump = missedJump,
                                    onCommand = ::send,
                                    onJump = { jump ->
                                        when (jump) {
                                            Jump.SUNSET -> find(TimeJump.SUNSET)
                                            Jump.DARKNESS -> find(TimeJump.DARKNESS)
                                            Jump.MIDNIGHT -> send(Command.SetTime(nextMidnight(shownTime.unixMs, ZoneId.systemDefault())))
                                            Jump.MOONRISE -> find(TimeJump.MOONRISE)
                                            Jump.HIGHEST -> find(TimeJump.HIGHEST, ::centre)
                                        }
                                    },
                                    modifier = Modifier.fillMaxWidth(),
                                )
                            }
                            if (pointing && compassPoor) CompassHint(Modifier.fillMaxWidth())
                            selected?.let {
                                SelectionCard(
                                    it,
                                    time?.unixMs ?: System.currentTimeMillis(),
                                    Modifier.fillMaxWidth(),
                                    ::centre,
                                    ::look,
                                )
                            }
                        }
                    }
                }
            }
            if (showSources) SourcesDialog(sources, onClose = { showSources = false }, dimBars = options.night)
        }
    }
}

@Composable
private fun SkyUnavailable(modifier: Modifier = Modifier) {
    Box(modifier = modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
        Text(
            text = stringResource(R.string.sky_unavailable),
            style = MaterialTheme.typography.bodyLarge,
            textAlign = TextAlign.Center,
        )
    }
}

@Composable
private fun SkyPreview(askForLocation: Boolean) {
    SkyScreen(
        failed = true,
        backend = GraphicsBackend.AUTO,
        place = null,
        askForLocation = askForLocation,
        selected = null,
        time = null,
        onUseLocation = {},
        onFirstFrame = {},
        onError = {},
        onSelected = {},
        onTime = {},
    )
}

@Preview
@Composable
private fun SkyUnavailablePreview() {
    SkyPreview(askForLocation = false)
}

@Preview(fontScale = 2f)
@Composable
private fun SkyUnavailableLargeFontPreview() {
    SkyPreview(askForLocation = false)
}

@Preview(locale = "ar")
@Composable
private fun SkyUnavailableRightToLeftPreview() {
    SkyPreview(askForLocation = false)
}

@Preview
@Composable
private fun UseMyLocationPreview() {
    SkyPreview(askForLocation = true)
}

@Preview(fontScale = 2f)
@Composable
private fun UseMyLocationLargeFontPreview() {
    SkyPreview(askForLocation = true)
}

@Preview(locale = "ar")
@Composable
private fun UseMyLocationRightToLeftPreview() {
    SkyPreview(askForLocation = true)
}
