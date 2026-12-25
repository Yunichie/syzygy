package app.syzygy

import android.util.DisplayMetrics
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.syzygy.engine.LabelStyle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class LabelRasterizerTest {
    private val metrics =
        InstrumentationRegistry
            .getInstrumentation()
            .targetContext.resources.displayMetrics
    private val rasterizer = LabelRasterizer(metrics)

    private fun LabelBitmap.channel(index: Int): List<Int> =
        inkAndHalo.filterIndexed { at, _ -> at % 2 == index }.map { it.toInt() and 0xFF }

    private fun LabelBitmap.fits(): Boolean = inkAndHalo.size == 2 * widthPx * heightPx && widthPx in 1..ATLAS_PX && heightPx in 1..ATLAS_PX

    @Test
    fun theHaloSurroundsTheLetters() {
        val label = rasterizer.rasterize("Sirius", LabelStyle.BRIGHT_STAR)
        val (ink, halo) = listOf(label.channel(0), label.channel(1))
        assertTrue(label.fits() && label.widthPx > label.heightPx)
        assertTrue(ink.max() > 200)
        assertTrue("${halo.max()}", halo.max() > 60)
        val beside = ink.indices.filter { ink[it] == 0 && halo[it] > 20 }
        assertTrue("${beside.size} of ${ink.size}", beside.size > ink.size / 10)
        val edge =
            ink.indices.filter {
                it / label.widthPx in setOf(0, label.heightPx - 1) || it % label.widthPx in setOf(0, label.widthPx - 1)
            }
        assertTrue("the halo is cut off", edge.all { halo[it] < 12 })
    }

    @Test
    fun rasterizesNothing() = assertTrue(rasterizer.rasterize("", LabelStyle.FAINT_STAR).fits())

    @Test
    fun arabicAndLongNamesFit() {
        val large = LabelRasterizer(metrics.scaled(2f))
        for (style in LabelStyle.entries) {
            for (name in listOf("الشعرى", "Triangulum Australe", "Camelopardalis", "Large Magellanic Cloud")) {
                val label = large.rasterize(name, style)
                assertTrue("$name is ${label.widthPx} wide", label.fits() && label.channel(0).max() > 128)
            }
        }
    }

    @Test
    fun planetsAreLargerThanFaintStars() {
        val heights = listOf(LabelStyle.PLANET, LabelStyle.FAINT_STAR).map { rasterizer.rasterize("Mars", it).heightPx }
        assertTrue("$heights", heights[0] > heights[1])
    }

    @Test
    fun constellationsAreInCapitals() {
        val names = listOf("Orion", "ORION").map { rasterizer.rasterize(it, LabelStyle.CONSTELLATION).inkAndHalo.toList() }
        assertEquals(names[0], names[1])
    }

    @Test
    fun constellationsAreWiderThanStars() {
        val (constellation, star) =
            listOf(LabelStyle.CONSTELLATION, LabelStyle.FAINT_STAR).map { rasterizer.rasterize("ORION", it).widthPx }
        assertTrue("$constellation beside $star", constellation >= 1.25 * star)
    }

    private fun DisplayMetrics.scaled(fontScale: Float) =
        DisplayMetrics().also {
            it.setTo(this)
            @Suppress("DEPRECATION")
            it.scaledDensity = density * fontScale
        }

    private companion object {
        const val ATLAS_PX = 2048
    }
}
