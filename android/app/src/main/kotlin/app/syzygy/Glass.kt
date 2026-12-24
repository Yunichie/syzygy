package app.syzygy

import android.app.UiModeManager
import android.content.Context
import android.os.Build
import android.view.accessibility.AccessibilityManager
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.findRootCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.syzygy.engine.GlassLens

private const val HIGH_CONTRAST = 0.5f
private const val MAX_LENSES = 7

enum class GlassKind { BAR, PANEL }

class GlassState(
    private val onChange: (List<GlassLens>) -> Unit,
) {
    private val lenses = LinkedHashMap<Any, GlassLens>()
    private var sent = emptyList<GlassLens>()

    fun change(
        key: Any,
        change: (GlassLens?) -> GlassLens?,
    ) {
        val lens = change(lenses[key])
        if (lens == null) lenses.remove(key) else lenses[key] = lens
        val shown = lenses.values.filter { it.alpha > 0 && it.widthPx > 0 && it.heightPx > 0 }.takeLast(MAX_LENSES)
        if (shown != sent) {
            sent = shown
            onChange(shown)
        }
    }
}

val LocalGlass = compositionLocalOf<GlassState?> { null }

@Composable
fun Modifier.glass(
    kind: GlassKind,
    corner: Dp,
    edge: Dp,
    alpha: () -> Float = { 1f },
): Modifier {
    val shape = RoundedCornerShape(corner)
    val glass =
        LocalGlass.current
            ?: return graphicsLayer { this.alpha = alpha() }.background(MaterialTheme.colorScheme.surfaceContainer, shape).clip(shape)
    val key = remember { Any() }
    val shown = { alpha().coerceIn(0f, 1f) }
    val density = LocalDensity.current
    DisposableEffect(glass, key) { onDispose { glass.change(key) { null } } }
    return onGloballyPositioned { coordinates ->
        val bounds = coordinates.findRootCoordinates().localBoundingBoxOf(coordinates, clipBounds = false)
        glass.change(key) {
            GlassLens(
                leftPx = bounds.left,
                topPx = bounds.top,
                widthPx = bounds.width,
                heightPx = bounds.height,
                radiusPx = with(density) { corner.toPx() },
                edgeDp = edge.value,
                alpha = it?.alpha ?: shown(),
                panel = kind == GlassKind.PANEL,
            )
        }
    }.graphicsLayer {
        this.alpha = shown()
        glass.change(key) { it?.copy(alpha = shown()) }
    }.clip(shape)
}

@Composable
fun GlassPanel(
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    Box(modifier.glass(GlassKind.PANEL, corner = 28.dp, edge = 18.dp), propagateMinConstraints = true) {
        CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurface, content = content)
    }
}

@Composable
fun wantsHighContrast(): Boolean {
    val context = LocalContext.current
    var wanted by remember(context) { mutableStateOf(context.wantsHighContrast()) }
    DisposableEffect(context) {
        val stop = context.watchContrast { wanted = context.wantsHighContrast() }
        onDispose(stop)
    }
    return wanted
}

private fun Context.wantsHighContrast(): Boolean {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return false
    if (getSystemService(UiModeManager::class.java).contrast >= HIGH_CONTRAST) return true
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.BAKLAVA) return false
    return getSystemService(AccessibilityManager::class.java).isHighContrastTextEnabled
}

private fun Context.watchContrast(onChange: () -> Unit): () -> Unit {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return {}
    val modes = getSystemService(UiModeManager::class.java)
    val contrast = UiModeManager.ContrastChangeListener { onChange() }
    modes.addContrastChangeListener(mainExecutor, contrast)
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.BAKLAVA) return { modes.removeContrastChangeListener(contrast) }
    val accessibility = getSystemService(AccessibilityManager::class.java)
    val text = AccessibilityManager.HighContrastTextStateChangeListener { onChange() }
    accessibility.addHighContrastTextStateChangeListener(mainExecutor, text)
    return {
        modes.removeContrastChangeListener(contrast)
        accessibility.removeHighContrastTextStateChangeListener(text)
    }
}
