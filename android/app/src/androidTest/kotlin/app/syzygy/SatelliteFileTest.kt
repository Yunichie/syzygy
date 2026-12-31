package app.syzygy

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.io.InputStream
import java.net.UnknownHostException

@RunWith(AndroidJUnit4::class)
class SatelliteFileTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val folder = File(instrumentation.targetContext.cacheDir, "satellites")
    private val golden =
        instrumentation.context.assets
            .open(GOLDEN_SATELLITES)
            .use { it.readBytes() }
    private var nowMs = 1_796_731_200_000L
    private val satellites = SatelliteFile(folder) { nowMs }

    @Before
    fun prepare() {
        folder.mkdirs()
    }

    @After
    fun clear() {
        openSatellites = offline
        folder.deleteRecursively()
    }

    private fun answer(bytes: ByteArray) {
        openSatellites = { bytes.inputStream() }
    }

    private fun downloadGolden() {
        answer(golden)
        assertTrue(satellites.isDue())
        assertTrue(satellites.download())
    }

    @Test
    fun aNewFileIsKeptForTwentyHours() {
        downloadGolden()
        assertArrayEquals(golden, satellites.file.readBytes())
        nowMs += 20 * HOUR_MS - MINUTE_MS
        assertFalse(satellites.isDue())
        nowMs += 2 * MINUTE_MS
        assertTrue(satellites.isDue())
    }

    @Test
    fun aFileFromTheFutureIsFetchedAgain() {
        downloadGolden()
        nowMs -= 48 * HOUR_MS
        assertTrue(satellites.isDue())
    }

    @Test
    fun aFailedDownloadKeepsTheOldFile() {
        downloadGolden()
        nowMs += 21 * HOUR_MS
        openSatellites = offline
        assertFalse(satellites.download())
        assertArrayEquals(golden, satellites.file.readBytes())
        nowMs += HOUR_MS - MINUTE_MS
        assertFalse(satellites.isDue())
        nowMs += 2 * MINUTE_MS
        assertTrue(satellites.isDue())
    }

    @Test
    fun aPhoneWithoutInternetNeedNotWait() {
        openSatellites = { throw UnknownHostException("github.com") }
        assertFalse(satellites.download())
        assertTrue(satellites.isDue())
    }

    @Test
    fun aLoginPageIsNotSwappedIn() {
        downloadGolden()
        answer("<html>Log in to the station's network</html>".encodeToByteArray())
        assertFalse(satellites.download())
        assertArrayEquals(golden, satellites.file.readBytes())
    }

    @Test
    fun aHalfWrittenFileIsNeverUsed() {
        answer(golden.copyOf(golden.size / 2))
        assertFalse(satellites.download())
        assertEquals(listOf("satellites-1.tried"), folder.list()?.toList())
    }

    @Test
    fun aHugeAnswerIsCutOff() {
        var read = 0L
        openSatellites = {
            object : InputStream() {
                override fun read(): Int = 0

                override fun read(
                    bytes: ByteArray,
                    offset: Int,
                    length: Int,
                ): Int = length.also { read += it }
            }
        }
        assertFalse(satellites.download())
        assertTrue("$read", read in 4_194_304..4_300_000)
        assertFalse(satellites.file.exists())
    }

    @Test
    fun aDamagedFileIsThrownAway() {
        assertNull(satellites.open())
        downloadGolden()
        checkNotNull(satellites.open()).close()
        satellites.file.writeBytes(golden.copyOf(golden.size / 2))
        assertNull(satellites.open())
        assertFalse(satellites.file.exists())
    }

    private companion object {
        const val GOLDEN_SATELLITES = "golden-satellites.syzp"
        const val MINUTE_MS = 60_000L
        const val HOUR_MS = 60 * MINUTE_MS
    }
}
