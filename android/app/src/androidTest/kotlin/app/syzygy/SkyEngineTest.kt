package app.syzygy

import android.graphics.Bitmap
import android.graphics.ImageFormat
import android.media.ImageReader
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.BodyKind
import app.syzygy.engine.Cities
import app.syzygy.engine.Command
import app.syzygy.engine.DeepSkyKind
import app.syzygy.engine.Designation
import app.syzygy.engine.Details
import app.syzygy.engine.Distance
import app.syzygy.engine.FaintPack
import app.syzygy.engine.FrameOutcome
import app.syzygy.engine.GalaxyPack
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.Hit
import app.syzygy.engine.LabelText
import app.syzygy.engine.MoonPhase
import app.syzygy.engine.PackFile
import app.syzygy.engine.Place
import app.syzygy.engine.SatellitePack
import app.syzygy.engine.SkyEngine
import app.syzygy.engine.SkyEvent
import app.syzygy.engine.SkyException
import app.syzygy.engine.SkyLayer
import app.syzygy.engine.SkyObject
import app.syzygy.engine.SmallerMaps
import app.syzygy.engine.TimeJump
import app.syzygy.engine.giveBackMemory
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import kotlin.math.cos

@RunWith(AndroidJUnit4::class)
class SkyEngineTest {
    private val reader = emptiedReader()
    private val files = mutableListOf<ParcelFileDescriptor>()

    @After
    fun releaseSurface() {
        reader.close()
        files.forEach { it.close() }
    }

    private fun window(): ULong = NativeWindows.fromSurface(reader.surface).toULong()

    private fun emptiedReader(): ImageReader =
        ImageReader.newInstance(SIZE_PX.toInt(), SIZE_PX.toInt(), ImageFormat.PRIVATE, 2).apply {
            setOnImageAvailableListener({ it.acquireLatestImage()?.close() }, Handler(Looper.getMainLooper()))
        }

    private fun withNewWindow(block: (ULong) -> Unit) {
        emptiedReader().use { block(NativeWindows.fromSurface(it.surface).toULong()) }
    }

    private val assets get() = InstrumentationRegistry.getInstrumentation().targetContext.assets

    private fun corePack(): PackFile = packFile("core.syzp")

    private fun deepSkyPack(): PackFile = packFile("deep-sky.syzp")

    private fun packFile(name: String): PackFile {
        val asset = assets.openFd(name)
        files += asset.parcelFileDescriptor
        return asset.packFile()
    }

    private fun packFile(bytes: ByteArray): PackFile {
        val file = File.createTempFile("pack", null, InstrumentationRegistry.getInstrumentation().targetContext.cacheDir)
        file.writeBytes(bytes)
        val descriptor = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
        files += descriptor
        file.delete()
        return PackFile(descriptor.fd, 0uL, bytes.size.toULong())
    }

    private fun corePackWithoutSection(kindOffset: Int): PackFile = packFile(pack("core.syzp").also { it[kindOffset] = 98 })

    private fun pack(name: String): ByteArray = assets.open(name).use { it.readBytes() }

    @Test
    fun citiesAreFoundQuickly() {
        Cities.open(pack("cities.syzp")).use { cities ->
            val found = { text: String -> cities.search(text).map { "${it.name} ${it.countryCode}" } }
            assertEquals("Köln DE", found("cologne").first())
            assertEquals("Mumbai IN", found("bombay").first())
            assertEquals(listOf("Paris FR", "Paris US"), found("paris").take(2))
            assertEquals(listOf("Paris US"), found("paris, texas"))
            assertEquals("America/Nome", cities.timeZone(Place(64.51, -165.42)))
            val zones = ZoneId.getAvailableZoneIds()
            val timesMs =
                ('a'..'z').map { letter ->
                    (1..5).minOf {
                        val startNs = System.nanoTime()
                        val hits = cities.search(letter.toString())
                        val elapsedMs = (System.nanoTime() - startNs) / 1_000_000
                        assertEquals(20, hits.size)
                        assertTrue("$letter", hits.all { it.timeZone in zones })
                        elapsedMs
                    }
                }
            assertTrue("$timesMs ms", timesMs.sorted()[timesMs.size / 2] < 20)
        }
    }

