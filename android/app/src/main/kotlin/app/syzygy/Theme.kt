package app.syzygy

import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.size
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import java.time.ZoneId

private val black = Color.Black
private val red = Color.Red
private val dark = Color(0xFF2A0000)

private val ink = Color(0xFF111111)
private val quiet = Color.White.copy(alpha = 0.74f)
private val fill = Color.White.copy(alpha = 0.13f)
private val solid = Color(0xFF161514)

private val dayColors =
    darkColorScheme(
        primary = Color.White,
        onPrimary = ink,
        secondaryContainer = fill,
        onSecondaryContainer = Color.White,
        background = black,
        onBackground = Color.White,
        surface = black,
        onSurface = Color.White,
        onSurfaceVariant = quiet,
        outline = quiet,
        outlineVariant = Color.White.copy(alpha = 0.12f),
        surfaceContainer = solid,
        surfaceContainerHigh = solid,
        surfaceContainerHighest = Color(0xFF2B2A29),
    )

val nightColors =
    darkColorScheme(
        primary = red,
        onPrimary = black,
        primaryContainer = dark,
        onPrimaryContainer = red,
        inversePrimary = dark,
        secondary = red,
        onSecondary = black,
        secondaryContainer = dark,
        onSecondaryContainer = red,
        tertiary = red,
        onTertiary = black,
        tertiaryContainer = dark,
        onTertiaryContainer = red,
        background = black,
        onBackground = red,
        surface = black,
        onSurface = red,
        surfaceVariant = dark,
        onSurfaceVariant = red,
        surfaceTint = red,
        inverseSurface = red,
        inverseOnSurface = black,
        error = red,
        onError = black,
        errorContainer = dark,
        onErrorContainer = red,
        outline = Color(0xFFC00000),
        outlineVariant = Color(0xFF550000),
        scrim = black,
        surfaceBright = dark,
        surfaceDim = black,
        surfaceContainer = Color(0xFF160000),
        surfaceContainerHigh = Color(0xFF200000),
        surfaceContainerHighest = dark,
        surfaceContainerLow = Color(0xFF0E0000),
        surfaceContainerLowest = black,
        primaryFixed = dark,
        primaryFixedDim = dark,
        onPrimaryFixed = red,
        onPrimaryFixedVariant = red,
        secondaryFixed = dark,
        secondaryFixedDim = dark,
        onSecondaryFixed = red,
        onSecondaryFixedVariant = red,
        tertiaryFixed = dark,
        tertiaryFixedDim = dark,
        onTertiaryFixed = red,
        onTertiaryFixedVariant = red,
    )

@Composable
fun SyzygyTheme(
    night: Boolean = false,
    glass: GlassState? = null,
    zone: ZoneId = ZoneId.systemDefault(),
    content: @Composable () -> Unit,
) {
    CompositionLocalProvider(LocalGlass provides glass, LocalPlaceZone provides zone) {
        MaterialTheme(colorScheme = if (night) nightColors else dayColors, content = content)
    }
}

@Composable
fun DimSystemBars(dim: Boolean) {
    val view = LocalView.current
    val window = (view.parent as? DialogWindowProvider)?.window ?: LocalActivity.current?.window ?: return
    LaunchedEffect(window, dim, LocalConfiguration.current) {
        val bars = WindowCompat.getInsetsController(window, view)
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        bars.isAppearanceLightNavigationBars = dim
        if (dim) bars.hide(WindowInsetsCompat.Type.statusBars()) else bars.show(WindowInsetsCompat.Type.statusBars())
    }
}

@Composable
fun ChoiceChip(
    selected: Boolean,
    onClick: () -> Unit,
    text: String,
    modifier: Modifier = Modifier,
) {
    FilterChip(
        selected = selected,
        onClick = onClick,
        label = { Text(text) },
        modifier = modifier,
        leadingIcon =
            if (selected) {
                { Icon(painterResource(R.drawable.ic_check), null, Modifier.size(FilterChipDefaults.IconSize)) }
            } else {
                null
            },
    )
}
