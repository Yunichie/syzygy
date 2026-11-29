package app.syzygy

import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import app.syzygy.engine.GraphicsBackend

/**
 * Shows the sky full screen.
 *
 * The intent extra `backend` (`vulkan` or `gles`) forces a graphics API, for measuring both on
 * one device; anything else picks automatically. Whether the sky failed lives here rather than
 * in a ViewModel while the screen holds only this one flag.
 */
class MainActivity : ComponentActivity() {
    private var skyFailed by mutableStateOf(false)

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
        setContent {
            SkyScreen(
                failed = skyFailed,
                backend = backend,
                onFirstFrame = { reportFullyDrawn() },
                onError = { skyFailed = true },
            )
        }
    }
}

/** The whole screen is sky; if the sky can't be drawn, a message says so instead. */
@Composable
fun SkyScreen(
    failed: Boolean,
    backend: GraphicsBackend,
    onFirstFrame: () -> Unit,
    onError: () -> Unit,
    modifier: Modifier = Modifier,
) {
    MaterialTheme(colorScheme = darkColorScheme()) {
        Surface(modifier = modifier.fillMaxSize()) {
            if (failed) {
                SkyUnavailable()
            } else {
                AndroidView(
                    factory = { context -> SkySurfaceView(context, backend, onFirstFrame, onError) },
                    modifier = Modifier.fillMaxSize(),
                )
            }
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

@Preview
@Composable
private fun SkyUnavailablePreview() {
    SkyScreen(failed = true, backend = GraphicsBackend.AUTO, onFirstFrame = {}, onError = {})
}

@Preview(fontScale = 2f)
@Composable
private fun SkyUnavailableLargeFontPreview() {
    SkyScreen(failed = true, backend = GraphicsBackend.AUTO, onFirstFrame = {}, onError = {})
}

@Preview(locale = "ar")
@Composable
private fun SkyUnavailableRightToLeftPreview() {
    SkyScreen(failed = true, backend = GraphicsBackend.AUTO, onFirstFrame = {}, onError = {})
}
