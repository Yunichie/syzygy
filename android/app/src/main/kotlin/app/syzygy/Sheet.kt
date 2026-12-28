package app.syzygy

import androidx.annotation.StringRes
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.dismiss
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.pow
import kotlin.math.roundToInt

private const val SCREEN_SHARE = 0.86f
private const val SPRING_RESPONSE_S = 0.36
private const val FLICK_DAMPING = 0.82f
private val FLICK_PER_S = 250.dp
private val HANDLE_SPACE = 26.dp
private val SPACE_ABOVE = 74.dp
private val LEAST_HEIGHT = 200.dp

val screenEdges: WindowInsets
    @Composable get() = WindowInsets.systemBars.union(WindowInsets.displayCutout)

@Composable
fun sheetCoversBars(): Boolean {
    val density = LocalDensity.current
    val edges = screenEdges
    val keyboard = WindowInsets.ime
    val windowPx = LocalWindowInfo.current.containerSize.height
    val covers by remember(density, edges, keyboard, windowPx) {
        derivedStateOf {
            val spacePx = windowPx - edges.getTop(density) - keyboard.getBottom(density)
            spacePx < with(density) { (SPACE_ABOVE + LEAST_HEIGHT).toPx() }
        }
    }
    return covers
}

enum class SheetStop { HIDDEN, REST, FULL }

fun nextStop(
    heightPx: Float,
    speedPxPerS: Float,
    stopsPx: List<Float>,
    flickPxPerS: Float,
): Int =
    when {
        speedPxPerS > flickPxPerS -> stopsPx.indexOfFirst { it > heightPx }.takeIf { it >= 0 } ?: stopsPx.lastIndex
        speedPxPerS < -flickPxPerS -> stopsPx.indexOfLast { it < heightPx }.coerceAtLeast(0)
        else -> stopsPx.indices.minBy { abs(stopsPx[it] - heightPx) }
    }

private class SheetHeight(
    private val scope: CoroutineScope,
) {
    var px by mutableFloatStateOf(0f)
        private set
    var goalPx = -1f
        private set
    var dragged = false
        private set
    private var motion: Job? = null

    fun drag(
        byPx: Float,
        maxPx: Float,
    ): Float {
        motion?.cancel()
        dragged = true
        val before = px
        px = (px + byPx).coerceIn(0f, maxPx)
        return px - before
    }

    fun settle(
        toPx: Float,
        speedPxPerS: Float = 0f,
        damping: Float = 1f,
        onEnd: () -> Unit = {},
    ) {
        motion?.cancel()
        dragged = false
        goalPx = toPx
        motion =
            scope.launch {
                val stiffness = (2 * PI / SPRING_RESPONSE_S).pow(2).toFloat()
                animate(px, toPx, speedPxPerS, spring(damping, stiffness, 0.5f)) { value, _ -> px = value.coerceAtLeast(0f) }
                onEnd()
            }
    }
}

