package app.syzygy

import android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_BACK
import android.app.UiAutomation
import android.content.Context.MODE_PRIVATE
import android.graphics.Rect
import android.os.Build
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.edit
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.BodyKind
import app.syzygy.engine.Command
import app.syzygy.engine.DeepSkyKind
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.Highlight
import app.syzygy.engine.Hit
import app.syzygy.engine.Place
import app.syzygy.engine.SatelliteKind
import app.syzygy.engine.SkyEvent
import app.syzygy.engine.SkyObject
import app.syzygy.engine.TimeState
import app.syzygy.engine.VisibleObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

@RunWith(AndroidJUnit4::class)
class SearchPanelTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val automation = instrumentation.uiAutomation

    @Test
    fun resultsSayWhetherTheyAreUp() {
        withPanel("m", listOf(MARS, ORION)) {
            row("Mars", "Planet · Up now")
            row("Orion", "Constellation · Below the horizon")
        }
    }

    @Test
    fun aGalaxyRow() {
        withPanel("m", listOf(ANDROMEDA)) { row("Andromeda Galaxy", "Galaxy · Up now") }
    }

    @Test
    fun equalNamesShowTheirNumbers() {
        val rockets = listOf(22_220u, 23_405u).map { SkyObject.Satellite(it, "SL-16", SatelliteKind.ROCKET_BODY) }
        withPanel("sl-16", listOf(Hit(1u, rockets[0], true), Hit(2u, rockets[1], false), Hit(3u, rockets[1], null))) {
            assertTrue(eventually { "Rocket body · 22220 · Up now" in texts() })
            assertTrue("Rocket body · 23405 · Below the horizon" in texts())
            assertTrue("No position: its orbit data is over 10 days from the time shown." in texts())
        }
    }

    @Test
    fun typingM31FindsAndromeda() {
        ActivityScenario.launch(MainActivity::class.java).use {
            openSearch()
            type("m31")
            row("Andromeda Galaxy", null)
            press("Andromeda Galaxy")
            assertTrue(eventually { field() == null && "Look closer" in texts() && "Galaxy in Andromeda" in texts() })
        }
    }

    @Test
    fun pickingReportsTheHit() {
        val picked = AtomicReference<UInt>()
        withPanel("m", listOf(MARS, ORION), picked::set) {
            press("Orion")
            assertTrue(eventually { picked.get() == ORION.id })
        }
    }

    @Test
    fun emptySearchShowsHighlights() {
        val picked = AtomicReference<Pair<UInt, Long>>()
        withPanel("", highlights = listOf(GEMINIDS), whatsUp = listOf(JUPITER), onPickHighlight = {
            id,
            unixMs,
            ->
            picked.set(id to unixMs)
        }) {
            row("Jupiter", "Planet · High in the south-west")
            row("Geminids", null)
            assertTrue(texts().any { "Meteor shower peaks tonight" in it && "Best at" in it })
            val shown = listOf("Geminids", "What's up", "Jupiter")
            assertEquals(shown, texts().filter { it in shown })
            press("Geminids")
            assertTrue(eventually { picked.get() == GEMINIDS.id to GEMINIDS.bestUnixMs })
        }
    }

    @Test
    fun nothingUpSaysSo() {
        withPanel("", whatsUp = emptyList()) {
            assertTrue(eventually { "Nothing bright is up at this time" in texts() })
            assertTrue("What's up" !in texts())
        }
        withPanel("", whatsUp = null) {
            assertTrue(eventually { field() != null })
            assertTrue(texts().none { it == "Nothing bright is up at this time" || it == "What's up" || it == "Nothing found" })
        }
    }

    @Test
    fun pickingWhatsUpSelectsAndCentres() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            show(scenario, FULL_MOON)
            openSearch()
            awaitWhatsUp()
            val brightest = whatsUp().first()
            press(brightest)
            assertTrue(eventually { field() == null && "Centre" in texts() && brightest in texts() })
        }
    }

    @Test
    fun clearingTheTextBringsTheListBack() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            val sky = sky(scenario)
            show(scenario, FULL_MOON)
            openSearch()
            awaitWhatsUp()
            val before = whatsUp()
            val held = hold(sky)
            type("ma")
            assertTrue(eventually { field()?.text?.toString() == "ma" && "What's up" !in texts() })
            Thread.sleep(500)
            type("")
            held.countDown()
            assertTrue(eventually { whatsUp() == before })
            Thread.sleep(1_000)
            assertEquals(before, whatsUp())
        }
    }

    @Test
    fun whatsUpFollowsTheTime() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            show(scenario, FULL_MOON)
            openSearch()
            awaitWhatsUp()
            val before = whatsUp()
            show(scenario, Command.SetTime(FULL_MOON.unixMs + 43_200_000, animated = false))
            assertTrue(eventually { whatsUp().isNotEmpty() && whatsUp() != before })
        }
    }

    @Test
    fun whatsUpFollowsThePlace() {
        var place by mutableStateOf(Place(51.4769, -0.0005))
        var time by mutableStateOf<TimeState?>(null)
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    SkyScreen(
                        false,
                        GraphicsBackend.AUTO,
                        place.here(),
                        false,
                        null,
                        null,
                        time,
                        {},
                        {},
                        {},
                        { _, _ -> },
                        { shown -> time = shown },
                    )
                }
            }
            assertTrue(eventually { time != null })
            show(scenario, FULL_MOON)
            openSearch()
            assertTrue(eventually { "Capella" in whatsUp() })
            place = Place(-33.867, 151.217)
            assertTrue(eventually { "What's up" in texts() && "Capella" !in whatsUp() })
        }
    }

    @Test
    fun typingHidesHighlights() {
        var text by mutableStateOf("")
        var highlights by mutableStateOf(listOf(GEMINIDS))
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    MaterialTheme {
                        SearchPanel(
                            text,
                            listOf(MARS),
                            highlights,
                            listOf(JUPITER),
                            { text = it },
                            {},
                            { _, _ -> },
                            {},
                        )
                    }
                }
            }
            row("Geminids", null)
            type("m")
            assertTrue(eventually { "Mars" in texts() && "Geminids" !in texts() && "Jupiter" !in texts() })
            scenario.onActivity { highlights = listOf(LEONIDS) }
            InstrumentationRegistry.getInstrumentation().waitForIdleSync()
            assertTrue(texts().toString(), "Leonids" !in texts())
            type("")
            row("Leonids", null)
            row("Jupiter", null)
            assertTrue(texts().toString(), "Mars" !in texts())
        }
    }

    @Test
    fun emptyResultsSaySo() {
        withPanel("zzz", emptyList()) { assertTrue(eventually { "Nothing found" in texts() }) }
        withPanel("zzz", null) {
            assertTrue(eventually { "zzz" in texts() })
            assertTrue("Nothing found" !in texts())
        }
    }

    @Test
    fun searchFindsAndCentres() {
        ActivityScenario.launch(MainActivity::class.java).use {
            openSearch()
            type("jupiter")
            row("Jupiter", null)
            press("Jupiter")
            assertTrue(eventually { field() == null && "Centre" in texts() && "Jupiter" in texts() })
        }
    }

    @Test
    fun searchingANumberFindsAFaintStar() {
        ActivityScenario.launch(MainActivity::class.java).use {
            openSearch()
            type("HIP 4")
            row("HIP 4", null)
            press("HIP 4")
            assertTrue(eventually { field() == null && "Centre" in texts() && "HIP 4" in texts() })
        }
    }

    @Test
    fun ceresCardShowsItsNumber() {
        ActivityScenario.launch(MainActivity::class.java).use {
            openSearch()
            type("Ceres")
            row("1 Ceres", null)
            press("1 Ceres")
            assertTrue(eventually { field() == null && "1 Ceres" in texts() && texts().any { it.startsWith("Dwarf planet") } })
        }
    }

    @Test
    fun anAsteroidIn1950SaysWhyItIsMissing() {
        withPanel("ceres", listOf(Hit(1u, SkyObject.Asteroid(1u, "Ceres"), null))) {
            assertTrue(eventually { "1 Ceres" in texts() && "Asteroid positions are available from 2000 to 2050." in texts() })
            assertNull(clickable(checkNotNull(node("1 Ceres"))))
        }
    }

    @Test
    fun brokenTextIsHarmless() {
        ActivityScenario.launch(MainActivity::class.java).use {
            openSearch()
            type("\uD83D")
            assertTrue(eventually { "Nothing found" in texts() })
            type("x".repeat(100_000))
            assertTrue(eventually { field()?.text?.length == 64 })
            type("jupiter")
            row("Jupiter", null)
        }
    }

    @Test
    fun lateResultsAreDropped() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            openSearch()
            type("jupiter")
            row("Jupiter", null)
            val sky = sky(scenario)
            val first = hold(sky)
            type("orion")
            assertTrue(eventually { field()?.text?.toString() == "orion" })
            Thread.sleep(500)
            val second = hold(sky)
            type("saturn")
            assertTrue(eventually { field()?.text?.toString() == "saturn" })
            Thread.sleep(500)
            first.countDown()
            Thread.sleep(1_000)
            assertTrue(texts().toString(), "Orion" !in texts())
            second.countDown()
            assertTrue(eventually { "Saturn" in texts() && "Jupiter" !in texts() })
        }
    }

    @Test
    fun searchPanelWorksWithTheKeyboardOpen() {
        withKeyboard {
            ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                openSearch()
                type("orion")
                row("Orion", null)
                var keyboard: Int? = null
                assertTrue(
                    "the keyboard never opened",
                    eventually {
                        val before = keyboard
                        Thread.sleep(500)
                        keyboard = keyboardTop(scenario)
                        keyboard != null && keyboard == before
                    },
                )
                assertTrue(
                    "the results reach under the keyboard",
                    eventually {
                        val bounds = Rect()
                        nodes().firstOrNull { it.isScrollable }?.getBoundsInScreen(bounds)
                        !bounds.isEmpty && bounds.bottom <= checkNotNull(keyboard)
                    },
                )
                val (bar, sheet) =
                    listOf(checkNotNull(described("Layers")), checkNotNull(nodes().firstOrNull { it.isScrollable }))
                        .map { Rect().also(it::getBoundsInScreen) }
                assertTrue("$sheet covers $bar", sheet.top >= bar.bottom)
                automation.performGlobalAction(GLOBAL_ACTION_BACK)
                assertTrue("Back didn't close the keyboard", eventually { keyboardTop(scenario) == null })
                assertTrue("Back closed the panel with the keyboard", field() != null)
                automation.performGlobalAction(GLOBAL_ACTION_BACK)
                assertTrue("Back didn't close the panel", eventually { field() == null && described("Search the sky") != null })
            }
        }
    }

    @Test
    fun theBarsMakeWayForSearchInALowWindow() {
        automation.setRotation(UiAutomation.ROTATION_FREEZE_90)
        try {
            withKeyboard {
                ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                    openSearch()
                    assertTrue("the keyboard never opened", eventually { keyboardTop(scenario) != null })
                    assertTrue("the bars stayed under the search", eventually { field() != null && described("Layers") == null })
                    automation.performGlobalAction(GLOBAL_ACTION_BACK)
                    assertTrue("the bars never came back", eventually { field() != null && described("Layers") != null })
                }
            }
        } finally {
            automation.setRotation(UiAutomation.ROTATION_UNFREEZE)
        }
    }

    @Test
    fun atNightTheKeyboardWaitsForATap() {
        val options = instrumentation.targetContext.getSharedPreferences("options", MODE_PRIVATE)
        options.edit(commit = true) { putBoolean("night", true) }
        try {
            withKeyboard {
                ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                    assertTrue(eventually { described("Search the sky")?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true })
                    assertTrue(eventually { field() != null })
                    Thread.sleep(1_000)
                    assertNull("the keyboard opened by itself", keyboardTop(scenario))
                    assertTrue(field()?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true)
                    assertTrue("the keyboard never opened", eventually { keyboardTop(scenario) != null })
                }
            }
        } finally {
            options.edit(commit = true) { clear() }
        }
    }

    @Test
    fun aShortListLeavesTheSkyInView() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            openSearch()
            type("jupiter")
            assertTrue(eventually { texts().let { "Jupiter" in it && "What's up" !in it } })
            var height = 0
            scenario.onActivity { height = it.window.decorView.height }
            val bounds = Rect()
            generateSequence(node("Jupiter")) { it.parent }
                .first { parent -> withDescendants(parent).any { it.isEditable } }
                .getBoundsInScreen(bounds)
            assertTrue("$bounds of $height", bounds.height() < height / 2)
        }
    }

    private fun withKeyboard(test: () -> Unit) {
        val before = shell("settings get secure $KEYBOARD_SETTING")
        shell("settings put secure $KEYBOARD_SETTING 1")
        try {
            test()
        } finally {
            shell(if (before == "null") "settings delete secure $KEYBOARD_SETTING" else "settings put secure $KEYBOARD_SETTING $before")
        }
    }

    private fun shell(command: String): String =
        ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand(command)).use { it.reader().readText().trim() }

    private fun keyboardTop(scenario: ActivityScenario<MainActivity>): Int? {
        var top: Int? = null
        scenario.onActivity { activity ->
            val view = activity.window.decorView
            val keyboard = ViewCompat.getRootWindowInsets(view)?.getInsets(WindowInsetsCompat.Type.ime())?.bottom ?: 0
            if (keyboard > view.height / 5) top = view.height - keyboard
        }
        return top
    }

    private fun withPanel(
        text: String,
        hits: List<Hit>? = null,
        onPick: (UInt) -> Unit = {},
        highlights: List<Highlight> = emptyList(),
        whatsUp: List<VisibleObject>? = null,
        onPickHighlight: (UInt, Long) -> Unit = { _, _ -> },
        test: () -> Unit,
    ) {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent {
                    MaterialTheme {
                        SearchPanel(
                            text,
                            hits,
                            highlights,
                            whatsUp,
                            {},
                            onPick,
                            onPickHighlight,
                            {},
                        )
                    }
                }
            }
            test()
        }
    }

    private fun sky(scenario: ActivityScenario<MainActivity>): SkySurfaceView {
        lateinit var sky: SkySurfaceView
        scenario.onActivity { sky = checkNotNull(it.window.decorView.sky()) }
        return sky
    }

    private fun show(
        scenario: ActivityScenario<MainActivity>,
        time: Command,
    ) {
        val sky = sky(scenario)
        scenario.onActivity { sky.send(time) }
    }

    private fun awaitWhatsUp() {
        if (!eventually { whatsUp().isNotEmpty() }) throw AssertionError("only ${texts()}")
    }

    private fun whatsUp(): List<String> = texts().dropWhile { it != "What's up" }.drop(1)

    private fun openSearch() {
        assertTrue(
            "no search button",
            eventually { described("Search the sky")?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true },
        )
        assertTrue("no search field", eventually { field()?.isFocused == true })
    }

    private fun type(text: String) {
        val arguments = Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text) }
        assertTrue(eventually { field()?.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, arguments) == true })
    }

    private fun row(
        title: String,
        details: String?,
    ) {
        assertTrue(
            "$title, $details not in ${texts()}",
            eventually {
                val row = node(title)?.let(::clickable)?.let(::withDescendants).orEmpty()
                row.any { it.isClickable } && (details == null || row.any { it.text?.toString() == details })
            },
        )
    }

    private fun press(title: String) {
        assertTrue(eventually { node(title)?.let(::clickable)?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true })
    }

    private fun hold(sky: SkySurfaceView): CountDownLatch {
        val engineThread =
            SkySurfaceView::class.java
                .getDeclaredField("engineThread")
                .apply { isAccessible = true }
                .get(sky) as ExecutorService
        val held = CountDownLatch(1)
        engineThread.execute { held.await(60, TimeUnit.SECONDS) }
        return held
    }

    private fun eventually(check: () -> Boolean): Boolean =
        (1..300).any { attempt ->
            if (attempt > 1) Thread.sleep(100)
            check()
        }

    private fun clickable(node: AccessibilityNodeInfo): AccessibilityNodeInfo? =
        generateSequence(node) {
            it.parent
        }.firstOrNull { it.isClickable }

    private fun field(): AccessibilityNodeInfo? = nodes().firstOrNull { it.isEditable }

    private fun node(text: String): AccessibilityNodeInfo? = nodes().firstOrNull { !it.isEditable && it.text?.toString() == text }

    private fun described(description: String): AccessibilityNodeInfo? =
        nodes().firstOrNull { it.contentDescription?.toString() == description || it.text?.toString() == description }?.let(::clickable)

    private fun texts(): List<String> = nodes().mapNotNull { it.text?.toString() }

    private fun nodes(): List<AccessibilityNodeInfo> {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) automation.clearCache()
        return automation.rootInActiveWindow?.let(::withDescendants).orEmpty()
    }

    private fun withDescendants(node: AccessibilityNodeInfo): List<AccessibilityNodeInfo> =
        listOf(node) + (0 until node.childCount).mapNotNull { node.getChild(it) }.flatMap(::withDescendants)

    private companion object {
        const val KEYBOARD_SETTING = "show_ime_with_hard_keyboard"
        val MARS = Hit(3u, SkyObject.Body(BodyKind.MARS), true)
        val JUPITER = VisibleObject(5u, SkyObject.Body(BodyKind.JUPITER), 60.0, 225.0)
        val FULL_MOON = Command.SetTime(1_767_477_600_000L, animated = false)
        val GEMINIDS = Highlight(50_037u, 1_765_677_600_000L, SkyEvent.Shower("Geminids", "Gemini", moonlit = false))
        val LEONIDS = Highlight(50_045u, 1_763_443_524_022L, SkyEvent.Shower("Leonids", "Leo", moonlit = false))
        val ANDROMEDA =
            Hit(
                60_000u,
                SkyObject.DeepSky(DeepSkyKind.GALAXY, "Andromeda Galaxy", listOf("M 31", "NGC 224"), 177.8, 69.7, null),
                true,
            )
        val ORION = Hit(50_000u, SkyObject.Constellation("Orion"), false)
    }
}
