package app.syzygy

import android.graphics.SurfaceTexture
import android.view.Surface
import androidx.test.ext.junit.runners.AndroidJUnit4
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.SkyException
import app.syzygy.engine.SkyView
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertThrows
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class SkyViewTest {
    private val texture = SurfaceTexture(false).apply { setDefaultBufferSize(SIZE_PX.toInt(), SIZE_PX.toInt()) }
    private val surface = Surface(texture)

    @After
    fun releaseSurface() {
        surface.release()
        texture.release()
    }

    private fun window(): ULong = NativeWindows.fromSurface(surface).toULong()

    @Test
    fun drawsOnVulkan() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.VULKAN).use { view ->
            view.render()
            assertEquals(GraphicsBackend.VULKAN, view.gpuInfo().backend)
        }
    }

    @Test
    fun drawsOnGles() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.GLES).use { view ->
            view.render()
            assertEquals(GraphicsBackend.GLES, view.gpuInfo().backend)
        }
    }

    @Test
    fun autoSettlesOnARealBackend() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO).use { view ->
            assertNotEquals(GraphicsBackend.AUTO, view.gpuInfo().backend)
        }
    }

    @Test
    fun zeroSizedWindowDrawsNothingUntilResized() {
        SkyView(window(), 0u, 0u, 1f, GraphicsBackend.AUTO).use { view ->
            view.render()
            view.resize(SIZE_PX, SIZE_PX)
            view.render()
        }
    }

    @Test
    fun rejectsMissingWindow() {
        assertThrows(SkyException.InvalidArgument::class.java) {
            SkyView(0uL, SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO)
        }
    }

    @Test
    fun rejectsZeroDensity() {
        assertThrows(SkyException.InvalidArgument::class.java) {
            SkyView(window(), SIZE_PX, SIZE_PX, 0f, GraphicsBackend.AUTO)
        }
    }

    @Test
    fun surfaceWithoutWindowGivesZero() {
        surface.release()
        assertEquals(0L, NativeWindows.fromSurface(surface))
    }

    private companion object {
        const val SIZE_PX = 64u
    }
}