    @Test
    fun satellitesJoinTheSky() {
        val golden =
            InstrumentationRegistry
                .getInstrumentation()
                .context.assets
                .open("golden-satellites.syzp")
                .use { it.readBytes() }
        val open = { bytes: ByteArray -> packFile(bytes).let { SatellitePack.open(it.fd, it.offset, it.length) } }
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            assertTrue(engine.sources().none { "Test satellites" in it.title })
            open(golden).use(engine::addSatellites)
            assertTrue("${engine.sources()}", engine.sources().any { "Test satellites" in it.title })
        }
        assertThrows(SkyException::class.java) { open(golden.copyOf(golden.size / 2)) }
    }

    @Test
    fun drawsOnVulkan() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            val gpu = engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.VULKAN)
            assertTrue(engine.frameAt(0uL).drew)
            engine.send(Command.Zoom(90f))
            assertTrue("a close view", engine.frameAt(FRAME_NS).drew)
            assertEquals(GraphicsBackend.VULKAN, gpu.backend)
        }
    }

    @Test
    fun drawsOnGles() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            val gpu = engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.GLES)
            assertTrue(engine.frameAt(0uL).drew)
            engine.send(Command.Zoom(90f))
            assertTrue("a close view", engine.frameAt(FRAME_NS).drew)
            assertEquals(GraphicsBackend.GLES, gpu.backend)
        }
    }

    private fun <P> bigPack(
        name: String,
        open: (Int, ULong, ULong) -> P,
        skipped: ULong = 0uL,
    ): P =
        assets.openFd(name).use {
            open(it.parcelFileDescriptor.fd, it.startOffset.toULong() + skipped, it.length.toULong() - skipped)
        }

    @Test
    fun faintStarsAndGalaxiesDrawCloseUpAndAfterReattach() {
        for (backend in listOf(GraphicsBackend.VULKAN, GraphicsBackend.GLES)) {
            SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
                engine.attach(window(), SIZE_PX, SIZE_PX, backend)
                engine.frameAt(0uL)
                bigPack("faint-stars.syzp", FaintPack::open).use { engine.addFaintStars(it) }
                bigPack("galaxies.syzp", GalaxyPack::open).use { engine.addGalaxies(it) }
                assertTrue("no fade", engine.frameAt(FRAME_NS).animating)
                engine.send(Command.Zoom(200f))
                assertTrue(engine.frameAt(60uL * FRAME_NS).drew)
                engine.detach()
                withNewWindow {
                    engine.attach(it, SIZE_PX, SIZE_PX, backend)
                    assertTrue(engine.frameAt(61uL * FRAME_NS).drew)
                    engine.detach()
                }
            }
        }
    }

    @Test
    fun rejectsBrokenBigPacks() {
        assertThrows(SkyException.CorruptPack::class.java) { bigPack("faint-stars.syzp", FaintPack::open, skipped = 4uL) }
        assertThrows(SkyException.CorruptPack::class.java) { bigPack("galaxies.syzp", GalaxyPack::open, skipped = 4uL) }
    }

    @Test
    fun autoSettlesOnARealBackend() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            assertNotEquals(GraphicsBackend.AUTO, engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO).backend)
        }
    }

    @Test
    fun zeroSizedWindowDrawsAfterResize() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), 0u, 0u, GraphicsBackend.AUTO)
            engine.frameAt(0uL)
            engine.resize(SIZE_PX, SIZE_PX)
            assertTrue(engine.frameAt(FRAME_NS).drew)
        }
    }

    @Test
    fun idleViewWaitsForTheClock() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            val first = engine.frameAt(0uL)
            assertTrue(first.drew)
            val tickNs = checkNotNull(first.nextFrameNs)
            assertTrue(tickNs in 100_000_000_000uL..160_000_000_000uL)
            for (frame in 1uL..100uL) {
                assertEquals(
                    FrameOutcome(
                        drew = false,
                        animating = false,
                        nextFrameNs = tickNs,
                        labelRequests = emptyList(),
                        mapRequests = emptyList(),
                    ),
                    engine.frameAt(frame * FRAME_NS),
                )
            }
            assertTrue(engine.frameAt(tickNs).drew)
        }
    }

    @Test
    fun unseenPlanetsArePreparedInOneFrame() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            engine.frameAt(0uL)
            engine.prepareUnseen()
            assertTrue(engine.frameAt(FRAME_NS).drew)
            assertFalse(engine.frameAt(2uL * FRAME_NS).drew)
        }
    }

    @Test
    fun dragRedrawsAndFlingAnimates() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            engine.frameAt(0uL)
            engine.send(Command.DragStart(10f, 10f))
            engine.send(Command.DragTo(40f, 10f))
            engine.send(Command.DragEnd(3000f, 0f))
            val outcome = engine.frameAt(FRAME_NS)
            assertTrue(outcome.drew && outcome.animating && outcome.nextFrameNs != null)
        }
    }

    @Test
    fun frameRejectsTimeOutsideSupportedYears() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            assertThrows(SkyException.InvalidArgument::class.java) {
                engine.frame(0uL, Long.MAX_VALUE)
            }
        }
    }

    @Test
    fun rejectsNanCommand() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            assertThrows(SkyException.InvalidArgument::class.java) {
                engine.send(Command.Zoom(Float.NaN))
            }
            assertThrows(SkyException.InvalidArgument::class.java) {
                engine.send(Command.Point(Float.NaN, 0f, 0f, 1f, 0u, 0f))
            }
        }
    }

    @Test
    fun pointingMovesTheRealSkyThenRests() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            engine.frameAt(0uL)
            val uprightFacingEast = Command.Point(0.5f, -0.5f, -0.5f, 0.5f, 0u, 0f)
            engine.send(uprightFacingEast)
            var nowNs = FRAME_NS
            var outcome = engine.frameAt(nowNs)
            assertTrue(outcome.drew && outcome.animating)
            while (outcome.animating && nowNs < 1_000_000_000uL) {
                nowNs += FRAME_NS
                outcome = engine.frameAt(nowNs)
            }
            assertFalse(outcome.animating)
            engine.send(uprightFacingEast)
            assertFalse(engine.frameAt(nowNs + 1uL).drew)
        }
    }

    @Test
    fun setPlaceRedraws() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            engine.frameAt(0uL)
            engine.frameAt(FRAME_NS)
            engine.send(Command.SetPlace(Place(-33.867, 151.217)))
            assertTrue(engine.frameAt(2uL * FRAME_NS).drew)
        }
    }

    @Test
    fun rejectsPlaceOutOfRange() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            assertThrows(SkyException.InvalidArgument::class.java) {
                engine.send(Command.SetPlace(Place(91.0, 0.0)))
            }
        }
        assertThrows(SkyException.InvalidArgument::class.java) {
            SkyEngine(corePack(), deepSkyPack(), OPEN_MS, Place(Double.NaN, 0.0), "Etc/UTC", 1f)
        }
    }

    @Test
    fun opensForAnyTimeZoneName() {
        for (timeZone in listOf("Australia/Sydney", "", "Not/A_Zone")) {
            SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, timeZone, 1f).use { engine ->
                engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
                assertTrue(engine.frameAt(0uL).drew)
            }
        }
    }

    @Test
    fun rejectsMissingWindow() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            assertThrows(SkyException.InvalidArgument::class.java) {
                engine.attach(0uL, SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            }
        }
    }

    @Test
    fun rejectsZeroDensity() {
        assertThrows(SkyException.InvalidArgument::class.java) {
            SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 0f)
        }
    }

    @Test
    fun rejectsCorruptPacks() {
        assertThrows(SkyException.CorruptPack::class.java) {
            SkyEngine(packFile("nope".toByteArray()), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f)
        }
        assertThrows(SkyException.CorruptPack::class.java) {
            SkyEngine(corePack(), packFile("nope".toByteArray()), OPEN_MS, null, "Etc/UTC", 1f)
        }
    }

    @Test
    fun rejectsPackWithoutEphemeris() {
        assertThrows(SkyException.CorruptPack::class.java) {
            SkyEngine(corePackWithoutSection(EPHEMERIS_KIND_OFFSET), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f)
        }
    }

    @Test
    fun rejectsPackWithoutTimeZones() {
        assertThrows(SkyException.CorruptPack::class.java) {
            SkyEngine(corePackWithoutSection(TIME_ZONES_KIND_OFFSET), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f)
        }
    }

    @Test
    fun rejectsPackWithoutDesignations() {
        assertThrows(SkyException.CorruptPack::class.java) {
            SkyEngine(corePackWithoutSection(DESIGNATIONS_KIND_OFFSET), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f)
        }
    }

    @Test
    fun rejectsTimeOutsideSupportedYears() {
        assertThrows(SkyException.InvalidArgument::class.java) {
            SkyEngine(corePack(), deepSkyPack(), Long.MAX_VALUE, null, "Etc/UTC", 1f)
        }
    }

    @Test
    fun surfaceWithoutWindowGivesZero() {
        val surface = reader.surface
        surface.release()
        assertEquals(0L, NativeWindows.fromSurface(surface))
    }

    @Test
    fun reattachesToANewSurface() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            assertTrue(engine.frameAt(0uL).drew)
            engine.detach()
            withNewWindow { window ->
                engine.attach(window, SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
                assertTrue(engine.frameAt(FRAME_NS).drew)
                engine.detach()
            }
        }
    }

    @Test
    fun flingSurvivesReattach() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            engine.frameAt(0uL)
            engine.send(Command.DragStart(10f, 10f))
            engine.send(Command.DragTo(40f, 10f))
            engine.send(Command.DragEnd(3000f, 0f))
            engine.detach()
            withNewWindow { window ->
                engine.attach(window, SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
                assertTrue(engine.frameAt(FRAME_NS).animating)
                engine.detach()
            }
        }
    }

    @Test
    fun searchFindsOnTheRealPack() {
        val bodies = BodyKind.entries.map { it.name }
        val wanted =
            mapOf(
                "Bootes" to "Boötes",
                "Orion" to "Orion",
                "hip32349" to "Sirius",
                "HIP 32349" to "Sirius",
                "Betelguese" to "Betelgeuse",
                "Cassiopea" to "Cassiopeia",
                "moon" to "MOON",
                "scorpio" to "Scorpius",
                "north star" to "Polaris",
                "pole star" to "Polaris",
                "dog star" to "Sirius",
                "alpha centauri" to "Rigil Kentaurus",
                "southern cross" to "Crux",
                "northern cross" to "Cygnus",
                "big dipper" to "Ursa Major",
                "plough" to "Ursa Major",
                "plow" to "Ursa Major",
                "great bear" to "Ursa Major",
                "little dipper" to "Ursa Minor",
                "little bear" to "Ursa Minor",
                "teapot" to "Sagittarius",
                "the sun" to "SUN",
                "HD 39801" to "Betelgeuse",
                "HR 2061" to "Betelgeuse",
                "SAO 113271" to "Betelgeuse",
                "58 Ori" to "Betelgeuse",
                "alpha Ori" to "Betelgeuse",
            )
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            val resources = InstrumentationRegistry.getInstrumentation().targetContext.resources
            val found =
                wanted.mapValues { (text, _) ->
                    when (val first = engine.search(text, bodies).first().`object`) {
                        is SkyObject.Body -> first.body.name
                        else -> objectTitle(resources, first)
                    }
                }
            assertEquals(wanted, found)
            for (text in listOf("beta orionis", "β Orionis", "eta carinae", "alpha lyrae", "β Cygni")) {
                assertEquals(text, emptyList<Hit>(), engine.search(text, bodies))
            }
        }
    }

    @Test
    fun realMessierObjectsAreFound() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            val bodies = BodyKind.entries.map { it.name }
            for (number in 1..110) {
                val first = engine.search("m$number", bodies).firstOrNull()?.`object`
                assertTrue("M $number: $first", first is SkyObject.DeepSky && "M $number" in first.designations)
            }
        }
    }

    @Test
    fun whatsUpOnTheRealPack() {
        val wanted =
            mapOf(
                "MOON" to (115.844 to 50.144),
                "JUPITER" to (119.281 to 47.845),
                "Sirius" to (151.831 to 17.560),
                "Vega" to (340.061 to 3.267),
                "Capella" to (141.123 to 83.222),
                "Rigel" to (173.795 to 30.196),
                "Procyon" to (128.501 to 32.297),
                "Betelgeuse" to (158.184 to 44.104),
                "Aldebaran" to (186.978 to 54.938),
                "SATURN" to (256.800 to 6.020),
                "Pollux" to (109.299 to 50.176),
                "Deneb" to (321.552 to 18.635),
                "Regulus" to (91.166 to 16.183),
                "Adhara" to (152.799 to 5.068),
            )
        SkyEngine(corePack(), deepSkyPack(), GREENWICH_2026_01_03_22H_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.send(Command.SetPlace(Place(51.4769, -0.0005)))
            val resources = InstrumentationRegistry.getInstrumentation().targetContext.resources
            val seen =
                engine.whatsUp().associateBy {
                    when (val sky = it.`object`) {
                        is SkyObject.Body -> sky.body.name
                        else -> objectTitle(resources, sky)
                    }
                }
            assertEquals(wanted.keys, seen.keys)
            for ((name, direction) in wanted) {
                val found = checkNotNull(seen[name])
                assertEquals(name, direction.second, found.altitudeDeg, 0.1)
                assertEquals(name, direction.first, found.azimuthDeg, 0.1 / cos(Math.toRadians(found.altitudeDeg)))
            }
        }
    }

    @Test
    fun centreAnimatesThenSettles() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, SIRIUS_DUE_SOUTH_AT_30_DEG, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            engine.frameAt(0uL)
            engine.send(Command.Select(SIZE_PX.toFloat() / 2, SIZE_PX.toFloat() / 2))
            engine.send(Command.Centre(true))
            assertTrue(engine.frameAt(FRAME_NS).animating)
            assertFalse(engine.frameAt(FRAME_NS + 1_000_000_000uL).animating)
            engine.send(Command.Centre(true))
            assertTrue(engine.frameAt(FRAME_NS + 1_100_000_000uL).animating)
            engine.send(Command.Centre(false))
            assertFalse(engine.frameAt(FRAME_NS + 1_200_000_000uL).animating)
        }
    }

    @Test
    fun lookCloserOnTheRealPack() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, GREENWICH, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            engine.send(Command.SelectObject(4u))
            for ((step, command) in listOf(Command.LookCloser(false), Command.LookWide(false)).withIndex()) {
                engine.send(command)
                engine.frameAt(FRAME_NS * step.toUInt())
                assertEquals(step == 0, engine.selected()?.close)
            }
        }
    }

    private fun SkyEngine.closeUpOf(
        id: UInt,
        nowNs: ULong,
    ): List<UInt> {
        send(Command.SelectObject(id))
        send(Command.LookCloser(false))
        return frameAt(nowNs).mapRequests
    }

    @Test
    fun mapsLoadOnTheRealPack() {
        for (backend in listOf(GraphicsBackend.VULKAN, GraphicsBackend.GLES)) {
            SkyEngine(corePack(), deepSkyPack(), MOONLIT_EVENING_MS, GREENWICH, "Etc/UTC", 1f).use { engine ->
                engine.attach(window(), SIZE_PX, SIZE_PX, backend)
                engine.send(Command.SetLayer(SkyLayer.ATMOSPHERE, false, animated = false))
                var nowNs = 0uL
                for ((id, maps) in listOf(8u to listOf(8u), 5u to listOf(5u, 9u))) {
                    assertEquals(maps, engine.closeUpOf(id, nowNs))
                    for (map in maps) {
                        engine.addMap(map, checkNotNull(decodeMap(checkNotNull(engine.mapImage(map)))))
                    }
                    nowNs += FRAME_NS
                    val next = engine.frameAt(nowNs)
                    assertTrue(next.drew && next.mapRequests.isEmpty())
                    nowNs += FRAME_NS
                }
            }
        }
    }

    @Test
    fun everyMapInTheRealPackDecodes() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            val sizes =
                (0u..10u).associateWith { id ->
                    engine.mapImage(id)?.let(::decodeMap)?.let { it.width to it.height }
                }
            val planets = (1u..7u).associateWith { 1024 to 512 }
            assertEquals(planets + mapOf(0u to null, 8u to (2048 to 1024), 9u to (1024 to 8), 10u to (1024 to 512)), sizes)
        }
    }

    @Test
    fun theMilkyWayLoadsAtNight() {
        for (backend in listOf(GraphicsBackend.VULKAN, GraphicsBackend.GLES)) {
            SkyEngine(corePack(), deepSkyPack(), MOONLIT_EVENING_MS, GREENWICH, "Etc/UTC", 1f).use { engine ->
                engine.attach(window(), SIZE_PX, SIZE_PX, backend)
                assertEquals(listOf(10u), engine.frameAt(0uL).mapRequests)
                engine.addMap(10u, checkNotNull(decodeMap(checkNotNull(engine.mapImage(10u)))))
                val next = engine.frameAt(FRAME_NS)
                assertTrue(next.drew && next.mapRequests.isEmpty())
                engine.send(Command.SetLayer(SkyLayer.MILKY_WAY, false, animated = false))
                assertTrue(engine.frameAt(2uL * FRAME_NS).drew)
            }
        }
    }

    @Test
    fun theSkyDrawsOnAfterGivingMemoryBack() {
        for (backend in listOf(GraphicsBackend.VULKAN, GraphicsBackend.GLES)) {
            SkyEngine(corePack(), deepSkyPack(), OPEN_MS, SIRIUS_DUE_SOUTH_AT_30_DEG, "Etc/UTC", 1f).use { engine ->
                engine.attach(window(), SIZE_PX, SIZE_PX, backend)
                assertTrue(engine.frameAt(0uL).drew)
                engine.giveBackPacks()
                shell("cmd activity compact full app.syzygy")
                giveBackMemory()
                assertTrue(engine.search("Sirius", List(9) { "" }).isNotEmpty())
                engine.send(Command.Zoom(1.1f))
                assertTrue(engine.frameAt(FRAME_NS).drew)
            }
        }
    }

    @Test
    fun aBrokenMapLeavesThePlainDisc() {
        SkyEngine(corePack(), deepSkyPack(), MOONLIT_EVENING_MS, GREENWICH, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            engine.send(Command.SetLayer(SkyLayer.ATMOSPHERE, false, animated = false))
            assertEquals(listOf(8u), engine.closeUpOf(8u, 0uL))
            engine.mapImage(8u)
            assertThrows(SkyException.InvalidArgument::class.java) { SmallerMaps(2u, 2u, 0uL) }
            smallerMaps(Bitmap.createBitmap(2, 2, Bitmap.Config.ARGB_8888)).use { smaller ->
                assertThrows(SkyException.InvalidArgument::class.java) { engine.addMap(8u, 0uL, smaller) }
            }
            engine.send(Command.Zoom(1.1f))
            val next = engine.frameAt(FRAME_NS)
            assertTrue(next.drew && next.mapRequests.isEmpty())
        }
    }

    @Test
    fun selectionSurvivesReattach() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, SIRIUS_DUE_SOUTH_AT_30_DEG, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            engine.frameAt(0uL)
            engine.send(Command.Zoom(8f))
            engine.send(Command.Select(SIZE_PX.toFloat() / 2, SIZE_PX.toFloat() / 2))
            engine.frameAt(FRAME_NS)
            val selected = engine.selected()
            assertEquals(SkyObject.Star("Sirius", Designation.Hipparcos(32349u)), selected?.`object`)
            engine.detach()
            withNewWindow { window ->
                engine.attach(window, SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
                engine.frameAt(FRAME_NS)
                assertEquals(selected, engine.selected())
                engine.detach()
            }
        }
    }

    @Test
    fun timeSurvivesReattach() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            engine.frameAt(0uL)
            engine.send(Command.ShiftTime(DAY_MS))
            engine.send(Command.SetRate(60.0))
            engine.frameAt(FRAME_NS)
            engine.detach()
            withNewWindow { window ->
                engine.attach(window, SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
                engine.frameAt(2uL * FRAME_NS)
                val time = engine.time()
                assertEquals(60.0, time.rate, 1e-9)
                assertFalse(time.live)
                val wallMs = OPEN_MS + (2uL * FRAME_NS / 1_000_000uL).toLong()
                assertTrue(time.toString(), time.unixMs - wallMs in DAY_MS - 120_000..DAY_MS + 120_000)
                engine.detach()
            }
        }
    }

    @Test
    fun pausedEngineSchedulesNoTicks() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            engine.frameAt(0uL)
            engine.send(Command.SetRate(0.0))
            val outcome = engine.frameAt(FRAME_NS)
            assertEquals(null, outcome.nextFrameNs)
            assertFalse(outcome.animating)
        }
    }

    @Test
    fun findTimeOnTheRealPack() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            val sunsetMs = checkNotNull(engine.findTime(TimeJump.SUNSET, OPEN_MS, OPEN_MS + JUMP_WINDOW_MS))
            assertTrue(sunsetMs.toString(), sunsetMs in OPEN_MS + 1..OPEN_MS + JUMP_WINDOW_MS)
        }
    }

    @Test
    fun darknessIsMissingUnderTheMidnightSun() {
        SkyEngine(corePack(), deepSkyPack(), MIDSUMMER_MS, TROMSO, "Etc/UTC", 1f).use { engine ->
            assertEquals(null, engine.findTime(TimeJump.DARKNESS, MIDSUMMER_MS, MIDSUMMER_MS + JUMP_WINDOW_MS))
        }
    }

    private fun assertAt(
        expected: String,
        actualMs: Long?,
    ) {
        val expectedMs = Instant.parse(expected).toEpochMilli()
        assertTrue(
            "$actualMs is not $expected",
            actualMs != null && actualMs in expectedMs - MINUTE_MS..expectedMs + MINUTE_MS,
        )
    }

    @Test
    fun detailsOnTheRealPack() {
        val shownMs = Instant.parse("2026-12-25T07:31:00Z").toEpochMilli()
        SkyEngine(corePack(), deepSkyPack(), shownMs, MOUNTAIN_VIEW, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)

            fun details(name: String): Details {
                engine.send(Command.SelectObject(engine.search(name, BodyKind.entries.map { it.name }).first().id))
                engine.frame(0uL, shownMs)
                return checkNotNull(engine.details())
            }

            val betelgeuse = details("Betelgeuse")
            assertEquals(89.16667, betelgeuse.raDeg, 0.003)
            assertEquals(7.41167, betelgeuse.decDeg, 0.003)
            assertEquals("M2Ib", betelgeuse.spectralType)
            assertEquals(498.0, (betelgeuse.distance as Distance.LightYears).value, 1.0)
            assertEquals(listOf("α Ori", "58 Ori", "HD 39801", "HR 2061", "HIP 27989", "SAO 113271"), betelgeuse.otherNames)
            assertAt("2026-12-25T01:24:00Z", betelgeuse.riseUnixMs)
            assertAt("2026-12-25T07:49:00Z", betelgeuse.transitUnixMs)
            assertAt("2026-12-25T14:14:00Z", betelgeuse.setUnixMs)
            assertEquals(61, betelgeuse.curve?.altitudesDeg?.size)
            val moon = details("moon")
            assertEquals(352_004.0, (moon.distance as Distance.Kilometres).value, 1_760.0)
            assertEquals(0.97, checkNotNull(moon.lit), 0.01)
            assertEquals(MoonPhase.WANING_GIBBOUS, moon.phase)
            assertEquals(42.0, checkNotNull(details("jupiter").sizeArcsec), 0.5)
        }
    }

    @Test
    fun tonightOnTheRealPack() {
        val eveningMs = Instant.parse("2025-01-21T18:00:00Z").toEpochMilli()
        SkyEngine(corePack(), deepSkyPack(), eveningMs, GREENWICH, "Etc/UTC", 1f).use { engine ->
            val report = checkNotNull(engine.tonight())
            assertAt("2025-01-21T12:11:00Z", report.window.fromUnixMs)
            assertAt("2025-01-22T12:12:00Z", report.window.untilUnixMs)
            assertAt("2025-01-21T16:31:00Z", report.sunDown?.fromUnixMs)
            assertAt("2025-01-22T07:52:00Z", report.sunDown?.untilUnixMs)
            assertEquals(MoonPhase.LAST_QUARTER, report.moon.phase)
            assertTrue(report.moon.toString(), report.moon.illuminated in 0.44..0.53)
            assertAt("2025-01-22T01:22:00Z", report.moon.riseUnixMs)
            assertAt("2025-01-22T01:22:00Z", report.moon.upUnixMs)
            assertAt("2025-01-22T10:39:00Z", report.moon.setUnixMs)
            assertEquals(
                setOf(
                    BodyKind.VENUS,
                    BodyKind.MARS,
                    BodyKind.JUPITER,
                    BodyKind.SATURN,
                    BodyKind.URANUS,
                    BodyKind.NEPTUNE,
                ),
                report.planets.map { it.body }.toSet(),
            )
            for ((id, body) in report.planets.map { it.id to it.body } + (report.moon.id to BodyKind.MOON)) {
                engine.send(Command.SelectObject(id))
                assertEquals(SkyObject.Body(body), engine.selected()?.`object`)
            }
        }
    }

    @Test
    fun highlightsOnTheRealPack() {
        val meetingMs = Instant.parse("2027-01-23T18:00:00Z").toEpochMilli()
        SkyEngine(corePack(), deepSkyPack(), meetingMs, GREENWICH, "Etc/UTC", 1f).use { engine ->
            val meeting = checkNotNull(engine.tonight()).highlights.single { it.event !is SkyEvent.WellPlaced }
            val event = meeting.event as SkyEvent.Meeting
            assertEquals(BodyKind.MOON to BodyKind.JUPITER, event.body to event.near)
            assertEquals(1.771, event.separationDeg, 0.005)
            assertFalse(event.covered)
            assertEquals(1_800_741_955_400.0, meeting.bestUnixMs.toDouble(), 5.0 * MINUTE_MS)
            engine.send(Command.SelectObject(meeting.id))
            assertEquals(SkyObject.Body(BodyKind.JUPITER), engine.selected()?.`object`)
        }
        val coveredMs = Instant.parse("2027-03-19T09:00:00Z").toEpochMilli()
        SkyEngine(corePack(), deepSkyPack(), coveredMs, SYDNEY, "Etc/UTC", 1f).use { engine ->
            val event = checkNotNull(engine.tonight()).highlights.first().event as SkyEvent.Meeting
            assertEquals(BodyKind.MOON to BodyKind.JUPITER, event.body to event.near)
            assertEquals(0.018, event.separationDeg, 0.005)
            assertTrue(event.covered)
        }
        val ursidsMs = Instant.parse("2026-12-22T20:00:00Z").toEpochMilli()
        SkyEngine(corePack(), deepSkyPack(), ursidsMs, GREENWICH, "Etc/UTC", 1f).use { engine ->
            val shower = checkNotNull(engine.tonight()).highlights.single { it.event !is SkyEvent.WellPlaced }
            assertEquals(SkyEvent.Shower("Ursids", "Ursa Minor", moonlit = true), shower.event)
            assertEquals(1_798_005_586_900.0, shower.bestUnixMs.toDouble(), 5.0 * MINUTE_MS)
            engine.send(Command.SelectObject(shower.id))
            assertEquals(SkyObject.Constellation("Ursa Minor"), engine.selected()?.`object`)
        }
    }

    @Test
    fun realSuggestionsHoldUp() {
        for (place in listOf(GREENWICH, JAKARTA, SYDNEY)) {
            var darkNights = 0
            var suggestions = 0
            SkyEngine(corePack(), deepSkyPack(), OPEN_MS, place, "Etc/UTC", 1f).use { engine ->
                engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.GLES)
                var nowNs = 0uL
                val altitudeOf = { id: UInt ->
                    engine.send(Command.SelectObject(id))
                    checkNotNull(engine.selected())
                }
                val sunId = engine.search("Sun", BodyKind.entries.map { it.name }).first().id
                for (month in 1..12) {
                    for (day in listOf(1, 15)) {
                        val evening = LocalDate.of(2027, month, day).atTime(18, 0).toInstant(ZoneOffset.UTC)
                        val eveningMs = evening.toEpochMilli() - (place.longitudeEastDeg * DAY_MS / 360).toLong()
                        engine.send(Command.SetTime(eveningMs, animated = false))
                        val night = checkNotNull(engine.tonight())
                        if (night.dark != null) darkNights++
                        val found = night.highlights.filter { it.event is SkyEvent.WellPlaced }
                        assertTrue("$found", found.size <= 1)
                        val suggestion = found.singleOrNull() ?: continue
                        suggestions++
                        val name = "${place.latitudeDeg} on 2027-$month-$day: $suggestion"
                        assertEquals(name, suggestion, night.highlights.last())
                        engine.send(Command.SetTime(suggestion.bestUnixMs, animated = false))
                        nowNs += FRAME_NS
                        assertTrue(engine.frameAt(nowNs).drew)
                        val shown = altitudeOf(suggestion.id)
                        val event = suggestion.event as SkyEvent.WellPlaced
                        assertEquals(name, event.`object`, shown.`object`)
                        assertTrue("$name is at ${shown.altitudeDeg}", shown.altitudeDeg >= 29.9)
                        assertTrue(name, altitudeOf(sunId).altitudeDeg <= -17.3)
                        val moonlit = night.moon.illuminated > 0.5 && altitudeOf(night.moon.id).altitudeDeg > 0
                        val cluster = (event.`object` as SkyObject.DeepSky).kind in STAR_CLUSTERS
                        assertTrue("$name in moonlight", cluster || !moonlit)
                    }
                }
            }
            assertTrue("$place: $suggestions of $darkNights", darkNights > 12 && suggestions * 2 >= darkNights)
        }
    }

    private fun SkyEngine.answer(outcome: FrameOutcome) {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val rasterizer = LabelRasterizer(context.resources.displayMetrics)
        for (request in outcome.labelRequests) {
            val label = rasterizer.rasterize(labelString(context.resources, request.text), request.style)
            addLabel(request.id, label.widthPx.toUInt(), label.heightPx.toUInt(), label.inkAndHalo)
        }
    }

    private fun SkyEngine.drawAllLabels(fromNs: ULong): ULong {
        var nowNs = fromNs
        var outcome = frameAt(nowNs)
        assertTrue(outcome.drew)
        assertTrue(outcome.labelRequests.toString(), outcome.labelRequests.any { it.text == SIRIUS_LABEL })
        repeat(LABEL_ROUNDS) {
            if (outcome.labelRequests.isEmpty()) return nowNs
            answer(outcome)
            nowNs += FRAME_NS
            outcome = frameAt(nowNs)
            assertTrue(outcome.drew)
        }
        assertTrue(outcome.labelRequests.toString(), outcome.labelRequests.isEmpty())
        return nowNs
    }

    @Test
    fun labelsAreRequestedThenDrawn() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, SIRIUS_DUE_SOUTH_AT_30_DEG, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            val nowNs = engine.drawAllLabels(0uL)
            assertFalse(engine.frameAt(nowNs + FRAME_NS).drew)
        }
    }

    @Test
    fun constellationNamesAreRequested() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, SIRIUS_DUE_SOUTH_AT_30_DEG, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            val requested = mutableListOf<LabelText>()
            repeat(LABEL_ROUNDS) { round ->
                val outcome = engine.frameAt(round.toULong() * FRAME_NS)
                requested += outcome.labelRequests.map { it.text }
                engine.answer(outcome)
            }
            assertTrue(requested.toString(), LabelText.Constellation("Orion") in requested)
        }
    }

    @Test
    fun labelsReturnAfterReattach() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, SIRIUS_DUE_SOUTH_AT_30_DEG, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            val nowNs = engine.drawAllLabels(0uL)
            engine.detach()
            withNewWindow { window ->
                engine.attach(window, SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
                engine.drawAllLabels(nowNs + FRAME_NS)
                engine.detach()
            }
        }
    }

    @Test
    fun mapsReturnAfterReattach() {
        SkyEngine(corePack(), deepSkyPack(), MOONLIT_EVENING_MS, GREENWICH, "Etc/UTC", 1f).use { engine ->
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            engine.send(Command.SetLayer(SkyLayer.ATMOSPHERE, false, animated = false))
            assertEquals(listOf(8u), engine.closeUpOf(8u, 0uL))
            engine.addMap(8u, checkNotNull(decodeMap(checkNotNull(engine.mapImage(8u)))))
            engine.detach()
            withNewWindow { window ->
                engine.attach(window, SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
                assertEquals(listOf(8u), engine.frameAt(FRAME_NS).mapRequests)
                engine.detach()
            }
        }
    }

    @Test
    fun survivesManyAttachCycles() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            for (cycle in 0uL until 20uL) {
                withNewWindow { window ->
                    engine.attach(window, SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
                    engine.frameAt(cycle * FRAME_NS)
                    engine.detach()
                }
            }
        }
    }

    @Test
    fun failedAttachLeavesEngineUsable() {
        SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f).use { engine ->
            assertThrows(SkyException.InvalidArgument::class.java) {
                engine.attach(0uL, SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            }
            engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
            assertTrue(engine.frameAt(0uL).drew)
        }
    }

    @Test
    fun closeWhileAttached() {
        val engine = SkyEngine(corePack(), deepSkyPack(), OPEN_MS, null, "Etc/UTC", 1f)
        engine.attach(window(), SIZE_PX, SIZE_PX, GraphicsBackend.AUTO)
        engine.frameAt(0uL)
        engine.close()
    }

    private fun SkyEngine.frameAt(ns: ULong): FrameOutcome = frame(ns, OPEN_MS + (ns / 1_000_000uL).toLong())

    private companion object {
        const val SIZE_PX = 64u
        const val FRAME_NS = 16_700_000uL
        const val OPEN_MS = 1_796_760_000_000L
        const val GREENWICH_2026_01_03_22H_MS = 1_767_477_600_000L
        const val MOONLIT_EVENING_MS = 1_797_534_000_000L
        const val MINUTE_MS = 60_000L
        const val DAY_MS = 86_400_000L
        const val JUMP_WINDOW_MS = 95_040_000L
        const val MIDSUMMER_MS = 1_782_000_000_000L
        const val EPHEMERIS_KIND_OFFSET = 104
        const val TIME_ZONES_KIND_OFFSET = 128
        const val DESIGNATIONS_KIND_OFFSET = 152
        const val LABEL_ROUNDS = 10
        val GREENWICH = Place(51.4769, -0.0005)
        val MOUNTAIN_VIEW = Place(37.3861, -122.0839)
        val TROMSO = Place(69.65, 18.96)
        val JAKARTA = Place(-6.2, 106.8)
        val SYDNEY = Place(-33.8568, 151.2153)
        val STAR_CLUSTERS = setOf(DeepSkyKind.OPEN_CLUSTER, DeepSkyKind.GLOBULAR_CLUSTER, DeepSkyKind.STAR_GROUP)
        val SIRIUS_DUE_SOUTH_AT_30_DEG = Place(43.3, 84.0)
        val SIRIUS_LABEL = LabelText.Name("Sirius")
    }
}
