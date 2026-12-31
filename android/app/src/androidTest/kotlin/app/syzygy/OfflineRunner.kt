package app.syzygy

import android.app.Application
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.AndroidJUnitRunner
import java.io.IOException
import java.io.InputStream

class OfflineRunner : AndroidJUnitRunner() {
    override fun callApplicationOnCreate(app: Application) {
        openSatellites = offline
        super.callApplicationOnCreate(app)
    }
}

val offline: () -> InputStream = { throw IOException("tests stay offline") }

val goldenSatellites: () -> InputStream = {
    InstrumentationRegistry
        .getInstrumentation()
        .context.assets
        .open("golden-satellites.syzp")
}

fun forgetSatellites() {
    openSatellites = offline
    val folder = InstrumentationRegistry.getInstrumentation().targetContext.filesDir
    folder.listFiles { file -> file.name.startsWith("satellites") }?.forEach { it.delete() }
}
