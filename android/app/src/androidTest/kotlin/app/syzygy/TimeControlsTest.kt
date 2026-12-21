package app.syzygy

import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.material3.MaterialTheme
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Command
import app.syzygy.engine.TimeState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.time.ZoneId
import java.util.Locale
import java.util.concurrent.CopyOnWriteArrayList

@RunWith(AndroidJUnit4::class)
class TimeControlsTest {
    @Test
    fun timeTextShowsDateAndTime() {
        val utc = timeText(SHOWN_MS, Locale.UK, ZoneId.of("UTC"))
        assertTrue(utc, "2026" in utc && "20:30" in utc)
        val jakarta = timeText(SHOWN_MS, Locale.UK, ZoneId.of("Asia/Jakarta"))
        assertTrue(jakarta, "03:30" in jakarta)
        val arabic = timeText(SHOWN_MS, Locale.forLanguageTag("ar-EG"), ZoneId.of("UTC"))
        assertTrue(arabic, arabic.any { it in '\u0660'..'\u0669' })
    }

    @Test
    fun panelSendsCommands() {
        val commands = CopyOnWriteArrayList<Command>()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { MaterialTheme { TimePanel(LIVE, { command -> commands.add(command) }) } } }
            click("+1 hour")
            click("−1 day")
            click("1 h/s")
            assertTrue(commands.toString(), eventually { commands.size >= 3 })
            assertEquals(listOf(Command.ShiftTime(3_600_000), Command.ShiftTime(-86_400_000), Command.SetRate(3600.0)), commands)
        }
    }

    @Test
    fun nowIsDisabledWhenLive() {
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { MaterialTheme { TimePanel(LIVE, {}) } } }
            assertTrue(eventually { !clickable(node("Now")).isEnabled })
            scenario.onActivity { it.setContent { MaterialTheme { TimePanel(LIVE.copy(live = false), {}) } } }
            assertTrue(eventually { clickable(node("Now")).isEnabled })
        }
    }

    @Test
    fun limitNoticeShows() {
        val notice = InstrumentationRegistry.getInstrumentation().targetContext.getString(R.string.time_limit)
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity {
                it.setContent { MaterialTheme { TimePanel(TimeState(SHOWN_MS, 0.0, false, true), {}) } }
            }
            node(notice)
        }
    }

    private fun eventually(check: () -> Boolean): Boolean =
        (1..50).any { attempt ->
            if (attempt > 1) Thread.sleep(100)
            check()
        }

    private fun click(text: String) {
        assertTrue(text, clickable(node(text)).performAction(AccessibilityNodeInfo.ACTION_CLICK))
    }

    private fun clickable(node: AccessibilityNodeInfo): AccessibilityNodeInfo =
        generateSequence(node) { it.parent }.firstOrNull { it.isClickable } ?: node

    private fun node(text: String): AccessibilityNodeInfo {
        val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
        repeat(50) { attempt ->
            if (attempt > 0) Thread.sleep(100)
            automation.rootInActiveWindow?.find(text)?.let { return it }
        }
        throw AssertionError("no node reads \"$text\"")
    }

    private fun AccessibilityNodeInfo.find(text: String): AccessibilityNodeInfo? =
        takeIf { this.text?.toString() == text } ?: (0 until childCount).firstNotNullOfOrNull { getChild(it)?.find(text) }

    private companion object {
        const val SHOWN_MS = 1_797_885_000_000L
        val LIVE = TimeState(SHOWN_MS, 1.0, true, false)
    }
}
