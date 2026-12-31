package app.syzygy

import android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_BACK
import android.content.Context.MODE_PRIVATE
import android.os.Build
import android.view.accessibility.AccessibilityNodeInfo
import androidx.core.content.edit
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Command
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.concurrent.atomic.AtomicInteger

@RunWith(AndroidJUnit4::class)
class SourcesTest {
    private val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val options = context.getSharedPreferences("options", MODE_PRIVATE)
    private val golden = {
        InstrumentationRegistry
            .getInstrumentation()
            .context.assets
            .open("golden-satellites.syzp")
    }

    @Before
    @After
    fun clear() {
        openSatellites = offline
        options.edit(commit = true) { clear() }
        context.filesDir.listFiles { file -> file.name.startsWith("satellites") }?.forEach { it.delete() }
    }

    @Test
    fun sourcesListEverythingShipped() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            press("Tonight")
            openSources()
            val missing =
                mutableListOf(
                    "ESA, Gaia DPAC",
                    "NASA/JPL-Caltech",
                    "IAU and Sky & Telescope",
                    "Jenniskens 1994",
                    "Jenniskens et al. 2016",
                    "Mattia Verga, OpenNGC",
                    "except galaxies, nebulae and clusters: CC BY-NC 4.0, creative",
                    "Galaxies, nebulae and clusters: CC BY-SA 4.0, creative",
                    "GeoNames",
                    "MPL-2.0",
                )
            assertTrue(
                "not shown: $missing",
                eventually {
                    val nodes = nodes()
                    val texts = nodes.mapNotNull { it.text?.toString() }
                    missing.removeAll { wanted -> texts.any { wanted in it } }
                    nodes.lastOrNull { it.isScrollable }?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
                    missing.isEmpty()
                },
            )
            assertEquals("the time chip shows through the dialog", null, nodes().firstOrNull(::isTimeChip))
            assertTrue("the dialog has no focus", eventually { !scenario.hasFocus() })
            automation.performGlobalAction(GLOBAL_ACTION_BACK)
            assertTrue("the sky didn't come back", eventually { nodes().any(::isTimeChip) })
        }
    }

    @Test
    fun sourcesSayWhereOrbitsComeFrom() {
        openSatellites = golden
        assertListed(
            "Test satellites",
            "Satellite orbits come from GitHub, once a day while Satellites is on. Your place is never sent.",
        )
    }

    @Test
    fun switchedOffSatellitesAreNotDownloaded() {
        val downloads = AtomicInteger()
        openSatellites = {
            downloads.incrementAndGet()
            golden()
        }
        options.save(SkyOptions(satellites = false))
        val old = File(context.filesDir, "satellites-1.syzp")
        golden().use { input -> old.outputStream().use(input::copyTo) }
        assertTrue(old.setLastModified(0))
        assertListed("Test satellites")
        assertEquals(0, downloads.get())
    }

    private fun assertListed(vararg wanted: String) =
        ActivityScenario.launch(MainActivity::class.java).use {
            press("Tonight")
            openSources()
            val missing = wanted.toMutableList()
            assertTrue(
                "not shown: $missing",
                eventually {
                    val nodes = nodes()
                    missing.removeAll { text -> nodes.any { it.text?.contains(text) == true } }
                    nodes.lastOrNull { it.isScrollable }?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
                    missing.isEmpty()
                },
            )
        }

    @Test
    fun sourcesOpenFromTheCardAndTonight() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            press("Tonight")
            openSources()
            assertTrue("no Sources from Tonight", eventually { showsSources() })
            press("Close")
            assertTrue(eventually { find("Drag handle") != null && scenario.hasFocus() })
            assertTrue(automation.performGlobalAction(GLOBAL_ACTION_BACK))
            scenario.onActivity { checkNotNull(it.window.decorView.sky()).send(Command.SelectObject(MOON)) }
            assertTrue(eventually { find("Centre") != null })
            val expand = AccessibilityNodeInfo.AccessibilityAction.ACTION_EXPAND.id
            assertTrue(eventually { find("Drag handle")?.performAction(expand) == true })
            press("Sources")
            assertTrue("no Sources from the card", eventually { showsSources() })
        }
    }

    private fun ActivityScenario<MainActivity>.hasFocus(): Boolean {
        var focused = false
        onActivity { focused = it.hasWindowFocus() }
        return focused
    }

    private fun openSources() =
        assertTrue(
            "no Sources",
            eventually {
                nodes().lastOrNull { it.isScrollable }?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)
                find("Sources")?.let(::press) == true
            },
        )

    private fun showsSources(): Boolean = nodes().any { it.text?.contains("ESA, Gaia DPAC") == true }

    private fun find(text: String): AccessibilityNodeInfo? =
        nodes().firstOrNull { it.text?.toString() == text || it.contentDescription?.toString() == text }

    private fun press(text: String) = assertTrue("no $text", eventually { find(text)?.let(::press) == true })

    private fun isTimeChip(node: AccessibilityNodeInfo): Boolean = node.contentDescription?.startsWith("Time: ") == true

    private fun press(node: AccessibilityNodeInfo): Boolean =
        (generateSequence(node) { it.parent }.firstOrNull { it.isClickable } ?: node)
            .performAction(AccessibilityNodeInfo.ACTION_CLICK)

    private fun eventually(check: () -> Boolean): Boolean =
        (1..300).any { attempt ->
            if (attempt > 1) Thread.sleep(100)
            check()
        }

    private fun nodes(): List<AccessibilityNodeInfo> {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) automation.clearCache()
        return automation.rootInActiveWindow?.let(::withDescendants).orEmpty()
    }

    private fun withDescendants(node: AccessibilityNodeInfo): List<AccessibilityNodeInfo> =
        listOf(node) + (0 until node.childCount).mapNotNull { node.getChild(it) }.flatMap(::withDescendants)

    private companion object {
        const val MOON = 8u
    }
}
