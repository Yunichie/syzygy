package app.syzygy

import android.graphics.Color
import android.graphics.HardwareRenderer
import android.graphics.PixelFormat
import android.graphics.RenderNode
import android.hardware.HardwareBuffer
import android.media.ImageReader

private const val SIDE_PX = 128

fun startWindowRenderer() {
    val usage = HardwareBuffer.USAGE_GPU_COLOR_OUTPUT or HardwareBuffer.USAGE_GPU_SAMPLED_IMAGE
    ImageReader.newInstance(SIDE_PX, SIDE_PX, PixelFormat.RGBA_8888, 1, usage).use { reader ->
        val node = RenderNode("early").apply { setPosition(0, 0, SIDE_PX, SIDE_PX) }
        node.beginRecording().drawColor(Color.BLACK)
        node.endRecording()
        val renderer = HardwareRenderer()
        renderer.setSurface(reader.surface)
        renderer.setContentRoot(node)
        renderer.createRenderRequest().setWaitForPresent(true).syncAndDraw()
        renderer.destroy()
    }
}
