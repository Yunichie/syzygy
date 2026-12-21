package app.syzygy

import android.content.res.Configuration
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.compose.setContent
import androidx.compose.material3.MaterialTheme
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.Designation
import app.syzygy.engine.Selected
import app.syzygy.engine.SkyObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.Locale

@RunWith(AndroidJUnit4::class)
class SelectionCardTest {
    @Test
    fun compassPoints() {
        val expected = mapOf(0.0 to 0, 22.4 to 0, 22.6 to 1, 180.0 to 4, 337.4 to 7, 337.6 to 0, 359.9 to 0, 360.0 to 0)
        assertEquals(expected, expected.mapValues { compassPoint(it.key) })
    }

    @Test
    fun designationTexts() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val resources = context.resources
        val arabic = context.createConfigurationContext(Configuration().apply { setLocale(Locale.forLanguageTag("ar-EG")) }).resources
        assertEquals("HIP 32349", designationText(resources, Designation.Hipparcos(32349u)))
        assertEquals("TYC 4628-237-1", designationText(resources, Designation.Tycho2(4628u, 237u, 1u)))
        assertEquals("Gaia DR3 3", designationText(resources, Designation.GaiaDr3(3uL)))
        assertEquals("HIP 32349", designationText(arabic, Designation.Hipparcos(32349u)))
    }

    @Test
    fun belowTheHorizonText() {
        val selected = Selected(SkyObject.Star(null, Designation.GaiaDr3(3uL)), 8.0, -5.0, 225.0, null, null, null)
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            scenario.onActivity { it.setContent { MaterialTheme { SelectionCard(selected) } } }
            val automation = InstrumentationRegistry.getInstrumentation().uiAutomation
            val shown =
                (1..50).any { attempt ->
                    if (attempt > 1) Thread.sleep(100)
                    BELOW in automation.rootInActiveWindow?.texts().orEmpty()
                }
            assertTrue(shown)
        }
    }

    private fun AccessibilityNodeInfo.texts(): List<String> =
        listOfNotNull(text?.toString()) + (0 until childCount).flatMap { getChild(it)?.texts().orEmpty() }

    private companion object {
        const val BELOW = "Below the horizon in the south-west"
    }
}
