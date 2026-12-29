package app.syzygy

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import app.syzygy.engine.SkyEngine
import app.syzygy.engine.SmallerMaps

fun decodeMap(image: ByteArray): Bitmap? =
    BitmapFactory.decodeByteArray(image, 0, image.size, BitmapFactory.Options().apply { inPremultiplied = false })

fun smallerMaps(map: Bitmap): SmallerMaps = map.withPixels { SmallerMaps(map.width.toUInt(), map.height.toUInt(), it) }

fun SkyEngine.addMap(
    id: UInt,
    map: Bitmap,
    smaller: SmallerMaps = smallerMaps(map),
) {
    smaller.use { map.withPixels { address -> addMap(id, address, it) } }
    map.recycle()
}

private fun <T> Bitmap.withPixels(read: (ULong) -> T): T {
    val address = NativeWindows.lockPixels(this)
    try {
        return read(address.toULong())
    } finally {
        if (address != 0L) NativeWindows.unlockPixels(this)
    }
}
