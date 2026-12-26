package app.syzygy

import android.graphics.Bitmap
import android.graphics.Color
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.sun.jna.Pointer
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder

@RunWith(AndroidJUnit4::class)
class MapPixelsTest {
    private fun image(vararg colours: Int): ByteArray {
        val bitmap = Bitmap.createBitmap(colours.size, 1, Bitmap.Config.ARGB_8888)
        bitmap.isPremultiplied = false
        bitmap.setPixels(colours, 0, colours.size, 0, 0, colours.size, 1)
        return ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
    }

    @Test
    fun decodesWithoutPremultiplying() {
        val map = checkNotNull(decodeMap(image(Color.argb(128, 200, 100, 40), Color.RED, Color.BLUE)))
        assertEquals(3 to 1, map.width to map.height)
        val rgba = ByteBuffer.allocate(map.byteCount).also { map.copyPixelsToBuffer(it) }.array()
        assertArrayEquals(
            listOf(200, 100, 40, 128, 255, 0, 0, 255, 0, 0, 255, 255).map { it.toByte() }.toByteArray(),
            rgba,
        )
    }

    @Test
    fun lockedPixelsAreTheOnesOfTheBitmap() {
        val map = checkNotNull(decodeMap(image(Color.argb(128, 200, 100, 40))))
        val address = NativeWindows.lockPixels(map)
        assertEquals(0xC8_64_28_80.toInt(), Pointer(address).getByteBuffer(0, 4).order(ByteOrder.BIG_ENDIAN).getInt(0))
        NativeWindows.unlockPixels(map)
        assertEquals(0, NativeWindows.lockPixels(Bitmap.createBitmap(1, 1, Bitmap.Config.ALPHA_8)))
    }

    @Test
    fun aBrokenMapIsNull() {
        assertNull(decodeMap("not an image".toByteArray()))
        assertNull(decodeMap(ByteArray(0)))
    }
}
