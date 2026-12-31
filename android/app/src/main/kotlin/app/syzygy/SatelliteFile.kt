package app.syzygy

import android.os.ParcelFileDescriptor
import android.util.Log
import app.syzygy.engine.SatellitePack
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.net.UnknownHostException

private const val TAG = "Syzygy"
private const val ADDRESS = "https://github.com/Yunichie/syzygy/releases/download/satellites/satellites-1.syzp"
private const val TIMEOUT_MS = 10_000
private const val MAX_BYTES = 4 shl 20
private const val HOUR_MS = 3_600_000L
private const val FRESH_MS = 20 * HOUR_MS

internal var openSatellites: () -> InputStream = {
    (URL(ADDRESS).openConnection() as HttpURLConnection).run {
        setRequestProperty("User-Agent", "Syzygy")
        connectTimeout = TIMEOUT_MS
        readTimeout = TIMEOUT_MS
        inputStream
    }
}

internal class SatelliteFile(
    folder: File,
    private val now: () -> Long = System::currentTimeMillis,
) {
    val file = File(folder, "satellites-1.syzp")
    private val tried = File(folder, "satellites-1.tried")
    private val new = File(folder, "satellites-1.new")

    fun isDue(): Boolean = !file.isYoungerThan(FRESH_MS) && !tried.isYoungerThan(HOUR_MS)

    private fun File.isYoungerThan(ageMs: Long): Boolean = now() - lastModified() in 0..ageMs

    fun open(): SatellitePack? =
        try {
            file.takeIf(File::exists)?.let(::openPack)
        } catch (error: Exception) {
            Log.w(TAG, "Couldn't read satellites", error)
            file.delete()
            null
        }

    fun download(): Boolean =
        try {
            tried.writeBytes(ByteArray(0))
            tried.setLastModified(now())
            openSatellites().use(::save)
            openPack(new).close()
            new.setLastModified(now())
            new.renameTo(file)
        } catch (error: Exception) {
            Log.w(TAG, "Couldn't fetch satellites", error)
            if (error is UnknownHostException) tried.delete()
            false
        } finally {
            new.delete()
        }

    private fun save(input: InputStream) =
        new.outputStream().use { output ->
            val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
            var saved = 0
            generateSequence { input.read(buffer).takeIf { it >= 0 } }.forEach { read ->
                saved += read
                if (saved > MAX_BYTES) throw IOException("more than $MAX_BYTES bytes")
                output.write(buffer, 0, read)
            }
        }

    private fun openPack(file: File): SatellitePack =
        ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY).use {
            SatellitePack.open(it.fd, 0uL, file.length().toULong())
        }
}
