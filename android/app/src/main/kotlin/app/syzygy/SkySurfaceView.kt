package app.syzygy

import android.animation.ValueAnimator
import android.content.Context
import android.content.res.AssetFileDescriptor
import android.content.res.Resources
import android.graphics.Bitmap
import android.util.Log
import android.view.Choreographer
import android.view.MotionEvent
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.ViewConfiguration
import android.view.animation.AnimationUtils
import app.syzygy.engine.AsteroidPack
import app.syzygy.engine.BodyKind
import app.syzygy.engine.Command
import app.syzygy.engine.Details
import app.syzygy.engine.FaintPack
import app.syzygy.engine.GalaxyPack
import app.syzygy.engine.GlassLens
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.GridMark
import app.syzygy.engine.Hit
import app.syzygy.engine.LabelText
import app.syzygy.engine.PackFile
import app.syzygy.engine.PassFinder
import app.syzygy.engine.PassNews
import app.syzygy.engine.Place
import app.syzygy.engine.SatellitePass
import app.syzygy.engine.Selected
import app.syzygy.engine.SkyEngine
import app.syzygy.engine.SkyLayer
import app.syzygy.engine.Source
import app.syzygy.engine.TimeJump
import app.syzygy.engine.TimeState
import app.syzygy.engine.TonightReport
import app.syzygy.engine.VisibleObject
import app.syzygy.engine.engineVersion
import app.syzygy.engine.giveBackMemory
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import java.text.NumberFormat
import java.time.ZoneId
import java.util.TimeZone
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.FutureTask
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread
import kotlin.coroutines.resume
import kotlin.math.abs

object NativeWindows {
    private var engineThread: ExecutorService? = null

    init {
        System.loadLibrary("syzygy")
    }

    fun openEarly(backend: GraphicsBackend) {
        engineThread = Executors.newSingleThreadExecutor().apply { execute { openRenderer(backend.ordinal) } }
    }

    fun takeEngineThread(): ExecutorService = engineThread?.also { engineThread = null } ?: Executors.newSingleThreadExecutor()

    @JvmStatic
    external fun fromSurface(surface: Surface): Long

    @JvmStatic
    private external fun openRenderer(backend: Int)

    @JvmStatic
    external fun lockPixels(bitmap: Bitmap): Long

    @JvmStatic
    external fun unlockPixels(bitmap: Bitmap)
}

fun AssetFileDescriptor.packFile(): PackFile = PackFile(parcelFileDescriptor.fd, startOffset.toULong(), length.toULong())

fun labelString(
    resources: Resources,
    text: LabelText,
): String =
    when (text) {
        is LabelText.Body -> resources.getString(bodyName(text.body))
        is LabelText.Name -> text.text
        is LabelText.Constellation -> text.name
        is LabelText.Satellite -> satelliteTitle(resources, text.number, text.name, text.kind)
        is LabelText.Grid -> gridString(resources, text.mark, text.arcmin)
    }

private fun gridString(
    resources: Resources,
    mark: GridMark,
    arcmin: Int,
): String {
    val locale = resources.configuration.locales[0]
    val directions = resources.getStringArray(R.array.compass_letters)
    val degrees = { sign: String ->
        resources.getString(
            R.string.grid_degrees,
            sign,
            NumberFormat.getInstance(locale).format(
                abs(arcmin) / 60.0,
            ),
        )
    }
    val minus = if (arcmin < 0) "\u2212" else ""
    return when (mark) {
        GridMark.AZIMUTH -> if (arcmin % EIGHTH_TURN_ARCMIN == 0) directions[arcmin / EIGHTH_TURN_ARCMIN] else degrees("")
        GridMark.HEIGHT -> degrees(minus)
        GridMark.DECLINATION -> degrees(if (arcmin > 0) "+" else minus)
        GridMark.HOUR -> {
            val minutes = arcmin / ARCMIN_PER_MINUTE
            if (minutes % 60 == 0) {
                resources.getString(R.string.grid_hours, minutes / 60)
            } else {
                resources.getString(R.string.grid_hours_minutes, minutes / 60, minutes % 60)
            }
        }
    }
}

