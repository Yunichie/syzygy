package app.syzygy

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import app.syzygy.engine.TimeState

private const val DIM = 0.4f
private const val LAYERS_PER_ROW = 3
private const val LARGE_TEXT = 1.15f

@Composable
private fun Capsule(
    shown: () -> Float,
    modifier: Modifier = Modifier,
    content: @Composable RowScope.() -> Unit,
) {
    Row(
        modifier.glass(GlassKind.BAR, corner = 24.dp, edge = 16.dp, alpha = shown).padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        content = content,
    )
}

@Composable
private fun BarIcon(
    @DrawableRes icon: Int,
    @StringRes name: Int?,
    modifier: Modifier = Modifier,
) {
    Icon(painterResource(icon), name?.let { stringResource(it) }, modifier.size(22.dp))
}

@Composable
fun SkyTopBar(
    place: String?,
    time: TimeState,
    night: Boolean,
    shown: () -> Float,
    onPlace: () -> Unit,
    onTime: () -> Unit,
    onLayers: () -> Unit,
    onNight: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        val text = barTime(time)
        val spoken =
            stringResource(
                R.string.time_chip_description,
                if (time.live) {
                    stringResource(
                        R.string.time_now,
                    )
                } else {
                    timeText(time.unixMs, LocalConfiguration.current.locales[0], LocalPlaceZone.current)
                },
            )
        Capsule(shown, Modifier.weight(1f, fill = false)) {
            val placeName = place ?: stringResource(R.string.choose_a_place)
            val spokenPlace = place?.let { stringResource(R.string.place_chip_description, it) } ?: placeName
            Row(
                Modifier
                    .weight(1f, fill = false)
                    .clickable(role = Role.Button, onClick = onPlace)
                    .heightIn(min = 48.dp)
                    .widthIn(min = 48.dp)
                    .padding(start = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                BarIcon(R.drawable.ic_place, null)
                Text(
                    placeName,
                    Modifier.semantics { contentDescription = spokenPlace },
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.titleSmall,
                )
            }
            Box(
                Modifier
                    .layout { measurable, constraints ->
                        val maxWidth = (constraints.maxWidth - 48.dp.roundToPx()).coerceAtLeast(0)
                        val placeable = measurable.measure(constraints.copy(maxWidth = maxWidth))
                        layout(placeable.width, placeable.height) { placeable.place(0, 0) }
                    }.clickable(role = Role.Button, onClick = onTime)
                    .heightIn(min = 48.dp)
                    .padding(horizontal = 14.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    text,
                    Modifier.semantics { contentDescription = spoken },
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.titleSmall,
                )
            }
        }
        Spacer(Modifier.width(10.dp))
        Capsule(shown) {
            Box(Modifier.clickable(role = Role.Button, onClick = onLayers).size(48.dp), contentAlignment = Alignment.Center) {
                BarIcon(R.drawable.ic_layers, R.string.layers)
            }
            Box(Modifier.toggleable(night, role = Role.Switch, onValueChange = onNight).size(48.dp), contentAlignment = Alignment.Center) {
                BarIcon(R.drawable.ic_night, R.string.night_mode, Modifier.lit(night, BAR_OFF))
            }
        }
    }
}

private const val BAR_OFF = 0.74f

@Composable
private fun Modifier.lit(
    on: Boolean,
    off: Float,
): Modifier {
    val strength = animateFloatAsState(if (on) 1f else off)
    return graphicsLayer {
        alpha = strength.value
        compositingStrategy = CompositingStrategy.ModulateAlpha
    }
}

@Composable
private fun barTime(time: TimeState): String {
    val locale = LocalConfiguration.current.locales[0]
    val zone = LocalPlaceZone.current
    val isToday = nearestMinute(time.unixMs, zone).toLocalDate() == nearestMinute(System.currentTimeMillis(), zone).toLocalDate()
    return if (time.live || isToday) clockTime(time.unixMs, locale, zone) else shortTimeText(time.unixMs, locale, zone)
}

@Composable
private fun BarButton(
    shown: () -> Float,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    checked: Boolean? = null,
    content: @Composable RowScope.() -> Unit,
) {
    val touches = remember { MutableInteractionSource() }
    val pressed by touches.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) 0.96f else 1f)
    val action =
        if (checked == null) {
            Modifier.clickable(touches, LocalIndication.current, role = Role.Button, onClick = onClick)
        } else {
            Modifier.toggleable(checked, touches, LocalIndication.current, role = Role.Switch) { onClick() }
        }
    Row(
        modifier
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }.glass(GlassKind.BAR, corner = 28.dp, edge = 18.dp, alpha = shown)
            .then(action)
            .heightIn(min = 56.dp)
            .widthIn(min = 56.dp),
        horizontalArrangement = Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
        content = content,
    )
}

