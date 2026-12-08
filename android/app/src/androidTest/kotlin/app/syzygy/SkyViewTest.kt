package app.syzygy

import android.graphics.SurfaceTexture
import android.view.Surface
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Command
import app.syzygy.engine.FrameOutcome
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.SkyException
import app.syzygy.engine.SkyView
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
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

    private fun corePack(): ByteArray =
        InstrumentationRegistry
            .getInstrumentation()
            .targetContext.assets
            .open("core.syzp")
            .use { it.readBytes() }

    @Test
    fun drawsOnVulkan() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.VULKAN, corePack(), System.currentTimeMillis()).use { view ->
            view.frame(0uL)
            assertEquals(GraphicsBackend.VULKAN, view.gpuInfo().backend)
        }
    }

    @Test
    fun drawsOnGles() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.GLES, corePack(), System.currentTimeMillis()).use { view ->
            view.frame(0uL)
            assertEquals(GraphicsBackend.GLES, view.gpuInfo().backend)
        }
    }

    @Test
    fun autoSettlesOnARealBackend() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), System.currentTimeMillis()).use { view ->
            assertNotEquals(GraphicsBackend.AUTO, view.gpuInfo().backend)
        }
    }

    @Test
    fun zeroSizedWindowDrawsAfterResize() {
        SkyView(window(), 0u, 0u, 1f, GraphicsBackend.AUTO, corePack(), System.currentTimeMillis()).use { view ->
            view.frame(0uL)
            view.resize(SIZE_PX, SIZE_PX)
            assertTrue(view.frame(FRAME_NS).drew)
        }
    }

    @Test
    fun idleViewDrawsOnlyOnce() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), System.currentTimeMillis()).use { view ->
            assertTrue(view.frame(0uL).drew)
            for (frame in 1uL..100uL) {
                assertEquals(FrameOutcome(drew = false, animating = false), view.frame(frame * FRAME_NS))
            }
        }
    }

    @Test
    fun dragRedrawsAndFlingAnimates() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), System.currentTimeMillis()).use { view ->
            view.frame(0uL)
            view.send(Command.DragStart(10f, 10f))
            view.send(Command.DragTo(40f, 10f))
            view.send(Command.DragEnd(3000f, 0f))
            assertEquals(FrameOutcome(drew = true, animating = true), view.frame(FRAME_NS))
        }
    }

    @Test
    fun rejectsNanCommand() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), System.currentTimeMillis()).use { view ->
            assertThrows(SkyException.InvalidArgument::class.java) {
                view.send(Command.Zoom(Float.NaN))
            }
        }
    }

    @Test
    fun rejectsMissingWindow() {
        assertThrows(SkyException.InvalidArgument::class.java) {
            SkyView(0uL, SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), System.currentTimeMillis())
        }
    }

    @Test
    fun rejectsZeroDensity() {
        assertThrows(SkyException.InvalidArgument::class.java) {
            SkyView(window(), SIZE_PX, SIZE_PX, 0f, GraphicsBackend.AUTO, corePack(), System.currentTimeMillis())
        }
    }

    @Test
    fun rejectsCorruptPack() {
        assertThrows(SkyException.CorruptPack::class.java) {
            SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, "nope".toByteArray(), System.currentTimeMillis())
        }
    }

    @Test
    fun rejectsTimeOutsideSupportedYears() {
        assertThrows(SkyException.InvalidArgument::class.java) {
            SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), Long.MAX_VALUE)
        }
    }

    @Test
    fun surfaceWithoutWindowGivesZero() {
        surface.release()
        assertEquals(0L, NativeWindows.fromSurface(surface))
    }

    private companion object {
        const val SIZE_PX = 64u
        const val FRAME_NS = 16_700_000uL
    }
}
