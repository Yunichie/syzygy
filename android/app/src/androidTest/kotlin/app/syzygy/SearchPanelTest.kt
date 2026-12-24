package app.syzygy

import android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_BACK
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
import app.syzygy.engine.Highlight
import app.syzygy.engine.Hit
import app.syzygy.engine.SkyEvent
import app.syzygy.engine.SkyObject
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
    fun pickingReportsTheHit() {
        val picked = AtomicReference<Hit>()
        withPanel("m", listOf(MARS, ORION), picked::set) {
            press("Orion")
            assertTrue(eventually { picked.get() == ORION })
        }
    }

    @Test
    fun emptySearchShowsHighlights() {
        val picked = AtomicReference<Pair<UInt, Long>>()
        withPanel("", listOf(MARS), highlights = listOf(GEMINIDS), onPickHighlight = { id, unixMs -> picked.set(id to unixMs) }) {
            row("Mars", "Planet · Up now")
            row("Geminids", null)
            assertTrue(texts().any { "Meteor shower peaks tonight" in it && "Best at" in it })
            assertEquals(listOf("Geminids", "Mars"), texts().filter { it == "Geminids" || it == "Mars" })
            press("Geminids")
            assertTrue(eventually { picked.get() == GEMINIDS.id to GEMINIDS.bestUnixMs })
        }
    }

    @Test
    fun typingHidesHighlights() {
        var text by mutableStateOf("")
        var highlights by mutableStateOf(listOf(GEMINIDS))
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent { MaterialTheme { SearchPanel(text, listOf(MARS), highlights, { text = it }, {}, { _, _ -> }, {}) } }
            }
            row("Geminids", null)
            type("m")
            assertTrue(eventually { "Mars" in texts() && "Geminids" !in texts() })
            scenario.onActivity { highlights = listOf(LEONIDS) }
            InstrumentationRegistry.getInstrumentation().waitForIdleSync()
            assertTrue(texts().toString(), "Leonids" !in texts())
            type("")
            row("Leonids", null)
            row("Mars", null)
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
    fun aFoundObjectIsNotBehindTheTimePanel() {
        ActivityScenario.launch(MainActivity::class.java).use {
            assertTrue(
                eventually {
                    nodes()
                        .firstOrNull {
                            it.contentDescription?.startsWith("Time: ") == true
                        }?.let(::clickable)
                        ?.performAction(AccessibilityNodeInfo.ACTION_CLICK) ==
                        true
                },
            )
            assertTrue(eventually { "More" in texts() })
            openSearch()
            type("jupiter")
            row("Jupiter", null)
            press("Jupiter")
            assertTrue(eventually { field() == null && "Centre" in texts() })
            assertTrue(texts().toString(), "More" !in texts())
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
            row("Jupiter", null)
            lateinit var sky: SkySurfaceView
            scenario.onActivity { sky = checkNotNull(it.window.decorView.sky()) }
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
                automation.performGlobalAction(GLOBAL_ACTION_BACK)
                assertTrue("Back didn't close the keyboard", eventually { keyboardTop(scenario) == null })
                assertTrue("Back closed the panel with the keyboard", field() != null)
                automation.performGlobalAction(GLOBAL_ACTION_BACK)
                assertTrue("Back didn't close the panel", eventually { field() == null && described("Search") != null })
            }
        }
    }

    @Test
    fun atNightTheKeyboardWaitsForATap() {
        val options = instrumentation.targetContext.getSharedPreferences("options", MODE_PRIVATE)
        options.edit(commit = true) { putBoolean("night", true) }
        try {
            withKeyboard {
                ActivityScenario.launch(MainActivity::class.java).use { scenario ->
                    assertTrue(eventually { described("Search")?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true })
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
            assertTrue(eventually { "Jupiter" in texts() && "Saturn" !in texts() })
            var height = 0
            scenario.onActivity { height = it.window.decorView.height }
            val bounds = Rect()
            generateSequence(node("Jupiter")) { it.parent }
                .first { parent -> withDescendants(parent).any { it.isEditable } }
                .getBoundsInScreen(bounds)
            assertTrue("$bounds of $height", bounds.bottom < height / 2)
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
        hits: List<Hit>?,
        onPick: (Hit) -> Unit = {},
        highlights: List<Highlight> = emptyList(),
        onPickHighlight: (UInt, Long) -> Unit = { _, _ -> },
        test: () -> Unit,
    ) {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { MaterialTheme { SearchPanel(text, hits, highlights, {}, onPick, onPickHighlight, {}) } } }
            test()
        }
    }

    private fun openSearch() {
        assertTrue("no search button", eventually { described("Search")?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true })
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
        nodes().firstOrNull { it.contentDescription?.toString() == description }?.let(::clickable)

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
        val GEMINIDS = Highlight(50_037u, 1_765_677_600_000L, SkyEvent.Shower("Geminids", "Gemini", moonlit = false))
        val LEONIDS = Highlight(50_045u, 1_763_443_524_022L, SkyEvent.Shower("Leonids", "Leo", moonlit = false))
        val ORION = Hit(50_000u, SkyObject.Constellation("Orion"), false)
    }
}