@Composable
fun GlassSheet(
    title: String,
    stop: SheetStop,
    onStop: (SheetStop) -> Unit,
    modifier: Modifier = Modifier,
    onHidden: () -> Unit = {},
    more: (@Composable (isShown: Boolean) -> Unit)? = null,
    rest: @Composable () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val height = remember { SheetHeight(scope) }
    val scroll = key(title) { rememberScrollState() }
    var contentPx by remember { mutableIntStateOf(0) }
    var moreTopPx by remember { mutableIntStateOf(0) }
    var touched by remember { mutableStateOf(false) }
    var byHandle by remember { mutableStateOf(false) }
    val navigationBar = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    BoxWithConstraints(
        modifier.fillMaxSize().windowInsetsPadding(screenEdges.only(WindowInsetsSides.Top)).imePadding(),
        contentAlignment = Alignment.BottomCenter,
    ) {
        val density = LocalDensity.current
        val screenPx = LocalWindowInfo.current.containerSize.height
        val bottomPx = with(density) { (navigationBar + 20.dp).toPx() }
        val space = maxOf(maxHeight - SPACE_ABOVE, minOf(maxHeight - 8.dp, LEAST_HEIGHT)).coerceIn(0.dp, 740.dp)
        val limitPx = minOf(screenPx * SCREEN_SHARE, with(density) { space.toPx() })
        val fullPx = minOf(contentPx.toFloat(), limitPx)
        val stops =
            buildList {
                add(SheetStop.HIDDEN to 0f)
                if (more != null) add(SheetStop.REST to minOf(moreTopPx + bottomPx, fullPx))
                add(SheetStop.FULL to fullPx)
            }
        val shownPx = stops[1].second
        val currentStops by rememberUpdatedState(stops)
        val change by rememberUpdatedState(onStop)
        val hidden by rememberUpdatedState(onHidden)
        val closing by rememberUpdatedState(stop == SheetStop.HIDDEN)

        fun moveTo(
            target: Pair<SheetStop, Float>,
            speedPxPerS: Float = 0f,
            damping: Float = 1f,
        ) = height.settle(target.second, speedPxPerS, if (target.first == SheetStop.HIDDEN) 1f else damping) {
            if (target.first == SheetStop.HIDDEN) hidden()
        }

        LaunchedEffect(title, stop, stops, contentPx > 0) {
            if (contentPx == 0 || height.dragged && !closing) return@LaunchedEffect
            val target = stops.firstOrNull { it.first == stop } ?: stops.last()
            if (target.second != height.goalPx) moveTo(target)
        }
        val drags =
            remember(density) {
                val flickPxPerS = with(density) { FLICK_PER_S.toPx() }
                object : NestedScrollConnection {
                    override fun onPreScroll(
                        available: Offset,
                        source: NestedScrollSource,
                    ): Offset = if (available.y < 0 || byHandle) drag(available.y, source) else Offset.Zero

                    override fun onPostScroll(
                        consumed: Offset,
                        available: Offset,
                        source: NestedScrollSource,
                    ): Offset = if (available.y > 0) drag(available.y, source) else Offset.Zero

                    override suspend fun onPreFling(available: Velocity): Velocity {
                        if (!height.dragged) return Velocity.Zero
                        val speed = -available.y
                        val target = currentStops[nextStop(height.px, speed, currentStops.map { it.second }, flickPxPerS)]
                        moveTo(target, speed, if (abs(speed) > flickPxPerS) FLICK_DAMPING else 1f)
                        change(target.first)
                        return available
                    }

                    private fun drag(
                        byPx: Float,
                        source: NestedScrollSource,
                    ): Offset {
                        val fullPx = currentStops.last().second
                        if (closing || source != NestedScrollSource.UserInput) return Offset.Zero
                        if (byPx < 0 && height.px >= fullPx) return Offset.Zero
                        if (!touched && !height.dragged) {
                            if (byPx > 0) return Offset.Zero
                            change(SheetStop.FULL)
                            return Offset(0f, byPx)
                        }
                        return Offset(0f, -height.drag(-byPx, fullPx))
                    }
                }
            }

        Box(
            Modifier
                .padding(horizontal = 8.dp)
                .padding(bottom = 8.dp)
                .widthIn(max = 640.dp)
                .fillMaxWidth()
                .layout { measurable, constraints ->
                    val heightPx = maxOf(height.px, shownPx).coerceAtMost(limitPx).roundToInt()
                    val placeable = measurable.measure(constraints.copy(minHeight = heightPx, maxHeight = heightPx))
                    val slide = if (shownPx > 0) (shownPx - height.px).coerceAtLeast(0f) / shownPx else 1f
                    layout(placeable.width, heightPx) { placeable.place(0, (slide * (heightPx + 16.dp.toPx())).roundToInt()) }
                }.glass(GlassKind.PANEL, corner = 38.dp, edge = 26.dp) { if (shownPx > 0) height.px / shownPx * 4 else 0f }
                .semantics { paneTitle = title }
                .pointerInput(Unit) {
                    awaitEachGesture {
                        byHandle = awaitFirstDown(requireUnconsumed = false, PointerEventPass.Initial).position.y < HANDLE_SPACE.toPx()
                        touched = true
                        do {
                            val event = awaitPointerEvent(PointerEventPass.Final)
                        } while (event.changes.any { it.pressed })
                        touched = false
                    }
                }.nestedScroll(drags),
        ) {
            Column(
                Modifier
                    .fadeUnderHandle { scroll.value }
                    .verticalScroll(scroll)
                    .onSizeChanged { contentPx = it.height }
                    .padding(start = 20.dp, end = 20.dp, top = HANDLE_SPACE, bottom = navigationBar + 20.dp),
            ) {
                Box(Modifier.onSizeChanged { moreTopPx = it.height + with(density) { HANDLE_SPACE.roundToPx() } }) { rest() }
                if (more != null) {
                    val showsMore by remember(shownPx) { derivedStateOf { height.px > shownPx } }
                    Box(
                        Modifier.layout { measurable, constraints ->
                            val placeable = measurable.measure(constraints)
                            layout(placeable.width, placeable.height) {
                                val strength = ((height.px - shownPx) / 60.dp.toPx()).coerceIn(0f, 1f)
                                if (strength > 0) placeable.placeWithLayer(0, 0) { alpha = strength }
                            }
                        },
                    ) { more(showsMore) }
                }
            }
            Handle(
                onExpand = { change(SheetStop.FULL) }.takeIf { stop == SheetStop.REST },
                onCollapse = { change(SheetStop.REST) }.takeIf { stop == SheetStop.FULL && more != null },
                onClose = { change(SheetStop.HIDDEN) },
                modifier = Modifier.align(Alignment.TopCenter),
            )
        }
    }
}

