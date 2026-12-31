package app.syzygy

import android.animation.ValueAnimator
import android.hardware.Sensor
import android.hardware.SensorManager
import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import app.syzygy.engine.Command
import app.syzygy.engine.Details
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.Hit
import app.syzygy.engine.PassNews
import app.syzygy.engine.SatellitePass
import app.syzygy.engine.Selected
import app.syzygy.engine.SkyObject
import app.syzygy.engine.Source
import app.syzygy.engine.TimeJump
import app.syzygy.engine.TimeState
import app.syzygy.engine.TonightReport
import app.syzygy.engine.VisibleObject
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import java.time.ZoneId
import java.util.Optional
import java.util.concurrent.atomic.AtomicReference
import kotlin.math.abs
import kotlin.math.roundToInt

private const val WHATS_UP_MAX_AGE_MS = 600_000
private const val POPOVER_STIFFNESS = 500f

enum class SkyPanel { TIME, LAYERS, SEARCH, TONIGHT, PLACE }

private enum class UnderBar { LAYERS, COMPASS_HINT, LOCATION_BUTTON }

private enum class SheetKind(
    @param:StringRes val title: Int?,
    val firstStop: SheetStop,
) {
    CARD(null, SheetStop.REST),
    TIME(R.string.time_scrubber, SheetStop.REST),
    SEARCH(R.string.search, SheetStop.FULL),
    TONIGHT(R.string.tonight, SheetStop.FULL),
    PLACE(R.string.place, SheetStop.FULL),
}

