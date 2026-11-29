package app.syzygy

import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class MainActivityTest {
    @Test
    fun skyComesBackAfterBackgroundingAndRecreation() {
        FirstFrames.clear()
        ActivityScenario.launch(MainActivity::class.java).use { scenario ->
            assertTrue("sky never drew after launch", FirstFrames.awaitOne())
            repeat(5) { round ->
                scenario.moveToState(Lifecycle.State.CREATED)
                scenario.moveToState(Lifecycle.State.RESUMED)
                assertTrue("sky never came back after backgrounding #${round + 1}", FirstFrames.awaitOne())
            }
            scenario.recreate()
            assertTrue("sky never came back after recreation", FirstFrames.awaitOne())
        }
    }
}
