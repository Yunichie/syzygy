package app.syzygy

import android.graphics.SurfaceTexture
import android.view.Surface
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Command
import app.syzygy.engine.FrameOutcome
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.Place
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
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.VULKAN, corePack(), OPEN_MS, null, "Etc/UTC").use { view ->
            view.frameAt(0uL)
            assertEquals(GraphicsBackend.VULKAN, view.gpuInfo().backend)
        }
    }

    @Test
    fun drawsOnGles() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.GLES, corePack(), OPEN_MS, null, "Etc/UTC").use { view ->
            view.frameAt(0uL)
            assertEquals(GraphicsBackend.GLES, view.gpuInfo().backend)
        }
    }

    @Test
    fun autoSettlesOnARealBackend() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), OPEN_MS, null, "Etc/UTC").use { view ->
            assertNotEquals(GraphicsBackend.AUTO, view.gpuInfo().backend)
        }
    }

    @Test
    fun zeroSizedWindowDrawsAfterResize() {
        SkyView(window(), 0u, 0u, 1f, GraphicsBackend.AUTO, corePack(), OPEN_MS, null, "Etc/UTC").use { view ->
            view.frameAt(0uL)
            view.resize(SIZE_PX, SIZE_PX)
            assertTrue(view.frameAt(FRAME_NS).drew)
        }
    }

    @Test
    fun idleViewWaitsForTheClock() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), OPEN_MS, null, "Etc/UTC").use { view ->
            val first = view.frameAt(0uL)
            assertTrue(first.drew)
            val tickNs = checkNotNull(first.nextFrameNs)
            assertTrue(tickNs in 100_000_000_000uL..160_000_000_000uL)
            for (frame in 1uL..100uL) {
                assertEquals(
                    FrameOutcome(drew = false, animating = false, nextFrameNs = tickNs),
                    view.frameAt(frame * FRAME_NS),
                )
            }
            assertTrue(view.frameAt(tickNs).drew)
        }
    }

    @Test
    fun dragRedrawsAndFlingAnimates() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), OPEN_MS, null, "Etc/UTC").use { view ->
            view.frameAt(0uL)
            view.send(Command.DragStart(10f, 10f))
            view.send(Command.DragTo(40f, 10f))
            view.send(Command.DragEnd(3000f, 0f))
            val outcome = view.frameAt(FRAME_NS)
            assertTrue(outcome.drew && outcome.animating && outcome.nextFrameNs != null)
        }
    }

    @Test
    fun frameRejectsTimeOutsideSupportedYears() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), OPEN_MS, null, "Etc/UTC").use { view ->
            assertThrows(SkyException.InvalidArgument::class.java) {
                view.frame(0uL, Long.MAX_VALUE)
            }
        }
    }

    @Test
    fun rejectsNanCommand() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), OPEN_MS, null, "Etc/UTC").use { view ->
            assertThrows(SkyException.InvalidArgument::class.java) {
                view.send(Command.Zoom(Float.NaN))
            }
        }
    }

    @Test
    fun setPlaceRedraws() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), OPEN_MS, null, "Etc/UTC").use { view ->
            view.frameAt(0uL)
            view.frameAt(FRAME_NS)
            view.send(Command.SetPlace(Place(-33.867, 151.217)))
            assertTrue(view.frameAt(2uL * FRAME_NS).drew)
        }
    }

    @Test
    fun rejectsPlaceOutOfRange() {
        SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), OPEN_MS, null, "Etc/UTC").use { view ->
            assertThrows(SkyException.InvalidArgument::class.java) {
                view.send(Command.SetPlace(Place(91.0, 0.0)))
            }
        }
        assertThrows(SkyException.InvalidArgument::class.java) {
            SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), OPEN_MS, Place(Double.NaN, 0.0), "Etc/UTC")
        }
    }

    @Test
    fun opensForAnyTimeZoneName() {
        for (timeZone in listOf("Australia/Sydney", "", "Not/A_Zone")) {
            SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), OPEN_MS, null, timeZone).use { view ->
                assertTrue(view.frameAt(0uL).drew)
            }
        }
    }

    @Test
    fun rejectsMissingWindow() {
        assertThrows(SkyException.InvalidArgument::class.java) {
            SkyView(0uL, SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), OPEN_MS, null, "Etc/UTC")
        }
    }

    @Test
    fun rejectsZeroDensity() {
        assertThrows(SkyException.InvalidArgument::class.java) {
            SkyView(window(), SIZE_PX, SIZE_PX, 0f, GraphicsBackend.AUTO, corePack(), OPEN_MS, null, "Etc/UTC")
        }
    }

    @Test
    fun rejectsCorruptPack() {
        assertThrows(SkyException.CorruptPack::class.java) {
            SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, "nope".toByteArray(), OPEN_MS, null, "Etc/UTC")
        }
    }

    @Test
    fun rejectsPackWithoutEphemeris() {
        val pack = corePack()
        pack[EPHEMERIS_KIND_OFFSET] = 98
        assertThrows(SkyException.CorruptPack::class.java) {
            SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, pack, OPEN_MS, null, "Etc/UTC")
        }
    }

    @Test
    fun rejectsPackWithoutTimeZones() {
        val pack = corePack()
        pack[TIME_ZONES_KIND_OFFSET] = 98
        assertThrows(SkyException.CorruptPack::class.java) {
            SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, pack, OPEN_MS, null, "Etc/UTC")
        }
    }

    @Test
    fun rejectsTimeOutsideSupportedYears() {
        assertThrows(SkyException.InvalidArgument::class.java) {
            SkyView(window(), SIZE_PX, SIZE_PX, 1f, GraphicsBackend.AUTO, corePack(), Long.MAX_VALUE, null, "Etc/UTC")
        }
    }

    @Test
    fun surfaceWithoutWindowGivesZero() {
        surface.release()
        assertEquals(0L, NativeWindows.fromSurface(surface))
    }

    private fun SkyView.frameAt(ns: ULong): FrameOutcome = frame(ns, OPEN_MS + (ns / 1_000_000uL).toLong())

    private companion object {
        const val SIZE_PX = 64u
        const val FRAME_NS = 16_700_000uL
        const val OPEN_MS = 1_796_760_000_000L
        const val EPHEMERIS_KIND_OFFSET = 104
        const val TIME_ZONES_KIND_OFFSET = 128
    }
}