@Composable
fun SkyScreen(
    failed: Boolean,
    backend: GraphicsBackend,
    place: SavedPlace?,
    askForLocation: Boolean,
    selected: Selected?,
    details: Details?,
    time: TimeState?,
    onUseLocation: (onDone: (problem: Int?) -> Unit) -> Unit,
    onFirstFrame: () -> Unit,
    onError: () -> Unit,
    onSelected: (Selected?, Details?) -> Unit,
    onTime: (TimeState) -> Unit,
    modifier: Modifier = Modifier,
    skyShown: Boolean = true,
    onPlace: (SavedPlace) -> Unit = {},
    options: SkyOptions = SkyOptions(),
    onOptions: ((SkyOptions) -> SkyOptions) -> Unit = {},
    onDetailsShown: (Boolean) -> Unit = {},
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
    var locationNotice by remember { mutableStateOf<Int?>(null) }
    val zone = place?.shownZone ?: ZoneId.systemDefault()
    var showSources by rememberSaveable { mutableStateOf(false) }
    var sources by remember { mutableStateOf(emptyList<Source>()) }
    var searchText by rememberSaveable { mutableStateOf("") }
    var hits by remember { mutableStateOf<List<Hit>?>(null) }
    val readyTime = time?.takeUnless { failed }
    val shownTime = readyTime?.takeIf { skyShown }
    val needsTonight = panel == SkyPanel.TONIGHT || panel == SkyPanel.SEARCH
    val tonight = remember(place?.place, needsTonight, shownTime == null) { mutableStateOf<Optional<TonightReport>?>(null) }
    var missedJump by remember(place?.place, selected?.`object`) { mutableStateOf(false) }
    val sky = remember { AtomicReference<SkySurfaceView>() }
    var packsAdded by remember { mutableIntStateOf(0) }
    val glass = remember { GlassState { sky.get()?.setGlass(it) } }
    val solidGlass = wantsHighContrast()

    fun send(command: Command) {
        missedJump = false
        sky.get()?.send(command)
    }

    fun moveTo(unixMs: Long) = send(Command.SetTime(unixMs, ValueAnimator.areAnimatorsEnabled()))

    fun find(
        jump: TimeJump,
        onFound: () -> Unit = {},
    ) {
        missedJump = false
        sky.get()?.findTime(jump, zone) { unixMs ->
            if (unixMs == null) {
                missedJump = true
            } else {
                moveTo(landingTime(unixMs, zone))
                onFound()
            }
        }
    }

    fun toggle(toggled: SkyPanel) {
        panel = toggled.takeIf { it != panel }
        searchText = ""
        missedJump = false
        locationNotice = null
    }

    fun useLocation() {
        locationNotice = R.string.location_searching
        onUseLocation { problem ->
            locationNotice = problem
            if (problem != null) {
                panel = SkyPanel.PLACE
            } else if (panel == SkyPanel.PLACE) {
                panel = null
            }
        }
    }

    fun centre() {
        wantsPointing = false
        sky.get()?.centre()
    }

    fun look(closer: Boolean) {
        wantsPointing = false
        sky.get()?.look(closer)
    }

    fun pick(id: UInt) {
        panel = null
        send(Command.SelectObject(id))
        centre()
    }

    fun pickAt(
        id: UInt,
        unixMs: Long,
    ) {
        if (shownTime != null && abs(shownTime.rate) > 1) send(Command.SetRate(1.0))
        moveTo(unixMs)
        pick(id)
    }

    fun pickTonight(
        id: UInt,
        unixMs: Long,
    ) = pickAt(id, landingTime(unixMs, zone))

    fun pickPass(pass: SatellitePass) {
        sky.get()?.headingTime {
            if (it in pass.fromUnixMs..<pass.untilUnixMs) pick(pass.id) else pickAt(pass.id, pass.fromUnixMs)
        }
    }

    fun jump(jump: Jump) {
        when (jump) {
            Jump.SUNSET -> find(TimeJump.SUNSET)
            Jump.DARKNESS -> find(TimeJump.DARKNESS)
            Jump.MIDNIGHT -> sky.get()?.headingTime { moveTo(dayOf(it, zone).first) }
            Jump.MOONRISE -> find(TimeJump.MOONRISE)
            Jump.HIGHEST -> find(TimeJump.HIGHEST, ::centre)
        }
    }

    LaunchedEffect(tonight) {
        if (needsTonight && shownTime != null) sky.get()?.tonight { tonight.value = Optional.ofNullable(it) }
    }

    val listsPasses = panel == SkyPanel.TONIGHT && shownTime != null && options.satellites
    val passes = remember(place?.place, listsPasses, packsAdded) { mutableStateOf<PassNews?>(null) }
    LaunchedEffect(passes) {
        if (listsPasses) passes.value = sky.get()?.passes()
    }

    val followed = (lastOf(selected)?.`object` as? SkyObject.Satellite)?.number
    val nextPass = remember(followed) { mutableStateOf<Optional<SatellitePass>?>(null) }
    val passOver = nextPass.value?.orElse(null)?.let { shownTime != null && it.untilUnixMs <= shownTime.unixMs }
    LaunchedEffect(nextPass, selected == null, place?.place, packsAdded, passOver, shownTime?.unixMs?.div(WHATS_UP_MAX_AGE_MS)) {
        if (followed != null && selected != null && shownTime != null) nextPass.value = Optional.ofNullable(sky.get()?.nextPass(followed))
    }

    LaunchedEffect(searchText, shownTime == null) {
        val text = searchText
        if (text.isEmpty() || shownTime == null) {
            hits = null
        } else {
            sky.get()?.search(text) { if (text == searchText) hits = it }
        }
    }

    val listsWhatsUp = panel == SkyPanel.SEARCH && searchText.isEmpty() && shownTime != null
    val whatsUp = remember(listsWhatsUp) { mutableStateOf<List<VisibleObject>?>(null) }
    LaunchedEffect(whatsUp, place?.place, shownTime?.unixMs?.div(WHATS_UP_MAX_AGE_MS)) {
        if (listsWhatsUp) sky.get()?.whatsUp { whatsUp.value = it }
    }

    val fadeAfterMs = LocalAccessibilityManager.current?.calculateRecommendedTimeoutMillis(4_000, containsControls = true) ?: 4_000
    val touching = LocalInputModeManager.current.inputMode == InputMode.Touch
    val mayFade = pointing && controlsFade && touching && panel == null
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

    SyzygyTheme(options.night, glass, zone) {
        Surface(modifier = modifier.fillMaxSize()) {
            if (failed) {
                SkyUnavailable()
            } else {
                AndroidView(
                    factory = { context ->
                        SkySurfaceView(context, backend, place?.place, onFirstFrame, onError, onSelected, onTime) { sources = it }
                            .also(sky::set)
                            .apply {
                                onObjectTapped = { panel = null }
                                onPackAdded = { packsAdded++ }
                                onTouched = {
                                    touches++
                                    if (panel == SkyPanel.LAYERS) panel = null
                                }
                            }
                    },
                    modifier = Modifier.fillMaxSize(),
                    update = { view ->
                        place?.let { view.setPlace(it.place) }
                        view.setOptions(options)
                        view.setGlassSolid(solidGlass)
                    },
                )
            }
            val leftToRight = LocalLayoutDirection.current == LayoutDirection.Ltr
            val shownDetails = lastOf(details)
            val shownUnixMs = time?.unixMs ?: System.currentTimeMillis()
            val sheet =
                when {
                    shownTime == null || panel == SkyPanel.TONIGHT && tonight.value == null -> null
                    panel == SkyPanel.LAYERS -> null
                    panel == SkyPanel.TIME -> SheetKind.TIME
                    panel == SkyPanel.SEARCH -> SheetKind.SEARCH
                    panel == SkyPanel.TONIGHT -> SheetKind.TONIGHT
                    panel == SkyPanel.PLACE -> SheetKind.PLACE
                    selected != null -> SheetKind.CARD
                    else -> null
                }
            val barsShown = shownTime != null && controlsShown && !(sheet != null && sheetCoversBars())
            val underBar =
                when {
                    panel == SkyPanel.LAYERS && shownTime != null -> UnderBar.LAYERS
                    sheet != null -> null
                    pointing && compassPoor -> UnderBar.COMPASS_HINT
                    askForLocation -> UnderBar.LOCATION_BUTTON
                    else -> null
                }
            DimSystemBars(options.night)
            Box(
                Modifier
                    .fillMaxSize()
                    .windowInsetsPadding(screenEdges)
                    .padding(horizontal = 14.dp, vertical = 8.dp),
            ) {
                Column(horizontalAlignment = Alignment.Start, verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Fading(visible = barsShown, ready = readyTime != null && !skyShown) { shown ->
                        readyTime?.let {
                            SkyTopBar(
                                place = place?.let { saved -> placeName(LocalResources.current, saved) },
                                time = it,
                                night = options.night,
                                shown = shown,
                                onPlace = { toggle(SkyPanel.PLACE) },
                                onTime = { toggle(SkyPanel.TIME) },
                                onLayers = { toggle(SkyPanel.LAYERS) },
                                onNight = { night -> onOptions { it.copy(night = night) } },
                            )
                        }
                    }
                    OneAtATime(underBar) { shownThing, shown ->
                        when (shownThing) {
                            UnderBar.LAYERS ->
                                LayersPopover(
                                    options,
                                    onOptions,
                                    Modifier.graphicsLayer {
                                        val scale = 0.9f + 0.1f * shown()
                                        scaleX = scale
                                        scaleY = scale
                                        transformOrigin = TransformOrigin(if (leftToRight) 0.8f else 0.2f, 0f)
                                    },
                                    shown,
                                )
                            UnderBar.COMPASS_HINT -> CompassHint(Modifier.fillMaxWidth().graphicsLayer { alpha = shown() })
                            UnderBar.LOCATION_BUTTON -> LocationButton(::useLocation, shown)
                        }
                    }
                }
                Fading(
                    visible = shownTime != null && controlsShown && sheet == null,
                    ready = readyTime != null && !skyShown,
                    Modifier.align(Alignment.BottomCenter),
                ) { shown ->
                    SkyBottomBar(
                        pointing = pointing.takeIf { sensor != null },
                        shown = shown,
                        onTonight = { toggle(SkyPanel.TONIGHT) },
                        onSearch = { toggle(SkyPanel.SEARCH) },
                        onPoint = { point ->
                            wantsPointing = point
                            if (!point) sky.get()?.stopPointing()
                        },
                        modifier = Modifier.offset { IntOffset(0, ((1 - shown()) * 34.dp.toPx()).roundToInt()) },
                    )
                }
            }
            BackHandler(enabled = panel != null && shownTime != null || sheet == SheetKind.CARD) {
                if (panel != null) panel = null else send(Command.Deselect)
            }
            SheetHost(
                kind = sheet,
                selected = selected,
                onClose = { closed -> if (closed == SheetKind.CARD) send(Command.Deselect) else panel = null },
                more = { kind, shownCard, isShown ->
                    when (kind) {
                        SheetKind.TIME ->
                            shownTime?.let {
                                MoreTimeControls(
                                    it,
                                    canJumpToHighest = selected != null && selected.`object` !is SkyObject.Satellite,
                                    { command -> send(command) },
                                    { wanted -> jump(wanted) },
                                )
                            }
                        SheetKind.CARD ->
                            shownCard?.let {
                                LaunchedEffect(isShown) { onDetailsShown(isShown) }
                                SelectionDetails(it, shownDetails, nextPass.value, shownUnixMs, onSources = { showSources = true })
                            }
                        else -> Unit
                    }
                },
            ) { kind, shownCard, close ->
                when (kind) {
                    SheetKind.TIME -> shownTime?.let { TimePanel(it, missedJump, { command -> send(command) }, close) }
                    SheetKind.CARD ->
                        shownCard?.let {
                            SelectionCard(
                                it,
                                shownDetails,
                                nextPass.value,
                                shownUnixMs,
                                close,
                                onCentre = ::centre,
                                onLook = ::look,
                            )
                        }
                    SheetKind.SEARCH ->
                        SearchPanel(
                            text = searchText,
                            hits = hits,
                            highlights =
                                lastOf(tonight.value)
                                    ?.orElse(null)
                                    ?.highlights
                                    .orEmpty(),
                            whatsUp = lastOf(whatsUp.value),
                            onText = { searchText = it },
                            onPick = ::pick,
                            onPickHighlight = ::pickTonight,
                            onClose = close,
                            openKeyboard = !options.night,
                        )
                    SheetKind.PLACE ->
                        PlacePanel(
                            notice = locationNotice,
                            onUseLocation = ::useLocation,
                            onPlace = {
                                panel = null
                                onPlace(it)
                            },
                            onClose = close,
                        )
                    SheetKind.TONIGHT ->
                        TonightPanel(
                            lastOf(tonight.value)?.orElse(null),
                            lastOf(passes.value).takeIf { options.satellites },
                            shownUnixMs,
                            ::pickTonight,
                            ::pickPass,
                            close,
                            onSources = { showSources = true },
                        )
                }
            }
            if (showSources) SourcesDialog(sources, onClose = { showSources = false }, dimBars = options.night)
        }
    }
}

