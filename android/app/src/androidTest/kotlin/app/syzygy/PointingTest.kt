package app.syzygy

import android.content.Context.MODE_PRIVATE
import android.content.pm.ActivityInfo.SCREEN_ORIENTATION_LOCKED
import android.content.pm.ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
import android.hardware.SensorManager
import android.os.Build
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.view.KeyEvent
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.edit
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Command
import app.syzygy.engine.GraphicsBackend
import app.syzygy.engine.Place
import app.syzygy.engine.TimeState
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.time.Instant
import kotlin.math.abs

@RunWith(AndroidJUnit4::class)
class PointingTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val automation = instrumentation.uiAutomation

    @Before
    @After
    fun clear() {
        instrumentation.targetContext.getSharedPreferences("options", MODE_PRIVATE).edit(commit = true) { clear() }
    }

    @Before
    fun startInTouchMode() = instrumentation.setInTouchMode(true)

    @Test
    fun declinationMatchesNoaa() {
        val newYear2027 = Instant.parse("2027-01-01T00:00:00Z").toEpochMilli()
        assertEquals(12.83f, declinationDeg(SYDNEY, newYear2027), 0.5f)
        assertEquals(-10.98f, declinationDeg(REYKJAVIK, newYear2027), 0.5f)
    }

    @Test
    fun declinationFollowsThePlace() {
        launch().use { scenario ->
            fun declination(): Float {
                var degrees = 0f
                scenario.onActivity {
                    val sky = checkNotNull(it.window.decorView.sky())
                    degrees =
                        SkySurfaceView::class.java
                            .getDeclaredField("declinationDeg")
                            .apply { isAccessible = true }
                            .getFloat(sky)
                }
                return degrees
            }
            for (place in listOf(SYDNEY, REYKJAVIK)) {
                val expected = declinationDeg(place, System.currentTimeMillis())
                val follows = {
                    scenario.onActivity { checkNotNull(it.window.decorView.sky()).setPlace(place) }
                    abs(declination() - expected) < 0.01f
                }
                assertTrue("$expected", eventually(follows))
            }
        }
    }

    @Test
    fun theButtonStartsAndStopsPointing() {
        launch().use { scenario ->
            press(POINT)
            assertTrue(eventually { isPointing() && isListening() })
            scenario.onActivity { assertEquals(SCREEN_ORIENTATION_LOCKED, it.requestedOrientation) }
            press(POINT)
            assertTrue(eventually { !isPointing() && !isListening() })
            scenario.onActivity { assertEquals(SCREEN_ORIENTATION_UNSPECIFIED, it.requestedOrientation) }
        }
    }

    @Test
    fun theSensorRestsInTheBackground() {
        launch().use { scenario ->
            press(POINT)
            assertTrue(eventually { isListening() })
            scenario.moveToState(Lifecycle.State.CREATED)
            assertTrue(eventually { !isListening() })
            scenario.moveToState(Lifecycle.State.RESUMED)
            assertStillPointing()
        }
    }

    @Test
    fun pointingSurvivesRecreation() {
        launch().use { scenario ->
            press(POINT)
            assertTrue(eventually { isListening() })
            scenario.recreate()
            assertStillPointing()
        }
    }

    @Test
    fun turningToAnObjectStopsPointing() {
        launch().use { scenario ->
            press(POINT)
            assertTrue(eventually { isListening() })
            press(SEARCH)
            val moon = Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, "moon") }
            assertTrue(
                eventually {
                    automation.rootInActiveWindow
                        ?.let(::withDescendants)
                        ?.firstOrNull { it.isEditable }
                        ?.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, moon) == true
                },
            )
            press("Moon")
            assertTrue("a search result", eventually { node("Centre") != null && !isListening() })
            for (button in listOf("Centre", "Look closer")) {
                press("Close")
                press(POINT)
                assertTrue(eventually { isListening() })
                scenario.onActivity { checkNotNull(it.window.decorView.sky()).send(Command.SelectObject(MOON)) }
                press(button)
                assertTrue(button, eventually { !isListening() })
            }
        }
    }

    @Test
    fun controlsFadeAndReturn() {
        launch().use { scenario ->
            show(scenario) { time, onTime -> Screen(time, onTime) }
            press(POINT)
            assertTrue("the controls stay", eventually { node(SEARCH) == null && node(POINT) == null })
            tapTheSky()
            press("Layers")
            Thread.sleep(6_000)
            assertTrue("the controls left with Layers open", node(SEARCH) != null)
        }
    }

    @Test
    fun aKeyBringsTheControlsBack() {
        launch().use { scenario ->
            show(scenario) { time, onTime -> Screen(time, onTime) }
            press(POINT)
            assertTrue("the controls stay", eventually { node(POINT) == null })
            instrumentation.sendKeyDownUpSync(KeyEvent.KEYCODE_TAB)
            assertTrue("no controls", eventually { node(POINT) != null })
            Thread.sleep(6_000)
            assertTrue("the controls left", node(POINT) != null)
        }
    }

    @Test
    fun controlsAreThereAfterSearch() {
        launch().use { scenario ->
            show(scenario) { time, onTime -> Screen(time, onTime) }
            press(POINT)
            press(SEARCH)
            Thread.sleep(6_000)
            withTimeToAct(30_000) {
                press("Close")
                assertTrue("no controls", eventually { node(POINT) != null })
            }
        }
    }

    @Test
    fun controlsStayForAccessibilityServices() {
        launch().use {
            press(POINT)
            Thread.sleep(6_000)
            assertTrue("the controls left", node(SEARCH) != null)
            assertTrue("pointing stopped", isPointing())
        }
    }

    @Test
    fun theHintShowsForAPoorCompass() {
        var poor by mutableStateOf(true)
        launch().use { scenario ->
            show(scenario) { time, onTime -> Screen(time, onTime, isPoor = { _, _, _ -> poor }) }
            assertTrue(eventually { node(POINT) != null })
            assertEquals(null, node(HINT))
            press(POINT)
            assertTrue(eventually { node(HINT) != null && node(SEARCH) == null })
            poor = false
            assertTrue(eventually { node(HINT) == null })
            poor = true
            assertTrue(eventually { node(HINT) != null })
            tapTheSky()
            press(POINT)
            assertTrue(eventually { node(HINT) == null })
        }
    }

    @Test
    fun noSensorNoButton() {
        var hasSensor by mutableStateOf(true)
        launch().use { scenario ->
            show(scenario) { time, onTime -> Screen(time, onTime, hasSensor = hasSensor) }
            press(POINT)
            assertTrue(eventually { isListening() })
            hasSensor = false
            assertTrue(eventually { node(SEARCH) != null && !isListening() })
            assertEquals(null, node(POINT))
        }
    }

    @Composable
    private fun Screen(
        time: TimeState?,
        onTime: (TimeState) -> Unit,
        hasSensor: Boolean = true,
        isPoor: (Int, Float?, Boolean) -> Boolean = { _, _, _ -> false },
    ) {
        val manager = instrumentation.targetContext.getSystemService(SensorManager::class.java)
        SkyScreen(
            failed = false,
            backend = GraphicsBackend.AUTO,
            place = SYDNEY.here(),
            askForLocation = false,
            selected = null,
            details = null,
            time = time,
            onUseLocation = {},
            onFirstFrame = {},
            onError = {},
            onSelected = { _, _ -> },
            onTime = onTime,
            sensor = if (hasSensor) pointingSensor(manager) else null,
            controlsFade = true,
            isCompassPoor = isPoor,
        )
    }

    private fun show(
        scenario: ActivityScenario<MainActivity>,
        content: @Composable (TimeState?, (TimeState) -> Unit) -> Unit,
    ) {
        var time by mutableStateOf<TimeState?>(null)
        scenario.onActivity { it.setContent { content(time) { shown -> time = shown } } }
        assertTrue(eventually { time != null })
    }

    private fun tapTheSky() {
        shell("input tap 500 1300")
    }

    private fun assertStillPointing() {
        assertTrue("not listening", eventually { isListening() })
        tapTheSky()
        assertTrue("not pointing", eventually { isPointing() })
    }

    private fun launch(): ActivityScenario<MainActivity> = ActivityScenario.launch(MainActivity::class.java)

    @Suppress("DEPRECATION")
    private fun isPointing(): Boolean = clickable(POINT)?.isChecked == true

    private fun isListening(): Boolean {
        val dump = shell("dumpsys sensorservice")
        val open = dump.substringAfter("open event connections", "").substringBefore("open direct connections", "")
        assertTrue(dump, open.isNotEmpty() || "0 open event connections" in dump)
        return "app.syzygy" in open
    }

    private fun withTimeToAct(
        ms: Int,
        block: () -> Unit,
    ) {
        val setting = "secure accessibility_interactive_ui_timeout_ms"
        val before = shell("settings get $setting").trim()
        shell("settings put $setting $ms")
        try {
            val manager = instrumentation.targetContext.getSystemService(AccessibilityManager::class.java)
            assertTrue(eventually { manager.getRecommendedTimeoutMillis(0, AccessibilityManager.FLAG_CONTENT_CONTROLS) == ms })
            block()
        } finally {
            shell(if (before == "null") "settings delete $setting" else "settings put $setting $before")
        }
    }

    private fun shell(command: String): String =
        ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand(command)).use { it.reader().readText() }

    private fun press(text: String) =
        assertTrue(
            "no $text",
            eventually {
                clickable(text)?.performAction(AccessibilityNodeInfo.ACTION_CLICK) == true
            },
        )

    private fun eventually(check: () -> Boolean): Boolean =
        (1..100).any { attempt ->
            if (attempt > 1) Thread.sleep(100)
            check()
        }

    private fun clickable(text: String): AccessibilityNodeInfo? = generateSequence(node(text)) { it.parent }.firstOrNull { it.isClickable }

    private fun node(text: String): AccessibilityNodeInfo? {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) automation.clearCache()
        return automation.rootInActiveWindow?.let(::withDescendants)?.firstOrNull {
            it.text?.toString() == text || it.contentDescription?.toString() == text
        }
    }

    private fun withDescendants(node: AccessibilityNodeInfo): List<AccessibilityNodeInfo> =
        listOf(node) + (0 until node.childCount).mapNotNull { node.getChild(it) }.flatMap(::withDescendants)

    private companion object {
        const val MOON = 8u
        const val POINT = "Point at the sky"
        const val SEARCH = "Search the sky"
        const val HINT = "The compass is unsure. Move the phone in a figure of eight."
        val SYDNEY = Place(-33.867, 151.217)
        val REYKJAVIK = Place(64.147, -21.94)
    }
}
