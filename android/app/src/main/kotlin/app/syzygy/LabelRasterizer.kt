package app.syzygy

import android.graphics.Bitmap
import android.graphics.BlurMaskFilter
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.util.DisplayMetrics
import android.util.TypedValue
import app.syzygy.engine.LabelStyle
import java.nio.ByteBuffer
import java.util.Locale
import kotlin.math.ceil

class LabelBitmap(
    val widthPx: Int,
    val heightPx: Int,
    val inkAndHalo: ByteArray,
)

class LabelRasterizer(
    metrics: DisplayMetrics,
) {
    private val paddingPx = ceil(PADDING_DP * metrics.density).toInt()
    private val blur = BlurMaskFilter(BLUR_DP * metrics.density, BlurMaskFilter.Blur.NORMAL)
    private val paints =
        LabelStyle.entries.associateWith { style ->
            Paint(Paint.ANTI_ALIAS_FLAG).apply {
                val (sizeSp, weight) =
                    when (style) {
                        LabelStyle.PLANET -> 15f to 600
                        LabelStyle.BRIGHT_STAR -> 14f to 500
                        LabelStyle.FAINT_STAR -> 13f to 400
                        LabelStyle.CONSTELLATION -> 11.5f to 500
                        LabelStyle.GRID -> 11.5f to 400
                        LabelStyle.DIRECTION -> 15f to 600
                    }
                textSize = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, sizeSp, metrics)
                typeface = Typeface.create(Typeface.DEFAULT, weight, false)
                if (style == LabelStyle.CONSTELLATION) letterSpacing = CAPITALS_SPACING_EM
            }
        }

    fun rasterize(
        name: String,
        style: LabelStyle,
    ): LabelBitmap {
        val text = if (style == LabelStyle.CONSTELLATION) name.uppercase(Locale.ROOT) else name
        val paint = paints.getValue(style)
        val metrics = paint.fontMetrics
        val widthPx = ceil(paint.measureText(text)).toInt() + 2 * paddingPx
        val heightPx = ceil(metrics.descent - metrics.ascent).toInt() + 2 * paddingPx
        val bitmap = Bitmap.createBitmap(widthPx, heightPx, Bitmap.Config.ALPHA_8)
        val rowBytes = bitmap.rowBytes
        val inkAndHalo = ByteArray(2 * widthPx * heightPx)
        for ((channel, filter) in listOf(null, blur).withIndex()) {
            bitmap.eraseColor(0)
            paint.maskFilter = filter
            Canvas(bitmap).drawText(text, paddingPx.toFloat(), paddingPx - metrics.ascent, paint)
            val pixels = ByteBuffer.allocate(bitmap.byteCount).also { bitmap.copyPixelsToBuffer(it) }.array()
            for (y in 0 until heightPx) {
                for (x in 0 until widthPx) inkAndHalo[2 * (y * widthPx + x) + channel] = pixels[y * rowBytes + x]
            }
        }
        bitmap.recycle()
        return LabelBitmap(widthPx, heightPx, inkAndHalo)
    }

    private companion object {
        const val PADDING_DP = 5f
        const val BLUR_DP = 4f
        const val CAPITALS_SPACING_EM = 0.21f
    }
}