@Composable
private fun SheetHost(
    kind: SheetKind?,
    selected: Selected?,
    onClose: (SheetKind) -> Unit,
    more: @Composable (SheetKind, Selected?, isShown: Boolean) -> Unit,
    rest: @Composable (SheetKind, Selected?, close: () -> Unit) -> Unit,
) {
    val shownKind = lastOf(kind) ?: return
    val shownCard = lastOf(selected)
    var gone by remember(kind == null) { mutableStateOf(false) }
    if (gone && kind == null) return
    val shownObject = selected?.`object`?.takeIf { kind == SheetKind.CARD }
    var stop by rememberSaveable(kind, shownObject?.toString()) { mutableStateOf(kind?.firstStop ?: SheetStop.HIDDEN) }
    val close = { onClose(shownKind) }
    val title = shownKind.title?.let { stringResource(it) } ?: shownCard?.let { objectTitle(LocalResources.current, it.`object`) }
    GlassSheet(
        title = title.orEmpty(),
        stop = stop,
        onStop = {
            if (it == SheetStop.HIDDEN) close() else stop = it
        },
        onHidden = { gone = true },
        more = if (shownKind.firstStop == SheetStop.REST) ({ isShown -> more(shownKind, shownCard, isShown) }) else null,
    ) { rest(shownKind, shownCard, close) }
}

