package app.syzygy

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import java.nio.ByteBuffer
import kotlin.math.ceil

class LabelBitmap(
    val widthPx: Int,
    val heightPx: Int,
    val alpha: ByteArray,
)

class LabelRasterizer(
    textSizePx: Float,
) {
    private val paint =
        Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = Color.WHITE
            textSize = textSizePx
        }

    fun rasterize(text: String): LabelBitmap {
        val metrics = paint.fontMetrics
        val widthPx = ceil(paint.measureText(text)).toInt() + 2 * PADDING_PX
        val heightPx = ceil(metrics.descent - metrics.ascent).toInt() + 2 * PADDING_PX
        val bitmap = Bitmap.createBitmap(widthPx, heightPx, Bitmap.Config.ALPHA_8)
        Canvas(bitmap).drawText(text, PADDING_PX.toFloat(), PADDING_PX - metrics.ascent, paint)
        val rowBytes = bitmap.rowBytes
        val pixels = ByteBuffer.allocate(bitmap.byteCount).also { bitmap.copyPixelsToBuffer(it) }.array()
        bitmap.recycle()
        if (rowBytes == widthPx) return LabelBitmap(widthPx, heightPx, pixels)
        val alpha = ByteArray(widthPx * heightPx)
        for (row in 0 until heightPx) System.arraycopy(pixels, row * rowBytes, alpha, row * widthPx, widthPx)
        return LabelBitmap(widthPx, heightPx, alpha)
    }

    private companion object {
        const val PADDING_PX = 2
    }
}
