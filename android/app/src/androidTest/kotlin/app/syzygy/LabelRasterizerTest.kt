package app.syzygy

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class LabelRasterizerTest {
    private fun LabelBitmap.isInked(): Boolean = alpha.any { it.toInt() and 0xFF > 128 }

    @Test
    fun rasterizesAName() {
        val label = LabelRasterizer(36f).rasterize("Sirius")
        assertTrue(label.widthPx > label.heightPx && label.heightPx > 0)
        assertEquals(label.widthPx * label.heightPx, label.alpha.size)
        assertTrue(label.isInked())
    }

    @Test
    fun rasterizesNothing() {
        val label = LabelRasterizer(36f).rasterize("")
        assertTrue(label.widthPx >= 1)
        assertEquals(label.widthPx * label.heightPx, label.alpha.size)
    }

    @Test
    fun rasterizesArabic() {
        assertTrue(LabelRasterizer(36f).rasterize("الشعرى").isInked())
    }

    @Test
    fun largerTextIsTaller() {
        assertTrue(LabelRasterizer(72f).rasterize("Sirius").heightPx > LabelRasterizer(36f).rasterize("Sirius").heightPx)
    }
}
