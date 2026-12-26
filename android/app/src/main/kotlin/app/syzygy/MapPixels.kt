package app.syzygy

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import app.syzygy.engine.SkyEngine

fun decodeMap(image: ByteArray): Bitmap? =
    BitmapFactory.decodeByteArray(image, 0, image.size, BitmapFactory.Options().apply { inPremultiplied = false })

fun SkyEngine.addMap(
    id: UInt,
    map: Bitmap,
) {
    val address = NativeWindows.lockPixels(map)
    try {
        addMap(id, map.width.toUInt(), map.height.toUInt(), address.toULong())
    } finally {
        if (address != 0L) NativeWindows.unlockPixels(map)
        map.recycle()
    }
}