@Composable
fun SkyBottomBar(
    pointing: Boolean?,
    shown: () -> Float,
    onTonight: () -> Unit,
    onSearch: () -> Unit,
    onPoint: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        BarButton(shown, onTonight) { BarIcon(R.drawable.ic_tonight, R.string.tonight) }
        BarButton(shown, onSearch, Modifier.weight(1f)) {
            Spacer(Modifier.width(18.dp))
            BarIcon(R.drawable.ic_search, null)
            Text(
                stringResource(R.string.search_the_sky),
                Modifier.weight(1f).padding(horizontal = 10.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodyLarge,
            )
        }
        if (pointing != null) {
            BarButton(shown, { onPoint(!pointing) }, checked = pointing) {
                BarIcon(R.drawable.ic_point, R.string.point_at_sky, Modifier.lit(pointing, BAR_OFF))
            }
        }
    }
}

private class Layer(
    @param:DrawableRes val icon: Int,
    @param:StringRes val name: Int,
    val on: (SkyOptions) -> Boolean,
    val flip: (SkyOptions) -> SkyOptions,
)

private val LAYERS =
    listOf(
        Layer(R.drawable.ic_names, R.string.option_names, { it.names }) { it.copy(names = !it.names) },
        Layer(R.drawable.ic_lines, R.string.option_lines, { it.constellations }) { it.copy(constellations = !it.constellations) },
        Layer(R.drawable.ic_azimuthal, R.string.option_azimuthal, { it.azimuthalGrid }) { it.copy(azimuthalGrid = !it.azimuthalGrid) },
        Layer(R.drawable.ic_equatorial, R.string.option_equatorial, { it.equatorialGrid }) { it.copy(equatorialGrid = !it.equatorialGrid) },
        Layer(R.drawable.ic_clusters, R.string.option_clusters, { it.deepSky }) { it.copy(deepSky = !it.deepSky) },
        Layer(R.drawable.ic_satellites, R.string.option_satellites, { it.satellites }) { it.copy(satellites = !it.satellites) },
        Layer(R.drawable.ic_milky_way, R.string.option_milky_way, { it.milkyWay }) { it.copy(milkyWay = !it.milkyWay) },
        Layer(R.drawable.ic_atmosphere, R.string.option_atmosphere, { it.atmosphere }) { it.copy(atmosphere = !it.atmosphere) },
        Layer(R.drawable.ic_ground, R.string.option_ground, { it.ground }) { it.copy(ground = !it.ground) },
    )

@Composable
fun LayersPopover(
    options: SkyOptions,
    onOptions: ((SkyOptions) -> SkyOptions) -> Unit,
    modifier: Modifier = Modifier,
    shown: () -> Float = { 1f },
) {
    val title = stringResource(R.string.layers)
    Column(
        modifier
            .glass(GlassKind.PANEL, corner = 28.dp, edge = 18.dp, alpha = shown)
            .pointerInput(Unit) {}
            .semantics { paneTitle = title }
            .padding(horizontal = 6.dp, vertical = 8.dp),
    ) {
        IconOptions(LAYERS, LAYERS_PER_ROW) { layer ->
            val on = layer.on(options)
            IconOption(layer.icon, layer.name, on, Modifier.toggleable(on, role = Role.Switch) { onOptions(layer.flip) })
        }
    }
}

@Composable
fun <T> IconOptions(
    options: List<T>,
    perRow: Int,
    option: @Composable RowScope.(T) -> Unit,
) {
    for (row in options.chunked(if (LocalDensity.current.fontScale > LARGE_TEXT) 2 else perRow)) {
        Row { for (shown in row) option(shown) }
    }
}

@Composable
fun RowScope.IconOption(
    @DrawableRes icon: Int,
    @StringRes name: Int,
    on: Boolean,
    action: Modifier,
) {
    val strength by animateFloatAsState(if (on) 1f else 0f)
    Column(
        Modifier
            .weight(1f)
            .then(action)
            .heightIn(min = 68.dp)
            .padding(vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(5.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        BarIcon(icon, null, Modifier.size(26.dp).lit(on, DIM))
        Text(
            stringResource(name),
            color = lerp(MaterialTheme.colorScheme.onSurfaceVariant, MaterialTheme.colorScheme.onSurface, strength),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            style = MaterialTheme.typography.labelMedium,
        )
    }
}

private const val PREVIEW_MS = 1_797_885_000_000L

@Composable
private fun BarsPreview(night: Boolean = false) {
    SyzygyTheme(night) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            SkyTopBar("Mountain View", TimeState(PREVIEW_MS, 1.0, live = false, atLimit = false), night, { 1f }, {}, {}, {}, {})
            LayersPopover(SkyOptions(atmosphere = false, night = night), {})
            SkyBottomBar(pointing = false, { 1f }, {}, {}, {})
        }
    }
}

@Preview(widthDp = 360)
@Preview(widthDp = 360, fontScale = 2f)
@Preview(widthDp = 360, locale = "ar")
@Composable
private fun SkyBarsPreview() {
    BarsPreview()
}

@Preview(widthDp = 360)
@Composable
private fun SkyBarsNightPreview() {
    BarsPreview(night = true)
}
