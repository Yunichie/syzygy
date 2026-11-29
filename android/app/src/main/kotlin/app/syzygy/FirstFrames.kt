package app.syzygy

import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit

internal object FirstFrames {
    private val drawn = Semaphore(0)

    fun record() = drawn.release()

    fun clear() {
        drawn.drainPermits()
    }

    fun awaitOne(): Boolean = drawn.tryAcquire(10, TimeUnit.SECONDS)
}