private fun Modifier.fadeUnderHandle(scrolledPx: () -> Int): Modifier =
    graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
        drawContent()
        if (scrolledPx() > 0) {
            val fade = Brush.verticalGradient(listOf(Color.Transparent, Color.Black), startY = 16.dp.toPx(), endY = 44.dp.toPx())
            drawRect(fade, blendMode = BlendMode.DstIn)
        }
    }

@Composable
private fun Handle(
    onExpand: (() -> Unit)?,
    onCollapse: (() -> Unit)?,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val name = stringResource(R.string.sheet_handle)
    Box(
        modifier
            .semantics {
                contentDescription = name
                onExpand?.let {
                    expand {
                        it()
                        true
                    }
                }
                onCollapse?.let {
                    collapse {
                        it()
                        true
                    }
                }
                dismiss {
                    onClose()
                    true
                }
            }.padding(vertical = 8.dp)
            .size(36.dp, 5.dp)
            .background(MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.45f), CircleShape),
    )
}

@Composable
fun SheetHead(
    title: String,
    details: String?,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Column(Modifier.weight(1f).semantics(mergeDescendants = true) { heading() }) {
            Text(title, style = MaterialTheme.typography.headlineSmall)
            if (details != null) {
                Text(details, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyLarge)
            }
        }
        CloseButton(onClose)
    }
}

@Composable
fun CloseButton(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    IconButton(onClick, modifier) {
        Icon(
            painterResource(R.drawable.ic_close),
            stringResource(R.string.close),
            Modifier.background(MaterialTheme.colorScheme.secondaryContainer, CircleShape).padding(8.dp).size(16.dp),
        )
    }
}

@Composable
fun SheetButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    FilledTonalButton(onClick, modifier.heightIn(min = 48.dp)) { Text(text) }
}

@Composable
fun SectionTitle(
    @StringRes title: Int,
    modifier: Modifier = Modifier,
) {
    Text(
        text = stringResource(title),
        modifier = modifier.padding(top = 16.dp, bottom = 4.dp).semantics { heading() },
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.titleSmall,
    )
}