private const val EIGHTH_TURN_ARCMIN = 2_700
private const val ARCMIN_PER_MINUTE = 15
internal const val MINUTE_MS = 60_000L

fun TimeState.toMinute(): TimeState = copy(unixMs = unixMs - Math.floorMod(unixMs, MINUTE_MS))

class SkySurfaceView(
    context: Context,
    private val backend: GraphicsBackend,
    initialPlace: Place?,
    private val onFirstFrame: () -> Unit,
    private val onError: () -> Unit,
    private val onSelected: (Selected?, Details?) -> Unit,
    private val onTime: (TimeState) -> Unit,
    private val onSources: (List<Source>) -> Unit,
) : SurfaceView(context),
    SurfaceHolder.Callback {
    private val engineThread = NativeWindows.takeEngineThread()
    private var engine: SkyEngine? = null
    private var stage = Stage.DETACHED
    private var selected: Selected? = null
    private var shownMinute: TimeState? = null
    private var prepared = false
    private var searchAgain: (() -> Unit)? = null

    @Volatile private var options: SkyOptions? = null
    private var tapped = false
    private var bigPacksAsked = false
    private val satellites = SatelliteFile(context.filesDir)
    private var satellitesLoaded = false

    @Volatile private var glass = emptyList<GlassLens>()

    @Volatile private var glassSolid = false

    @Volatile private var awaitsBars = false
    private val framePending = AtomicBoolean(false)
    private val commands = ConcurrentLinkedQueue<Command>()
    private val tick = Runnable { requestFrame() }
    private val stopAwaitingBars =
        Runnable {
            awaitsBars = false
            requestFrame()
        }
    private val prepareUnseen =
        Runnable {
            onEngine {
                engine?.prepareUnseen()
                prepared = true
            }
            requestFrame()
        }
    private val giveBack =
        Runnable {
            onEngine { engine?.giveBackPacks() }
            thread(priority = Thread.MIN_PRIORITY) {
                Runtime.getRuntime().gc()
                giveBackMemory()
            }
        }
    private val labels = LabelRasterizer(resources.displayMetrics)

    @Volatile private var place: Place? = initialPlace

    @Volatile private var declinationDeg = 0f

    var onTouched: () -> Unit = {}
    var onObjectTapped: () -> Unit = {}
    var onPackAdded: () -> Unit = {}

    private val gestures =
        ViewConfiguration.get(context).let { config ->
            SkyGestures(
                config.scaledMinimumFlingVelocity.toFloat(),
                config.scaledMaximumFlingVelocity.toFloat(),
                config.scaledTouchSlop.toFloat(),
                ViewConfiguration.getLongPressTimeout().toLong(),
                ::send,
            )
        }

    init {
        holder.addCallback(this)
        val density = resources.displayMetrics.density
        val opening = FutureTask { open(density) }
        thread(block = opening::run)
        onEngine { use(opening.get()) }
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        gestures.onTouchEvent(event)
        onTouched()
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> removeCallbacks(giveBack)
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> giveBackLater()
        }
        if (event.actionMasked == MotionEvent.ACTION_UP) performClick()
        return true
    }

    override fun performClick(): Boolean = super.performClick()

    override fun surfaceCreated(holder: SurfaceHolder) = Unit

    override fun surfaceChanged(
        holder: SurfaceHolder,
        format: Int,
        width: Int,
        height: Int,
    ) = connect(width, height)

    private fun connect(
        width: Int,
        height: Int,
    ) {
        val density = resources.displayMetrics.density
        onEngine {
            val engine = engine ?: open(density).also(::use)
            if (stage == Stage.DETACHED) {
                attach(engine, holder.surface, width, height)
                drawFrame(System.nanoTime())
            } else {
                engine.resize(width.toUInt(), height.toUInt())
                post(::requestFrame)
            }
        }
    }

    fun setPlace(place: Place) {
        if (place == this.place) return
        this.place = place
        send(Command.SetPlace(place))
        onEngine { engine?.let(::updateDeclination) }
    }

    private fun updateDeclination(engine: SkyEngine) {
        sendQueued(engine)
        declinationDeg = declinationDeg(engine.place(), System.currentTimeMillis())
    }

    fun point(values: FloatArray) {
        val quarterTurns = display?.rotation ?: return
        pointCommand(values, quarterTurns, declinationDeg)?.let(::send)
    }

    fun stopPointing() = send(Command.StopPointing(ValueAnimator.areAnimatorsEnabled()))

    fun setOptions(options: SkyOptions) {
        val before = this.options ?: SkyOptions()
        val animated = this.options != null && ValueAnimator.areAnimatorsEnabled()
        for (layer in SkyLayer.entries) {
            val on = options.shows(layer)
            if (on != before.shows(layer)) send(Command.SetLayer(layer, on, animated))
        }
        this.options = options
        if (options.satellites && !before.satellites) updateSatellites()
    }

    fun setGlass(lenses: List<GlassLens>) {
        glass = lenses
        awaitsBars = false
        drawNow()
    }

    fun setGlassSolid(solid: Boolean) {
        if (solid == glassSolid) return
        glassSolid = solid
        drawNow()
    }

    private fun drawNow() {
        if (!framePending.compareAndSet(false, true)) return
        val frameTimeNanos = AnimationUtils.currentAnimationTimeMillis() * 1_000_000
        onEngine { drawFrame(frameTimeNanos) }
    }

    fun send(command: Command) {
        commands.add(command)
        requestFrame()
    }

    fun centre() = send(Command.Centre(ValueAnimator.areAnimatorsEnabled()))

    fun look(closer: Boolean) {
        val animated = ValueAnimator.areAnimatorsEnabled()
        send(if (closer) Command.LookCloser(animated) else Command.LookWide(animated))
    }

    fun headingTime(onResult: (Long) -> Unit) {
        onEngine {
            val engine = engine ?: return@onEngine
            sendQueued(engine)
            val unixMs = engine.headingUnixMs()
            post { onResult(unixMs) }
        }
    }

    fun findTime(
        jump: TimeJump,
        zone: ZoneId,
        onResult: (Long?) -> Unit,
    ) {
        onEngine {
            val engine = engine ?: return@onEngine
            sendQueued(engine)
            val day = dayOf(engine.headingUnixMs(), zone)
            val unixMs = engine.findTime(jump, day.first, day.last)
            post { onResult(unixMs) }
        }
    }

    fun tonight(onResult: (TonightReport?) -> Unit) {
        onEngine {
            val engine = engine ?: return@onEngine
            sendQueued(engine)
            val report = engine.tonight()
            post { onResult(report) }
        }
    }

    private val passSearches = Dispatchers.Default.limitedParallelism(1)

    suspend fun passes(): PassNews = withPassFinder { tonight() }

    suspend fun nextPass(number: UInt): SatellitePass? = withPassFinder { next(number) }

    private suspend fun <T> withPassFinder(search: PassFinder.() -> T): T {
        val finder =
            suspendCancellableCoroutine { waiting ->
                onEngine {
                    val engine = engine ?: return@onEngine
                    sendQueued(engine)
                    waiting.resume(engine.passFinder(System.currentTimeMillis()))
                }
            }
        return finder.use { withContext(passSearches) { it.search() } }
    }

    fun search(
        text: String,
        onResult: (List<Hit>) -> Unit,
    ) {
        searchAgain = { search(text, onResult) }
        val bodyNames = BodyKind.entries.map { resources.getString(bodyName(it)) }
        val wellFormed = text.encodeToByteArray().decodeToString()
        onEngine {
            val engine = engine ?: return@onEngine
            sendQueued(engine)
            val hits = engine.search(wellFormed, bodyNames)
            post { onResult(hits) }
        }
    }

    fun whatsUp(onResult: (List<VisibleObject>) -> Unit) {
        onEngine {
            val engine = engine ?: return@onEngine
            sendQueued(engine)
            val seen = engine.whatsUp()
            post { onResult(seen) }
        }
    }

    private fun sendQueued(engine: SkyEngine) {
        generateSequence { commands.poll() }.forEach {
            engine.send(it)
            tapped = tapped || it is Command.Select
        }
    }

    private fun requestFrame() {
        if (awaitsBars || engineThread.isShutdown || !framePending.compareAndSet(false, true)) return
        Choreographer.getInstance().postFrameCallback { frameTimeNanos -> onEngine { drawFrame(frameTimeNanos) } }
    }

    private fun drawFrame(frameTimeNanos: Long) {
        framePending.set(false)
        val engine = engine?.takeIf { stage != Stage.DETACHED } ?: return
        if (!prepared && glass.any { it.alpha < 1f }) engine.finishLastFrame()
        sendQueued(engine)
        engine.setGlass(glass, glassSolid)
        val frameUnixMs = System.currentTimeMillis() - (System.nanoTime() - frameTimeNanos) / 1_000_000
        val outcome = engine.frame(frameTimeNanos.toULong(), frameUnixMs)
        if (outcome.drew && stage == Stage.ATTACHED) {
            stage = Stage.DRAWN
            if (BuildConfig.DEBUG) FirstFrames.record()
            awaitsBars = glass.isEmpty()
            postDelayed(stopAwaitingBars, BARS_WAIT_MS)
            post(onFirstFrame)
            giveBackLater()
            if (!bigPacksAsked) loadBigPacks()
        }
        if (outcome.drew) {
            val now = engine.selected()
            val time = engine.time().toMinute()
            val minutePassed = time != shownMinute
            if (now != selected || minutePassed) publish(engine, now)
            if (minutePassed) {
                publishTime(time)
                giveBackLater()
            }
            if (tapped && now != null) post(onObjectTapped)
            tapped = false
        }
        for (request in outcome.labelRequests) {
            val label = labels.rasterize(labelString(resources, request.text), request.style)
            engine.addLabel(request.id, label.widthPx.toUInt(), label.heightPx.toUInt(), label.inkAndHalo)
        }
        for (id in outcome.mapRequests) {
            engine.mapImage(id)?.let { loadMap(id, it) }
        }
        if (outcome.animating || glass.any { it.alpha < 1f }) removeCallbacks(prepareUnseen)
        if (!prepared && handler?.hasCallbacks(prepareUnseen) == false) postDelayed(prepareUnseen, SETTLE_MS)
        val nextFrameNs = outcome.nextFrameNs
        if (outcome.animating || outcome.labelRequests.isNotEmpty()) {
            post(::requestFrame)
        } else if (nextFrameNs != null) {
            val delayMs = ((nextFrameNs.toLong() - System.nanoTime() + 999_999) / 1_000_000).coerceAtLeast(0)
            removeCallbacks(tick)
            postDelayed(tick, delayMs)
        }
    }

    private fun loadMap(
        id: UInt,
        image: ByteArray,
    ) {
        thread {
            val map = decodeMap(image)
            if (map == null) {
                Log.w(TAG, "Couldn't read map $id")
                return@thread
            }
            val smaller = runCatching { smallerMaps(map) }
            post {
                onEngine {
                    engine?.addMap(id, map, smaller.getOrThrow())
                    post(::requestFrame)
                }
            }
        }
    }

    private fun loadBigPacks() {
        bigPacksAsked = true
        thread {
            loadBigPack(ASTEROID_PACK, AsteroidPack::open, SkyEngine::addAsteroids)
            loadBigPack(FAINT_PACK, FaintPack::open, SkyEngine::addFaintStars)
            loadBigPack(GALAXY_PACK, GalaxyPack::open, SkyEngine::addGalaxies)
            updateSatellites()
        }
    }

    private fun updateSatellites() {
        thread {
            synchronized(satellites) {
                if (!satellitesLoaded) loadSatellites()
                if (options?.satellites == true && satellites.isDue() && satellites.download()) loadSatellites()
            }
        }
    }

    private fun loadSatellites() {
        satellites.open()?.let {
            satellitesLoaded = true
            addPack(it, SkyEngine::addSatellites)
        }
    }

    private fun <P : AutoCloseable> loadBigPack(
        name: String,
        open: (Int, ULong, ULong) -> P,
        add: (SkyEngine, P) -> Unit,
    ) {
        val pack =
            try {
                context.assets.openFd(name).use {
                    open(it.parcelFileDescriptor.fd, it.startOffset.toULong(), it.length.toULong())
                }
            } catch (error: Exception) {
                Log.e(TAG, "Couldn't read $name", error)
                return
            }
        addPack(pack, add)
    }

    private fun <P : AutoCloseable> addPack(
        pack: P,
        add: (SkyEngine, P) -> Unit,
    ) {
        post {
            onEngine {
                val engine = engine ?: return@onEngine pack.close()
                pack.use { add(engine, it) }
                val sources = engine.sources()
                post {
                    onSources(sources)
                    requestFrame()
                    searchAgain?.invoke()
                    onPackAdded()
                }
            }
        }
    }

    private fun onEngine(job: () -> Unit) {
        if (engineThread.isShutdown) return
        engineThread.execute {
            try {
                job()
            } catch (error: Exception) {
                Log.e(TAG, "Sky unavailable", error)
                if (stage == Stage.DRAWN) {
                    stage = Stage.DETACHED
                    post { if (holder.surface.isValid) connect(width, height) }
                } else {
                    post(onError)
                }
            }
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        engineThread
            .submit {
                try {
                    engine?.detach()
                } catch (error: Exception) {
                    Log.e(TAG, "Couldn't release the surface", error)
                }
                stage = Stage.DETACHED
            }.get()
        removeCallbacks(tick)
        removeCallbacks(prepareUnseen)
        giveBackLater()
    }

    private fun giveBackLater() {
        removeCallbacks(giveBack)
        postDelayed(giveBack, GIVE_BACK_DELAY_MS)
        postDelayed(giveBack, 2 * GIVE_BACK_DELAY_MS)
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        removeCallbacks(tick)
        removeCallbacks(prepareUnseen)
        removeCallbacks(giveBack)
        onEngine { engine?.close() }
        engineThread.shutdown()
    }

    private fun open(density: Float): SkyEngine =
        context.assets
            .openFd(CORE_PACK)
            .use { core ->
                context.assets.openFd(DEEP_SKY_PACK).use { deepSky ->
                    val timeZone = TimeZone.getDefault().id
                    SkyEngine(core.packFile(), deepSky.packFile(), System.currentTimeMillis(), place, timeZone, density)
                }
            }

    private fun use(opened: SkyEngine) {
        engine = opened
        updateDeclination(opened)
    }

    private fun attach(
        engine: SkyEngine,
        surface: Surface,
        width: Int,
        height: Int,
    ) {
        val sources = engine.sources()
        post { onSources(sources) }
        val gpu = engine.attach(NativeWindows.fromSurface(surface).toULong(), width.toUInt(), height.toUInt(), backend)
        Log.i(TAG, "Engine ${engineVersion()} on $gpu")
        stage = Stage.ATTACHED
        prepared = false
        if (bigPacksAsked) updateSatellites()
        publish(engine, engine.selected())
    }

    private fun publish(
        engine: SkyEngine,
        selected: Selected?,
    ) {
        this.selected = selected
        val details = engine.details()
        post { onSelected(selected, details) }
    }

    private fun publishTime(time: TimeState) {
        shownMinute = time
        post { onTime(time) }
    }

    private enum class Stage { DETACHED, ATTACHED, DRAWN }

    private companion object {
        const val TAG = "Syzygy"
        const val BARS_WAIT_MS = 100L
        const val CORE_PACK = "core.syzp"
        const val DEEP_SKY_PACK = "deep-sky.syzp"
        const val FAINT_PACK = "faint-stars.syzp"
        const val ASTEROID_PACK = "asteroids.syzp"
        const val GALAXY_PACK = "galaxies.syzp"
        const val GIVE_BACK_DELAY_MS = 5_000L
        const val SETTLE_MS = 250L
    }
}
