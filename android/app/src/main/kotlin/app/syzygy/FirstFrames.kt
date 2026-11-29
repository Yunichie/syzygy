package app.syzygy

import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit

/**
 * Test-only hook: one permit for every sky view that opened and drew its first frame, so
 * instrumented tests can wait for the sky instead of sleeping. Only debug builds record into it,
 * behind [BuildConfig.DEBUG], so R8 strips it from release builds.
 */
internal object FirstFrames {
    private val drawn = Semaphore(0)

    fun record() = drawn.release()

    fun clear() {
        drawn.drainPermits()
    }

    /** Waits up to 10 s for a view to draw its first frame; false if none did. */
    fun awaitOne(): Boolean = drawn.tryAcquire(10, TimeUnit.SECONDS)
}
