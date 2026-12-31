package app.syzygy

import android.app.Application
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