@Composable
private fun <T : Any> lastOf(value: T?): T? {
    val last = remember { mutableStateOf(value) }
    if (value != null) last.value = value
    return last.value
}

@Composable
private fun Fading(
    visible: Boolean,
    ready: Boolean,
    modifier: Modifier = Modifier,
    content: @Composable (shown: () -> Float) -> Unit,
) {
    val strength = animateFloatAsState(if (visible) 1f else 0f, spring(stiffness = POPOVER_STIFFNESS))
    val isDrawn by remember { derivedStateOf { strength.value > 0f } }
    if (visible || ready || isDrawn) Box(modifier) { content { strength.value } }
}

@Composable
private fun <T : Any> OneAtATime(
    wanted: T?,
    content: @Composable (T, shown: () -> Float) -> Unit,
) {
    var current by remember { mutableStateOf(wanted) }
    val strength = animateFloatAsState(if (current != null && current == wanted) 1f else 0f, spring(stiffness = POPOVER_STIFFNESS))
    LaunchedEffect(wanted) {
        snapshotFlow { current == wanted || strength.value <= 0f }.first { it }
        current = wanted
    }
    current?.let { Box { content(it) { strength.value } } }
}

@Composable
private fun LocationButton(
    onClick: () -> Unit,
    shown: () -> Float,
) {
    Box(
        Modifier
            .glass(GlassKind.BAR, corner = 24.dp, edge = 16.dp, alpha = shown)
            .clickable(role = Role.Button, onClick = onClick)
            .heightIn(min = 48.dp)
            .padding(horizontal = 16.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(stringResource(R.string.use_my_location), style = MaterialTheme.typography.titleSmall)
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
        details = null,
        time = null,
        onUseLocation = {},
        onFirstFrame = {},
        onError = {},
        onSelected = { _, _ -> },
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
