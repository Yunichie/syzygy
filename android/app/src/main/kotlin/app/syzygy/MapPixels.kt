package app.syzygy

import android.graphics.BitmapFactory
import java.nio.ByteBuffer

class MapPixels(
    val widthPx: Int,
    val heightPx: Int,
    val rgba: ByteArray,
)

fun decodeMap(image: ByteArray): MapPixels? {
    val options = BitmapFactory.Options().apply { inPremultiplied = false }
    val bitmap = BitmapFactory.decodeByteArray(image, 0, image.size, options) ?: return null
    val rgba = ByteBuffer.allocate(bitmap.byteCount).also { bitmap.copyPixelsToBuffer(it) }.array()
    return MapPixels(bitmap.width, bitmap.height, rgba).also { bitmap.recycle() }
}
