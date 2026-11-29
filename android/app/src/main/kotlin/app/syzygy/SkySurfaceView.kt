package app.syzygy

import android.content.Context
import android.util.Log
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.SkyView
import app.syzygy.engine.engineVersion
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/** The one hand-written JNI entry point into the engine: UniFFI can't pass a [Surface]. */
object NativeWindows {
    init {
        System.loadLibrary("syzygy")
    }

    /**
     * The address of the `ANativeWindow` behind [surface], holding one reference that
     * [SkyView] takes over, or 0 if the surface has no window.
     */
    @JvmStatic
    external fun fromSurface(surface: Surface): Long
}

/**
 * Hosts the sky in a [SurfaceView] and owns its [SkyView].
 *
 * Every engine call blocks, so all of them run on one background thread owned by this view, in
 * the order the surface callbacks arrive. [surfaceDestroyed] waits for that thread, because
 * Android frees the surface as soon as the callback returns.
 */
class SkySurfaceView(
    context: Context,
    private val backend: GraphicsBackend,
    private val onFirstFrame: () -> Unit,
    private val onError: () -> Unit,
) : SurfaceView(context),
    SurfaceHolder.Callback {
    private val engineThread: ExecutorService = Executors.newSingleThreadExecutor()
    private var view: SkyView? = null
    private var drewFirstFrame = false

    init {
        holder.addCallback(this)
    }

    override fun surfaceCreated(holder: SurfaceHolder) = Unit

    override fun surfaceChanged(
        holder: SurfaceHolder,
        format: Int,
        width: Int,
        height: Int,
    ) {
        val density = resources.displayMetrics.density
        engineThread.execute {
            try {
                val opening = view == null
                val current = view ?: open(holder.surface, width, height, density)
                current.resize(width.toUInt(), height.toUInt())
                current.render()
                if (BuildConfig.DEBUG && opening) FirstFrames.record()
                if (!drewFirstFrame) {
                    drewFirstFrame = true
                    post(onFirstFrame)
                }
            } catch (error: Exception) {
                Log.e(TAG, "Sky unavailable", error)
                post(onError)
            }
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        engineThread
            .submit {
                try {
                    view?.close()
                } catch (error: Exception) {
                    Log.e(TAG, "Couldn't release the sky", error)
                }
                view = null
            }.get()
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        engineThread.shutdown()
    }

    private fun open(
        surface: Surface,
        width: Int,
        height: Int,
        density: Float,
    ): SkyView {
        val window = NativeWindows.fromSurface(surface).toULong()
        val opened = SkyView(window, width.toUInt(), height.toUInt(), density, backend)
        Log.i(TAG, "Engine ${engineVersion()} on ${opened.gpuInfo()}")
        view = opened
        return opened
    }

    private companion object {
        const val TAG = "Syzygy"
    }
}
